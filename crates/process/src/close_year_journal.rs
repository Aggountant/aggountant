//! Journal-home close-year vouchers: seal with process binding, attribute the
//! exact current entry snapshot to the closing year, and complete the pending
//! process effect. The legacy path stays in `close_year.rs`.

use aggountant_domain::PolicySet;
use aggountant_ledger::{
    JournalAttributionRequest, Ledger, LedgerError, VoucherChangeActor, VoucherChangeMeta,
};
use aggountant_model::{VoucherDraft, VoucherSnapshot};
use sha2::{Digest, Sha256};

use crate::journal_refs;
use crate::ProcessError;

fn short_hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_be_bytes());
        h.update(p.as_bytes());
    }
    hex::encode(h.finalize())[..32].to_string()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn seal_and_attribute(
    ledger: &Ledger,
    draft: &VoucherDraft,
    natural_key: &str,
    year: i32,
    policy_set_id: &str,
    run_id: &str,
    effect_key: &str,
) -> Result<(), ProcessError> {
    let policy = PolicySet {
        id: policy_set_id.to_string(),
    };
    let sealed = journal_refs::seal_process_voucher(
        ledger,
        run_id,
        effect_key,
        "close-year",
        "process:close-year",
        "process:close-year",
        draft,
        natural_key,
        &policy,
        None,
        Vec::new(),
    )?;
    let current = sealed.current_entry().ok_or_else(|| {
        ProcessError::Ledger(LedgerError::VoucherStateConflict(format!(
            "close-year voucher {natural_key:?} resolves to no current live entry"
        )))
    })?;
    let parsed_id = aggountant_model::VoucherId::parse(&current.id)
        .map_err(|e| ProcessError::from(LedgerError::from(e)))?;
    let snapshot = VoucherSnapshot::new(
        parsed_id,
        current.version,
        aggountant_model::Hash::parse_hex(&current.content_hash)
            .map_err(|e| ProcessError::from(LedgerError::from(e)))?,
    )
    .map_err(|e| ProcessError::from(LedgerError::from(e)))?;
    let attr_meta = VoucherChangeMeta {
        request_id: format!(
            "close-year-attr-{}",
            short_hash(&[run_id, effect_key, natural_key])
        ),
        actor: VoucherChangeActor {
            kind: "process".into(),
            id: "process:close-year".into(),
        },
        principal: "process:close-year".into(),
        reason: format!(
            "run {run_id} effect {effect_key}: attribute {natural_key} to fiscal year {year}"
        ),
    };
    ledger.attribute_journal_voucher(&JournalAttributionRequest {
        change: attr_meta,
        entry: snapshot,
        effective_year: year,
        run_id: run_id.to_string(),
        actor: "process:close-year".to_string(),
    })?;
    journal_refs::complete_process_effect(
        ledger,
        run_id,
        effect_key,
        Some(natural_key),
        "process:close-year",
    )?;
    Ok(())
}
