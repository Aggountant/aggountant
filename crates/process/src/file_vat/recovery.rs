//! A VAT filing whose outcome is unknown, and the way out of it.
//!
//! Once a FileVATReturn may have been accepted (a timeout, a 5xx, a 2xx without a
//! receipt), nothing may send the period's return again until the Tax
//! Administration has said what happened. [`ProcessEngine::refuse_while_filing_unresolved`]
//! is that rule; every route to a filing request passes it.
//!
//! `file-vat reconcile` asks with the read-only GetFiledVATReturn/v2 and records
//! the answer on the unresolved Run:
//! - the approved return, processed: the filing is adopted and nothing is sent;
//! - `Missing`: one "not found". A second one at least one Finnish bank day after
//!   the first (the same clock time on the next bank day or later) closes the Run
//!   as not filed, and a new Run may file the period;
//! - anything else: recorded, and the "not found" count starts over, because the
//!   authority shows something for the period;
//! - a failed or unreadable read: nothing is recorded.
//!
//! Each answer is an `Observe(GetFiledVATReturn)` effect on the Run, planned and
//! succeeded with the remote status and the check time in its note, so the
//! evidence sits in the Run's hash-chained journal with the attempt it resolves.
//! Closing the Run skips its filing and payment effects.
//!
//! An interrupted Run (the filing effect left executing, `vat_filed` not set) is
//! reconciled the same way, after what the Run left locally is used first:
//! - the fiscal filing already landed: the Run records it, nothing is read; a
//!   filing `complete-manual` recorded meanwhile is not the Run's, which is
//!   closed without claiming it;
//! - the outbox holds the authority's receipt: the receipt is recorded, nothing
//!   is read;
//! - a request may have reached the authority (an `Unknown` attempt, including a
//!   crash between the outbox intent and its answer): exactly as an unknown
//!   outcome above, because `Missing` right after sending does not prove the
//!   return was lost;
//! - no request for the period left, or the authority refused each outright (by
//!   the same codes rule as a journalled rejection): one `Missing` closes the Run
//!   as not filed, because no return of it can surface. A processed return is then
//!   someone else's filing, recorded with `complete-manual`, never adopted.
//!
//! A replacement return is resolved the same way, with two differences. Its
//! filing has reached the books when the period has more filings than when the
//! Run started, not when `vat_filed` is set (it already was). And the authority
//! keeps showing the replaced return until the replacement is processed, so for
//! a replacement the answer that counts as "not found" is the unchanged return
//! that was in force before it was sent (the Run stored that answer before the
//! approval). A match is sound because a replacement that changes no amount is
//! refused at the start.
//!
//! `file-vat status` reads the same evidence without recording it and names
//! `file-vat reconcile`; there is no resume command.

use aggountant_model::Instant;
use jiff::civil::Date as CivilDate;
use serde::Serialize;

use aggountant_broker::{
    outbox::{OutboxEntry, Resolution},
    AttemptOutcome, Broker, FileVatReceipt, FileVatReturn, FiledVatReturn, VatValueDifference,
    SVC_VERO_FILE_VAT_RETURN,
};
use aggountant_domain::bank_days::{finnish_date, finnish_local_time, one_bank_day_after};
use aggountant_ledger::Ledger;
use aggountant_model::PeriodId;

use super::{
    approved_filing_request, assert_filing_gate_approved_and_bound, filed_vat_return_envelope,
    filing_landed, filing_natural_key, filing_outcome_may_be_accepted, is_filing_slot, map_adapter,
    map_broker, rebuild_filing_env, FileVatState, Unresolved, EFFECT_SUBMIT_FILING,
    EFFECT_SUBMIT_PAYMENT,
};
use crate::journal::{EventPayload, Journal, JournalEvent};
use crate::{fold, Clock, EffectStatus, Fold, ProcessEngine, ProcessError, RunView, SystemClock};

const CHECK_EFFECT_PREFIX: &str = "authority-check:";
const CHECK_EFFECT_TYPE: &str = "Observe(GetFiledVATReturn)";
const CHECKED_AT: &str = " checked_at=";
/// The GetFiledVATReturn/v2 status for "no return for this period".
const NOT_FOUND: &str = "Missing";
/// Recorded for a replacement when the authority still shows, unchanged, the
/// processed return the replacement was to replace. For a replacement this is
/// what "not found" is for a first return: the authority does not show it.
const REPLACED_RETURN_IN_FORCE: &str = "Processed (the return in force before the replacement)";

/// Whether a recorded answer says the authority does not show the Run's return.
fn says_not_shown(remote_status: &str) -> bool {
    remote_status == NOT_FOUND || remote_status == REPLACED_RETURN_IN_FORCE
}

/// What `file-vat reconcile` concluded from the authority's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileVatReconcileOutcome {
    /// The authority has processed the approved return; the filing is recorded.
    Adopted,
    /// The authority has no return for the period. Recorded; one more such answer
    /// a bank day later closes the Run.
    NotFound,
    /// The second qualifying "not found": the Run is closed as not filed.
    ClosedNotFiled,
    /// An interrupted Run whose period was meanwhile filed some other way
    /// (manually, or by another Run): closed without claiming that filing.
    Superseded,
    /// Anything else. Nothing counts toward re-filing.
    Unresolved,
}

/// One answer recorded on the Run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuthorityCheck {
    pub checked_at: Instant,
    /// The Finnish calendar date of the check, which bank days are counted in.
    pub finnish_date: CivilDate,
    /// GetFiledVATReturn's `Status`, or `(none)`.
    pub remote_status: String,
}

/// Result of `file-vat reconcile`.
#[derive(Debug, Clone, Serialize)]
pub struct FileVatReconcile {
    #[serde(flatten)]
    pub run: RunView,
    pub outcome: FileVatReconcileOutcome,
    /// The status this read returned.
    pub remote_status: Option<String>,
    /// Every answer recorded on the Run, oldest first.
    pub authority_checks: Vec<AuthorityCheck>,
    /// After a "not found": the earliest instant a second one counts.
    pub next_check_from: Option<Instant>,
    /// Where the processed return the authority shows differs from the approved
    /// request; empty unless this read found one that differs.
    pub differences: Vec<VatValueDifference>,
    pub message: String,
}

/// The exact command that records or settles a manual filing already in the books
/// (or, with `None`, the command to run once the operator has the status reference).
pub(super) fn manual_completion_command(
    period: &PeriodId,
    manual: &aggountant_ledger::ManualVatFilingEvidence,
    replacement: bool,
    remote_status_evidence_ref: Option<&str>,
) -> String {
    let mut command = format!(
        "aggountant file-vat complete-manual --period {period} --channel {} --evidence-ref {}",
        manual.channel,
        shell_argument(&manual.evidence_ref)
    );
    if replacement {
        command.push_str(" --replacement");
    }
    match remote_status_evidence_ref {
        Some(reference) => {
            command.push_str(&format!(
                " --remote-status-evidence-ref {}",
                shell_argument(reference)
            ));
        }
        None => {
            command.push_str(" --remote-status-evidence-ref <evidence-of-authority-status>");
        }
    }
    command
}

/// Leave an ordinary reference readable and quote any shell-special characters
/// that the evidence validator permits.
fn shell_argument(value: &str) -> String {
    let plain = value.bytes().all(|byte| {
        byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'/' | b'.' | b'_' | b'-' | b':' | b'@' | b'%' | b'+' | b','
            )
    });
    if plain {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

pub(super) fn orphaned_filing_message(period: &PeriodId) -> String {
    format!(
        "The outbox records a VAT return for {period} that may have been accepted, but \
         there is no unresolved Run to reconcile. Do not send it again. Restore the original \
         Run from backup if available. Otherwise check the outcome in OmaVero or with the Tax \
         Administration. Once the outcome is confirmed and the correct return is on file, \
         record it with `file-vat complete-manual` (add `--replacement` for a replacement) \
         and supply `--remote-status-evidence-ref`. If it was not accepted, settle the filing \
         with the Tax Administration before recording it manually."
    )
}

impl ProcessEngine {
    pub(super) fn pending_vat_submissions(
        &self,
        period: &PeriodId,
    ) -> Result<Vec<OutboxEntry>, ProcessError> {
        Broker::pending_vat_submissions(&self.home, &filing_natural_key(period)).map_err(map_broker)
    }

    /// How to settle a pending outbox attempt, and what to tell the user.
    /// Returns the Run that can reconcile it, when one does, the exact next
    /// command, and the message.
    pub(super) fn pending_vat_recovery_message(
        &self,
        period: &PeriodId,
        pending: &[OutboxEntry],
    ) -> Result<(Option<String>, Option<String>, String), ProcessError> {
        let filings = Ledger::open(&self.home)?.vat_filings(period)?;
        let runs = self.file_vat_filing_runs(period)?;
        for (slot, filing) in filings.iter().enumerate().rev() {
            if !pending
                .iter()
                .any(|entry| is_filing_slot(&entry.effect_key, period, slot))
            {
                continue;
            }
            if let Some(manual) = &filing.manual {
                let replacement = slot != 0;
                let argument = manual_completion_command(
                    period,
                    manual,
                    replacement,
                    manual.remote_status_evidence_ref.as_deref(),
                );
                if manual.remote_status_evidence_ref.is_some() {
                    let message = format!(
                        "A manual VAT filing for {period} is recorded in the books but its \
                         outbox attempt still needs to be settled. Run `{argument}` with the \
                         recorded arguments and evidence to finish recording it. Do not send \
                         it again."
                    );
                    return Ok((None, Some(argument), message));
                }
                let command = manual_completion_command(period, manual, replacement, None);
                let message = format!(
                    "A manual VAT filing for {period} is recorded in the books without remote \
                     status evidence, and its outbox attempt still needs to be settled. The \
                     recorded filing alone does not prove whether the earlier send arrived. \
                     Run `{command}` with a reference to the Tax Administration's status in \
                     place of the placeholder; it settles the attempt without recording \
                     another filing and leaves the recorded filing unchanged. Do not send it \
                     again."
                );
                return Ok((None, Some(command), message));
            }
            let Some(run_id) = filing
                .run_id
                .as_ref()
                .filter(|id| runs.iter().any(|run| run.run_id == **id))
            else {
                return Ok((
                    None,
                    None,
                    format!(
                        "A VAT filing for {period} is recorded in the books but its outbox \
                         attempt still needs to be settled, and the Run that filed it is \
                         missing. Restore the original Run from backup if available; do not \
                         send the filing again and do not record another filing."
                    ),
                ));
            };
            let key = self.read_file_vat_state(run_id)?.filing_outbox_key();
            if pending.iter().any(|entry| entry.effect_key == key) {
                let command = format!("aggountant file-vat reconcile --run-id {run_id}");
                let message = format!(
                    "A VAT filing for {period} is recorded in the books but its outbox attempt \
                     still needs to be settled. Run `{command}` to finish recording the \
                     outcome. Do not send it again."
                );
                return Ok((Some(run_id.clone()), Some(command), message));
            }
            return Ok((
                None,
                None,
                format!(
                    "A VAT filing for {period} is recorded in the books but its outbox \
                     attempt still needs to be settled, and it does not match the original \
                     Run's filing. Restore the original Run from backup if available; do not \
                     send the filing again and do not record another filing."
                ),
            ));
        }
        for run in runs
            .iter()
            .rev()
            .filter(|run| run.status == EffectStatus::Skipped)
        {
            let events = self.open_journal(&run.run_id)?.read_all()?;
            if checks_after_not_filed(&events).is_none() {
                continue;
            }
            let state = self.read_file_vat_state(&run.run_id)?;
            if filings.len() == state.replaces_filings()
                && pending
                    .iter()
                    .any(|entry| entry.effect_key == state.filing_outbox_key())
            {
                let run_id = &run.run_id;
                let command = format!("aggountant file-vat reconcile --run-id {run_id}");
                return Ok((
                    Some(run_id.clone()),
                    Some(command.clone()),
                    format!(
                        "The earlier Run for {period} was closed as not filed without tying its \
                     checks to an outbox attempt. Run `{command}` to confirm the outcome \
                     again before filing."
                    ),
                ));
            }
        }
        Ok((None, None, orphaned_filing_message(period)))
    }

    /// Refuse to file `period` while an earlier filing for it may have been
    /// accepted: a Run whose filing outcome is unknown (this Run included), or
    /// another Run whose dispatch was interrupted before its outcome reached the
    /// books. `own_run` is the Run about to file, `None` before a Run exists.
    pub(super) fn refuse_while_filing_unresolved(
        &self,
        period: &PeriodId,
        own_run: Option<&str>,
    ) -> Result<(), ProcessError> {
        let Some((run_id, why)) = self.unresolved_filing(period, own_run)? else {
            let pending = self.pending_vat_submissions(period)?;
            return if pending.is_empty() {
                Ok(())
            } else {
                let (_, _, message) = self.pending_vat_recovery_message(period, &pending)?;
                Err(ProcessError::VatFilingUnresolved(message))
            };
        };
        let message = match why {
            Unresolved::OutcomeUnknown => format!(
                "Run {run_id} sent a VAT return for {period} whose outcome is unknown; it may \
                 have been accepted. Run `aggountant file-vat reconcile --run-id {run_id}`: it \
                 adopts the filing if the Tax Administration has it, and two answers that it \
                 has none, at least one bank day apart, close that Run so the period can be \
                 filed again"
            ),
            Unresolved::Interrupted => format!(
                "Run {run_id} was interrupted while sending a VAT return for {period}; it may \
                 have been accepted. Run `aggountant file-vat status --period {period}`: it asks \
                 the Tax Administration what happened and names the command that records the \
                 answer. Do not file the period again until that Run is resolved"
            ),
        };
        Err(ProcessError::VatFilingUnresolved(message))
    }

    /// Whether a filing for `period` is unresolved, and in which Run. One rule for
    /// the dispatch guard, `complete-manual` and `file-vat status`.
    pub(super) fn unresolved_filing(
        &self,
        period: &PeriodId,
        own_run: Option<&str>,
    ) -> Result<Option<(String, Unresolved)>, ProcessError> {
        let ledger = Ledger::open(&self.home)?;
        self.unresolved_filing_using(period, own_run, &ledger)
    }

    /// Whether an unresolved filing operation exists for `period`, using an
    /// already-open (normally read-only) ledger so chart preflight creates no
    /// store or journal.
    pub(crate) fn unresolved_filing_run_with_ledger(
        &self,
        period: &PeriodId,
        ledger: &Ledger,
    ) -> Result<Option<String>, ProcessError> {
        Ok(self
            .unresolved_filing_using(period, None, ledger)?
            .map(|(run_id, _)| run_id))
    }

    fn unresolved_filing_using(
        &self,
        period: &PeriodId,
        own_run: Option<&str>,
        ledger: &Ledger,
    ) -> Result<Option<(String, Unresolved)>, ProcessError> {
        for run in self.file_vat_filing_runs(period)? {
            let Some(why) = super::unresolved_dispatch(run.status, run.rejected_code.as_deref())
            else {
                continue;
            };
            // A filing recorded since the Run started settles it: the Run's own, or
            // a manual one, which is recorded over an unknown outcome only with
            // evidence that the outcome was resolved.
            if filing_landed(ledger, period, &self.read_file_vat_state(&run.run_id)?)? {
                continue;
            }
            // A Run resuming its own interrupted dispatch is the one allowed through:
            // it replays a stored outcome and never sends again.
            if matches!(why, Unresolved::OutcomeUnknown) || Some(run.run_id.as_str()) != own_run {
                return Ok(Some((run.run_id, why)));
            }
        }
        Ok(None)
    }

    /// Reconcile needs the original Run, including its approved request. Check
    /// this before requiring authority credentials or taking a lease.
    pub fn ensure_file_vat_reconcile_run(&self, run_id: &str) -> Result<(), ProcessError> {
        self.open_journal(run_id)
            .map(|_| ())
            .map_err(|error| match error {
                ProcessError::RunNotFound(_) => ProcessError::RunNotFound(format!(
                    "{run_id}; an outbox entry alone cannot be reconciled. Use `file-vat status \
                 --period <period>` for next steps, or restore the original Run from backup. \
                 Do not resend a return that may have been accepted"
                )),
                other => other,
            })
    }

    /// Ask the Tax Administration about a Vero filing parked after a rejection or
    /// interrupted mid-dispatch, with the read-only GetFiledVATReturn/v2. A processed return matching the
    /// approved request is adopted without a re-submit. For a filing whose outcome
    /// is unknown the answer is recorded on the Run, and two "not found" answers at
    /// least one bank day apart close it as not filed (see the module docs).
    pub fn reconcile_file_vat(
        &self,
        run_id: &str,
        broker: &Broker,
    ) -> Result<FileVatReconcile, ProcessError> {
        self.reconcile_file_vat_at(run_id, broker, &SystemClock)
    }

    /// As [`Self::reconcile_file_vat`], with the clock that dates the check.
    pub fn reconcile_file_vat_at(
        &self,
        run_id: &str,
        broker: &Broker,
        clock: &dyn Clock,
    ) -> Result<FileVatReconcile, ProcessError> {
        self.ensure_file_vat_reconcile_run(run_id)?;
        let _lease = self.acquire_lease(run_id)?;
        let journal = self.open_journal(run_id)?;
        let events = journal.read_all()?;
        let f = fold(run_id, &events)?;
        self.check_version(&f, "file-vat")?;
        let filing = f.effect(EFFECT_SUBMIT_FILING).map(|effect| effect.status);
        if !matches!(
            filing,
            Some(
                EffectStatus::Rejected
                    | EffectStatus::Executing
                    | EffectStatus::Succeeded
                    | EffectStatus::Skipped
            )
        ) {
            return Err(ProcessError::InvalidAnswer(
                "submit-filing is neither parked for reconciliation nor interrupted".into(),
            ));
        }
        let state = self.read_file_vat_state(run_id)?;
        assert_filing_gate_approved_and_bound(
            &f,
            &state.filing_body,
            &state.vero_period,
            &state.filing_sent_hash,
        )?;
        let period = PeriodId::parse(&state.period)
            .map_err(|e| ProcessError::JournalCorrupt(format!("bad period: {e}")))?;
        let vat_filed = filing_landed(&Ledger::open(&self.home)?, &period, &state)?;

        let succeeded = filing == Some(EffectStatus::Succeeded);
        let route = if filing == Some(EffectStatus::Skipped) {
            // Legacy runs did not bind their evidence to an attempt number. Do
            // not use old observations (or wall-clock ordering) to clear a row
            // that could be a newer send from a different restored Run.
            let checks_from = checks_after_not_filed(&events).ok_or_else(|| {
                ProcessError::InvalidAnswer("this Run was not closed as not filed".into())
            })?;
            if vat_filed
                || pending_filing_attempt(broker, &period, &state, &state.filing_outbox_key())?
                    .is_none()
            {
                return Err(ProcessError::InvalidAnswer(
                    "this closed Run has no pending filing to recheck".into(),
                ));
            }
            Route::Parked {
                outcome_unknown: true,
                checks_from,
            }
        } else if vat_filed {
            // The filing that followed the ones this Run started from is the Run's
            // own only when it carries the Run's request. `complete-manual` or
            // another Run may have filed the period while this Run was unresolved;
            // that filing, and any replacement after it, is not this Run's to claim.
            let slot = Ledger::open(&self.home)?
                .vat_filings(&period)?
                .into_iter()
                .nth(state.replaces_filings())
                .ok_or_else(|| ProcessError::Store("the landed VAT filing is missing".into()))?;
            if slot.run_id.as_deref() == Some(run_id)
                && slot.sent_hash.as_deref() == Some(state.filing_sent_hash.as_str())
            {
                Route::FiscalLanded
            } else if succeeded {
                return Err(ProcessError::InvalidAnswer(
                    "this completed Run does not own the recorded VAT filing".into(),
                ));
            } else {
                Route::Superseded(match slot.manual {
                    Some(manual) => format!(
                        "manually through {} (evidence {})",
                        manual.channel, manual.evidence_ref
                    ),
                    None => format!(
                        "by Run {} with another request",
                        slot.run_id.as_deref().unwrap_or("(unknown)")
                    ),
                })
            }
        } else if succeeded {
            return Err(ProcessError::InvalidAnswer(
                "this completed Run has no fiscal filing to reconcile".into(),
            ));
        } else if filing == Some(EffectStatus::Rejected) {
            Route::Parked {
                outcome_unknown: latest_filing_rejection(&events)
                    .is_some_and(|code| filing_outcome_may_be_accepted(&code)),
                checks_from: 0,
            }
        } else {
            match self.interrupted_dispatch(broker, &events, &period, &state)? {
                Dispatch::Receipt(receipt) => Route::OutboxReceipt(receipt),
                Dispatch::MayHaveArrived { attempted } => {
                    Route::Interrupted(Reach::MayHaveArrived { attempted })
                }
                Dispatch::NotAccepted { since } => Route::Interrupted(Reach::Refused { since }),
            }
        };
        let adopted = |message: String| -> Result<_, ProcessError> {
            let f2 = fold(run_id, &journal.read_all()?)?;
            self.finish_filing_postcondition(&journal, &f2, &state, broker)?;
            Ok((FileVatReconcileOutcome::Adopted, None, None, message))
        };
        let mut differences = Vec::new();
        let (outcome, remote_status, next_check_from, message) = match route {
            // The fiscal filing landed and the Run stopped before journalling it: the
            // books already hold the filing, so only the Run catches up.
            Route::FiscalLanded => {
                let outbox_key = state.filing_outbox_key();
                if let Some(attempt) = pending_filing_attempt(broker, &period, &state, &outbox_key)?
                {
                    broker
                        .record_resolution(
                            SVC_VERO_FILE_VAT_RETURN,
                            &outbox_key,
                            Resolution::RecordedFiling(attempt),
                        )
                        .map_err(map_broker)?;
                } else if succeeded {
                    return Err(ProcessError::InvalidAnswer(
                        "this completed Run has no unresolved outbox attempt".into(),
                    ));
                }
                if !succeeded {
                    journal.append(EventPayload::EffectReconciled {
                        effect_key: EFFECT_SUBMIT_FILING.into(),
                        note: format!("fiscal shows period {period} vat_filed (fiscal wins)"),
                    })?;
                }
                adopted(
                    "The filing had already been recorded in the books before the Run was \
                     interrupted; the Run now records it too. Nothing was sent."
                        .into(),
                )?
            }
            Route::Superseded(how) => {
                close_as_not_filed(
                    &journal,
                    &format!(
                        "SUPERSEDED: period {period} was filed {how}; this Run's filing is \
                         not recorded as filed"
                    ),
                )?;
                (
                    FileVatReconcileOutcome::Superseded,
                    None,
                    None,
                    format!(
                        "{period} was filed {how} while this Run was interrupted. The Run is \
                         closed without claiming that filing; nothing was sent."
                    ),
                )
            }
            // The authority's receipt is proof; no read is needed.
            Route::OutboxReceipt(receipt) => {
                self.record_filing(&period, run_id, &state, Some(&receipt))?;
                journal.append(EventPayload::EffectSucceeded {
                    effect_key: EFFECT_SUBMIT_FILING.into(),
                    note: super::receipt_note(&receipt),
                })?;
                adopted(format!(
                    "The Tax Administration accepted the return with receipt {} at {} before \
                     the Run was interrupted. The receipt is recorded and nothing was sent.",
                    receipt.unique_identifier, receipt.accepted_timestamp
                ))?
            }
            Route::Parked {
                outcome_unknown,
                checks_from,
            } => {
                let attempted = self.last_attempt_date(broker, &state)?.ok_or_else(|| {
                    ProcessError::Store("Vero filing attempt timestamp is missing".into())
                })?;
                let reach = if outcome_unknown {
                    Reach::MayHaveArrived { attempted }
                } else {
                    Reach::Refused { since: attempted }
                };
                self.reconcile_with_authority(
                    &journal,
                    &f,
                    run_id,
                    &state,
                    &period,
                    broker,
                    clock,
                    &reach,
                    false,
                    checks_from,
                    &mut differences,
                )?
            }
            Route::Interrupted(reach) => self.reconcile_with_authority(
                &journal,
                &f,
                run_id,
                &state,
                &period,
                broker,
                clock,
                &reach,
                true,
                0,
                &mut differences,
            )?,
        };
        let events = journal.read_all()?;
        Ok(FileVatReconcile {
            run: self.show(run_id)?,
            outcome,
            remote_status,
            authority_checks: authority_checks(&events)?,
            next_check_from,
            differences,
            message,
        })
    }

    /// Ask GetFiledVATReturn about the period and act on the answer (see the module
    /// docs). `interrupted` says the Run stopped mid-dispatch rather than parking on
    /// a rejection; such a Run whose request never reached the authority is closed
    /// on one "not found", because nothing of it can surface later. A processed
    /// return that differs from the approved request leaves its differences in
    /// `differences` and names them in the message.
    #[allow(clippy::too_many_arguments)]
    fn reconcile_with_authority(
        &self,
        journal: &Journal,
        f: &Fold,
        run_id: &str,
        state: &FileVatState,
        period: &PeriodId,
        broker: &Broker,
        clock: &dyn Clock,
        reach: &Reach,
        interrupted: bool,
        checks_from: usize,
        differences: &mut Vec<VatValueDifference>,
    ) -> Result<ReconcileStep, ProcessError> {
        let expected = approved_filing_request(state)?;
        let outbox_key = state.filing_outbox_key();
        let pending_attempt = pending_filing_attempt(broker, period, state, &outbox_key)?;
        let record_resolution = |resolution: fn(u32) -> Resolution| {
            if let Some(attempt) = pending_attempt {
                broker
                    .record_resolution(SVC_VERO_FILE_VAT_RETURN, &outbox_key, resolution(attempt))
                    .map_err(map_broker)?;
            }
            Ok::<_, ProcessError>(())
        };
        let envelope = filed_vat_return_envelope(&expected, format!("reconcile:{}", state.period))?;
        // A failed or unreadable read returns here, before anything is recorded.
        let body = broker.fetch(&envelope).map_err(map_broker)?;
        let filed: FiledVatReturn = serde_json::from_value(body)
            .map_err(|e| ProcessError::Store(format!("GetFiledVATReturn malformed: {e}")))?;
        let checked_at = clock_now(clock)?;
        let remote_status = filed.status.clone();
        let status = remote_status.as_deref().unwrap_or("(none)").to_string();

        let finding = judge(&filed, &expected, reach, state);
        if let Finding::Other { differences: found } = &finding {
            differences.clone_from(found);
        }
        // What the answer is recorded as, and how the messages name it.
        let replacement = state.replacement.is_some();
        let status = if replacement && finding == Finding::NotFound && status != NOT_FOUND {
            REPLACED_RETURN_IN_FORCE.to_string()
        } else {
            status
        };
        let (absent, refile) = if replacement {
            (
                format!("it does not show the replacement return for {period}"),
                "start a new `file-vat replace` Run to send the replacement",
            )
        } else {
            (
                format!("it has no return for {period}"),
                "start a new file-vat Run to file the period",
            )
        };
        let step = match finding {
            // This Run's request provably did not reach the authority, so a processed
            // return is someone else's filing, never this Run's to record.
            Finding::Matches if interrupted && matches!(reach, Reach::Refused { .. }) => {
                record_authority_check(journal, f, &status, checked_at)?;
                (
                    FileVatReconcileOutcome::Unresolved,
                    filed_elsewhere(period, replacement),
                    None,
                )
            }
            Finding::Matches => {
                // A reconciliation response carries no FileVATReturn receipt fields;
                // never invent them. The approved payload hash is still audited.
                self.record_filing(period, run_id, state, None)?;
                record_resolution(Resolution::RecordedFiling)?;
                journal.append(EventPayload::EffectReconciled {
                    effect_key: EFFECT_SUBMIT_FILING.into(),
                    note: "GetFiledVATReturn semantically matches approved FileVATReturn bytes"
                        .into(),
                })?;
                let f2 = fold(run_id, &journal.read_all()?)?;
                self.finish_filing_postcondition(journal, &f2, state, broker)?;
                (
                    FileVatReconcileOutcome::Adopted,
                    "The Tax Administration has processed the approved return; the filing is \
                     recorded and nothing was sent."
                        .to_string(),
                    None,
                )
            }
            // A rejected filing has nothing outstanding to record answers for.
            _ if !interrupted && matches!(reach, Reach::Refused { .. }) => (
                FileVatReconcileOutcome::Unresolved,
                "The Tax Administration does not show the approved return. This filing was \
                 rejected, so nothing is outstanding."
                    .to_string(),
                None,
            ),
            Finding::NotFound if matches!(reach, Reach::Refused { .. }) => {
                record_authority_check(journal, f, &status, checked_at)?;
                let at = finnish_minute(checked_at);
                close_as_not_filed(
                    journal,
                    &format!(
                        "NOT_FILED: the Run was interrupted before the Tax Administration \
                         accepted a FileVATReturn request, and GetFiledVATReturn answered \
                         {status} on {at} (Finnish time)"
                    ),
                )?;
                (
                    FileVatReconcileOutcome::ClosedNotFiled,
                    format!(
                        "The Run was interrupted before the Tax Administration accepted its \
                         request, and on {at} (Finnish time) it answered that {absent}. This \
                         Run is closed as not filed; {refile}."
                    ),
                    None,
                )
            }
            Finding::Other { .. } if matches!(reach, Reach::Refused { .. }) => {
                record_authority_check(journal, f, &status, checked_at)?;
                (
                    FileVatReconcileOutcome::Unresolved,
                    format!(
                        "The Tax Administration answered with status {status} for {period}, \
                         which neither matches the approved return nor says it has none, \
                         although this Run's request was not accepted. The answer is recorded. \
                         Compare the return in OmaVero; do not file again."
                    ),
                    None,
                )
            }
            _ => {
                record_authority_check(journal, f, &status, checked_at)?;
                let checks = authority_checks(&journal.read_all()?[checks_from..])?;
                match not_found_streak(&checks) {
                    NotFoundStreak::Conclusive { first, last } => {
                        let (first, last) = (finnish_minute(first), finnish_minute(last));
                        record_resolution(Resolution::ConfirmedAbsent)?;
                        close_as_not_filed(
                            journal,
                            &format!(
                                "NOT_FILED: GetFiledVATReturn answered {status} on {first} \
                                 and on {last} (Finnish time)"
                            ),
                        )?;
                        (
                            FileVatReconcileOutcome::ClosedNotFiled,
                            format!(
                                "The Tax Administration answered on {first} and again on {last} \
                                 (Finnish time) that {absent}. This Run is closed as not filed; \
                                 {refile}."
                            ),
                            None,
                        )
                    }
                    NotFoundStreak::Waiting { first } => {
                        let next = one_bank_day_after(first);
                        (
                            FileVatReconcileOutcome::NotFound,
                            format!(
                                "The Tax Administration answered that {absent} yet; a return \
                                 can take days to show. Ask again at {} (Finnish time) or later: \
                                 a second such answer then closes this Run so the return can \
                                 be sent again. Do not file before that.",
                                finnish_minute(next)
                            ),
                            Some(next),
                        )
                    }
                    NotFoundStreak::None => (
                        FileVatReconcileOutcome::Unresolved,
                        format!(
                            "The Tax Administration answered with status {status}, which \
                             neither matches the approved return nor says it has none. The \
                             answer is recorded and the \"not found\" count starts over. \
                             Compare the return in OmaVero; do not file again."
                        ),
                        None,
                    ),
                }
            }
        };
        let (outcome, mut message, next_check_from) = step;
        message.push_str(&describe_differences(differences));
        Ok((outcome, remote_status, next_check_from, message))
    }

    /// What the outbox says about the dispatch of an interrupted Run: the requests
    /// made under the period's key.
    pub(super) fn interrupted_dispatch(
        &self,
        broker: &Broker,
        events: &[JournalEvent],
        period: &PeriodId,
        state: &FileVatState,
    ) -> Result<Dispatch, ProcessError> {
        let began = events
            .iter()
            .find(|event| {
                matches!(&event.payload, EventPayload::EffectExecuting { effect_key }
                    if effect_key == EFFECT_SUBMIT_FILING)
            })
            .map(|event| parse_instant(&event.ts))
            .ok_or_else(|| {
                ProcessError::JournalCorrupt("submit-filing never began executing".into())
            })??;
        let entry = broker
            .outbox_entry(SVC_VERO_FILE_VAT_RETURN, &state.filing_outbox_key())
            .map_err(map_broker)?;
        let Some(entry) = entry else {
            return Ok(Dispatch::NotAccepted { since: began });
        };
        // A receipt under the period's key is the period's filing whichever attempt
        // earned it: the Broker replays it instead of sending again.
        if let Some(success) = entry.terminal_success() {
            let sent_hash = rebuild_filing_env(period, &state.filing_body)
                .sent_hash()
                .map_err(map_broker)?;
            if success.sent_hash != sent_hash {
                return Err(ProcessError::JournalCorrupt(format!(
                    "the outbox receipt for {period} acknowledges a different FileVATReturn \
                     request than this Run approved; compare the filing in OmaVero"
                )));
            }
            let (AttemptOutcome::Delivered { receipt }
            | AttemptOutcome::RecoveredAlreadyProcessed { receipt }) = &success.outcome
            else {
                unreachable!("terminal_success returns a delivered attempt");
            };
            let receipt = FileVatReceipt::decode(receipt).map_err(map_adapter)?;
            return Ok(Dispatch::Receipt(receipt));
        }
        // Every attempt under the period's key counts, not only this Run's: an earlier
        // Run closed as not filed sent the same bytes, and telling attempts apart by
        // wall-clock time would let a clock step hide one that may have arrived.
        let arrived = entry
            .attempts
            .iter()
            .rev()
            .find(|attempt| match &attempt.outcome {
                AttemptOutcome::Unknown { .. } => true,
                // The same rule as a journalled rejection: older binaries recorded a
                // receiptless 2xx under these codes.
                AttemptOutcome::Failed { code, .. } => filing_outcome_may_be_accepted(code),
                _ => false,
            });
        Ok(match arrived {
            Some(attempt) => Dispatch::MayHaveArrived {
                attempted: parse_instant(&attempt.provenance.ts).unwrap_or(began),
            },
            None => Dispatch::NotAccepted { since: began },
        })
    }

    /// When the period's latest filing attempt was made.
    fn last_attempt_date(
        &self,
        broker: &Broker,
        state: &FileVatState,
    ) -> Result<Option<Instant>, ProcessError> {
        let entry = broker
            .outbox_entry(SVC_VERO_FILE_VAT_RETURN, &state.filing_outbox_key())
            .map_err(map_broker)?
            .ok_or_else(|| ProcessError::Store("Vero filing outbox entry is missing".into()))?;
        entry
            .attempts
            .last()
            .map(|attempt| parse_instant(&attempt.provenance.ts))
            .transpose()
    }
}

/// Bind a resolution to the pending attempt covered by this Run's approval.
fn pending_filing_attempt(
    broker: &Broker,
    period: &PeriodId,
    state: &FileVatState,
    outbox_key: &str,
) -> Result<Option<u32>, ProcessError> {
    let entry = broker
        .outbox_entry(SVC_VERO_FILE_VAT_RETURN, outbox_key)
        .map_err(map_broker)?;
    let Some(attempt) = entry.as_ref().and_then(OutboxEntry::pending_attempt) else {
        return Ok(None);
    };
    let sent_hash = rebuild_filing_env(period, &state.filing_body)
        .sent_hash()
        .map_err(map_broker)?;
    if attempt.sent_hash != sent_hash {
        return Err(ProcessError::JournalCorrupt(format!(
            "the pending outbox attempt for {period} sent different bytes than this Run approved; \
             compare the filing in OmaVero"
        )));
    }
    Ok(Some(attempt.attempt))
}

/// The message for an interrupted Run that sent nothing while the authority shows
/// the approved values processed.
pub(super) fn filed_elsewhere(period: &PeriodId, replacement: bool) -> String {
    let command = if replacement {
        "`file-vat complete-manual --replacement`"
    } else {
        "`file-vat complete-manual`"
    };
    format!(
        "The Tax Administration shows a processed return for {period} with the approved \
         values, but this Run's request never reached it, so the return was filed some \
         other way. Confirm it in OmaVero and record it with {command} \
         (citing this answer as the remote status evidence); `file-vat reconcile` then \
         closes this Run. Do not file again."
    )
}

/// What one reconciliation concluded: outcome, the status read, when to ask
/// again, and the message.
type ReconcileStep = (
    FileVatReconcileOutcome,
    Option<String>,
    Option<Instant>,
    String,
);

enum Route {
    /// The filing effect was rejected; `outcome_unknown` when it may still have
    /// been accepted.
    Parked {
        outcome_unknown: bool,
        checks_from: usize,
    },
    /// Interrupted after the fiscal filing was written.
    FiscalLanded,
    /// Interrupted, and the filing that followed was not this Run's: how the
    /// period was filed instead (manually, or by another Run).
    Superseded(String),
    /// Interrupted after the authority's receipt reached the outbox.
    OutboxReceipt(FileVatReceipt),
    /// Interrupted with nothing recorded locally.
    Interrupted(Reach),
}

/// What the outbox shows about an interrupted Run's FileVATReturn request.
#[derive(Debug)]
pub(super) enum Dispatch {
    /// The authority accepted the request; the outbox holds its receipt.
    Receipt(FileVatReceipt),
    /// A request may have reached the authority without an answer recorded.
    MayHaveArrived { attempted: Instant },
    /// No request for the period left, or every one was refused outright, so no
    /// return of the Run can surface later. `since` is when the Run began
    /// dispatching.
    NotAccepted { since: Instant },
}

/// Whether the authority may hold a return from this filing.
pub(super) enum Reach {
    MayHaveArrived { attempted: Instant },
    Refused { since: Instant },
}

/// What GetFiledVATReturn says about the approved return.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Finding {
    /// The approved return, processed on or after the attempt.
    Matches,
    /// No return for the period.
    NotFound,
    /// Anything else. `differences` names the amounts of a processed return,
    /// submitted on or after the attempt, that differ from the approved request.
    Other {
        differences: Vec<VatValueDifference>,
    },
}

/// One rule for `file-vat status` and `file-vat reconcile`. For a replacement,
/// the unchanged answer the Run stored before sending is the replaced return
/// still in force, which is its "not found".
pub(super) fn judge(
    filed: &FiledVatReturn,
    expected: &FileVatReturn,
    reach: &Reach,
    state: &FileVatState,
) -> Finding {
    if state
        .replacement
        .as_ref()
        .is_some_and(|replacement| &replacement.prior_filed_return == filed)
    {
        return Finding::NotFound;
    }
    let since = match reach {
        Reach::MayHaveArrived { attempted } => attempted,
        Reach::Refused { since } => since,
    };
    // SubmittedDate is a Finnish calendar date, compared with the attempt's.
    let earliest = finnish_date(*since).to_string();
    match filed.processed_differences(expected, Some(&earliest)) {
        Some(differences) if differences.is_empty() => Finding::Matches,
        Some(differences) => Finding::Other { differences },
        None if filed.status.as_deref() == Some(NOT_FOUND) => Finding::NotFound,
        None => Finding::Other {
            differences: Vec::new(),
        },
    }
}

/// ` Differs: 301 VATOnDomesticSalesByTaxRate.HighVATRate: approved 255, authority 0; …`
/// for a message, or nothing when there is no difference to name.
pub(super) fn describe_differences(differences: &[VatValueDifference]) -> String {
    if differences.is_empty() {
        return String::new();
    }
    let listed: Vec<String> = differences
        .iter()
        .map(VatValueDifference::describe)
        .collect();
    format!(" Differs: {}.", listed.join("; "))
}

fn parse_instant(value: &str) -> Result<Instant, ProcessError> {
    Instant::parse(value)
        .map_err(|_| ProcessError::JournalCorrupt(format!("bad timestamp {value:?}")))
}

fn clock_now(clock: &dyn Clock) -> Result<Instant, ProcessError> {
    i64::try_from(clock.now_epoch_secs())
        .ok()
        .and_then(|secs| Instant::from_unix(secs, 0))
        .ok_or_else(|| ProcessError::Store("the clock is out of range".into()))
}

/// An instant as Finnish local time to the minute, for messages and notes.
fn finnish_minute(instant: Instant) -> String {
    finnish_local_time(instant)
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

fn latest_filing_rejection(events: &[crate::journal::JournalEvent]) -> Option<String> {
    events.iter().rev().find_map(|event| match &event.payload {
        EventPayload::EffectRejected {
            effect_key,
            error_code,
        } if effect_key == EFFECT_SUBMIT_FILING => Some(error_code.clone()),
        _ => None,
    })
}

/// Record one GetFiledVATReturn answer on the Run.
fn record_authority_check(
    journal: &Journal,
    f: &Fold,
    remote_status: &str,
    checked_at: Instant,
) -> Result<(), ProcessError> {
    let n = f
        .effects
        .iter()
        .filter(|effect| effect.key.starts_with(CHECK_EFFECT_PREFIX))
        .count()
        + 1;
    let effect_key = format!("{CHECK_EFFECT_PREFIX}{n}");
    journal.append(EventPayload::EffectPlanned {
        effect_key: effect_key.clone(),
        effect_type: CHECK_EFFECT_TYPE.into(),
    })?;
    journal.append(EventPayload::EffectSucceeded {
        effect_key,
        note: format!(
            "{remote_status}{CHECKED_AT}{}",
            checked_at.to_whole_seconds_z()
        ),
    })?;
    Ok(())
}

/// The answers recorded on a Run, oldest first.
fn authority_checks(
    events: &[crate::journal::JournalEvent],
) -> Result<Vec<AuthorityCheck>, ProcessError> {
    events
        .iter()
        .filter_map(|event| match &event.payload {
            EventPayload::EffectSucceeded { effect_key, note }
                if effect_key.starts_with(CHECK_EFFECT_PREFIX) =>
            {
                Some(note)
            }
            _ => None,
        })
        .map(|note| {
            let corrupt = || ProcessError::JournalCorrupt(format!("bad authority check {note:?}"));
            let (remote_status, checked_at) = note.rsplit_once(CHECKED_AT).ok_or_else(corrupt)?;
            let instant = Instant::parse(checked_at).map_err(|_| corrupt())?;
            Ok(AuthorityCheck {
                checked_at: instant,
                finnish_date: finnish_date(instant),
                remote_status: remote_status.to_string(),
            })
        })
        .collect()
}

enum NotFoundStreak {
    None,
    Waiting { first: Instant },
    Conclusive { first: Instant, last: Instant },
}

/// The "not found" answers since the last other answer. Conclusive once one of
/// them came at least one bank day after the first ([`one_bank_day_after`]).
fn not_found_streak(checks: &[AuthorityCheck]) -> NotFoundStreak {
    let since = checks
        .iter()
        .rposition(|check| !says_not_shown(&check.remote_status))
        .map_or(0, |index| index + 1);
    let streak = &checks[since..];
    let Some(first) = streak.first().map(|check| check.checked_at) else {
        return NotFoundStreak::None;
    };
    let due = one_bank_day_after(first);
    match streak
        .iter()
        .map(|check| check.checked_at)
        .find(|checked_at| *checked_at >= due)
    {
        Some(last) => NotFoundStreak::Conclusive { first, last },
        None => NotFoundStreak::Waiting { first },
    }
}

fn checks_after_not_filed(events: &[JournalEvent]) -> Option<usize> {
    events
        .iter()
        .rposition(|event| {
            matches!(&event.payload,
                EventPayload::EffectSkipped { effect_key, reason }
                    if effect_key == EFFECT_SUBMIT_FILING && reason.starts_with("NOT_FILED:")
            )
        })
        .map(|index| index + 1)
}

/// Close a Run as not filed: its filing and payment will never run. `reason`
/// cites the authority's answers.
fn close_as_not_filed(journal: &Journal, reason: &str) -> Result<(), ProcessError> {
    journal.append(EventPayload::EffectSkipped {
        effect_key: EFFECT_SUBMIT_FILING.into(),
        reason: reason.to_string(),
    })?;
    journal.append(EventPayload::EffectSkipped {
        effect_key: EFFECT_SUBMIT_PAYMENT.into(),
        reason: "the filing was closed as not filed".into(),
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(status: &str, date: &str) -> AuthorityCheck {
        let checked_at = Instant::parse(&format!("{date}T09:00:00Z")).unwrap();
        AuthorityCheck {
            checked_at,
            finnish_date: finnish_date(checked_at),
            remote_status: status.into(),
        }
    }

    #[test]
    fn manual_completion_command_quotes_shell_special_references() {
        let manual = aggountant_ledger::ManualVatFilingEvidence {
            channel: "omavero".into(),
            evidence_ref: "archive/return(1)'s.pdf".into(),
            remote_status_evidence_ref: None,
        };
        let command = manual_completion_command(
            &PeriodId::parse("2026-Q1").unwrap(),
            &manual,
            false,
            Some("status(1)'x.pdf"),
        );
        assert!(
            command.contains("--evidence-ref 'archive/return(1)'\\''s.pdf'"),
            "{command}"
        );
        assert!(
            command.contains("--remote-status-evidence-ref 'status(1)'\\''x.pdf'"),
            "{command}"
        );
        let plain = manual_completion_command(
            &PeriodId::parse("2026-Q1").unwrap(),
            &aggountant_ledger::ManualVatFilingEvidence {
                channel: "omavero".into(),
                evidence_ref: "archive/vero/2026-q1.pdf".into(),
                remote_status_evidence_ref: None,
            },
            false,
            Some("archive/status.pdf"),
        );
        assert!(
            plain.contains("--evidence-ref archive/vero/2026-q1.pdf"),
            "{plain}"
        );
        assert!(
            plain.contains("--remote-status-evidence-ref archive/status.pdf"),
            "{plain}"
        );
    }

    #[test]
    fn another_answer_restarts_the_not_found_count() {
        let streak = not_found_streak(&[
            check("Missing", "2026-11-16"),
            check("Being Processed", "2026-11-17"),
            check("Missing", "2026-11-18"),
        ]);
        assert!(matches!(streak, NotFoundStreak::Waiting { first }
            if finnish_date(first).to_string() == "2026-11-18"));
        assert!(matches!(
            not_found_streak(&[
                check("Missing", "2026-11-16"),
                check("Processed", "2026-11-17")
            ]),
            NotFoundStreak::None
        ));
        assert!(matches!(
            not_found_streak(&[
                check("Missing", "2026-11-16"),
                check("Missing", "2026-11-16"),
                check("Missing", "2026-11-17"),
            ]),
            NotFoundStreak::Conclusive { .. }
        ));
    }

    #[test]
    fn two_answers_across_midnight_are_not_a_bank_day_apart() {
        let at = |value: &str| AuthorityCheck {
            checked_at: Instant::parse(value).unwrap(),
            finnish_date: finnish_date(Instant::parse(value).unwrap()),
            remote_status: NOT_FOUND.into(),
        };
        // Monday 23:59 and Tuesday 00:00 in Finland (UTC+2).
        let streak = not_found_streak(&[at("2026-11-16T21:59:00Z"), at("2026-11-16T22:00:00Z")]);
        assert!(matches!(streak, NotFoundStreak::Waiting { .. }));
        // Tuesday 23:59 counts.
        let streak = not_found_streak(&[at("2026-11-16T21:59:00Z"), at("2026-11-17T21:59:00Z")]);
        assert!(matches!(streak, NotFoundStreak::Conclusive { .. }));
    }
}
