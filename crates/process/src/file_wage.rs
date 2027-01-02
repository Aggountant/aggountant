//! A single own-organisation earnings report; shared journal/gates/outbox.
//! Start/preview are offline. State contains NO HETU or XML: re-resolve PII and
//! re-bind exact unsigned canonical bytes at approval. The PII-derived full hash
//! is an ephemeral caller token, never part of git-native process state. Once dispatch is journalled,
//! only status reconciliation or evidenced manual completion is possible.
use crate::{
    file_employer_report::{
        outbox_comparison_code, record_new_report_send, record_report_comparison,
    },
    fold,
    journal::{EventPayload, Journal},
    ProcessEngine, ProcessError, RunView,
};
use aggountant_broker::{
    tulorekisteri::{
        wage_envelope, wage_status_envelope, WageRequest, DELIVERY_REFERENCE_REUSED,
        REPORT_ALREADY_ON_FILE, SVC_WAGE, WAGE_DELIVERY_UNVERIFIED,
    },
    tulorekisteri_xml::{record_hash, wage_record},
    Broker, RemoteOutcome,
};
use aggountant_domain::{payroll::ReportMonth, WageReport};
use aggountant_ledger::Ledger;
use aggountant_model::Instant;
use serde::{Deserialize, Serialize};
use std::{fs, io::Write};
const WORKFLOW: &str = "file-wage/v1: Preview(bind canonical unsigned record) -> ApproveWage -> SendWageReport(at-most-once) -> signed GetDeliveryDataStatus";
pub(crate) const GATE: &str = "ApproveWage";
pub(crate) const EFFECT: &str = "submit-wage";
/// A dispatch with no definitive answer; settled only by `reconcile`, never resent.
pub(crate) const UNKNOWN_CODE: &str = "OUTCOME_UNKNOWN_RECONCILE_ONLY";
fn invalid(s: &str) -> ProcessError {
    ProcessError::InvalidAnswer(s.into())
}
fn version() -> String {
    aggountant_broker::tulorekisteri_xml::record_hash(WORKFLOW)
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WageState {
    pub(crate) report: WageReport,
    timestamp: Instant,
    proposal_hash: String,
    identity_hash: String,
}
#[derive(Serialize)]
pub struct WagePreview {
    pub report: WageReport,
    /// Stored employee name shown beside `report.employee_id` for a cash wage.
    /// Read from the register when previewing; display only, never stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub employee_name: Option<String>,
    pub timestamp: Instant,
    pub deadline: String,
    pub delivery_id: String,
    pub report_id: String,
    /// Sensitive PII-derived token: SHA-256 of the exact unsigned record with HETU.
    /// Do not persist/log it. Git-native state uses a separate non-PII proposal hash.
    /// Signature is added with the current valid credential ONLY after approval.
    pub record_hash: String,
    /// Says in the output itself which fields are sensitive and why, so a caller
    /// that only sees the JSON knows not to store, log or share them.
    pub sensitive: WagePreviewSensitive,
}
/// The preview's sensitive fields, each with the reason a caller must protect it.
#[derive(Debug, Clone, Serialize)]
pub struct WagePreviewSensitive {
    pub record_hash: &'static str,
}
/// Why `record_hash` is sensitive; shown with every wage preview.
pub(crate) const RECORD_HASH_SENSITIVE: &str = "derived from the employee's personal identity code (HETU): use it only to approve this report; do not store, log or share it";
impl ProcessEngine {
    fn wage_request(
        &self,
        report: &WageReport,
        timestamp: Instant,
    ) -> Result<WageRequest, ProcessError> {
        report.validate(timestamp.utc_date()).map_err(|e| {
            if report.cash.is_some() {
                crate::cash_wage::refused(e.error_code(), e.to_string())
            } else {
                invalid(&e.to_string())
            }
        })?;
        let ledger = Ledger::open(&self.home)?;
        self.check_new_cash_report(report, &ledger)?;
        let employee = ledger.get_employee(&report.employee_id)?;
        Ok(WageRequest {
            report: report.clone(),
            hetu: employee.hetu,
            timestamp,
        })
    }
    pub fn preview_wage(
        &self,
        report: &WageReport,
        timestamp: Instant,
    ) -> Result<WagePreview, ProcessError> {
        let request = self.wage_request(report, timestamp)?;
        let employee_name = self.shown_employee_name(report)?;
        let xml = wage_record(report, &request.hetu, timestamp)
            .map_err(|_| invalid("invalid income earner HETU or wage record"))?;
        Ok(WagePreview {
            report: report.clone(),
            employee_name,
            timestamp,
            deadline: report.deadline().to_string(),
            delivery_id: report.delivery_id(),
            report_id: report.report_id(),
            record_hash: record_hash(&xml),
            sensitive: WagePreviewSensitive {
                record_hash: RECORD_HASH_SENSITIVE,
            },
        })
    }
    /// Natural identity also owns the local Run. Repeated start returns the same
    /// proposal; changed amounts/contact/PII/timestamp cannot create a second send.
    pub fn start_wage(
        &self,
        report: &WageReport,
        timestamp: Instant,
    ) -> Result<RunView, ProcessError> {
        // Validate PII without persisting its low-entropy-derived digest.
        self.preview_wage(report, timestamp)?;
        let proposal_hash = proposal_hash(report, timestamp)?;
        let run_id = format!("wr-{}", report.identity_hash());
        let dir = self.run_dir(&run_id);
        let _lease = self.create_run_lease(&run_id)?;
        let path = dir.join("wage.json");
        if path.exists() {
            let state = self.read_wage(&run_id)?;
            if state.proposal_hash != proposal_hash || state.identity_hash != report.identity_hash()
            {
                return Err(invalid("existing wage proposal differs; inspect existing run, do not create a new delivery identity"));
            }
        } else {
            let state = WageState {
                report: report.clone(),
                timestamp,
                proposal_hash,
                identity_hash: report.identity_hash(),
            };
            let bytes = serde_json::to_vec_pretty(&state)
                .map_err(|e| ProcessError::Store(e.to_string()))?;
            let tmp = path.with_extension("tmp");
            let mut f = fs::File::create(&tmp).map_err(store)?;
            f.write_all(&bytes).map_err(store)?;
            f.sync_all().map_err(store)?;
            fs::rename(&tmp, &path).map_err(store)?;
        }
        let journal = Journal::new(&dir);
        // Finish a partially initialized proposal, never rewrite its immutable state.
        let events = journal.read_all()?;
        if events.is_empty() {
            journal.append(EventPayload::RunStarted {
                workflow: "file-wage".into(),
                workflow_version: version(),
                git_commit: crate::git_commit(),
                policy_set: if report.cash.is_some() {
                    "tyel-cash-wage-v1"
                } else {
                    "travel-only-2026"
                }
                .into(),
                period: report.payment_date.to_string(),
            })?;
        }
        let events = journal.read_all()?;
        if !events
            .iter()
            .any(|e| matches!(e.payload, EventPayload::EffectPlanned { .. }))
        {
            journal.append(EventPayload::EffectPlanned {
                effect_key: EFFECT.into(),
                effect_type: "SendWageReport".into(),
            })?;
        }
        let state = self.read_wage(&run_id)?;
        if !journal
            .read_all()?
            .iter()
            .any(|e| matches!(e.payload, EventPayload::GateOpened { .. }))
        {
            journal.append(EventPayload::GateOpened {
                gate_id: GATE.into(),
                gate_kind: "Preview".into(),
                snapshot_hash: state.proposal_hash,
            })?;
        }
        self.show(&run_id)
    }
    /// Months that hold a payment date of any file-wage report, whatever its state.
    /// The employer's separate report uses it to refuse "no wages payable" for a
    /// month in which reimbursements were paid.
    pub(crate) fn wage_payment_months(&self) -> Result<Vec<ReportMonth>, ProcessError> {
        let mut months = Vec::new();
        for run_id in self.list()? {
            if run_id.starts_with("wr-") && self.run_dir(&run_id).join("wage.json").exists() {
                months.push(ReportMonth::of(
                    self.read_wage(&run_id)?.report.payment_date.inner(),
                ));
            }
        }
        Ok(months)
    }
    pub(crate) fn read_wage(&self, run_id: &str) -> Result<WageState, ProcessError> {
        // Identity is a full digest, never a caller-controlled path.
        if !run_id.starts_with("wr-")
            || run_id.len() != 67
            || !run_id[3..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(invalid("invalid file-wage run id"));
        }
        let bytes = fs::read(self.run_dir(run_id).join("wage.json")).map_err(store)?;
        let state: WageState =
            serde_json::from_slice(&bytes).map_err(|_| invalid("corrupt wage state"))?;
        if run_id != format!("wr-{}", state.report.identity_hash())
            || state.identity_hash != state.report.identity_hash()
        {
            return Err(invalid("wage natural identity changed"));
        }
        Ok(state)
    }
    /// Whether `hetu` is the identity code the accepted report of `run_id` was
    /// sent with: the accepted outbox attempt's hash covers the whole request,
    /// the code included. `None` when no accepted send is recorded (a report
    /// given in the e-service, also after a rejected send whose identity code
    /// may be the very thing that was wrong). Read-only; a home without an
    /// outbox is left without one.
    pub(crate) fn wage_sent_with_hetu(
        &self,
        run_id: &str,
        hetu: &str,
    ) -> Result<Option<bool>, ProcessError> {
        let state = self.read_wage(run_id)?;
        if !self.home.join("integration/outbox/outbox.db").exists() {
            return Ok(None);
        }
        let stored = |e: aggountant_broker::BrokerError| ProcessError::Store(e.to_string());
        let Some(first) = aggountant_broker::Outbox::open(&self.home)
            .map_err(stored)?
            .load(SVC_WAGE, &state.report.delivery_id())
            .map_err(stored)?
            .and_then(|entry| entry.terminal_success().cloned())
        else {
            return Ok(None);
        };
        let envelope = wage_envelope(&WageRequest {
            report: state.report,
            hetu: hetu.to_string(),
            timestamp: state.timestamp,
        })
        .map_err(|_| invalid("invalid wage request"))?;
        Ok(Some(
            envelope.sent_hash().map_err(stored)? == first.sent_hash,
        ))
    }
    fn bound_wage(
        &self,
        run_id: &str,
    ) -> Result<(WageState, Vec<crate::JournalEvent>), ProcessError> {
        let state = self.read_wage(run_id)?;
        let events = Journal::new(&self.run_dir(run_id)).read_all()?;
        let f = fold(run_id, &events)?;
        if f.workflow != "file-wage" || f.effective_version != version() {
            return Err(invalid("file-wage workflow version mismatch"));
        }
        if f.gates.len() != 1
            || f.gates[0].snapshot_hash != state.proposal_hash
            || proposal_hash(&state.report, state.timestamp)? != state.proposal_hash
        {
            return Err(invalid("wage approval binding changed"));
        }
        Ok((state, events))
    }
    pub fn approve_wage(
        &self,
        run_id: &str,
        expected_hash: &str,
        broker: &Broker,
    ) -> Result<RunView, ProcessError> {
        self.read_wage(run_id)?;
        let _lease = self.acquire_lease(run_id)?;
        let (state, events) = self.bound_wage(run_id)?;
        // A crash after this marker is uncertain. Use the status query, not a
        // second send, even if the outbox does not yet hold an intent.
        if events.iter().any(|e| {
            matches!(
                e.payload,
                EventPayload::EffectExecuting { .. }
                    | EventPayload::EffectSucceeded { .. }
                    | EventPayload::EffectReconciled { .. }
            )
        }) {
            return self.show(run_id);
        }
        let request = self.wage_request(&state.report, state.timestamp)?;
        let current_hash = record_hash(
            &wage_record(&request.report, &request.hetu, request.timestamp)
                .map_err(|_| invalid("invalid wage PII or record"))?,
        );
        if expected_hash != current_hash {
            return Err(invalid(
                "approval must name the exact preview record_hash; report or PII changed",
            ));
        }
        let envelope = wage_envelope(&request).map_err(|_| invalid("invalid wage request"))?;
        let delivery_id = state.report.delivery_id();
        // If a restore did retain the outbox, do not journal a dispatch that
        // Broker will refuse for different bytes: reconcile could then mistake
        // the retained attempt (and its receipt) for this approval.
        if let Some(first) = broker
            .outbox_entry(SVC_WAGE, &delivery_id)?
            .and_then(|entry| entry.attempts.into_iter().next())
        {
            if first.sent_hash != envelope.sent_hash()? {
                return Err(invalid("a retained delivery attempt used different bytes; check the Incomes Register e-service and record verified references with complete-manual, not a new send"));
            }
        }
        let journal = Journal::new(&self.run_dir(run_id));
        if !events
            .iter()
            .any(|e| matches!(e.payload, EventPayload::GateAnswered { .. }))
        {
            journal.append(EventPayload::GateAnswered {
                gate_id: GATE.into(),
                answer: "approve".into(),
            })?;
        }
        journal.append(EventPayload::EffectExecuting {
            effect_key: EFFECT.into(),
        })?;
        let outcome = broker.submit("process:file-wage", &delivery_id, &envelope)?;
        record_new_report_send(&journal, EFFECT, outcome, broker, SVC_WAGE, &delivery_id)?;
        self.show(run_id)
    }
    fn record_wage_outcome(
        &self,
        run_id: &str,
        outcome: RemoteOutcome,
        reconciled: bool,
    ) -> Result<(), ProcessError> {
        crate::file_employer_report::record_outcome(
            &Journal::new(&self.run_dir(run_id)),
            EFFECT,
            outcome,
            reconciled,
        )
    }
    pub fn reconcile_wage(
        &self,
        run_id: &str,
        broker: &Broker,
        now: Instant,
    ) -> Result<RunView, ProcessError> {
        self.read_wage(run_id)?;
        let _lease = self.acquire_lease(run_id)?;
        let (state, events) = self.bound_wage(run_id)?;
        let Some(dispatch) = events
            .iter()
            .find(|e| matches!(e.payload, EventPayload::EffectExecuting { .. }))
        else {
            return Err(invalid("no wage dispatch to reconcile"));
        };
        if events.iter().any(|e| {
            matches!(
                e.payload,
                EventPayload::EffectSucceeded { .. } | EventPayload::EffectReconciled { .. }
            )
        }) {
            return self.show(run_id);
        }
        if events.iter().any(|e| {
            matches!(&e.payload, EventPayload::EffectRejected { error_code, .. }
                if matches!(error_code.as_str(), REPORT_ALREADY_ON_FILE | WAGE_DELIVERY_UNVERIFIED))
        }) {
            return self.show(run_id);
        }
        let journal = Journal::new(&self.run_dir(run_id));
        // If dispatch succeeded before a process crash, the existing terminal outbox
        // success is sufficient; otherwise only the signed status operation is used.
        if let Some(entry) = broker
            .outbox_entry(SVC_WAGE, &state.report.delivery_id())
            .map_err(|e| ProcessError::Store(e.to_string()))?
        {
            if let Some(code) = outbox_comparison_code(&entry) {
                record_report_comparison(&journal, EFFECT, code)?;
                return self.show(run_id);
            }
            if let Some(attempt) = entry.terminal_success().or_else(|| entry.pending_attempt()) {
                // Older builds journalled EffectExecuting before rejecting a
                // hash mismatch. An outbox attempt that predates the marker
                // could belong to that earlier proposal, so bind its bytes
                // before using it. This does not reopen PII for a normal crash.
                let from_dispatch = matches!(
                    (attempt.provenance.ts.parse::<Instant>(), dispatch.ts.parse::<Instant>()),
                    (Ok(attempt_at), Ok(dispatch_at)) if attempt_at >= dispatch_at
                );
                if !from_dispatch {
                    let rebuilt_hash = self
                        .wage_request(&state.report, state.timestamp)
                        .ok()
                        .and_then(|request| wage_envelope(&request).ok())
                        .and_then(|envelope| envelope.sent_hash().ok());
                    if rebuilt_hash.as_deref() != Some(&attempt.sent_hash) {
                        record_report_comparison(&journal, EFFECT, WAGE_DELIVERY_UNVERIFIED)?;
                        return self.show(run_id);
                    }
                }
            }
            if let Some(success) = entry.terminal_success() {
                let receipt = match &success.outcome {
                    aggountant_broker::AttemptOutcome::Delivered { receipt }
                    | aggountant_broker::AttemptOutcome::RecoveredAlreadyProcessed { receipt } => {
                        receipt.clone()
                    }
                    _ => unreachable!(),
                };
                self.record_wage_outcome(run_id, RemoteOutcome::Delivered { receipt }, true)?;
                return self.show(run_id);
            }
        }
        // A status query contains no employee identity. It remains possible after
        // employee PII correction/erasure, including across a process restart.
        let envelope = wage_status_envelope(&state.report, state.timestamp, now)
            .map_err(|_| invalid("invalid wage status request"))?;
        // Read once so a later transport failure cannot mask duplicate feedback.
        let body = match broker.fetch_once(&envelope) {
            Ok(body) => body,
            Err(aggountant_broker::BrokerError::Fetch { code, .. })
                if code == REPORT_ALREADY_ON_FILE =>
            {
                record_report_comparison(&journal, EFFECT, REPORT_ALREADY_ON_FILE)?;
                return self.show(run_id);
            }
            Err(aggountant_broker::BrokerError::Fetch { code, .. })
                if matches!(
                    code.as_str(),
                    WAGE_DELIVERY_UNVERIFIED | DELIVERY_REFERENCE_REUSED
                ) =>
            {
                record_report_comparison(&journal, EFFECT, WAGE_DELIVERY_UNVERIFIED)?;
                return self.show(run_id);
            }
            Err(aggountant_broker::BrokerError::Fetch { code, message })
                if code == "TULOREKISTERI_REJECTED" =>
            {
                self.record_wage_outcome(run_id, RemoteOutcome::Rejected { code, message }, true)?;
                return self.show(run_id);
            }
            Err(_) => {
                return Err(invalid(
                    "status not definitive; keep run parked and reconcile later",
                ))
            }
        };
        let delivery = body
            .get("ir_delivery_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| invalid("missing reconciled delivery reference"))?;
        let report = body
            .get("ir_report_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| invalid("missing reconciled report reference"))?;
        self.record_wage_outcome(
            run_id,
            RemoteOutcome::Delivered {
                receipt: format!("{delivery}/{report}/1"),
            },
            true,
        )?;
        self.show(run_id)
    }
    /// No automatic fallback. Operator must check e-service for a possibly accepted
    /// delivery FIRST and provide its remote delivery/report references. Evidence
    /// for a report that is already accepted is refused, never dropped: what the
    /// register holds after a correction is recorded by a correction, not here.
    pub fn complete_wage_manual(
        &self,
        run_id: &str,
        ir_delivery_id: &str,
        ir_report_id: &str,
    ) -> Result<RunView, ProcessError> {
        use aggountant_broker::tulorekisteri::{parse_ir_reference, IR_REFERENCE_FORMS};
        self.read_wage(run_id)?;
        let (Some(ir_delivery_id), Some(ir_report_id)) = (
            parse_ir_reference(ir_delivery_id),
            parse_ir_reference(ir_report_id),
        ) else {
            return Err(invalid(&format!(
                "manual evidence requires the record (delivery) and report references from the e-service, each as {IR_REFERENCE_FORMS}"
            )));
        };
        let _lease = self.acquire_lease(run_id)?;
        let (_, events) = self.bound_wage(run_id)?;
        if events.iter().any(|e| {
            matches!(
                e.payload,
                EventPayload::EffectSucceeded { .. } | EventPayload::EffectReconciled { .. }
            )
        }) {
            return Err(ProcessError::IncomesRegister {
                code: "WAGE_REPORT_ALREADY_ACCEPTED",
                message: format!(
                    "{run_id} already holds an accepted report, so nothing was recorded: \
                     complete-manual settles only a report with no recorded acceptance. \
                     Correct an accepted report with `file-wage correction preview` and \
                     `submit`; record a replacement or cancellation that was already made \
                     in the e-service with `file-wage correction complete-manual`"
                ),
            });
        }
        let journal = Journal::new(&self.run_dir(run_id));
        if !events
            .iter()
            .any(|e| matches!(e.payload, EventPayload::GateAnswered { .. }))
        {
            journal.append(EventPayload::GateAnswered {
                gate_id: GATE.into(),
                answer: "approve".into(),
            })?;
        }
        journal.append(EventPayload::EffectReconciled {
            effect_key: EFFECT.into(),
            note: format!("manual-e-service:{ir_delivery_id}/{ir_report_id}"),
        })?;
        self.show(run_id)
    }
}
fn store(e: std::io::Error) -> ProcessError {
    ProcessError::Store(e.to_string())
}

/// Git-native approval state binds ONLY non-PII content. The full record hash is
/// supplied ephemerally by the approving caller and checked against resolved PII
/// immediately before dispatch; only the private outbox keeps a PII-bearing digest.
fn proposal_hash(report: &WageReport, timestamp: Instant) -> Result<String, ProcessError> {
    let bytes = serde_json::to_string(&(report, timestamp))
        .map_err(|e| ProcessError::Store(e.to_string()))?;
    Ok(record_hash(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The approval binds the hash of the report and its timestamp in serde
    /// form; an approval stored before must still match the same proposal.
    #[test]
    fn proposal_hash_is_reproducible() {
        let report: WageReport = serde_json::from_value(serde_json::json!({"business_id":"1234567-1","employee_id":"fictional-employee","source_reference":"fictional-expense-2026-09","payment_date":"2026-10-25","period_start":"2026-09-01","period_end":"2026-09-30","joint_owner":true,"contact_name":"Fictional Contact","contact_phone":"+358 40 1234567","lines":[{"income_type":"311","amount":"120.00","kilometers":218}]})).unwrap();
        let hash = |t: &str| proposal_hash(&report, t.parse().unwrap()).unwrap();
        assert_eq!(
            hash("2026-10-25T12:00:00Z"),
            "79e6126ea8413178ff53bd2c0329d794984371c3b3084c948e19c31934e3e996"
        );
        assert_eq!(
            hash("2026-10-25T12:00:00.120Z"),
            "a58223837d6f39ae630eaacc8bad68e6524ecc4d994c486d0f8800a0a0d2cecc"
        );
        // A 331 line in the single-code shape every stored run has, given in
        // either input shape, keeps the hash the earlier build computed.
        for line in [
            serde_json::json!({"income_type":"331","amount":"54.00","allowance_code":3}),
            serde_json::json!({"income_type":"331","amount":"54.00","allowance_codes":[3]}),
        ] {
            let mut with_daily = report.clone();
            with_daily.lines.push(serde_json::from_value(line).unwrap());
            assert_eq!(
                proposal_hash(&with_daily, "2026-10-25T12:00:00Z".parse().unwrap()).unwrap(),
                "ed9edb7d8411bf1155b04f0ee05cade484942840abd58c19c6f0fb08ba58a76d"
            );
        }
    }
}
