//! Process-owned preflight and entry point for chart-edition activation and
//! rollback. The process layer folds every Run journal, blocks unfinished
//! operations that could change the affected statement/posting years, builds the
//! canonical plan hash and refuses stale approvals before calling the ledger's
//! atomic publication primitive.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use aggountant_ledger::{
    ChartChangeAction, ChartChangeError, ChartChangeLedgerPlan, Ledger, PeriodState,
};
use aggountant_model::PeriodId;

use crate::{ProcessEngine, ProcessError, RunStatus};

const CODE_BLOCKED: &str = "CHART_CHANGE_BLOCKED";
const CODE_STALE: &str = "CHART_APPROVAL_STALE";
const CODE_INVALID_INPUT: &str = "INVALID_INPUT";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartChangeMode {
    DryRun,
    Apply,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChartRunState {
    pub run_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_gate_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statement_year: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub posting_year: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_archive: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChartPreflightBlocker {
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offending_id: Option<String>,
    pub reason: String,
    pub next_action: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChartPreflight {
    pub affected_from_year: i32,
    pub runs: Vec<ChartRunState>,
    pub blockers: Vec<ChartPreflightBlocker>,
}

fn map_plan_error(error: aggountant_ledger::LedgerError) -> ProcessError {
    match error {
        aggountant_ledger::LedgerError::ChartChange(change) => {
            ProcessError::ChartChange(change)
        }
        aggountant_ledger::LedgerError::MasterDataCorrupt(message) => {
            ProcessError::ChartChange(ChartChangeError {
                code: "MASTERDATA_CORRUPT",
                offending_id: None,
                reason: message,
                next_action: "run `aggountant home upgrade --dry-run` then `--apply` when a bundled snapshot or role file is missing; otherwise inspect masterdata/reference and do not guess".to_string(),
            })
        }
        other => ProcessError::Ledger(other),
    }
}

fn chart_error(
    code: &'static str,
    offending_id: Option<String>,
    reason: impl Into<String>,
    next_action: impl Into<String>,
) -> ProcessError {
    ProcessError::ChartChange(ChartChangeError {
        code,
        offending_id,
        reason: reason.into(),
        next_action: next_action.into(),
    })
}

fn blocker(
    code: &str,
    offending_id: Option<String>,
    reason: impl Into<String>,
    next_action: impl Into<String>,
) -> ChartPreflightBlocker {
    ChartPreflightBlocker {
        code: code.to_string(),
        offending_id,
        reason: reason.into(),
        next_action: next_action.into(),
    }
}

fn status_name(status: RunStatus) -> String {
    serde_json::to_value(status)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| format!("{status:?}"))
}

fn show_run_command(run_id: &str) -> String {
    format!("aggountant run show --run-id {run_id}")
}

fn close_year_next_action(
    run_id: &str,
    gate: Option<&str>,
    status: RunStatus,
    archive_missing: bool,
) -> String {
    match (status, gate) {
        (RunStatus::Completed, None) if archive_missing => format!(
            "inspect with `aggountant close-year show --run-id {run_id}`; write the pending archive with `aggountant close-year resume --run-id {run_id}`"
        ),
        (_, Some(gate)) => format!(
            "inspect with `aggountant close-year show --run-id {run_id}`; continue with `aggountant close-year resume --run-id {run_id}`, or reject the open {gate} with `aggountant close-year answer --run-id {run_id} --gate {gate} --answer reject`; never discard a gate or force a reseal"
        ),
        _ => format!(
            "inspect with `aggountant close-year show --run-id {run_id}`; continue with `aggountant close-year resume --run-id {run_id}` (rejecting an open gate ends the run without forcing a reseal)"
        ),
    }
}

fn close_period_next_action(run_id: &str, gate: Option<&str>) -> String {
    match gate {
        Some(gate) => format!(
            "inspect with `aggountant run show --run-id {run_id}`; answer the open {gate} with `aggountant run answer --run-id {run_id} --gate {gate} --answer reject` (or approve to finish), or continue with `aggountant run resume --run-id {run_id}`"
        ),
        None => format!(
            "inspect with `aggountant run show --run-id {run_id}`; continue with `aggountant run resume --run-id {run_id}`"
        ),
    }
}

fn filing_next_action(run_id: &str, period: &str, gate: Option<&str>) -> String {
    match gate {
        Some("ApproveFiling") => format!(
            "inspect with `aggountant run show --run-id {run_id}`; reject the unapproved filing with `aggountant file-vat approve-filing --run-id {run_id} --answer reject`, or, if a send may already have begun, check `aggountant file-vat status --period {period}` and settle it with `aggountant file-vat reconcile --run-id {run_id}`"
        ),
        Some("ApprovePayment") => format!(
            "inspect with `aggountant run show --run-id {run_id}`; complete the payment step with `aggountant file-vat user-pays --run-id {run_id}` or its payment command"
        ),
        Some(gate) => format!(
            "inspect with `aggountant run show --run-id {run_id}`; answer or reject the open {gate}"
        ),
        None => format!(
            "inspect with `aggountant run show --run-id {run_id}`; for a filing whose outcome is unclear run `aggountant file-vat status --period {period}` and settle it with `aggountant file-vat reconcile --run-id {run_id}`"
        ),
    }
}

fn effect_outcome_unknown(workflow: &str, code: &str) -> bool {
    match workflow {
        "file-vat" => crate::file_vat::filing_outcome_may_be_accepted(code),
        "file-wage" => code == crate::file_wage::UNKNOWN_CODE,
        "file-wage-correction" => code == crate::file_wage_correction::UNKNOWN_CODE,
        "file-employer-report" => code == crate::file_employer_report::UNKNOWN_CODE,
        _ => {
            code == "OUTCOME_UNKNOWN"
                || code.starts_with("OUTCOME_UNKNOWN")
                || code.starts_with("MALFORMED")
                || code.starts_with("HTTP_2")
        }
    }
}

impl ProcessEngine {
    /// Read-only journal/state fold for the chart-change preflight. Uses the same
    /// run status fold as `run list` and the same close-year state read as
    /// `open_close_year_run`.
    pub fn preflight_chart_change(
        &self,
        from_year: i32,
        ledger: &Ledger,
    ) -> Result<ChartPreflight, ProcessError> {
        let mut runs = Vec::new();
        let mut blockers = Vec::new();

        let period_views = ledger.chart_preflight_periods()?;
        let calendar = ledger.fiscal_calendar()?;

        let ids = self.list()?;
        for run_id in ids {
            let folded = self
                .open_journal(&run_id)
                .and_then(|journal| journal.read_all())
                .and_then(|events| crate::fold(&run_id, &events));
            let fold = match folded {
                Ok(fold) => fold,
                Err(error) => {
                    let code = error.error_code().to_string();
                    let message = error.to_string();
                    runs.push(ChartRunState {
                        run_id: run_id.clone(),
                        workflow: None,
                        status: None,
                        period: None,
                        open_gate_id: None,
                        error_code: Some(code.clone()),
                        error_message: Some(message.clone()),
                        statement_year: None,
                        posting_year: None,
                        pending_archive: None,
                    });
                    blockers.push(blocker(
                        "run-state-unreadable",
                        Some(run_id.clone()),
                        format!("run {run_id} journal/state is unreadable ({code}): {message}"),
                        "inspect or restore the run's journal from a backup; chart changes are refused while process state is unreadable",
                    ));
                    continue;
                }
            };
            let summary = fold.summary();
            let status = summary.status;
            let terminal = status.is_terminal();
            let gate = summary.open_gate_id.clone();
            let period = summary.period.clone();
            let workflow = summary.workflow.clone();
            let mut entry = ChartRunState {
                run_id: run_id.clone(),
                workflow: Some(workflow.clone()),
                status: Some(status_name(status)),
                period: Some(period.clone()),
                open_gate_id: gate.clone(),
                error_code: None,
                error_message: None,
                statement_year: None,
                posting_year: None,
                pending_archive: None,
            };

            if workflow == "close-year" {
                match self.close_year_preflight(&run_id) {
                    Ok(info) => {
                        let posting_year = calendar
                            .year_of(info.posting_date)
                            .map(|year| year.year())
                            .unwrap_or_else(|_| info.posting_date.year());
                        entry.statement_year = Some(info.year);
                        entry.posting_year = Some(posting_year);
                        entry.pending_archive = Some(info.archive_missing);
                        let affected = info.year >= from_year || posting_year >= from_year;
                        let pending_archive =
                            info.archive_missing && status == RunStatus::Completed;
                        let superseded_dead = status == RunStatus::NeedsAttention
                            && gate.is_none()
                            && fold.effects.iter().any(|effect| {
                                effect.status == crate::EffectStatus::Rejected
                                    && fold.error_codes.get(&effect.key).map(String::as_str)
                                        == Some("SUPERSEDED_BY_ANOTHER_CLOSE")
                            });
                        let live_close_year = !terminal && !superseded_dead;
                        if (live_close_year || pending_archive) && affected {
                            if pending_archive && terminal {
                                blockers.push(blocker(
                                    "close-year-archive-pending",
                                    Some(run_id.clone()),
                                    format!(
                                        "close-year run {run_id} sealed fiscal year {} but its archive is still missing",
                                        info.year
                                    ),
                                    close_year_next_action(&run_id, gate.as_deref(), status, true),
                                ));
                            } else if live_close_year {
                                blockers.push(blocker(
                                    "close-year-pending",
                                    Some(run_id.clone()),
                                    format!(
                                        "close-year run {run_id} ({}) for fiscal year {} (posting year {}) is unfinished; the chart change could change its statement or posting year",
                                        status_name(status),
                                        info.year,
                                        posting_year
                                    ),
                                    close_year_next_action(&run_id, gate.as_deref(), status, false),
                                ));
                            }
                        }
                    }
                    Err(error) => {
                        let code = error.error_code().to_string();
                        let message = error.to_string();
                        entry.error_code = Some(code.clone());
                        entry.error_message = Some(message.clone());
                        blockers.push(blocker(
                            "close-year-state-unreadable",
                            Some(run_id.clone()),
                            format!(
                                "close-year run {run_id} state is unreadable ({code}): {message}; its statement and posting years are uncertain"
                            ),
                            format!(
                                "inspect with `aggountant close-year show --run-id {run_id}` and restore what is needed; an uncertain unfinished year close blocks the chart change"
                            ),
                        ));
                    }
                }
            }

            if !terminal && workflow != "close-year" {
                let live_status = matches!(status, RunStatus::Running | RunStatus::Waiting);
                let mut live = gate.is_some() || live_status;
                match workflow.as_str() {
                    "close-period" => {
                        // A duplicate close whose transition was refused has no gate
                        // and no path to a terminal status; an actual Closing period
                        // is reported by the period check below.
                        if live {
                            blockers.push(blocker(
                                "close-period-pending",
                                Some(run_id.clone()),
                                format!(
                                    "close-period run {run_id} is unfinished ({}) for period {period}",
                                    status_name(status)
                                ),
                                close_period_next_action(&run_id, gate.as_deref()),
                            ));
                        }
                    }
                    "file-vat" => {
                        let mut unresolved_run = None;
                        if !live && status == RunStatus::NeedsAttention {
                            let parsed = PeriodId::parse(&period).map_err(|error| {
                                ProcessError::ChartChange(ChartChangeError {
                                    code: "CHART_CHANGE_BLOCKED",
                                    offending_id: Some(run_id.clone()),
                                    reason: format!(
                                        "file-vat run {run_id} has an unreadable period {period:?}: {error}"
                                    ),
                                    next_action: format!(
                                        "inspect with `aggountant run show --run-id {run_id}` and restore the run state"
                                    ),
                                })
                            })?;
                            unresolved_run = self
                                .unresolved_filing_run_with_ledger(&parsed, ledger)
                                .map_err(|error| match error {
                                    ProcessError::Ledger(error) => map_plan_error(error),
                                    other => other,
                                })?;
                            if unresolved_run.is_some() {
                                live = true;
                            }
                        }
                        if live {
                            let offending = unresolved_run.unwrap_or_else(|| run_id.clone());
                            blockers.push(blocker(
                                "filing-unresolved",
                                Some(offending.clone()),
                                format!(
                                    "file-vat run {offending} has an unresolved filing operation for period {period}"
                                ),
                                filing_next_action(
                                    &offending,
                                    &period,
                                    if offending == run_id { gate.as_deref() } else { None },
                                ),
                            ));
                        }
                    }
                    other => {
                        if !live && status == RunStatus::NeedsAttention {
                            let unknown_outcome = fold.effects.iter().any(|effect| {
                                effect.status == crate::EffectStatus::Rejected
                                    && fold
                                        .error_codes
                                        .get(&effect.key)
                                        .is_some_and(|code| effect_outcome_unknown(&workflow, code))
                            });
                            let in_flight = fold.effects.iter().any(|effect| {
                                matches!(
                                    effect.status,
                                    crate::EffectStatus::Executing | crate::EffectStatus::Waiting
                                )
                            });
                            live = unknown_outcome || in_flight;
                        }
                        if live {
                            blockers.push(blocker(
                                "run-pending",
                                Some(run_id.clone()),
                                format!(
                                    "run {run_id} ({other}, {}) is unfinished",
                                    status_name(status)
                                ),
                                format!(
                                    "inspect with `{}` and finish or reject it with its own commands before changing the chart edition",
                                    show_run_command(&run_id)
                                ),
                            ));
                        }
                    }
                }
            }
            runs.push(entry);
        }

        for period in &period_views {
            if period.state == PeriodState::Closing {
                let owner = period
                    .owning_run_id
                    .as_deref()
                    .map(|id| format!(" (owned by run {id})"))
                    .unwrap_or_default();
                let next = period
                    .owning_run_id
                    .as_deref()
                    .map(|id| close_period_next_action(id, None))
                    .unwrap_or_else(|| {
                        "resume or reject the closing run with `aggountant run show --run-id <id>` and `run answer`/`run resume`; never force a seal by hand".to_string()
                    });
                blockers.push(blocker(
                    "period-closing",
                    Some(period.period.clone()),
                    format!(
                        "period {} is Closing{owner}; an active period close blocks a chart-edition change",
                        period.period
                    ),
                    next,
                ));
            }
        }

        Ok(ChartPreflight {
            affected_from_year: from_year,
            runs,
            blockers,
        })
    }

    /// `chart editions --year Y`: installed/available editions, selection,
    /// boundaries, resolved dates and per-edition activation/rollback eligibility.
    pub fn chart_editions(&self, year: i32) -> Result<Value, ProcessError> {
        let ledger = Ledger::open_read_only(&self.home)?;
        let data = ledger.chart_editions_data(year)?;
        let preflight = self.preflight_chart_change(year, &ledger)?;
        let mut out =
            serde_json::to_value(&data).map_err(|e| ProcessError::Store(e.to_string()))?;
        let mut activate_list = Vec::new();
        let mut rollback_list = Vec::new();
        for edition in &data.editions {
            let mut eligibility = [("activate", true), ("rollback", true)];
            let mut activate_reasons: Vec<String> = Vec::new();
            let mut rollback_reasons: Vec<String> = Vec::new();
            let mut activate_already = false;
            let mut rollback_already = false;
            match ledger.plan_chart_change(
                ChartChangeAction::Activate,
                year,
                &edition.chart_version,
            ) {
                Ok(plan) => {
                    activate_already = plan.already_achieved;
                }
                Err(error) => {
                    eligibility[0].1 = false;
                    activate_reasons.push(error.to_string());
                }
            }
            match ledger.plan_chart_change(
                ChartChangeAction::Rollback,
                year,
                &edition.chart_version,
            ) {
                Ok(plan) => {
                    rollback_already = plan.already_achieved;
                }
                Err(error) => {
                    eligibility[1].1 = false;
                    rollback_reasons.push(error.to_string());
                }
            }
            if !preflight.blockers.is_empty() {
                let reasons: Vec<String> = preflight
                    .blockers
                    .iter()
                    .map(|b| match &b.offending_id {
                        Some(id) => format!("{}: {} [{}]", b.code, b.reason, id),
                        None => format!("{}: {}", b.code, b.reason),
                    })
                    .collect();
                if !activate_already && eligibility[0].1 {
                    activate_reasons.extend(reasons.clone());
                    eligibility[0].1 = false;
                }
                if !rollback_already && eligibility[1].1 {
                    rollback_reasons.extend(reasons);
                    eligibility[1].1 = false;
                }
            }
            activate_list.push(json!({
                "chart_version": edition.chart_version,
                "eligible": eligibility[0].1,
                "already_achieved": activate_already,
                "reasons": activate_reasons,
            }));
            rollback_list.push(json!({
                "chart_version": edition.chart_version,
                "eligible": eligibility[1].1,
                "already_achieved": rollback_already,
                "reasons": rollback_reasons,
            }));
            if let Some(list) = out["editions"].as_array_mut() {
                if let Some(item) = list.iter_mut().find(|item| {
                    item["chart_version"].as_str() == Some(edition.chart_version.as_str())
                }) {
                    item["activate_eligible"] = json!(eligibility[0].1);
                    item["activate_already_achieved"] = json!(activate_already);
                    item["activate_reasons"] = json!(activate_reasons);
                    item["rollback_eligible"] = json!(eligibility[1].1);
                    item["rollback_already_achieved"] = json!(rollback_already);
                    item["rollback_reasons"] = json!(rollback_reasons);
                }
            }
        }
        out["schema_version"] = json!(1);
        out["eligibility"] = json!({
            "from_year": year,
            "activate": activate_list,
            "rollback": rollback_list,
        });
        out["blockers"] = serde_json::to_value(&preflight.blockers)
            .map_err(|e| ProcessError::Store(e.to_string()))?;
        out["run_state"] = serde_json::to_value(&preflight.runs)
            .map_err(|e| ProcessError::Store(e.to_string()))?;
        Ok(out)
    }

    pub fn chart_activate(
        &self,
        from_year: i32,
        version: &str,
        mode: ChartChangeMode,
        expect: Option<&str>,
    ) -> Result<Value, ProcessError> {
        self.chart_change(
            ChartChangeAction::Activate,
            from_year,
            version,
            mode,
            expect,
        )
    }

    pub fn chart_rollback(
        &self,
        from_year: i32,
        version: &str,
        mode: ChartChangeMode,
        expect: Option<&str>,
    ) -> Result<Value, ProcessError> {
        self.chart_change(
            ChartChangeAction::Rollback,
            from_year,
            version,
            mode,
            expect,
        )
    }

    fn chart_change(
        &self,
        action: ChartChangeAction,
        from_year: i32,
        version: &str,
        mode: ChartChangeMode,
        expect: Option<&str>,
    ) -> Result<Value, ProcessError> {
        match (mode, expect) {
            (ChartChangeMode::Apply, None) => {
                return Err(chart_error(
                    CODE_INVALID_INPUT,
                    Some("--expect".to_string()),
                    "apply requires the plan hash from --dry-run in --expect",
                    "run the same command with --dry-run, review the plan and pass --apply --expect <plan_hash>",
                ));
            }
            (ChartChangeMode::DryRun, Some(_)) => {
                return Err(chart_error(
                    CODE_INVALID_INPUT,
                    Some("--expect".to_string()),
                    "--expect is only valid with --apply",
                    "remove --expect for --dry-run, or use --apply with the plan hash",
                ));
            }
            _ => {}
        }

        let ledger = Ledger::open_read_only(&self.home)?;
        let ledger_plan = ledger
            .plan_chart_change(action, from_year, version)
            .map_err(map_plan_error)?;
        let preflight = self.preflight_chart_change(from_year, &ledger)?;
        if !ledger_plan.already_achieved && !preflight.blockers.is_empty() {
            let mut sorted: Vec<&ChartPreflightBlocker> = preflight.blockers.iter().collect();
            sorted.sort_by(|a, b| {
                a.code
                    .cmp(&b.code)
                    .then(a.offending_id.cmp(&b.offending_id))
            });
            let reason = sorted
                .iter()
                .map(|b| match &b.offending_id {
                    Some(id) => format!("{}: {} [{}]", b.code, b.reason, id),
                    None => format!("{}: {}", b.code, b.reason),
                })
                .collect::<Vec<_>>()
                .join("; ");
            let first = sorted[0];
            return Err(chart_error(
                CODE_BLOCKED,
                first.offending_id.clone(),
                reason,
                first.next_action.clone(),
            ));
        }

        let mut operation = serde_json::to_value(&ledger_plan)
            .map_err(|error| ProcessError::Store(error.to_string()))?;
        operation["evidence"]["run_state"] = serde_json::to_value(&preflight.runs)
            .map_err(|error| ProcessError::Store(error.to_string()))?;
        let canonical = serde_json::to_vec(&operation)
            .map_err(|error| ProcessError::Store(error.to_string()))?;
        let plan_hash = hex::encode(Sha256::digest(&canonical));

        if mode == ChartChangeMode::Apply && !ledger_plan.already_achieved {
            if expect != Some(plan_hash.as_str()) {
                return Err(chart_error(
                    CODE_STALE,
                    expect.map(str::to_string),
                    format!(
                        "the approval hash {} does not match the recomputed plan hash {}",
                        expect.unwrap_or("(none)"),
                        plan_hash
                    ),
                    "run the same command with --dry-run, review the new plan and apply with its plan hash",
                ));
            }
        }

        let published_plan = match mode {
            ChartChangeMode::DryRun => None,
            ChartChangeMode::Apply => {
                let published = Ledger::publish_chart_change(&self.home, &ledger_plan)
                    .map_err(map_plan_error)?;
                Some(published)
            }
        };
        let effective_plan: &ChartChangeLedgerPlan =
            published_plan.as_ref().unwrap_or(&ledger_plan);

        let mut output = operation;
        output["schema_version"] = json!(1);
        output["dry_run"] = json!(mode == ChartChangeMode::DryRun);
        output["plan_hash"] = json!(plan_hash);
        output["before"] = serde_json::to_value(&effective_plan.old_schedule)
            .map_err(|e| ProcessError::Store(e.to_string()))?;
        output["after"] = serde_json::to_value(&effective_plan.new_schedule)
            .map_err(|e| ProcessError::Store(e.to_string()))?;
        let would = if mode == ChartChangeMode::DryRun && effective_plan.changed {
            vec![json!({
                "action": "write_chart_version",
                "path": "masterdata/reference/chart_version",
                "before": effective_plan.old_schedule,
                "after": effective_plan.new_schedule,
            })]
        } else {
            Vec::new()
        };
        output["would"] = json!(would);
        output["would_change"] = json!(effective_plan.changed);
        output["changed"] = json!(mode == ChartChangeMode::Apply && effective_plan.changed);
        output["selected_version"] = json!(effective_plan.new_selected_version);
        output["boundary"] = serde_json::to_value(&effective_plan.boundary)
            .map_err(|e| ProcessError::Store(e.to_string()))?;
        output["run_state"] = serde_json::to_value(&preflight.runs)
            .map_err(|e| ProcessError::Store(e.to_string()))?;
        output["blockers"] = json!([]);
        Ok(output)
    }
}

/// Map JSON serialization of the plan's `evidence.run_state` back into a stable
/// map shape when callers compare plans; kept here as a small helper for tests.
#[allow(dead_code)]
fn run_state_by_id(runs: &[ChartRunState]) -> BTreeMap<&str, &ChartRunState> {
    runs.iter().map(|run| (run.run_id.as_str(), run)).collect()
}
