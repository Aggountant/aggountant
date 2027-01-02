//! Chart-edition activation and rollback planning/publication (slice 3).
//!
//! The one selection authority is `masterdata/reference/chart_version`. The
//! process entry point folds journals first and calls this layer; this module
//! owns the ledger-side proof, suffix validation, rollback evidence and atomic
//! publication primitive. Dry-run performs the same checks without writing.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use aggountant_model::{Account, AccountKind, Date, FiscalCalendar, PeriodId};

use crate::error::ChartChangeError;
use crate::store::git_masterdata::{
    bundled_edition_infos, is_bundled_edition, is_full_chart_version, parse_selector_document,
    render_selector_document, reviewed_successor, sync_dir_strict, sync_reference_tree,
    ChartBoundary, ChartPeriodHead,
};
use crate::store::{FiscalSnapshot, FiscalStore, MasterDataRefStore, PeriodRow};
use crate::{FiscalYearState, Ledger, LedgerError, PeriodState};

const CODE_BLOCKED: &str = "CHART_CHANGE_BLOCKED";
const CODE_TARGET: &str = "CHART_TARGET_NOT_ALLOWED";
const CODE_STALE: &str = "CHART_APPROVAL_STALE";
const CODE_UNCERTAIN: &str = "CHART_PUBLISH_UNCERTAIN";
const CODE_FISCAL_YEAR: &str = "FISCAL_YEAR_UNDEFINED";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartChangeAction {
    Activate,
    Rollback,
}

impl ChartChangeAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Activate => "activate",
            Self::Rollback => "rollback",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartScheduleView {
    pub base: String,
    pub changes: Vec<ChartBoundary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartBoundarySummary {
    pub year: i32,
    pub start: Date,
    pub version: String,
}

impl From<&ChartBoundary> for ChartBoundarySummary {
    fn from(value: &ChartBoundary) -> Self {
        Self {
            year: value.year,
            start: value.start,
            version: value.version.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartResolvedDates {
    pub year: i32,
    pub start: Date,
    pub end: Date,
    pub old_boundary: Option<ChartBoundarySummary>,
    pub new_boundary: Option<ChartBoundarySummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartAccountDelta {
    pub id: String,
    pub before: Account,
    pub after: Account,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartAccountDiff {
    pub added: Vec<Account>,
    pub removed: Vec<Account>,
    pub changed: Vec<ChartAccountDelta>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartProofSummary {
    pub status: String,
    pub source_version: String,
    pub destination_version: String,
    pub accounts_before: usize,
    pub accounts_after: usize,
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
    pub roles_verified: bool,
    pub settlement_verified: bool,
    pub rows_verified: bool,
    pub retained_result_verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartAffectedVouchers {
    pub total: u64,
    pub by_chart_version: BTreeMap<String, u64>,
    pub attributed_into_affected: u64,
    pub pinned_to_target: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartPeriodStateRecord {
    pub period: String,
    pub state: String,
    pub vat_filed: bool,
    pub transition_seq: u64,
    pub transition_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartOpeningChange {
    pub year: i32,
    pub prior_year: Option<i32>,
    pub before_chart_version: String,
    pub after_chart_version: String,
    pub changed: bool,
    pub before_role_policy_hash: Option<String>,
    pub after_role_policy_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartFiscalYearHead {
    pub year: i32,
    pub state: String,
    pub head_seq: u64,
    pub head_hash: String,
    pub statements_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartLedgerEvidence {
    pub fiscal_head_number: u64,
    pub fiscal_head_hash: String,
    pub voucher_count: u64,
    pub fiscal_heads: Vec<ChartFiscalYearHead>,
    pub period_heads: BTreeMap<String, ChartPeriodHead>,
    pub filed_periods: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartChangeLedgerPlan {
    pub action: ChartChangeAction,
    pub from_year: i32,
    pub version: String,
    pub kind: String,
    pub already_achieved: bool,
    pub changed: bool,
    pub resolved_dates: ChartResolvedDates,
    pub old_schedule: ChartScheduleView,
    pub new_schedule: ChartScheduleView,
    pub old_selected_version: String,
    pub new_selected_version: String,
    pub selected_version: String,
    pub boundary: Option<ChartBoundary>,
    pub account_diff: ChartAccountDiff,
    pub proof: ChartProofSummary,
    pub affected_vouchers: ChartAffectedVouchers,
    pub period_states: Vec<ChartPeriodStateRecord>,
    pub opening_changes: Vec<ChartOpeningChange>,
    pub downgrade_warning: Option<String>,
    pub evidence: ChartLedgerEvidence,
}

fn change_error(
    code: &'static str,
    offending_id: Option<String>,
    reason: impl Into<String>,
    next_action: impl Into<String>,
) -> LedgerError {
    LedgerError::ChartChange(ChartChangeError {
        code,
        offending_id,
        reason: reason.into(),
        next_action: next_action.into(),
    })
}

fn blocked(
    offending_id: Option<String>,
    reason: impl Into<String>,
    next_action: impl Into<String>,
) -> LedgerError {
    change_error(CODE_BLOCKED, offending_id, reason, next_action)
}

fn target_refused(
    offending_id: Option<String>,
    reason: impl Into<String>,
    next_action: impl Into<String>,
) -> LedgerError {
    change_error(CODE_TARGET, offending_id, reason, next_action)
}

fn period_fiscal_year(calendar: &FiscalCalendar, period: &PeriodId) -> Option<i32> {
    calendar
        .year_of(period.last_date())
        .ok()
        .map(|year| year.year())
        .or_else(|| {
            calendar
                .year_of(Date::from_ymd(period.year(), 1, 1).ok()?)
                .ok()
                .map(|year| year.year())
        })
}

fn selection_at(schedule: &[ChartBoundary], base: &str, start: Date) -> String {
    let mut version = base.to_string();
    for change in schedule {
        if change.start <= start {
            version = change.version.clone();
        } else {
            break;
        }
    }
    version
}

fn selection_chain_at(schedule: &[ChartBoundary], base: &str, start: Date) -> Vec<String> {
    let mut chain = vec![base.to_string()];
    for change in schedule {
        if change.start <= start {
            chain.push(change.version.clone());
        } else {
            break;
        }
    }
    chain
}

fn validate_schedule_against_calendar(
    calendar: &FiscalCalendar,
    schedule: &[ChartBoundary],
) -> Result<(), LedgerError> {
    for change in schedule {
        let fiscal_year = calendar.year(change.year).map_err(|error| {
            LedgerError::MasterDataCorrupt(format!(
                "chart selection boundary names fiscal year {} (start {}), which is missing or skipped in the home's fiscal calendar: {error}",
                change.year, change.start
            ))
        })?;
        if fiscal_year.start() != change.start {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart selection boundary for fiscal year {} is {} but the fiscal year starts {}",
                change.year,
                change.start,
                fiscal_year.start()
            )));
        }
    }
    Ok(())
}

fn baseline_from_rows(
    calendar: &FiscalCalendar,
    months_or_quarters: &[PeriodRow],
    from_year: i32,
    below_year: Option<i32>,
) -> (BTreeMap<String, ChartPeriodHead>, Vec<String>) {
    let mut heads = BTreeMap::new();
    let mut filed = Vec::new();
    for row in months_or_quarters {
        let Ok(period) = PeriodId::parse(&row.period_id) else {
            continue;
        };
        let Some(fy) = period_fiscal_year(calendar, &period) else {
            continue;
        };
        if fy < from_year || below_year.is_some_and(|upper| fy >= upper) {
            continue;
        }
        if row.head_seq > 0 {
            heads.insert(
                row.period_id.clone(),
                ChartPeriodHead {
                    seq: row.head_seq,
                    hash: row.head_hash.to_hex(),
                },
            );
        }
        if row.vat_filed {
            filed.push(row.period_id.clone());
        }
    }
    filed.sort();
    filed.dedup();
    (heads, filed)
}

fn select_affected_period_rows<'a>(
    snapshot: &'a FiscalSnapshot,
    calendar: &FiscalCalendar,
    from_year: i32,
) -> Vec<&'a PeriodRow> {
    snapshot
        .periods
        .iter()
        .filter(|row| {
            PeriodId::parse(&row.period_id)
                .ok()
                .and_then(|period| period_fiscal_year(calendar, &period))
                .is_some_and(|fy| fy >= from_year)
        })
        .collect()
}

fn decode_body(
    stored: &crate::store::StoredVoucher,
) -> Result<aggountant_model::VoucherBody, LedgerError> {
    aggountant_wire::decode_voucher_body(&stored.canonical).map_err(LedgerError::from)
}

/// Ledger-side validation of the proposed selection against every voucher pin,
/// touched account, attribution, fiscal-year seal and rollback baseline.
#[derive(Clone, Copy)]
struct ProposedStateCheck<'a> {
    old_base: &'a str,
    old_schedule: &'a [ChartBoundary],
    new_schedule: &'a [ChartBoundary],
    action: ChartChangeAction,
    from_year: i32,
    target_version: &'a str,
}

fn validate_proposed_state(
    ledger: &Ledger,
    snapshot: &FiscalSnapshot,
    calendar: &FiscalCalendar,
    check: &ProposedStateCheck<'_>,
) -> Result<(), LedgerError> {
    let ProposedStateCheck {
        old_base,
        old_schedule,
        new_schedule,
        action,
        from_year,
        target_version,
    } = *check;
    for row in &snapshot.fiscal_years {
        if row.state == FiscalYearState::Sealed && row.year >= from_year {
            return Err(blocked(
                Some(row.year.to_string()),
                format!(
                    "fiscal year {} is sealed; an edition can be selected only while every affected fiscal year is open",
                    row.year
                ),
                "leave the selector as it is; a sealed year's statements and archive stay on their edition",
            ));
        }
    }

    if action == ChartChangeAction::Rollback {
        if let Some(last) = old_schedule.last() {
            if last.year == from_year && last.version == target_version {
                for stored in &snapshot.vouchers {
                    let body = decode_body(stored)?;
                    if body.chart_version() == target_version {
                        return Err(blocked(
                            Some(format!("voucher {}", body.number())),
                            format!(
                                "voucher {} is pinned to chart_version {}; undo works only before the first durable use of an edition",
                                body.number(),
                                target_version
                            ),
                            "leave the selection in place; the edition has sealed vouchers and cannot be undone",
                        ));
                    }
                }
                let affected = select_affected_period_rows(snapshot, calendar, from_year);
                for row in &affected {
                    let expected = last.period_heads.get(&row.period_id);
                    let current_seq = row.head_seq;
                    let current_hash = row.head_hash.to_hex();
                    let (expected_seq, expected_hash) =
                        expected.map_or((0, "0".repeat(64)), |head| (head.seq, head.hash.clone()));
                    if current_seq != expected_seq || current_hash != expected_hash {
                        return Err(blocked(
                            Some(row.period_id.clone()),
                            format!(
                                "period {} transition evidence changed after activation (head {} {} != recorded {} {})",
                                row.period_id, current_seq, current_hash, expected_seq, expected_hash
                            ),
                            "leave the selector as it is; rollback is only available before first use and while the recorded period and filing evidence is unchanged",
                        ));
                    }
                }
                for (period, expected) in &last.period_heads {
                    let found = affected.iter().find(|row| &row.period_id == period);
                    if let Some(row) = found {
                        if row.head_seq != expected.seq || row.head_hash.to_hex() != expected.hash {
                            return Err(blocked(
                                Some(period.clone()),
                                format!(
                                    "period {} transition evidence changed after activation",
                                    period
                                ),
                                "leave the selector as it is",
                            ));
                        }
                    } else {
                        return Err(blocked(
                            Some(period.clone()),
                            format!(
                                "recorded period {period} is no longer present in the fiscal store"
                            ),
                            "leave the selector as it is",
                        ));
                    }
                }
                let mut current_filed: Vec<String> = affected
                    .iter()
                    .filter(|row| row.vat_filed)
                    .map(|row| row.period_id.clone())
                    .collect();
                current_filed.sort();
                current_filed.dedup();
                let mut baseline_filed = last.filed_periods.clone();
                baseline_filed.sort();
                baseline_filed.dedup();
                if current_filed != baseline_filed {
                    let offending = current_filed
                        .iter()
                        .find(|id| !baseline_filed.contains(id))
                        .cloned()
                        .or_else(|| {
                            baseline_filed
                                .iter()
                                .find(|id| !current_filed.contains(id))
                                .cloned()
                        });
                    return Err(blocked(
                        offending,
                        format!(
                            "the affected filed-period set changed after activation (now [{}], recorded [{}])",
                            current_filed.join(", "),
                            baseline_filed.join(", ")
                        ),
                        "leave the selector as it is; a filed return or changed period evidence prevents undo",
                    ));
                }
            }
        }
    }

    // An opening-only source year (a company moving in at the turn of a year)
    // must remain one edition. Changing the selection of that year itself would
    // let further postings on its last day use another edition and split the
    // source; selecting a later year as the cut-over target remains allowed
    // because the source year stays on its own edition.
    let attributed: std::collections::BTreeSet<u64> = snapshot
        .attributions
        .iter()
        .map(|a| a.voucher_number)
        .collect();
    let mut by_posting_year: BTreeMap<
        i32,
        Vec<(&crate::store::StoredVoucher, aggountant_model::VoucherBody)>,
    > = BTreeMap::new();
    for stored in &snapshot.vouchers {
        let body = decode_body(stored)?;
        let posting_year = calendar.year_of(body.posting_date())?.year();
        by_posting_year
            .entry(posting_year)
            .or_default()
            .push((stored, body));
    }
    for (year, vouchers) in &by_posting_year {
        let Ok(fy) = calendar.year(*year) else {
            continue;
        };
        // The cut-over predicate requires nothing further back: any voucher in
        // an earlier posting year makes this a kept year, not an opening-only
        // source.
        if by_posting_year.keys().any(|other| other < year) {
            continue;
        }
        let all_opening_only = vouchers.iter().all(|(stored, body)| {
            !attributed.contains(&stored.number)
                && body.posting_date() == fy.end()
                && body.postings().iter().all(|posting| {
                    ledger
                        .masterdata
                        .list_accounts_at(body.chart_version())
                        .ok()
                        .is_some_and(|accounts| {
                            accounts
                                .iter()
                                .find(|account| account.id == posting.account)
                                .is_some_and(|account| {
                                    matches!(
                                        account.kind,
                                        aggountant_model::AccountKind::Asset
                                            | aggountant_model::AccountKind::Liability
                                            | aggountant_model::AccountKind::Equity
                                    )
                                })
                        })
                })
        });
        if !all_opening_only {
            continue;
        }
        let kept_periods = snapshot.periods.iter().any(|row| {
            PeriodId::parse(&row.period_id).ok().is_some_and(|period| {
                Date::from_ymd(period.year(), period.month_bounds().0.into(), 1).is_ok_and(
                    |start| {
                        start <= fy.end()
                            && (row.head_seq > 0 || row.state != PeriodState::Open || row.vat_filed)
                    },
                )
            })
        });
        if kept_periods {
            continue;
        }
        let proposed = selection_at(new_schedule, old_base, fy.start());
        if vouchers
            .iter()
            .any(|(stored, _)| stored.chart_version != proposed)
        {
            let last = vouchers
                .iter()
                .max_by_key(|(stored, _)| stored.number)
                .map(|(stored, _)| stored.number)
                .unwrap_or_default();
            return Err(blocked(
                Some(format!("voucher {last}")),
                format!(
                    "fiscal year {year} is an opening-only source year whose vouchers are pinned to another chart_version; selecting {proposed} for that year would allow a later opening voucher to split the source across editions"
                ),
                "select the successor only from the following fiscal year, leaving the opening-only source year on its own edition",
            ));
        }
    }

    let effective_of: BTreeMap<u64, i32> = snapshot
        .attributions
        .iter()
        .map(|a| (a.voucher_number, a.effective_year))
        .collect();
    for stored in &snapshot.vouchers {
        let body = decode_body(stored)?;
        let number = body.number();
        let posting_year = calendar.year_of(body.posting_date())?.year();
        let statement_year = effective_of.get(&number).copied().unwrap_or(posting_year);
        let posting_fy = calendar.year(posting_year)?;
        let chain = selection_chain_at(new_schedule, old_base, posting_fy.start());
        if !chain.iter().any(|version| version == body.chart_version()) {
            let selected = selection_at(new_schedule, old_base, posting_fy.start());
            return Err(blocked(
                Some(format!(
                    "voucher {} ({})",
                    number,
                    body.chart_version()
                )),
                format!(
                    "voucher {} is pinned to chart_version {}, which is not fiscal year {}'s selected chart {} or a proven predecessor ({})",
                    number,
                    body.chart_version(),
                    posting_year,
                    selected,
                    chain.join(", ")
                ),
                "leave the selector as it is; a legacy home with an unexplained pin cannot be converted by guessing a mapping",
            ));
        }
        let pinned_accounts = ledger.masterdata.list_accounts_at(body.chart_version())?;
        let statement_fy = calendar.year(statement_year)?;
        let selected_version = selection_at(new_schedule, old_base, statement_fy.start());
        let selected_accounts = ledger.masterdata.list_accounts_at(&selected_version)?;
        let pinned_kinds: BTreeMap<&str, AccountKind> = pinned_accounts
            .iter()
            .map(|account| (account.id.as_str(), account.kind))
            .collect();
        let selected_kinds: BTreeMap<&str, AccountKind> = selected_accounts
            .iter()
            .map(|account| (account.id.as_str(), account.kind))
            .collect();
        for posting in body.postings() {
            let account = posting.account.as_str();
            let Some(pinned_kind) = pinned_kinds.get(account) else {
                return Err(blocked(
                    Some(format!("voucher {number} account {account}")),
                    format!(
                        "voucher {number} posts account {account}, which is absent from its pinned chart_version {}",
                        body.chart_version()
                    ),
                    "restore the home from a verified backup; never reinterpret a sealed voucher",
                ));
            };
            match selected_kinds.get(account) {
                Some(kind) if kind == pinned_kind => {}
                Some(kind) => {
                    return Err(blocked(
                        Some(format!("voucher {number} account {account}")),
                        format!(
                            "voucher {number} account {account} is {:?} under its pinned chart {} but {:?} under the proposed presentation {} for fiscal year {statement_year}",
                            pinned_kind,
                            body.chart_version(),
                            kind,
                            selected_version
                        ),
                        "leave the selector as it is; a kind change needs a separate reviewed mapping and reconciliation",
                    ));
                }
                None => {
                    return Err(blocked(
                        Some(format!("voucher {number} account {account}")),
                        format!(
                            "voucher {number} account {account} is absent from the proposed presentation {} for fiscal year {statement_year}",
                            selected_version
                        ),
                        "leave the selector as it is; the proposed edition is not additive for this sealed posting",
                    ));
                }
            }
        }
    }
    for attribution in &snapshot.attributions {
        if !snapshot
            .vouchers
            .iter()
            .any(|voucher| voucher.number == attribution.voucher_number)
        {
            return Err(blocked(
                Some(format!("voucher {}", attribution.voucher_number)),
                "an adjustment attribution names a voucher that is not in the sealed chain",
                "restore the home from a verified backup and verify the chain",
            ));
        }
    }
    Ok(())
}

fn account_diff(before: &[Account], after: &[Account]) -> ChartAccountDiff {
    let before_map: BTreeMap<&str, &Account> = before
        .iter()
        .map(|account| (account.id.as_str(), account))
        .collect();
    let after_map: BTreeMap<&str, &Account> = after
        .iter()
        .map(|account| (account.id.as_str(), account))
        .collect();
    let added = after
        .iter()
        .filter(|account| !before_map.contains_key(account.id.as_str()))
        .cloned()
        .collect();
    let removed = before
        .iter()
        .filter(|account| !after_map.contains_key(account.id.as_str()))
        .cloned()
        .collect();
    let changed = before
        .iter()
        .filter_map(|before_account| {
            let after_account = after_map.get(before_account.id.as_str())?;
            (before_account.name != after_account.name || before_account.kind != after_account.kind)
                .then(|| ChartAccountDelta {
                    id: before_account.id.as_str().to_string(),
                    before: before_account.clone(),
                    after: (*after_account).clone(),
                })
        })
        .collect();
    ChartAccountDiff {
        added,
        removed,
        changed,
    }
}

fn period_state_name(state: PeriodState) -> &'static str {
    match state {
        PeriodState::Open => "open",
        PeriodState::Closing => "closing",
        PeriodState::Sealed => "sealed",
    }
}

fn fiscal_year_state_name(state: FiscalYearState) -> &'static str {
    match state {
        FiscalYearState::Open => "open",
        FiscalYearState::Sealed => "sealed",
    }
}

fn map_model_calendar_error(error: aggountant_model::ModelError, from_year: i32) -> LedgerError {
    change_error(
        CODE_FISCAL_YEAR,
        Some(from_year.to_string()),
        error.to_string(),
        "choose a fiscal-year label the home's calendar actually defines (see `aggountant fiscal-year list`)",
    )
}

impl Ledger {
    /// All materialized period rows as public views, for the process preflight.
    pub fn chart_preflight_periods(&self) -> Result<Vec<crate::PeriodView>, LedgerError> {
        let snapshot = self.fiscal.verification_snapshot()?;
        Ok(snapshot
            .periods
            .into_iter()
            .map(crate::row_to_view)
            .collect())
    }

    /// All materialized fiscal-year rows with their transition heads.
    pub fn chart_preflight_fiscal_years(&self) -> Result<Vec<ChartFiscalYearHead>, LedgerError> {
        let snapshot = self.fiscal.verification_snapshot()?;
        let mut out: Vec<ChartFiscalYearHead> = snapshot
            .fiscal_years
            .into_iter()
            .map(|row| ChartFiscalYearHead {
                year: row.year,
                state: fiscal_year_state_name(row.state).to_string(),
                head_seq: row.head_seq,
                head_hash: row.head_hash.to_hex(),
                statements_hash: row.statements_hash,
            })
            .collect();
        out.sort_by_key(|row| row.year);
        Ok(out)
    }

    /// Plan an activation or rollback without writing anything. All ledger-side
    /// preconditions, proof, evidence and rollback baselines are checked here.
    pub fn plan_chart_change(
        &self,
        action: ChartChangeAction,
        from_year: i32,
        version: &str,
    ) -> Result<ChartChangeLedgerPlan, LedgerError> {
        if !is_full_chart_version(version) {
            return Err(target_refused(
                Some(version.to_string()),
                "the version must be a full name@64-lowercase-hex chart version",
                "pass the full chart_version printed by `aggountant chart editions`",
            ));
        }
        if !is_bundled_edition(version)? {
            return Err(target_refused(
                Some(version.to_string()),
                "the chart version is not a registered bundled edition; this slice refuses unregistered pairs",
                "use a bundled reviewed edition; a company chart successor needs its own reviewed metadata and mapping",
            ));
        }

        // Verify the whole sealed chain before planning a selection change, so a
        // corrupt chain is refused rather than used as evidence.
        self.verify()?;
        let snapshot = self.fiscal.verification_snapshot()?;
        let calendar = &snapshot.calendar;
        let fiscal_year = calendar
            .year(from_year)
            .map_err(|error| map_model_calendar_error(error, from_year))?;
        let start = fiscal_year.start();
        let base = self.masterdata.chart_base_version();
        let old_changes = self.masterdata.chart_schedule().to_vec();
        let selection_document = self.masterdata.is_selection_document();
        let old_schedule_view = ChartScheduleView {
            base: base.clone(),
            changes: old_changes.clone(),
        };
        let old_selected_version = selection_at(&old_changes, &base, start);

        let mut new_changes = old_changes.clone();
        let kind;
        let mut already_achieved = false;
        let mut downgrade_warning = None;
        let new_boundary_for_resolved: Option<ChartBoundarySummary>;
        let old_boundary_for_resolved =
            old_changes
                .last()
                .map(ChartBoundarySummary::from)
                .or_else(|| {
                    old_changes
                        .iter()
                        .find(|change| change.year == from_year)
                        .map(ChartBoundarySummary::from)
                });

        match action {
            ChartChangeAction::Activate => {
                if let Some(existing) = old_changes
                    .iter()
                    .find(|change| change.year == from_year && change.start == start)
                {
                    if existing.version == version {
                        already_achieved = true;
                        kind = "noop".to_string();
                        new_boundary_for_resolved = Some(ChartBoundarySummary::from(existing));
                    } else {
                        return Err(target_refused(
                            Some(format!("year {from_year}")),
                            format!(
                                "fiscal year {from_year} already selects {}; a selection boundary cannot be replaced or a different edition inserted at the same year",
                                existing.version
                            ),
                            "leave the selector as it is; select a successor only at a strictly later year",
                        ));
                    }
                } else if old_changes.iter().any(|change| change.year == from_year) {
                    let existing = old_changes
                        .iter()
                        .find(|change| change.year == from_year)
                        .expect("checked");
                    return Err(target_refused(
                        Some(format!("year {from_year}")),
                        format!(
                            "fiscal year {from_year} already has a selection boundary for {} with a different start ({})",
                            existing.version, existing.start
                        ),
                        "redefine or inspect the fiscal calendar; a boundary must match the year's actual start",
                    ));
                } else {
                    match old_changes.last() {
                        None => {
                            // Append the first selection boundary.
                            let current_version = base.clone();
                            require_successor(&current_version, version)?;
                            let (heads, filed) =
                                baseline_from_rows(calendar, &snapshot.periods, from_year, None);
                            let boundary = ChartBoundary {
                                year: from_year,
                                start,
                                version: version.to_string(),
                                period_heads: heads,
                                filed_periods: filed,
                            };
                            new_changes.push(boundary.clone());
                            new_boundary_for_resolved = Some(ChartBoundarySummary::from(&boundary));
                            kind = "append".to_string();
                        }
                        Some(last) if from_year > last.year => {
                            require_successor(&last.version, version)?;
                            let (heads, filed) =
                                baseline_from_rows(calendar, &snapshot.periods, from_year, None);
                            let boundary = ChartBoundary {
                                year: from_year,
                                start,
                                version: version.to_string(),
                                period_heads: heads,
                                filed_periods: filed,
                            };
                            new_changes.push(boundary.clone());
                            new_boundary_for_resolved = Some(ChartBoundarySummary::from(&boundary));
                            kind = "append".to_string();
                        }
                        Some(last) if from_year < last.year => {
                            if version != last.version {
                                return Err(target_refused(
                                    Some(format!("year {from_year} version {version}")),
                                    format!(
                                        "fiscal year {from_year} lies before the last selection {} for {}; only the last selection may be extended earlier, and a different edition cannot be inserted",
                                        last.version, last.year
                                    ),
                                    "append a reviewed successor only after the last boundary, or activate the last selection's own edition earlier",
                                ));
                            }
                            if let Some(previous) = old_changes
                                .len()
                                .checked_sub(2)
                                .and_then(|index| old_changes.get(index))
                            {
                                if from_year <= previous.year || start <= previous.start {
                                    return Err(target_refused(
                                        Some(format!("year {from_year}")),
                                        format!(
                                            "extending {} earlier to {} would cross or replace the predecessor boundary {} at {}",
                                            version, from_year, previous.year, previous.start
                                        ),
                                        "choose a year strictly inside the predecessor's range",
                                    ));
                                }
                            }
                            let old_last = last.clone();
                            let mut heads = old_last.period_heads.clone();
                            let mut filed = old_last.filed_periods.clone();
                            let (new_heads, new_filed) = baseline_from_rows(
                                calendar,
                                &snapshot.periods,
                                from_year,
                                Some(old_last.year),
                            );
                            for (period, head) in new_heads {
                                heads.entry(period).or_insert(head);
                            }
                            for period in new_filed {
                                filed.push(period);
                            }
                            filed.sort();
                            filed.dedup();
                            let boundary = ChartBoundary {
                                year: from_year,
                                start,
                                version: version.to_string(),
                                period_heads: heads,
                                filed_periods: filed,
                            };
                            let mut replaced = old_changes.clone();
                            let last_index = replaced.len() - 1;
                            replaced[last_index] = boundary.clone();
                            new_changes = replaced;
                            new_boundary_for_resolved = Some(ChartBoundarySummary::from(&boundary));
                            kind = "extend".to_string();
                        }
                        Some(last) => {
                            // from_year == last.year is handled above; defensive.
                            return Err(target_refused(
                                Some(format!("year {from_year}")),
                                format!(
                                    "fiscal year {from_year} already has the selection boundary {}",
                                    last.year
                                ),
                                "use the exact existing boundary or activate at another year",
                            ));
                        }
                    }
                }
            }
            ChartChangeAction::Rollback => {
                if let Some(last) = old_changes.last() {
                    if last.year == from_year {
                        if last.version != version || last.start != start {
                            return Err(target_refused(
                                Some(format!("year {from_year} version {version}")),
                                format!(
                                    "the last selection boundary is {} from {} at {}, not {version} from {}",
                                    last.version, last.year, last.start, from_year
                                ),
                                "pass the exact last boundary (version and --from-year) to undo it",
                            ));
                        }
                        let mut removed = old_changes.clone();
                        removed.pop();
                        new_changes = removed;
                        let new_selected = selection_at(&new_changes, &base, start);
                        downgrade_warning = rollback_warning(version, &new_selected, from_year);
                        new_boundary_for_resolved =
                            new_changes.last().map(ChartBoundarySummary::from);
                        kind = "rollback".to_string();
                    } else if old_changes.iter().any(|change| change.year == from_year) {
                        let existing = old_changes
                            .iter()
                            .find(|change| change.year == from_year)
                            .expect("checked");
                        return Err(target_refused(
                            Some(format!("year {from_year}")),
                            format!(
                                "fiscal year {from_year} selects {} ({}) but it is not the last boundary ({} at {}); undo would pop a different edge",
                                existing.version,
                                existing.start,
                                last.version,
                                last.year
                            ),
                            "rollback removes only the last selection boundary; remove later boundaries first",
                        ));
                    } else if let Some(later) =
                        old_changes.iter().find(|change| change.year > from_year)
                    {
                        return Err(target_refused(
                            Some(format!("year {}", later.year)),
                            format!(
                                "a later selection boundary exists at fiscal year {}; rollback never removes or bypasses a boundary that is not the last one",
                                later.year
                            ),
                            "rollback removes only the last selection boundary; remove later boundaries first",
                        ));
                    } else {
                        // No boundary at or after `from_year`: recognise it only
                        // when the requested edge is still the next allowed one.
                        if version == base {
                            return Err(target_refused(
                                Some(version.to_string()),
                                format!("chart version {version} is the base edition, not a removable selection boundary"),
                                "pass the full version of the last activated selection boundary",
                            ));
                        }
                        require_successor(&last.version, version).map_err(|_| {
                            target_refused(
                                Some(format!("year {from_year} version {version}")),
                                format!(
                                    "no selection boundary matches {version} at {from_year}; rollback does not pop a different edge and an absent edge is recognised only when it is the next allowed successor of {}",
                                    last.version
                                ),
                                "pass the exact last boundary that was activated",
                            )
                        })?;
                        already_achieved = true;
                        kind = "noop".to_string();
                        let selected = selection_at(&old_changes, &base, start);
                        new_boundary_for_resolved =
                            old_changes.last().map(ChartBoundarySummary::from);
                        downgrade_warning = rollback_warning(version, &selected, from_year);
                    }
                } else {
                    if !selection_document {
                        return Err(target_refused(
                            Some(version.to_string()),
                            "the home uses the legacy single-version selector; there is no selection boundary to roll back",
                            "nothing to undo; a legacy chart_version stays its own bootstrap selection",
                        ));
                    }
                    // v2 with empty changes: recognize absence only if the
                    // requested edge is the next allowed edge.
                    if version == base {
                        return Err(target_refused(
                            Some(version.to_string()),
                            format!("chart version {version} is the base edition, not a removable selection boundary"),
                            "pass the full version of the last activated selection boundary",
                        ));
                    }
                    require_successor(&base, version).map_err(|_| {
                        target_refused(
                            Some(format!("year {from_year} version {version}")),
                            "rollback found no boundary for the requested version and that edge is not the next allowed selection edge from the base edition",
                            "only the last exact selection boundary can be removed; this edge was never the next allowed one",
                        )
                    })?;
                    already_achieved = true;
                    kind = "noop".to_string();
                    new_boundary_for_resolved = None;
                    downgrade_warning = rollback_warning(version, &base, from_year);
                }
            }
        }

        let new_schedule_view = ChartScheduleView {
            base: base.clone(),
            changes: new_changes.clone(),
        };

        if !already_achieved {
            self.masterdata.validate_proposed_schedule(&new_changes)?;
            validate_schedule_against_calendar(calendar, &new_changes)?;
            validate_proposed_state(
                self,
                &snapshot,
                calendar,
                &ProposedStateCheck {
                    old_base: &base,
                    old_schedule: &old_changes,
                    new_schedule: &new_changes,
                    action,
                    from_year,
                    target_version: version,
                },
            )?;
        }

        let new_selected_version = selection_at(&new_changes, &base, start);
        let selected_version = if already_achieved {
            // For an already-achieved activation the selected edition is the
            // target; for an already-undone rollback it is the predecessor.
            match action {
                ChartChangeAction::Activate => new_selected_version.clone(),
                ChartChangeAction::Rollback => new_selected_version.clone(),
            }
        } else {
            new_selected_version.clone()
        };
        let boundary = if already_achieved && action == ChartChangeAction::Activate {
            old_changes
                .iter()
                .find(|change| change.year == from_year && change.version == version)
                .cloned()
                .or_else(|| new_changes.last().cloned())
        } else {
            new_changes.last().cloned()
        };

        let old_accounts = self.masterdata.list_accounts_at(&old_selected_version)?;
        let new_accounts = self.masterdata.list_accounts_at(&new_selected_version)?;
        let account_diff = account_diff(&old_accounts, &new_accounts);
        let proof = ChartProofSummary {
            status: if already_achieved {
                "unchanged".to_string()
            } else {
                "verified".to_string()
            },
            source_version: old_selected_version.clone(),
            destination_version: new_selected_version.clone(),
            accounts_before: old_accounts.len(),
            accounts_after: new_accounts.len(),
            added: account_diff.added.len(),
            removed: account_diff.removed.len(),
            changed: account_diff.changed.len(),
            roles_verified: true,
            settlement_verified: true,
            rows_verified: true,
            retained_result_verified: true,
        };

        let effective_of: BTreeMap<u64, i32> = snapshot
            .attributions
            .iter()
            .map(|a| (a.voucher_number, a.effective_year))
            .collect();
        let mut affected_vouchers = ChartAffectedVouchers {
            total: 0,
            by_chart_version: BTreeMap::new(),
            attributed_into_affected: 0,
            pinned_to_target: 0,
        };
        let mut affected_years: BTreeSet<i32> = BTreeSet::new();
        affected_years.insert(from_year);
        for row in &snapshot.fiscal_years {
            if row.year >= from_year {
                affected_years.insert(row.year);
            }
        }
        for stored in &snapshot.vouchers {
            let body = decode_body(stored)?;
            let posting_year = calendar.year_of(body.posting_date())?.year();
            let statement_year = effective_of
                .get(&body.number())
                .copied()
                .unwrap_or(posting_year);
            if posting_year >= from_year {
                affected_years.insert(posting_year);
            }
            if statement_year >= from_year {
                affected_years.insert(statement_year);
            }
            if body.chart_version() == version {
                affected_vouchers.pinned_to_target += 1;
            }
            if posting_year >= from_year || statement_year >= from_year {
                affected_vouchers.total += 1;
                *affected_vouchers
                    .by_chart_version
                    .entry(body.chart_version().to_string())
                    .or_default() += 1;
                if statement_year >= from_year && posting_year < from_year {
                    affected_vouchers.attributed_into_affected += 1;
                }
            }
        }
        let affected_rows = select_affected_period_rows(&snapshot, calendar, from_year);
        for row in &affected_rows {
            if let Ok(period) = PeriodId::parse(&row.period_id) {
                if let Some(fy) = period_fiscal_year(calendar, &period) {
                    affected_years.insert(fy);
                }
            }
        }
        for row in snapshot.fiscal_years.iter() {
            if row.year >= from_year {
                affected_years.insert(row.year);
            }
        }

        let period_states: Vec<ChartPeriodStateRecord> = affected_rows
            .iter()
            .map(|row| ChartPeriodStateRecord {
                period: row.period_id.clone(),
                state: period_state_name(row.state).to_string(),
                vat_filed: row.vat_filed,
                transition_seq: row.head_seq,
                transition_hash: row.head_hash.to_hex(),
            })
            .collect();
        let mut affected_period_heads = BTreeMap::new();
        let mut affected_filed = Vec::new();
        for row in &affected_rows {
            if row.head_seq > 0 {
                affected_period_heads.insert(
                    row.period_id.clone(),
                    ChartPeriodHead {
                        seq: row.head_seq,
                        hash: row.head_hash.to_hex(),
                    },
                );
            }
            if row.vat_filed {
                affected_filed.push(row.period_id.clone());
            }
        }
        affected_filed.sort();

        let mut opening_changes = Vec::new();
        for year in &affected_years {
            let Ok(fy) = calendar.year(*year) else {
                continue;
            };
            let prior_year = calendar.previous(&fy).ok().map(|prior| prior.year());
            let before = selection_at(&old_changes, &base, fy.start());
            let after = selection_at(&new_changes, &base, fy.start());
            let hash_for = |version: &str| -> Option<String> {
                let accounts = self.masterdata.list_accounts_at(version).ok()?;
                self.statement_account_roles_for(version, &accounts)
                    .ok()
                    .map(|(_, hash)| hash.to_hex())
            };
            let before_hash = hash_for(&before);
            let after_hash = hash_for(&after);
            let changed = before != after
                || (before_hash.is_some() && after_hash.is_some() && before_hash != after_hash);
            opening_changes.push(ChartOpeningChange {
                year: *year,
                prior_year,
                before_chart_version: before,
                after_chart_version: after,
                changed,
                before_role_policy_hash: before_hash,
                after_role_policy_hash: after_hash,
            });
        }

        let mut fiscal_heads: Vec<ChartFiscalYearHead> = snapshot
            .fiscal_years
            .iter()
            .map(|row| ChartFiscalYearHead {
                year: row.year,
                state: fiscal_year_state_name(row.state).to_string(),
                head_seq: row.head_seq,
                head_hash: row.head_hash.to_hex(),
                statements_hash: row.statements_hash.clone(),
            })
            .collect();
        fiscal_heads.sort_by_key(|row| row.year);

        let resolved_dates = ChartResolvedDates {
            year: from_year,
            start,
            end: fiscal_year.end(),
            old_boundary: old_boundary_for_resolved,
            new_boundary: new_boundary_for_resolved,
        };

        Ok(ChartChangeLedgerPlan {
            action,
            from_year,
            version: version.to_string(),
            kind,
            already_achieved,
            changed: !already_achieved,
            resolved_dates,
            old_schedule: old_schedule_view,
            new_schedule: new_schedule_view,
            old_selected_version,
            new_selected_version,
            selected_version,
            boundary,
            account_diff,
            proof,
            affected_vouchers,
            period_states,
            opening_changes,
            downgrade_warning,
            evidence: ChartLedgerEvidence {
                fiscal_head_number: snapshot.head_number,
                fiscal_head_hash: snapshot.head_hash.to_hex(),
                voucher_count: snapshot.vouchers.len() as u64,
                fiscal_heads,
                period_heads: affected_period_heads,
                filed_periods: affected_filed,
            },
        })
    }

    /// Publish the selector of a previously planned change with no injected stop.
    pub fn publish_chart_change(
        home: &Path,
        expected: &ChartChangeLedgerPlan,
    ) -> Result<ChartChangeLedgerPlan, LedgerError> {
        Self::publish_chart_change_seam(home, expected, ChartPublishSeam::None)
    }

    /// The same publication primitive with a test seam that stops at each write,
    /// sync, rename and reopen point. Production callers use
    /// [`Self::publish_chart_change`] (`Seam::None`).
    #[doc(hidden)]
    pub fn publish_chart_change_seam(
        home: &Path,
        expected: &ChartChangeLedgerPlan,
        seam: ChartPublishSeam,
    ) -> Result<ChartChangeLedgerPlan, LedgerError> {
        let ledger = Ledger::open_read_only(home)?;
        let fresh =
            ledger.plan_chart_change(expected.action, expected.from_year, &expected.version)?;
        if &fresh != expected {
            return Err(change_error(
                CODE_STALE,
                None,
                "the home or its evidence changed after the approved plan was computed",
                "run the same command with --dry-run again, review the new plan and apply with its new plan hash",
            ));
        }
        let reference = home.join("masterdata").join("reference");
        if fresh.already_achieved {
            sync_selector_and_reopen(home, &reference)?;
            return Ok(fresh);
        }

        let document =
            render_selector_document(&fresh.new_schedule.base, &fresh.new_schedule.changes)?;
        if seam == ChartPublishSeam::BeforeTempWrite {
            return Err(seam_stop("before writing the selector temp file"));
        }
        let temp = create_selector_temp_unsynced(&reference, document.as_bytes())?;
        if seam == ChartPublishSeam::AfterTempWriteBeforeSync {
            return Err(seam_stop(
                "after writing the selector temp file and before its sync",
            ));
        }
        if let Err(error) = sync_temp_file(&temp) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        if seam == ChartPublishSeam::AfterTempSyncBeforeValidation {
            return Err(seam_stop(
                "after syncing the selector temp file and before validation",
            ));
        }
        let read_back = match fs::read_to_string(&temp) {
            Ok(raw) => raw,
            Err(error) => {
                let _ = fs::remove_file(&temp);
                return Err(LedgerError::Store(format!(
                    "could not re-read staged chart selector {}: {error}; the old selection is unchanged",
                    temp.display()
                )));
            }
        };
        let validation = (|| -> Result<(), LedgerError> {
            let (base, changes, selection_document) =
                parse_selector_document(read_back.trim(), &temp.display().to_string())?;
            if !selection_document
                || base != fresh.new_schedule.base
                || changes != fresh.new_schedule.changes
            {
                return Err(LedgerError::MasterDataCorrupt(format!(
                    "staged chart selector {} does not hold the planned v2 schedule",
                    temp.display()
                )));
            }
            ledger.masterdata.validate_proposed_schedule(&changes)?;
            let snapshot = ledger.fiscal.verification_snapshot()?;
            validate_schedule_against_calendar(&snapshot.calendar, &changes)?;
            validate_proposed_state(
                &ledger,
                &snapshot,
                &snapshot.calendar,
                &ProposedStateCheck {
                    old_base: &fresh.new_schedule.base,
                    old_schedule: &fresh.old_schedule.changes,
                    new_schedule: &changes,
                    action: fresh.action,
                    from_year: fresh.from_year,
                    target_version: &fresh.version,
                },
            )
        })();
        if let Err(error) = validation {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        if seam == ChartPublishSeam::AfterTempValidationBeforeRename {
            return Err(seam_stop(
                "after validating the staged selector and before the rename",
            ));
        }

        let target = reference.join("chart_version");
        if let Err(error) = fs::rename(&temp, &target) {
            let _ = fs::remove_file(&temp);
            return Err(change_error(
                CODE_UNCERTAIN,
                Some(target.display().to_string()),
                format!(
                    "could not atomically replace chart_version: {error}; the old selector was left in place"
                ),
                "inspect masterdata/reference/chart_version, then run the same command again; retrying converges to the planned selection",
            ));
        }
        if seam == ChartPublishSeam::AfterRenameBeforeDirSync {
            return Err(seam_stop(
                "after renaming the selector and before syncing the directory",
            ));
        }
        if let Err(error) = sync_reference_tree(&reference) {
            return Err(change_error(
                CODE_UNCERTAIN,
                Some(reference.display().to_string()),
                format!(
                    "the new selector was renamed into chart_version, but syncing its directory failed: {error}"
                ),
                "inspect masterdata/reference/chart_version, then run the same command again to re-sync and verify; do not write the old selector back by hand",
            ));
        }
        if seam == ChartPublishSeam::AfterDirSyncBeforeReopen {
            return Err(seam_stop(
                "after syncing the selector directory and before reopening",
            ));
        }
        match Ledger::open_read_only(home) {
            Ok(opened) => {
                if let Err(error) = opened.verify() {
                    return Err(change_error(
                        CODE_UNCERTAIN,
                        Some(home.display().to_string()),
                        format!(
                            "the new selector was written, but reopening and verifying the home failed: {error}"
                        ),
                        "inspect masterdata/reference/chart_version and run `aggountant voucher verify`; retry the same command only after the cause is clear",
                    ));
                }
            }
            Err(error) => {
                return Err(change_error(
                    CODE_UNCERTAIN,
                    Some(home.display().to_string()),
                    format!("the new selector was written, but reopening the home failed: {error}"),
                    "inspect masterdata/reference/chart_version; retry the same command only after the cause is clear and do not write the old selector back by hand",
                ));
            }
        }
        if seam == ChartPublishSeam::AfterReopen {
            return Err(seam_stop("after reopening and verifying the new selection"));
        }
        Ok(fresh)
    }

    /// `chart editions` data: installed/available editions, selection at `year`,
    /// boundaries and the fiscal year's resolved dates.
    pub fn chart_editions_data(&self, year: i32) -> Result<ChartEditionsData, LedgerError> {
        let calendar = self.fiscal.fiscal_calendar()?;
        let fiscal_year = calendar
            .year(year)
            .map_err(|error| map_model_calendar_error(error, year))?;
        let base = self.masterdata.chart_base_version();
        let schedule = self.masterdata.chart_schedule().to_vec();
        let selected = selection_at(&schedule, &base, fiscal_year.start());
        let installed_snapshots: BTreeSet<String> = self
            .masterdata
            .installed_snapshot_versions()
            .into_iter()
            .collect();
        let installed_sidecars: BTreeSet<String> = self
            .masterdata
            .installed_sidecar_versions()
            .into_iter()
            .collect();
        let bundled = bundled_edition_infos()?;
        let bundled_versions: BTreeSet<String> = bundled
            .iter()
            .map(|edition| edition.chart_version.clone())
            .collect();
        let mut editions = Vec::new();
        for edition in bundled {
            let has_snapshot = installed_snapshots.contains(&edition.chart_version);
            let has_sidecar = installed_sidecars.contains(&edition.chart_version);
            let is_base = edition.chart_version == base;
            editions.push(ChartEditionRecord {
                available: true,
                installed: has_snapshot && (is_base || has_sidecar),
                chart_version: edition.chart_version.clone(),
                chart: edition.chart,
                chart_date: edition.chart_date,
                account_count: edition.account_count,
                selected_for_year: edition.chart_version == selected,
                role: if is_base {
                    "base".to_string()
                } else {
                    "successor".to_string()
                },
                reviewed_successor: reviewed_successor(&edition.chart_version)?,
            });
        }
        // Also expose installed snapshots not bundled (a company chart) so the
        // operator can see the home's complete installed set.
        for version in installed_snapshots.iter() {
            if bundled_versions.contains(version) {
                continue;
            }
            let accounts = self.masterdata.list_accounts_at(version)?;
            editions.push(ChartEditionRecord {
                available: false,
                installed: true,
                chart_version: version.clone(),
                chart: version
                    .split_once('@')
                    .map(|(n, _)| n.to_string())
                    .unwrap_or_default(),
                chart_date: String::new(),
                account_count: accounts.len(),
                selected_for_year: version == &selected,
                role: "installed".to_string(),
                reviewed_successor: None,
            });
        }
        Ok(ChartEditionsData {
            fiscal_year: ChartFiscalYearDates {
                year,
                start: fiscal_year.start(),
                end: fiscal_year.end(),
            },
            base_chart_version: base.clone(),
            selected_version: selected.clone(),
            selection: ChartScheduleView {
                base: base.clone(),
                changes: schedule.clone(),
            },
            boundaries: schedule,
            editions,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ChartFiscalYearDates {
    pub year: i32,
    pub start: Date,
    pub end: Date,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChartEditionRecord {
    pub chart_version: String,
    pub chart: String,
    pub chart_date: String,
    pub account_count: usize,
    pub available: bool,
    pub installed: bool,
    pub selected_for_year: bool,
    pub role: String,
    pub reviewed_successor: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChartEditionsData {
    pub fiscal_year: ChartFiscalYearDates,
    pub base_chart_version: String,
    pub selected_version: String,
    pub selection: ChartScheduleView,
    pub boundaries: Vec<ChartBoundary>,
    pub editions: Vec<ChartEditionRecord>,
}

fn require_successor(current: &str, requested: &str) -> Result<(), LedgerError> {
    if current == requested {
        return Err(target_refused(
            Some(requested.to_string()),
            format!(
                "chart version {requested} repeats the current selection instead of a reviewed forward successor"
            ),
            "select the reviewed successor edition printed by `aggountant chart editions`",
        ));
    }
    let Some(successor) = reviewed_successor(current)? else {
        return Err(target_refused(
            Some(requested.to_string()),
            format!(
                "chart version {current} has no reviewed forward successor; selecting {requested} would be a replacement or downgrade"
            ),
            "leave the selection as it is; a new edition must be reviewed and added to the registry",
        ));
    };
    if successor != requested {
        return Err(target_refused(
            Some(requested.to_string()),
            format!(
                "chart version {requested} is not the reviewed forward successor {successor} of {current}; string or date comparison cannot authorise the pair"
            ),
            "use the exact reviewed successor printed by `aggountant chart editions`",
        ));
    }
    Ok(())
}

fn rollback_warning(removed_or_requested: &str, selected: &str, from_year: i32) -> Option<String> {
    Some(format!(
        "Removing the selection of {removed_or_requested} from fiscal year {from_year} onward returns the affected years to {selected}. The edition's snapshots and role files stay installed. Any unsealed approval bound to the removed edition will be refused and must be approved again under the selected edition; sealed vouchers on the removed edition block rollback."
    ))
}

/// Test seam for stops around the selector publication phases.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartPublishSeam {
    None,
    BeforeTempWrite,
    AfterTempWriteBeforeSync,
    AfterTempSyncBeforeValidation,
    AfterTempValidationBeforeRename,
    AfterRenameBeforeDirSync,
    AfterDirSyncBeforeReopen,
    AfterReopen,
}

fn seam_stop(where_at: &str) -> LedgerError {
    change_error(
        CODE_UNCERTAIN,
        None,
        format!(
            "injected stop {where_at}; inspect whether the old or new selector landed and retry"
        ),
        "reopen the home and run the same command again; retry converges to the planned selection",
    )
}

pub(crate) fn create_selector_temp_unsynced(
    reference: &Path,
    bytes: &[u8],
) -> Result<PathBuf, LedgerError> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    for attempt in 0..100u64 {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed) + attempt;
        let temp = reference.join(format!(
            ".chart_version.tmp.{}.{}",
            std::process::id(),
            unique
        ));
        let opened = OpenOptions::new().create_new(true).write(true).open(&temp);
        let mut file = match opened {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(LedgerError::Store(format!(
                    "could not create staged chart selector {}: {error}",
                    temp.display()
                )));
            }
        };
        if let Err(error) = file.write_all(bytes) {
            drop(file);
            let _ = fs::remove_file(&temp);
            return Err(LedgerError::Store(format!(
                "could not write staged chart selector {}: {error}; the old selection is unchanged",
                temp.display()
            )));
        }
        return Ok(temp);
    }
    Err(LedgerError::Store(
        "could not allocate a unique staged chart selector temp file".to_string(),
    ))
}

pub(crate) fn sync_temp_file(path: &Path) -> Result<(), LedgerError> {
    let file = OpenOptions::new().write(true).open(path).map_err(|error| {
        LedgerError::Store(format!(
            "could not open staged chart selector {} for sync: {error}",
            path.display()
        ))
    })?;
    file.sync_all().map_err(|error| {
        LedgerError::Store(format!(
            "could not sync staged chart selector {}: {error}; the old selection is unchanged",
            path.display()
        ))
    })
}

fn sync_selector_and_reopen(home: &Path, reference: &Path) -> Result<(), LedgerError> {
    let selector = reference.join("chart_version");
    if let Ok(file) = fs::File::open(&selector) {
        if let Err(error) = file.sync_all() {
            return Err(change_error(
                CODE_UNCERTAIN,
                Some(selector.display().to_string()),
                format!("could not re-sync chart_version: {error}"),
                "inspect masterdata/reference/chart_version and run the same command again to re-sync and verify",
            ));
        }
    }
    if let Err(error) = sync_dir_strict(reference) {
        return Err(change_error(
            CODE_UNCERTAIN,
            Some(reference.display().to_string()),
            format!("could not re-sync the reference directory: {error}"),
            "inspect masterdata/reference/chart_version and run the same command again to re-sync and verify",
        ));
    }
    match Ledger::open_read_only(home) {
        Ok(opened) => {
            opened.verify()?;
            Ok(())
        }
        Err(error) => Err(change_error(
            CODE_UNCERTAIN,
            Some(home.display().to_string()),
            format!("could not reopen and verify the home after re-syncing: {error}"),
            "inspect masterdata/reference/chart_version and run `aggountant voucher verify`",
        )),
    }
}
