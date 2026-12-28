//! Journal-home process effects: seal a voucher with its producer/run/snapshot
//! and pending state atomically, complete the effect, and release an obligation
//! dependency. Gate-off homes keep the legacy `Ledger::seal` path unchanged.

use aggountant_domain::PolicySet;
use aggountant_ledger::{
    CreateProcessVoucherRequest, EditableVouchersGate, JournalDependencyView, JournalVoucherView,
    Ledger, LedgerError, ProcessBinding, ProcessDependencyKind, ProcessDependencySpec,
    ProcessVoucherResult, VoucherChangeActor, VoucherChangeMeta, EDITABLE_VOUCHERS_SCHEMA_VERSION,
};
use aggountant_model::VoucherDraft;
use sha2::{Digest, Sha256};

use crate::error::ProcessError;

fn short_hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_be_bytes());
        h.update(p.as_bytes());
    }
    hex::encode(h.finalize())[..32].to_string()
}

pub(crate) fn process_meta(
    action: &str,
    run_id: &str,
    effect_key: &str,
    resume_key: &str,
    reason: String,
) -> VoucherChangeMeta {
    VoucherChangeMeta {
        request_id: format!(
            "process-{}",
            short_hash(&[action, run_id, effect_key, resume_key])
        ),
        actor: VoucherChangeActor {
            kind: "process".into(),
            id: "process".into(),
        },
        principal: "aggountant process".into(),
        reason,
    }
}

pub(crate) struct SealedProcessVoucher {
    pub number: u64,
    pub entry_id: Option<String>,
    pub current_entries: Vec<JournalVoucherView>,
    pub posted: bool,
    pub journal: bool,
}

impl SealedProcessVoucher {
    /// A note naming the current entries (never a retired original as current).
    pub(crate) fn note(&self, what: &str) -> String {
        if !self.journal {
            return format!("{what} #{} sealed", self.number);
        }
        if self.current_entries.is_empty() {
            return format!(
                "{what} {} has no current live entry (retired)",
                self.entry_id.as_deref().unwrap_or("?")
            );
        }
        let listed: Vec<String> = self
            .current_entries
            .iter()
            .map(|v| {
                format!(
                    "{} (#{})",
                    v.id,
                    v.number
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "?".into())
                )
            })
            .collect();
        format!(
            "{what} {} {}",
            listed.join(", "),
            if self.posted {
                "sealed"
            } else {
                "already in the books"
            }
        )
    }

    pub(crate) fn current_entry(&self) -> Option<&JournalVoucherView> {
        if self.journal {
            self.current_entries.first()
        } else {
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn seal_process_voucher(
    ledger: &Ledger,
    run_id: &str,
    effect_key: &str,
    kind: &str,
    producer: &str,
    actor: &str,
    draft: &VoucherDraft,
    natural_key: &str,
    policy_set: &PolicySet,
    source_fingerprint: Option<&str>,
    dependencies: Vec<ProcessDependencySpec>,
) -> Result<SealedProcessVoucher, LedgerError> {
    if !ledger.journal_enabled() {
        let request = aggountant_ledger::SealRequest {
            natural_key: natural_key.to_string(),
            actor: actor.to_string(),
            policy_set: policy_set.clone(),
        };
        let sealed = match source_fingerprint {
            Some(fingerprint) => {
                ledger.seal_with_source_fingerprint(draft, &request, fingerprint)?
            }
            None => ledger.seal(draft, &request)?,
        };
        return Ok(SealedProcessVoucher {
            number: sealed.number,
            entry_id: sealed.voucher_id.clone(),
            current_entries: Vec::new(),
            posted: !sealed.replayed,
            journal: false,
        });
    }
    let meta = process_meta(
        "voucher",
        run_id,
        effect_key,
        natural_key,
        format!("run {run_id} effect {effect_key}: process voucher {natural_key}"),
    );
    let binding = ProcessBinding {
        run_id: run_id.to_string(),
        effect_key: effect_key.to_string(),
        resume_key: natural_key.to_string(),
        kind: kind.to_string(),
        dependencies,
    };
    let result: ProcessVoucherResult =
        ledger.create_process_voucher(&CreateProcessVoucherRequest {
            change: meta,
            draft: draft.clone(),
            natural_keys: vec![natural_key.to_string()],
            producer: producer.to_string(),
            policy_set: policy_set.clone(),
            source_fingerprint: source_fingerprint.map(str::to_string),
            binding,
        })?;
    let number = result
        .current_entries
        .first()
        .and_then(|v| v.number)
        .or(result.original.number)
        .unwrap_or(0);
    let entry_id = result
        .current_entries
        .first()
        .map(|v| v.id.clone())
        .or(Some(result.original.id.clone()));
    Ok(SealedProcessVoucher {
        number,
        entry_id,
        current_entries: result.current_entries,
        posted: result.posted,
        journal: true,
    })
}

pub(crate) fn complete_process_effect(
    ledger: &Ledger,
    run_id: &str,
    effect_key: &str,
    resume_key: Option<&str>,
    actor: &str,
) -> Result<(), ProcessError> {
    if !ledger.journal_enabled() {
        return Ok(());
    }
    let key = resume_key.unwrap_or("");
    let meta = process_meta(
        "complete",
        run_id,
        effect_key,
        key,
        format!("run {run_id} effect {effect_key}: complete process effect"),
    );
    let meta = VoucherChangeMeta {
        actor: VoucherChangeActor {
            kind: "process".into(),
            id: actor.to_string(),
        },
        principal: actor.to_string(),
        ..meta
    };
    match ledger.complete_process_effect(&meta, run_id, effect_key, resume_key) {
        Ok(_) => Ok(()),
        // A repeated run reusing a voucher sealed by an earlier run has no
        // pending process_effect row of its own to complete.
        Err(LedgerError::VoucherNotFound(_)) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn release_obligation_dependency(
    ledger: &Ledger,
    obligation_id: &str,
    actor: &str,
) -> Result<(), ProcessError> {
    if !ledger.journal_enabled() {
        return Ok(());
    }
    let dep_id = format!("obligation:{obligation_id}");
    let meta = process_meta(
        "obligation",
        "obligation",
        &dep_id,
        obligation_id,
        format!("obligation {obligation_id} resolved"),
    );
    let meta = VoucherChangeMeta {
        actor: VoucherChangeActor {
            kind: "process".into(),
            id: actor.to_string(),
        },
        principal: actor.to_string(),
        ..meta
    };
    match ledger.release_process_dependency(&meta, &dep_id) {
        Ok(_) => Ok(()),
        Err(LedgerError::VoucherNotFound(_)) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn obligation_dependency(
    run_id: &str,
    input_kind: &str,
    period: &str,
) -> ProcessDependencySpec {
    ProcessDependencySpec {
        id: format!("obligation:obl-{run_id}"),
        kind: ProcessDependencyKind::Obligation,
        reference: format!("obligation obl-{run_id} ({input_kind}, period {period})"),
    }
}

pub(crate) fn matched_receipt_dependency(run_id: &str, intake_id: &str) -> ProcessDependencySpec {
    ProcessDependencySpec {
        id: format!("matched-receipt:{intake_id}"),
        kind: ProcessDependencyKind::MatchedReceipt,
        reference: format!("intake candidate {intake_id} of run {run_id}"),
    }
}

/// Apply the journal's current dependency state to the git-native process
/// files. The journal is authoritative: the process files follow it, can be
/// rebuilt after a crash, and this is idempotent.
pub(crate) fn reconcile_process_files(
    home: &std::path::Path,
) -> Result<(), crate::error::ProcessError> {
    // Reading process files on a legacy (gate-off) home must not depend on the
    // fiscal store being readable; only a known journal home is reconciled.
    let Ok(Some(probe)) = aggountant_ledger::inspect_fiscal_schema(home) else {
        return Ok(());
    };
    if probe.version != EDITABLE_VOUCHERS_SCHEMA_VERSION {
        return Ok(());
    }
    let ledger = Ledger::open_with_gate(home, EditableVouchersGate::Enabled)?;
    reconcile_with_ledger(home, &ledger)
}

/// Reconciliation against an already-open journal ledger.
pub(crate) fn reconcile_with_ledger(
    home: &std::path::Path,
    ledger: &Ledger,
) -> Result<(), crate::error::ProcessError> {
    if !ledger.journal_enabled() {
        return Ok(());
    }
    let deps = ledger.list_journal_dependencies()?;
    let intake = crate::intake::Intake::open(home);
    let obligations =
        crate::obligation::Obligations::open_with_gate(home, EditableVouchersGate::Enabled);
    for dep in deps {
        if let Some(obligation_id) = dep.dep_id.strip_prefix("obligation:") {
            reconcile_obligation(&obligations, obligation_id, &dep)?;
        } else if let Some(intake_id) = dep.dep_id.strip_prefix("matched-receipt:") {
            reconcile_intake(&intake, ledger, intake_id, &dep)?;
        }
    }
    Ok(())
}

fn missing_process_record(dep: &JournalDependencyView, what: &str) -> crate::error::ProcessError {
    crate::error::ProcessError::Store(format!(
        "journal dependency {} ({}: {}) has no {what} record; resume the run or restore the          record before relying on the process files",
        dep.dep_id,
        dep.kind.as_str(),
        dep.reference
    ))
}

fn read_obligation_record(
    obligations: &crate::obligation::Obligations,
    obligation_id: &str,
    dep: &JournalDependencyView,
) -> Result<crate::obligation::Obligation, crate::error::ProcessError> {
    match obligations.get_raw(obligation_id) {
        Ok(record) => Ok(record),
        Err(crate::error::ProcessError::RunNotFound(_)) => {
            Err(missing_process_record(dep, "obligation"))
        }
        Err(error) => Err(error),
    }
}

fn read_intake_record(
    intake: &crate::intake::Intake,
    intake_id: &str,
    dep: &JournalDependencyView,
) -> Result<crate::intake::MatchCandidate, crate::error::ProcessError> {
    match intake.get_raw(intake_id) {
        Ok(record) => Ok(record),
        Err(crate::error::ProcessError::RunNotFound(_)) => {
            Err(missing_process_record(dep, "intake candidate"))
        }
        Err(error) => Err(error),
    }
}

fn reconcile_obligation(
    obligations: &crate::obligation::Obligations,
    obligation_id: &str,
    dep: &JournalDependencyView,
) -> Result<(), crate::error::ProcessError> {
    let mut obligation = read_obligation_record(obligations, obligation_id, dep)?;
    use crate::obligation::ObligationStatus;
    let (status, action, reason) = match dep.state.as_str() {
        "open" => (ObligationStatus::Open, None, None),
        "released" => (
            ObligationStatus::Resolved,
            dep.release_action.clone(),
            dep.release_reason.clone(),
        ),
        _ => return Ok(()),
    };
    if obligation.status != status
        || obligation.resolution_action != action
        || obligation.resolution_reason != reason
    {
        obligation.status = status;
        obligation.resolution_action = action;
        obligation.resolution_reason = reason;
        obligations.write_raw(&obligation)?;
    }
    Ok(())
}

fn reconcile_intake(
    intake: &crate::intake::Intake,
    ledger: &Ledger,
    intake_id: &str,
    dep: &JournalDependencyView,
) -> Result<(), crate::error::ProcessError> {
    let mut candidate = read_intake_record(intake, intake_id, dep)?;
    use crate::intake::{MatchStatus, MatchedVoucherEntry, MatchedVoucherRef};
    match dep.state.as_str() {
        "open" => {
            let Some(lookup) = ledger.journal_lookup_key(intake_id)? else {
                return Ok(());
            };
            let voucher = MatchedVoucherRef {
                original_entry_id: lookup.original.id.clone(),
                document_id: lookup.original.document_id.clone(),
                current_entries: lookup
                    .current_entries
                    .iter()
                    .map(|v| MatchedVoucherEntry {
                        id: v.id.clone(),
                        document_id: v.document_id.clone(),
                        slot_id: v.slot_id.clone().unwrap_or_default(),
                        number: v.number.unwrap_or(0),
                        version: v.version,
                        content_hash: v.content_hash.clone(),
                    })
                    .collect(),
                retired: lookup.retired,
            };
            if candidate.status != MatchStatus::Matched
                || candidate.matched_voucher.as_ref() != Some(&voucher)
                || candidate.status_reason.is_some()
                || candidate.status_changeset.is_some()
            {
                candidate.status = MatchStatus::Matched;
                candidate.matched_voucher = Some(voucher);
                candidate.status_reason = None;
                candidate.status_changeset = None;
                intake.write_raw(&candidate)?;
            }
        }
        "released" => {
            // A release is applied once, keyed by its changeset. A later
            // discard or other process decision stands; reconciliation must
            // not undo it on every read.
            if candidate.matched_voucher.is_none() && candidate.status_changeset == dep.released_cs
            {
                return Ok(());
            }
            let status = match dep.release_action.as_deref() {
                Some("unmatched") => MatchStatus::Pending,
                Some("discarded") => MatchStatus::Discarded,
                _ => return Ok(()),
            };
            if candidate.status != status
                || candidate.matched_voucher.is_some()
                || candidate.status_reason != dep.release_reason
                || candidate.status_changeset != dep.released_cs
            {
                candidate.status = status;
                candidate.matched_voucher = None;
                candidate.status_reason = dep.release_reason.clone();
                candidate.status_changeset = dep.released_cs;
                intake.write_raw(&candidate)?;
            }
        }
        _ => {}
    }
    Ok(())
}
