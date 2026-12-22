//! `file-vat status`: what happened to a period's VAT return, without sending
//! anything.
//!
//! The question is answered from local records first: the fiscal filing record
//! (receipt or manual evidence) and the period's `file-vat` Run journals. Two
//! cases then ask the authority's GetFiledVATReturn/v2 view: a direct filing with
//! a stored receipt, and a Run interrupted while dispatching its filing, whose
//! outbox and remote view tell whether `file-vat reconcile` will adopt the filing
//! or close the Run as not filed. The read never submits, never writes the outbox,
//! the journal or the fiscal store, and a failed read is `VAT_STATUS_UNKNOWN`,
//! never "not filed": the receipt, not OmaVero visibility, proves the filing.
//!
//! The fetched status is deliberately not recorded as an observation. A Run's
//! journal records what the Run did, and a completed Run has nothing left to do;
//! a status read that wrote would also stop being safe to repeat at will.

use serde::Serialize;
use serde_json::Value;

use aggountant_broker::{Broker, FileVatReturn, FiledVatReturn, VatValueDifference};
use aggountant_ledger::{Ledger, ManualVatFilingEvidence, VatFilingReceipt, VatFilingRecord};
use aggountant_model::PeriodId;

use super::recovery::{
    describe_differences, filed_elsewhere, judge, orphaned_filing_message, Dispatch, Finding,
    Reach, Unresolved,
};
use super::{
    approved_filing_request, filed_vat_return_envelope, voucher_source_fingerprint,
    voucher_sources, FileVatState, EFFECT_SUBMIT_FILING,
};
use crate::journal::EventPayload;
use crate::{fold, EffectStatus, ProcessEngine, ProcessError};

const NO_REFILE: &str = "The receipt proves the filing; do not file this period again.";

/// The answer `file-vat status` gives for a period.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileVatFilingStatus {
    /// Accepted with a receipt; the authority does not show the return yet.
    Received,
    /// Accepted with a receipt; the authority is still processing it, or still
    /// shows an earlier return.
    PendingAuthorityProcessing,
    /// The authority shows the return processed with the approved values.
    Processed,
    /// The authority shows a return processed on or after the receipt whose
    /// values differ from the approved request.
    ProcessedValuesDiffer,
    /// The authority answered with a status this version cannot interpret.
    UnrecognizedRemoteStatus,
    /// Filed, but with no API receipt to ask about (manual filing, or a filing
    /// recorded by `file-vat reconcile`).
    FiledWithoutReceipt,
    /// A direct filing whose outcome is unknown; `file-vat reconcile` resolves it.
    OutcomeUnknown,
    /// A filing dispatch was interrupted before its outcome reached the books, and
    /// what the Tax Administration shows does not settle it yet.
    FilingInterrupted,
    /// An interrupted filing the Tax Administration accepted (its receipt is in
    /// the outbox, or it shows the approved return processed); `file-vat
    /// reconcile` records it without sending anything.
    InterruptedFiled,
    /// An interrupted filing that never reached the Tax Administration, which has
    /// no return for the period; `file-vat reconcile` closes the Run as not filed.
    InterruptedNotFiled,
    /// No filing and no filing attempt is recorded for the period.
    NotFiled,
}

/// Result of `file-vat status`. Every key is always present so a caller can
/// branch on `status` and read the rest without probing.
#[derive(Debug, Clone, Serialize)]
pub struct FileVatStatus {
    pub period: String,
    pub status: FileVatFilingStatus,
    /// True only when GetFiledVATReturn/v2 was actually read for this answer.
    pub authority_checked: bool,
    pub run_id: Option<String>,
    pub receipt: Option<VatFilingReceipt>,
    pub remote_status: Option<String>,
    pub submitted_date: Option<String>,
    pub manual_filing: Option<ManualVatFilingEvidence>,
    /// Every filing recorded for the period, oldest first: the first return and
    /// each replacement. The last is the return in force; `receipt` and
    /// `manual_filing` above are its evidence.
    pub filings: Vec<VatFilingRecord>,
    /// Correction vouchers sealed for this period after its latest filing: the
    /// return in force does not cover them, so a replacement return is due.
    pub unfiled_corrections: Vec<u64>,
    /// Where a processed return's amounts differ from the approved request;
    /// empty unless the authority shows one that differs.
    pub differences: Vec<VatValueDifference>,
    pub next_command: Option<String>,
    pub message: String,
}

/// The local half of `file-vat status`. A caller builds a Broker (which needs
/// credentials) only for [`FileVatStatusPlan::Query`].
#[derive(Debug)]
pub enum FileVatStatusPlan {
    Answered(FileVatStatus),
    Query(FiledVatQuery),
}

/// A filing to compare with the authority's view by
/// [`ProcessEngine::query_file_vat_status`]: a direct filing with a stored
/// receipt, or a Run interrupted mid-dispatch.
#[derive(Debug)]
pub struct FiledVatQuery {
    period: String,
    run_id: String,
    expected: FileVatReturn,
    kind: QueryKind,
    filings: Vec<VatFilingRecord>,
    unfiled_corrections: Vec<u64>,
}

#[derive(Debug)]
enum QueryKind {
    /// `run_lags`: the Run holding the request was interrupted after the receipt
    /// reached the books, so `file-vat reconcile` still has to catch it up.
    Receipted {
        receipt: VatFilingReceipt,
        run_lags: bool,
    },
    Interrupted,
}

impl FiledVatQuery {
    /// Why nothing may be filed while the authority's view cannot be read.
    pub fn unread_meaning(&self) -> &'static str {
        match self.kind {
            QueryKind::Receipted { .. } => "the stored receipt still proves the filing",
            QueryKind::Interrupted => {
                "the interrupted filing may have been accepted and nothing was changed"
            }
        }
    }
}

/// What a period's `file-vat` Run journal says about its filing effect.
pub(super) struct FilingRun {
    pub(super) run_id: String,
    pub(super) status: EffectStatus,
    /// The error code of the latest `EffectRejected` for the filing effect.
    pub(super) rejected_code: Option<String>,
}

impl ProcessEngine {
    /// Decide from local records alone what can be said about the period's VAT
    /// filing. Writes nothing.
    pub fn file_vat_status_plan(
        &self,
        period: &PeriodId,
    ) -> Result<FileVatStatusPlan, ProcessError> {
        let ledger = Ledger::open(&self.home)?;
        let view = ledger.period_view(period)?;
        let runs = self.file_vat_filing_runs(period)?;
        let filings = ledger.vat_filings(period)?;
        let unfiled_corrections = self.unfiled_vat_corrections(&ledger, period)?;
        let local = |status, run_id: Option<String>, next_command, message| FileVatStatus {
            period: period.to_string(),
            status,
            authority_checked: false,
            run_id,
            receipt: None,
            remote_status: None,
            submitted_date: None,
            manual_filing: None,
            filings: filings.clone(),
            unfiled_corrections: unfiled_corrections.clone(),
            differences: Vec::new(),
            next_command,
            message,
        };
        let answer = |status, run_id, next_command, message| {
            FileVatStatusPlan::Answered(local(status, run_id, next_command, message))
        };

        // An unresolved filing comes first: on a filed period it is a replacement
        // whose outcome is open, and the return in force says nothing about it.
        match self.unresolved_filing(period, None)? {
            Some((run_id, Unresolved::OutcomeUnknown)) => {
                return Ok(answer(
                    FileVatFilingStatus::OutcomeUnknown,
                    Some(run_id.clone()),
                    Some(format!("aggountant file-vat reconcile --run-id {run_id}")),
                    "A direct filing was sent but its outcome is unknown (no timely answer, or \
                     an answer that was neither a receipt nor a rejection). It may have been \
                     received. Resolve it with `file-vat reconcile`: it adopts the filing if \
                     the Tax Administration has it, and two answers that it does not show \
                     it, at least one bank day apart, close the Run so the return can be \
                     sent again. Do not file again before that."
                        .into(),
                ));
            }
            Some((run_id, Unresolved::Interrupted)) => {
                let state = self.read_file_vat_state(&run_id)?;
                let expected = approved_filing_request(&state)?;
                return Ok(FileVatStatusPlan::Query(FiledVatQuery {
                    period: state.period,
                    run_id,
                    expected,
                    kind: QueryKind::Interrupted,
                    filings,
                    unfiled_corrections,
                }));
            }
            None => {}
        }
        let pending = self.pending_vat_submissions(period)?;
        if !pending.is_empty() {
            for run_id in filings
                .iter()
                .rev()
                .filter_map(|filing| filing.run_id.as_deref())
            {
                if runs.iter().any(|run| run.run_id == run_id) {
                    let state = self.read_file_vat_state(run_id)?;
                    if pending
                        .iter()
                        .any(|entry| entry.effect_key == state.filing_outbox_key())
                    {
                        return Ok(answer(
                            FileVatFilingStatus::OutcomeUnknown,
                            Some(run_id.to_string()),
                            Some(reconcile_command(run_id)),
                            "A filing is recorded in the books but its outbox attempt still \
                             needs to be settled. Run `file-vat reconcile` to finish recording \
                             the outcome. Do not send it again."
                                .into(),
                        ));
                    }
                }
            }
            return Ok(answer(
                FileVatFilingStatus::OutcomeUnknown,
                None,
                None,
                orphaned_filing_message(period),
            ));
        }
        if view.vat_filed {
            let in_force = filings.last().cloned();
            if let Some(receipt) = in_force.as_ref().and_then(|f| f.receipt.clone()) {
                let sent_hash = in_force.and_then(|f| f.sent_hash).unwrap_or_default();
                let holder = self.filing_run_with_receipt(&runs, &sent_hash)?;
                let (run_id, state) = holder.ok_or_else(|| {
                    ProcessError::JournalCorrupt(format!(
                        "period {period} has VAT receipt {} but no single file-vat Run holds \
                         the approved request; {NO_REFILE}",
                        receipt.unique_identifier
                    ))
                })?;
                let expected = approved_filing_request(&state)?;
                let run_lags = runs
                    .iter()
                    .any(|run| run.run_id == run_id && run.status == EffectStatus::Executing);
                return Ok(FileVatStatusPlan::Query(FiledVatQuery {
                    period: state.period,
                    run_id,
                    expected,
                    kind: QueryKind::Receipted { receipt, run_lags },
                    filings,
                    unfiled_corrections,
                }));
            }
            if let Some(manual) = ledger.manual_vat_filing_evidence(period)? {
                let mut message = format!(
                    "Filed manually through {} (evidence {}). There is no API receipt, so \
                     aggountant has nothing to ask the Tax Administration about; check OmaVero. \
                     Do not file this period again.",
                    manual.channel, manual.evidence_ref
                );
                note_unfiled_corrections(&mut message, &unfiled_corrections);
                // A Run interrupted before the manual filing is closed by reconcile.
                let interrupted = runs
                    .iter()
                    .find(|run| run.status == EffectStatus::Executing)
                    .map(|run| run.run_id.clone());
                let next_command = interrupted.as_deref().map(reconcile_command);
                let mut status = local(
                    FileVatFilingStatus::FiledWithoutReceipt,
                    interrupted,
                    next_command,
                    message,
                );
                status.manual_filing = Some(manual);
                return Ok(FileVatStatusPlan::Answered(status));
            }
            let run_id = filings.last().and_then(|filing| filing.run_id.clone());
            let mut message = "Filed: `file-vat reconcile` matched the Tax Administration's \
                               processed return to the approved request. That path returns no \
                               receipt to ask about; check OmaVero. Do not file this period \
                               again."
                .to_string();
            note_unfiled_corrections(&mut message, &unfiled_corrections);
            return Ok(answer(
                FileVatFilingStatus::FiledWithoutReceipt,
                run_id,
                None,
                message,
            ));
        }

        let rejected = runs.iter().rev().find(|run| run.rejected_code.is_some());
        let message = match rejected {
            Some(run) => format!(
                "No VAT filing is recorded for {period}. The direct filing in Run {} was \
                 rejected ({}), so nothing was accepted. If the return may have been filed \
                 outside aggountant, check OmaVero before filing.",
                run.run_id,
                run.rejected_code.as_deref().unwrap_or_default()
            ),
            None => format!(
                "No VAT filing is recorded for {period}. If the return may have been filed \
                 outside aggountant, check OmaVero before filing."
            ),
        };
        Ok(answer(
            FileVatFilingStatus::NotFiled,
            rejected.map(|run| run.run_id.clone()),
            None,
            message,
        ))
    }

    /// Compare a receipted filing with the authority's GetFiledVATReturn/v2 view.
    /// A read only: nothing is submitted and nothing local is written.
    pub fn query_file_vat_status(
        &self,
        query: &FiledVatQuery,
        broker: &Broker,
    ) -> Result<FileVatStatus, ProcessError> {
        let QueryKind::Receipted { receipt, run_lags } = &query.kind else {
            return self.query_interrupted_filing(query, broker);
        };
        let unknown = |detail: String| {
            ProcessError::VatStatusUnknown(format!(
                "could not read the Tax Administration's view of {}: {detail}. Receipt {} \
                 (accepted {}) still proves the filing; do not file again.",
                query.period, receipt.unique_identifier, receipt.accepted_timestamp
            ))
        };
        let filed = read_filed_return(query, broker).map_err(unknown)?;
        let submitted_date = submitted_date(&filed);
        let (status, detail, differences) =
            classify(&filed, submitted_date.as_deref(), query, receipt);
        let mut message = format!(
            "Accepted by the Tax Administration with receipt {} at {}. {detail} {NO_REFILE}",
            receipt.unique_identifier, receipt.accepted_timestamp
        );
        note_unfiled_corrections(&mut message, &query.unfiled_corrections);
        let next_command = run_lags.then(|| {
            message.push_str(
                " The Run was interrupted before it recorded the filing; `file-vat reconcile` \
                 catches it up without sending anything.",
            );
            reconcile_command(&query.run_id)
        });
        Ok(FileVatStatus {
            period: query.period.clone(),
            status,
            authority_checked: true,
            run_id: Some(query.run_id.clone()),
            receipt: Some(receipt.clone()),
            remote_status: filed.status.clone(),
            submitted_date,
            manual_filing: None,
            filings: query.filings.clone(),
            unfiled_corrections: query.unfiled_corrections.clone(),
            differences,
            next_command,
            message,
        })
    }

    /// What `file-vat reconcile` would conclude about an interrupted Run, from its
    /// outbox and the authority's view, without recording anything.
    fn query_interrupted_filing(
        &self,
        query: &FiledVatQuery,
        broker: &Broker,
    ) -> Result<FileVatStatus, ProcessError> {
        let (period, run_id) = (&query.period, &query.run_id);
        let unknown = |detail: String| {
            ProcessError::VatStatusUnknown(format!(
                "could not tell what happened to the filing Run {run_id} was sending for \
                 {period}: {detail}. Nothing was changed; check again later. The return may \
                 have been accepted, so do not file again."
            ))
        };
        let period_id = PeriodId::parse(period)
            .map_err(|e| ProcessError::JournalCorrupt(format!("bad period: {e}")))?;
        let state = self.read_file_vat_state(run_id)?;
        let events = self.open_journal(run_id)?.read_all()?;
        let dispatch = self
            .interrupted_dispatch(broker, &events, &period_id, &state)
            .map_err(|e| unknown(e.to_string()))?;
        let reconcile = Some(reconcile_command(run_id));
        let status =
            |status, filed: Option<&FiledVatReturn>, next_command, message| FileVatStatus {
                period: period.clone(),
                status,
                authority_checked: filed.is_some(),
                run_id: Some(run_id.clone()),
                receipt: None,
                remote_status: filed.and_then(|f| f.status.clone()),
                submitted_date: filed.and_then(submitted_date),
                manual_filing: None,
                filings: query.filings.clone(),
                unfiled_corrections: query.unfiled_corrections.clone(),
                differences: Vec::new(),
                next_command,
                message,
            };
        let reach = match dispatch {
            Dispatch::Receipt(receipt) => {
                let message = format!(
                    "The Run was interrupted after the Tax Administration accepted the return \
                     with receipt {} at {}, before the filing reached the books. Record it with \
                     `file-vat reconcile`; nothing will be sent. {NO_REFILE}",
                    receipt.unique_identifier, receipt.accepted_timestamp
                );
                let mut answered = status(
                    FileVatFilingStatus::InterruptedFiled,
                    None,
                    reconcile,
                    message,
                );
                answered.receipt = Some(VatFilingReceipt {
                    unique_identifier: receipt.unique_identifier,
                    accepted_timestamp: receipt.accepted_timestamp,
                });
                return Ok(answered);
            }
            Dispatch::MayHaveArrived { attempted } => Reach::MayHaveArrived { attempted },
            Dispatch::NotAccepted { since } => Reach::Refused { since },
        };
        let filed = read_filed_return(query, broker).map_err(unknown)?;
        let remote = filed.status.as_deref().unwrap_or("(none)");
        let replacement = state.replacement.is_some();
        let (absent, refile) = if replacement {
            (
                format!("it does not show the replacement return for {period}"),
                "then start a new `file-vat replace` Run to send the replacement",
            )
        } else {
            (
                format!("it has no return for {period}"),
                "then start a new file-vat Run to file the period",
            )
        };
        Ok(
            match (judge(&filed, &query.expected, &reach, &state), &reach) {
                (Finding::Matches, Reach::Refused { .. }) => status(
                    FileVatFilingStatus::FilingInterrupted,
                    Some(&filed),
                    None,
                    filed_elsewhere(&period_id, replacement),
                ),
                (Finding::Matches, Reach::MayHaveArrived { .. }) => status(
                    FileVatFilingStatus::InterruptedFiled,
                    Some(&filed),
                    reconcile,
                    "The Run was interrupted while sending the return, and the Tax Administration \
                 shows the approved return processed. Record it with `file-vat reconcile`; \
                 nothing will be sent. Do not file this period again."
                        .into(),
                ),
                (Finding::NotFound, Reach::Refused { .. }) => status(
                    FileVatFilingStatus::InterruptedNotFiled,
                    Some(&filed),
                    reconcile,
                    format!(
                        "The Run was interrupted before the Tax Administration accepted its \
                     request, and {absent}. `file-vat reconcile` records this answer and \
                     closes the Run as not filed; {refile}."
                    ),
                ),
                (Finding::NotFound, Reach::MayHaveArrived { .. }) => status(
                    FileVatFilingStatus::FilingInterrupted,
                    Some(&filed),
                    reconcile,
                    format!(
                        "The Run was interrupted after its request may have reached the Tax \
                     Administration, and {absent} yet; a return can take days to show. \
                     `file-vat reconcile` records the answer, and two such answers at least \
                     one bank day apart close the Run so the return can be sent again. Do \
                     not file before that."
                    ),
                ),
                (Finding::Other { differences }, _) => {
                    let mut answered = status(
                        FileVatFilingStatus::FilingInterrupted,
                        Some(&filed),
                        None,
                        format!(
                            "The Run was interrupted while sending the return, and the Tax \
                         Administration answers with status {remote}, which neither matches \
                         the approved return nor says it has none.{} Compare the return in \
                         OmaVero and check again later; do not file again.",
                            describe_differences(&differences)
                        ),
                    );
                    answered.differences = differences;
                    answered
                }
            },
        )
    }

    /// The receipt of the filing that recorded `run_id`'s approved request: the
    /// filing whose `sent_hash` the Run bound. `None` when no receipted filing
    /// carries those bytes (a filing adopted without a receipt, another Run's
    /// request, a manual filing), so a receipt is never shown on a Run whose
    /// request it does not acknowledge. A first return and its replacement each
    /// keep their own.
    pub(crate) fn vat_receipt_of_run(
        &self,
        run_id: &str,
        period: &PeriodId,
    ) -> Result<Option<VatFilingReceipt>, ProcessError> {
        let filings = Ledger::open(&self.home)?.vat_filings(period)?;
        if filings.iter().all(|filing| filing.receipt.is_none()) {
            return Ok(None);
        }
        let sent_hash = self.read_file_vat_state(run_id)?.filing_sent_hash;
        Ok(filings
            .into_iter()
            .rev()
            .find(|filing| filing.sent_hash.as_deref() == Some(sent_hash.as_str()))
            .and_then(|filing| filing.receipt))
    }

    /// The Run that holds the approved request of the receipted filing in force
    /// (the one that bound `sent_hash`): one whose filing effect succeeded, or,
    /// after a crash between the fiscal record and the journal, the one still
    /// executing it.
    fn filing_run_with_receipt(
        &self,
        runs: &[FilingRun],
        sent_hash: &str,
    ) -> Result<Option<(String, FileVatState)>, ProcessError> {
        for wanted in [EffectStatus::Succeeded, EffectStatus::Executing] {
            for run in runs.iter().filter(|run| run.status == wanted) {
                let state = self.read_file_vat_state(&run.run_id)?;
                if state.filing_sent_hash == sent_hash {
                    return Ok(Some((run.run_id.clone(), state)));
                }
            }
        }
        Ok(None)
    }

    /// The correction vouchers of `period`'s VAT return that the return in force
    /// does not cover. Empty for a period that is not filed.
    ///
    /// A return a Run sent covers exactly the vouchers its approved proposal was
    /// bound to: the dispatch guard sends only while the period's VAT vouchers
    /// still give the proposal's voucher-source fingerprint, and sealed vouchers
    /// are only ever appended, so the covered vouchers are the prefix (by voucher
    /// number) of today's VAT vouchers with that fingerprint. Deciding by that
    /// prefix needs no clock; comparing seal and dispatch times would misjudge a
    /// correction whenever the wall clock is stepped between the two.
    ///
    /// A filing no Run holds (a manual one), or a Run whose fingerprint no prefix
    /// gives, has only times to go by: a correction sealed after the filing's
    /// figures were fixed, which for a Run is when it began dispatching and
    /// otherwise when the filing was recorded.
    pub(super) fn unfiled_vat_corrections(
        &self,
        ledger: &Ledger,
        period: &PeriodId,
    ) -> Result<Vec<u64>, ProcessError> {
        let Some(in_force) = ledger.vat_filings(period)?.pop() else {
            return Ok(Vec::new());
        };
        let instant = |value: &str| {
            aggountant_model::Instant::parse(value)
                .map_err(|_| ProcessError::JournalCorrupt(format!("bad timestamp {value:?}")))
        };
        let mut cutoff = instant(&in_force.recorded_at)?;
        let mut fingerprints = Vec::new();
        if let Some(sent_hash) = &in_force.sent_hash {
            for run in self.file_vat_filing_runs(period)? {
                // A Run whose start failed before its proposal was stored sent nothing.
                let Ok(state) = self.read_file_vat_state(&run.run_id) else {
                    continue;
                };
                // Only the Run that recorded the filing in force: another Run can
                // have sent the same bytes over fewer vouchers, as an earlier
                // replacement or a rejected attempt of this one.
                if &state.filing_sent_hash != sent_hash
                    || state.replaces_filings() + 1 != in_force.filing as usize
                    || in_force
                        .run_id
                        .as_deref()
                        .is_some_and(|holder| holder != run.run_id)
                {
                    continue;
                }
                let mut dispatched = false;
                for event in self.open_journal(&run.run_id)?.read_all()? {
                    if matches!(&event.payload, EventPayload::EffectExecuting { effect_key }
                        if effect_key == EFFECT_SUBMIT_FILING)
                    {
                        dispatched = true;
                        cutoff = cutoff.min(instant(&event.ts)?);
                    }
                }
                if dispatched {
                    fingerprints.push(state.voucher_source_fingerprint);
                }
            }
        }
        if !fingerprints.is_empty() {
            let vouchers = ledger.vat_period_vouchers(period)?;
            let sources = voucher_sources(ledger, &vouchers)?;
            let covered: Option<Vec<usize>> = fingerprints
                .iter()
                .map(|fingerprint| {
                    (0..=sources.len())
                        .find(|&len| voucher_source_fingerprint(&sources[..len]) == *fingerprint)
                })
                .collect();
            // A filing that names no Run can match several: the smaller cover is the
            // safe one.
            if let Some(covered) = covered.and_then(|lens| lens.into_iter().min()) {
                return Ok(vouchers[covered..]
                    .iter()
                    .filter(|voucher| voucher.corrects_vat_period() == Some(period))
                    .map(|voucher| voucher.number())
                    .collect());
            }
        }
        Ok(ledger.vat_corrections_sealed_after(period, cutoff)?)
    }

    /// The filing effect of every `file-vat` Run for `period`, in run-id order.
    pub(super) fn file_vat_filing_runs(
        &self,
        period: &PeriodId,
    ) -> Result<Vec<FilingRun>, ProcessError> {
        let period = period.to_string();
        let mut runs = Vec::new();
        for run_id in self.list()? {
            let journal = match self.open_journal(&run_id) {
                Ok(journal) => journal,
                // A directory without a journal is not a Run.
                Err(ProcessError::RunNotFound(_)) => continue,
                Err(error) => return Err(error),
            };
            let events = journal.read_all()?;
            let f = fold(&run_id, &events)?;
            if f.workflow != "file-vat" || f.period != period {
                continue;
            }
            let Some(effect) = f.effect(EFFECT_SUBMIT_FILING) else {
                continue;
            };
            let rejected_code = events.iter().rev().find_map(|event| match &event.payload {
                EventPayload::EffectRejected {
                    effect_key,
                    error_code,
                } if effect_key == EFFECT_SUBMIT_FILING => Some(error_code.clone()),
                _ => None,
            });
            runs.push(FilingRun {
                status: effect.status,
                // A later success or retry supersedes an earlier rejection.
                rejected_code: rejected_code.filter(|_| effect.status == EffectStatus::Rejected),
                run_id,
            });
        }
        Ok(runs)
    }
}

/// Say in a filed period's status that the return in force is short of the books.
fn note_unfiled_corrections(message: &mut String, vouchers: &[u64]) {
    if !vouchers.is_empty() {
        message.push_str(&format!(
            " Correction voucher(s) {vouchers:?} were sealed for this period after its latest \
             filing, so a replacement return is due: `file-vat replace`."
        ));
    }
}

fn reconcile_command(run_id: &str) -> String {
    format!("aggountant file-vat reconcile --run-id {run_id}")
}

/// GetFiledVATReturn/v2 for the query's period; a read only.
fn read_filed_return(query: &FiledVatQuery, broker: &Broker) -> Result<FiledVatReturn, String> {
    let envelope = filed_vat_return_envelope(&query.expected, format!("status:{}", query.period))
        .map_err(|e| e.to_string())?;
    let body = broker.fetch(&envelope).map_err(|e| e.to_string())?;
    serde_json::from_value(body).map_err(|e| format!("GetFiledVATReturn malformed: {e}"))
}

fn submitted_date(filed: &FiledVatReturn) -> Option<String> {
    filed
        .values
        .get("SubmittedDate")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

fn classify(
    filed: &FiledVatReturn,
    submitted_date: Option<&str>,
    query: &FiledVatQuery,
    receipt: &VatFilingReceipt,
) -> (FileVatFilingStatus, String, Vec<VatValueDifference>) {
    let (status, detail) = match filed.status.as_deref() {
        Some("Missing") => (
            FileVatFilingStatus::Received,
            "The return is not visible in GetFiledVATReturn yet; processing and OmaVero \
             visibility can take days."
                .into(),
        ),
        Some("Being Processed") => (
            FileVatFilingStatus::PendingAuthorityProcessing,
            "The Tax Administration is processing the return.".into(),
        ),
        Some("Processed") => {
            let receipt_date = receipt_date(&receipt.accepted_timestamp);
            let (Some(receipt_date), Some(submitted)) =
                (receipt_date, submitted_date.filter(|d| is_date(d)))
            else {
                return (
                    FileVatFilingStatus::UnrecognizedRemoteStatus,
                    "The authority shows a processed return, but its submission date cannot be \
                     compared with the receipt, so it cannot be identified as this filing."
                        .into(),
                    Vec::new(),
                );
            };
            // The receipt timestamp is UTC (or carries its offset) and the authority's
            // date is Finnish local time, which is never earlier, so a submission date
            // before the receipt's date belongs to an earlier return.
            if submitted < receipt_date {
                (
                    FileVatFilingStatus::PendingAuthorityProcessing,
                    format!(
                        "The authority still shows an earlier return submitted {submitted}; this \
                         filing is awaiting processing."
                    ),
                )
            } else {
                let differences = filed.value_differences(&query.expected);
                if differences.is_empty() {
                    (
                        FileVatFilingStatus::Processed,
                        format!(
                            "The Tax Administration has processed the return (submitted \
                             {submitted}) with the approved values."
                        ),
                    )
                } else {
                    let detail = format!(
                        "The authority shows a processed return submitted {submitted} whose \
                         values differ from the approved request.{} Compare it in OmaVero; a \
                         correction is a replacement return with its own approval.",
                        describe_differences(&differences)
                    );
                    return (
                        FileVatFilingStatus::ProcessedValuesDiffer,
                        detail,
                        differences,
                    );
                }
            }
        }
        other => (
            FileVatFilingStatus::UnrecognizedRemoteStatus,
            format!(
                "The authority answered with status {} that aggountant cannot interpret.",
                other.unwrap_or("(none)")
            ),
        ),
    };
    (status, detail, Vec::new())
}

fn receipt_date(accepted_timestamp: &str) -> Option<&str> {
    accepted_timestamp.get(..10).filter(|date| is_date(date))
}

fn is_date(value: &str) -> bool {
    aggountant_model::Date::parse(value).is_ok()
}
