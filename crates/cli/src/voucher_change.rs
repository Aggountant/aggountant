//! Trial-home voucher change commands (`voucher change`) and their read views
//! (`voucher history`, `voucher changes`, `voucher numbers`). Everything here
//! goes through the Ledger's journal writer; no fiscal table is touched here.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::{json, Value};

use aggountant_domain::PolicySet;
use aggountant_ledger::{
    AttachEvidenceRequest, DependencyDisposition, EditVoucherRequest, JournalChangeRequest,
    JournalChangeResult, JournalState, JournalVoucherView, Ledger, MatchedReceiptDisposition,
    MergeVoucherRequest, ObligationDisposition, RebookVoucherRequest, SplitVoucherRequest,
    VoidVoucherRequest, VoucherChangeActor, VoucherChangeMeta, VoucherEntryBodyView,
};
use aggountant_model::{DocumentId, Hash, Money, VoucherDraft, VoucherId, VoucherSnapshot};
use aggountant_process::{prepare_structured_receipt, StructuredReceiptInput};

use crate::CliError;

pub(crate) const CHANGE_HELP: &str = r#"INPUT (JSON on stdin)
  One small JSON document for every change. Required common fields:
    action   edit | split | merge | void | undo | rebook | evidence
    reason   why the change is made (recorded in the journal history)
  Optional: actor (default "cli"), request_id (a repeated exact request returns
  the first result even without one).
  Writes name the exact snapshot the user looked at: {"id":"v-...",
  "version":1,"content_hash":"..."} as returned by `voucher show --json`.
  A stale snapshot is refused with STALE_BASE_VERSION naming what is current.

  Per action:
    edit      voucher (snapshot) + draft (complete replacement draft, same shape
              as `voucher seal` draft)
    split     voucher + drafts (at least two complete drafts) + continuing_index
              (0-based part that keeps the number)
    merge     vouchers (at least two snapshots of one document) + survivor
              (one of them) + draft (complete merged draft)
    void      voucher (no draft)
    undo      changeset (or changeset_seq) + optional changeset_hash
    rebook    voucher (the exact voided snapshot) + siblings (current live
              document snapshots, [] when none) + draft (unchanged fields, only
              the posting date moves) + missing_amount {"amount","currency"}
    evidence  voucher (snapshot) + reference + evidence_hash (or attachment_ref
              from `artifact attach`); document_id optional when derivable
  Dependency statements (optional unless the dry run asks for them):
    obligation      {"action":"follow"} or {"action":"settle","reason":"..."}
    matched_receipt {"action":"follow"|"unmatch"|"discard","reason":"..."}
    transfer_target_index (split) or target_indices {dep_id: index}

  First run with --dry-run. It shows before/after, VAT and month-result effect
  and open obligations or matched receipts, and returns change_hash. Then:
    aggountant --home ./home voucher change --approved-change-hash H < change.json
  Run the example after `aggountant --home ./accounting --json init --trial` and
  a `voucher show --json` snapshot:
    aggountant --home ./accounting --json voucher change --dry-run < change.json

Example JSON (edit; input-shape demonstration only):
```json
{
  "action": "edit",
  "reason": "wrong expense account",
  "actor": "agent",
  "voucher": {"id":"v-0123456789abcdef0123456789abcdef","version":1,"content_hash":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
  "draft": {
    "document_date":"2026-03-11",
    "posting_date":"2026-03-11",
    "description":"Fictional invoice",
    "postings":[
      {"account":"7690","amount":{"amount":"98.80","currency":"EUR"},"side":"debit"},
      {"account":"1763","amount":{"amount":"25.20","currency":"EUR"},"side":"debit"},
      {"account":"2700","amount":{"amount":"124.00","currency":"EUR"},"side":"credit"}
    ]
  }
}
```"#;

pub(crate) const HISTORY_HELP: &str = r#"Trial homes only. Resolves the selector to the slot, its document and all
entries in the slot's history, and lists every changeset step touching it: who
(actor and principal), when, why, and the exact before and after entry state.

  aggountant --home ./trial voucher history 2
  aggountant --home ./trial --json voucher history 2

The selector is a positive voucher number, a full voucher ID (v-... or
legacy-N) or a unique v- prefix with at least eight hex digits. On a normal
home the command is refused with TRIAL_HOME_REQUIRED."#;

pub(crate) const CHANGES_HELP: &str = r#"Trial homes only. With no SEQ, lists the most recent changesets (newest last,
bounded by --limit 1..=100) with who, when, why and the changed entry states.
With SEQ, shows that changeset in full: its operations and every before/after
entry state.

  aggountant --home ./trial voucher changes
  aggountant --home ./trial voucher changes 3

Read-only. On a normal home the command is refused with TRIAL_HOME_REQUIRED."#;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeInput {
    action: String,
    #[serde(default = "default_actor")]
    actor: String,
    reason: String,
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    voucher: Option<VoucherSnapshot>,
    #[serde(default)]
    vouchers: Option<Vec<VoucherSnapshot>>,
    #[serde(default)]
    survivor: Option<VoucherSnapshot>,
    #[serde(default)]
    draft: Option<VoucherDraft>,
    #[serde(default)]
    drafts: Option<Vec<VoucherDraft>>,
    #[serde(default)]
    receipt: Option<StructuredReceiptInput>,
    #[serde(default)]
    continuing_index: Option<usize>,
    #[serde(default)]
    obligation: Option<ObligationDisposition>,
    #[serde(default)]
    matched_receipt: Option<MatchedReceiptDisposition>,
    #[serde(default)]
    transfer_target_index: Option<usize>,
    #[serde(default)]
    target_indices: Option<BTreeMap<String, usize>>,
    #[serde(default)]
    changeset: Option<u64>,
    #[serde(default)]
    changeset_seq: Option<u64>,
    #[serde(default)]
    changeset_hash: Option<String>,
    #[serde(default)]
    siblings: Option<Vec<VoucherSnapshot>>,
    #[serde(default)]
    missing_amount: Option<Money>,
    #[serde(default)]
    evidence_hash: Option<String>,
    #[serde(default, alias = "artifact_ref")]
    attachment_ref: Option<String>,
    #[serde(default)]
    reference: Option<String>,
    #[serde(default)]
    document_id: Option<String>,
}

fn default_actor() -> String {
    "cli".to_string()
}

fn require<T>(value: Option<T>, field: &str) -> Result<T, CliError> {
    value.ok_or_else(|| {
        CliError::user(
            "INVALID_CHANGE_REQUEST",
            format!("voucher change requires {field:?} for this action"),
        )
    })
}

fn validate_change_fields(input: &ChangeInput) -> Result<(), CliError> {
    let action = input.action.as_str();
    let reject = |field: &str| {
        CliError::user(
            "INVALID_CHANGE_REQUEST",
            format!("field {field:?} is not allowed for voucher change action {action:?}"),
        )
    };
    let voucher = input.voucher.is_some();
    let vouchers = input.vouchers.is_some();
    let survivor = input.survivor.is_some();
    let draft = input.draft.is_some();
    let drafts = input.drafts.is_some();
    let receipt = input.receipt.is_some();
    let continuing = input.continuing_index.is_some();
    let obligation = input.obligation.is_some();
    let matched = input.matched_receipt.is_some();
    let transfer = input.transfer_target_index.is_some();
    let indices = input.target_indices.is_some();
    let changeset = input.changeset.is_some();
    let changeset_seq = input.changeset_seq.is_some();
    let changeset_hash = input.changeset_hash.is_some();
    let siblings = input.siblings.is_some();
    let missing_amount = input.missing_amount.is_some();
    let evidence_hash = input.evidence_hash.is_some();
    let attachment_ref = input.attachment_ref.is_some();
    let reference = input.reference.is_some();
    let document_id = input.document_id.is_some();

    if draft && receipt {
        return Err(CliError::user(
            "INVALID_CHANGE_REQUEST",
            "edit takes either \"draft\" or \"receipt\", not both",
        ));
    }
    if action == "evidence" && evidence_hash && attachment_ref {
        return Err(CliError::user(
            "INVALID_CHANGE_REQUEST",
            "evidence takes either \"evidence_hash\" or \"attachment_ref\", not both",
        ));
    }
    match action {
        "edit" => {
            for (present, field) in [
                (vouchers, "vouchers"),
                (survivor, "survivor"),
                (drafts, "drafts"),
                (continuing, "continuing_index"),
                (transfer, "transfer_target_index"),
                (indices, "target_indices"),
                (changeset, "changeset"),
                (changeset_seq, "changeset_seq"),
                (changeset_hash, "changeset_hash"),
                (siblings, "siblings"),
                (missing_amount, "missing_amount"),
                (evidence_hash, "evidence_hash"),
                (attachment_ref, "attachment_ref"),
                (reference, "reference"),
                (document_id, "document_id"),
            ] {
                if present {
                    return Err(reject(field));
                }
            }
            let _ = (voucher, draft, receipt, obligation, matched);
        }
        "split" => {
            for (present, field) in [
                (vouchers, "vouchers"),
                (survivor, "survivor"),
                (draft, "draft"),
                (receipt, "receipt"),
                (changeset, "changeset"),
                (changeset_seq, "changeset_seq"),
                (changeset_hash, "changeset_hash"),
                (siblings, "siblings"),
                (missing_amount, "missing_amount"),
                (evidence_hash, "evidence_hash"),
                (attachment_ref, "attachment_ref"),
                (reference, "reference"),
                (document_id, "document_id"),
            ] {
                if present {
                    return Err(reject(field));
                }
            }
            let _ = (
                voucher, drafts, continuing, obligation, matched, transfer, indices,
            );
        }
        "merge" => {
            for (present, field) in [
                (voucher, "voucher"),
                (drafts, "drafts"),
                (receipt, "receipt"),
                (continuing, "continuing_index"),
                (transfer, "transfer_target_index"),
                (indices, "target_indices"),
                (changeset, "changeset"),
                (changeset_seq, "changeset_seq"),
                (changeset_hash, "changeset_hash"),
                (siblings, "siblings"),
                (missing_amount, "missing_amount"),
                (evidence_hash, "evidence_hash"),
                (attachment_ref, "attachment_ref"),
                (reference, "reference"),
                (document_id, "document_id"),
            ] {
                if present {
                    return Err(reject(field));
                }
            }
            let _ = (vouchers, survivor, draft, obligation, matched);
        }
        "void" => {
            for (present, field) in [
                (vouchers, "vouchers"),
                (survivor, "survivor"),
                (draft, "draft"),
                (drafts, "drafts"),
                (receipt, "receipt"),
                (continuing, "continuing_index"),
                (transfer, "transfer_target_index"),
                (indices, "target_indices"),
                (changeset, "changeset"),
                (changeset_seq, "changeset_seq"),
                (changeset_hash, "changeset_hash"),
                (siblings, "siblings"),
                (missing_amount, "missing_amount"),
                (evidence_hash, "evidence_hash"),
                (attachment_ref, "attachment_ref"),
                (reference, "reference"),
                (document_id, "document_id"),
            ] {
                if present {
                    return Err(reject(field));
                }
            }
            let _ = (voucher, obligation, matched);
        }
        "undo" => {
            for (present, field) in [
                (voucher, "voucher"),
                (vouchers, "vouchers"),
                (survivor, "survivor"),
                (draft, "draft"),
                (drafts, "drafts"),
                (receipt, "receipt"),
                (continuing, "continuing_index"),
                (obligation, "obligation"),
                (matched, "matched_receipt"),
                (transfer, "transfer_target_index"),
                (indices, "target_indices"),
                (siblings, "siblings"),
                (missing_amount, "missing_amount"),
                (evidence_hash, "evidence_hash"),
                (attachment_ref, "attachment_ref"),
                (reference, "reference"),
                (document_id, "document_id"),
            ] {
                if present {
                    return Err(reject(field));
                }
            }
            let _ = (changeset, changeset_seq, changeset_hash);
        }
        "rebook" => {
            for (present, field) in [
                (vouchers, "vouchers"),
                (survivor, "survivor"),
                (drafts, "drafts"),
                (receipt, "receipt"),
                (continuing, "continuing_index"),
                (obligation, "obligation"),
                (matched, "matched_receipt"),
                (transfer, "transfer_target_index"),
                (indices, "target_indices"),
                (changeset, "changeset"),
                (changeset_seq, "changeset_seq"),
                (changeset_hash, "changeset_hash"),
                (evidence_hash, "evidence_hash"),
                (attachment_ref, "attachment_ref"),
                (reference, "reference"),
                (document_id, "document_id"),
            ] {
                if present {
                    return Err(reject(field));
                }
            }
            let _ = (voucher, draft, siblings, missing_amount);
        }
        "evidence" => {
            for (present, field) in [
                (vouchers, "vouchers"),
                (survivor, "survivor"),
                (draft, "draft"),
                (drafts, "drafts"),
                (receipt, "receipt"),
                (continuing, "continuing_index"),
                (obligation, "obligation"),
                (matched, "matched_receipt"),
                (transfer, "transfer_target_index"),
                (indices, "target_indices"),
                (changeset, "changeset"),
                (changeset_seq, "changeset_seq"),
                (changeset_hash, "changeset_hash"),
                (siblings, "siblings"),
                (missing_amount, "missing_amount"),
            ] {
                if present {
                    return Err(reject(field));
                }
            }
            let _ = (
                voucher,
                document_id,
                evidence_hash,
                attachment_ref,
                reference,
            );
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn parse_example(json: &str) -> Result<(), String> {
    let input: ChangeInput = serde_json::from_str(json).map_err(|error| error.to_string())?;
    validate_change_fields(&input).map_err(|error| error.message)
}

fn snapshot_ids_from_input(input: &ChangeInput) -> Vec<String> {
    let mut ids = Vec::new();
    if let Some(voucher) = &input.voucher {
        ids.push(voucher.id().as_str().to_string());
    }
    if let Some(vouchers) = &input.vouchers {
        ids.extend(vouchers.iter().map(|v| v.id().as_str().to_string()));
    }
    ids
}

fn view_summary(view: &JournalVoucherView) -> Value {
    serde_json::to_value(view).expect("journal voucher view serializes")
}

fn before_views_for(
    ledger: &Ledger,
    input: &ChangeInput,
    target_seq: Option<u64>,
) -> Result<Vec<JournalVoucherView>, CliError> {
    let mut out = Vec::new();
    match input.action.as_str() {
        "edit" | "split" | "void" | "evidence" | "rebook" => {
            for id in snapshot_ids_from_input(input) {
                let parsed = VoucherId::parse(&id)
                    .map_err(|e| CliError::user(e.error_code(), e.to_string()))?;
                if let Some(view) = ledger.journal_voucher(&parsed)? {
                    out.push(view);
                }
            }
        }
        "merge" => {
            for id in snapshot_ids_from_input(input) {
                let parsed = VoucherId::parse(&id)
                    .map_err(|e| CliError::user(e.error_code(), e.to_string()))?;
                if let Some(view) = ledger.journal_voucher(&parsed)? {
                    out.push(view);
                }
            }
        }
        "undo" => {
            let seq = require(target_seq, "changeset")?;
            let change = ledger.journal_changeset(seq)?;
            let mut slots = BTreeSet::new();
            for unit in &change.changes {
                if let Some(before) = &unit.before {
                    if let Some(slot) = &before.slot_id {
                        slots.insert(slot.clone());
                    }
                }
                if let Some(after) = &unit.after {
                    if let Some(slot) = &after.slot_id {
                        slots.insert(slot.clone());
                    }
                }
            }
            for slot in slots {
                let slot_id = aggountant_model::SlotId::parse(&slot)
                    .map_err(|e| CliError::user(e.error_code(), e.to_string()))?;
                let Some(view) = ledger.journal_slot(&slot_id)? else {
                    continue;
                };
                if let Some(entry) = view.current_entry_id {
                    let parsed = VoucherId::parse(&entry)
                        .map_err(|e| CliError::user(e.error_code(), e.to_string()))?;
                    if let Some(entry_view) = ledger.journal_voucher(&parsed)? {
                        if entry_view.state == "live" {
                            out.push(entry_view);
                        }
                    }
                }
            }
        }
        other => {
            return Err(CliError::user(
                "INVALID_CHANGE_REQUEST",
                format!("unknown voucher change action {other:?}; expected edit, split, merge, void, undo, rebook or evidence"),
            ));
        }
    }
    Ok(out)
}

fn dependencies_for_views(
    ledger: &Ledger,
    before: &[JournalVoucherView],
) -> Result<Vec<Value>, CliError> {
    let ids: BTreeSet<&str> = before.iter().map(|v| v.id.as_str()).collect();
    let open = ledger
        .list_journal_dependencies()?
        .into_iter()
        .filter(|dep| dep.state == "open" && ids.contains(dep.entry_id.as_str()))
        .map(|dep| serde_json::to_value(dep).expect("dependency serializes"))
        .collect();
    Ok(open)
}

fn change_meta(input: &ChangeInput, request_id: String) -> VoucherChangeMeta {
    VoucherChangeMeta {
        request_id,
        actor: VoucherChangeActor {
            kind: "cli".into(),
            id: input.actor.clone(),
        },
        principal: input.actor.clone(),
        reason: input.reason.clone(),
    }
}

fn dispositions(input: &ChangeInput) -> DependencyDisposition {
    DependencyDisposition {
        obligation: input.obligation.clone(),
        matched_receipt: input.matched_receipt.clone(),
        transfer_target_index: input.transfer_target_index,
        target_indices: input.target_indices.clone().unwrap_or_default(),
    }
}

fn draft_with_guard(
    ledger: &Ledger,
    target_id: &str,
    draft: VoucherDraft,
    what: &str,
) -> Result<VoucherDraft, CliError> {
    if let Some(old) = ledger.journal_voucher(
        &VoucherId::parse(target_id).map_err(|e| CliError::user(e.error_code(), e.to_string()))?,
    )? {
        if let VoucherEntryBodyView::Ordinary(body) = &old.body {
            if !body.vat_expansions().is_empty() && draft.vat_expansions().is_empty() {
                return Err(CliError::user(
                    "VAT_STRUCTURE",
                    format!(
                        "{what} draft drops the existing VAT-A treatment of voucher {}; copy \".draft\" from `voucher show --json` (keeping vat_expansion) or give \"receipt\" to state the treatment again",
                        old.number.map(|n| format!("#{n}")).unwrap_or_else(|| old.id.clone())
                    ),
                ));
            }
        }
    }
    Ok(draft)
}

fn execute_change(
    ledger: &Ledger,
    input: &ChangeInput,
    meta: VoucherChangeMeta,
    dry_run: bool,
    expected_state: Option<&JournalState>,
) -> Result<JournalChangeResult, CliError> {
    let deps = dispositions(input);
    let policy_set = PolicySet::default();
    match input.action.as_str() {
        "edit" => {
            let snapshot = require(input.voucher.clone(), "voucher")?;
            let draft = if let Some(receipt) = input.receipt.clone() {
                let mut receipt = receipt;
                if receipt
                    .natural_key
                    .as_deref()
                    .is_none_or(|key| key.trim().is_empty())
                {
                    receipt.natural_key = Some("change-preview".into());
                }
                prepare_structured_receipt(ledger, &receipt)?.draft
            } else {
                require(input.draft.clone(), "draft")?
            };
            let draft = draft_with_guard(ledger, snapshot.id().as_str(), draft, "edit")?;
            let req = EditVoucherRequest {
                change: meta,
                snapshot,
                draft,
                policy_set,
            };
            if dry_run {
                Ok(ledger.preview_edit_voucher(&req, &deps)?)
            } else {
                Ok(ledger.apply_journal_change_guarded(
                    JournalChangeRequest::Edit {
                        request: &req,
                        dependencies: &deps,
                    },
                    expected_state,
                )?)
            }
        }
        "split" => {
            let snapshot = require(input.voucher.clone(), "voucher")?;
            let drafts = require(input.drafts.clone(), "drafts")?;
            let drafts = drafts
                .into_iter()
                .map(|draft| draft_with_guard(ledger, snapshot.id().as_str(), draft, "split"))
                .collect::<Result<Vec<_>, _>>()?;
            let continuing_index = require(input.continuing_index, "continuing_index")?;
            let req = SplitVoucherRequest {
                change: meta,
                snapshot,
                drafts,
                continuing_index,
                policy_set,
            };
            if dry_run {
                Ok(ledger.preview_split_voucher(&req, &deps)?)
            } else {
                Ok(ledger.apply_journal_change_guarded(
                    JournalChangeRequest::Split {
                        request: &req,
                        dependencies: &deps,
                    },
                    expected_state,
                )?)
            }
        }
        "merge" => {
            let snapshots = require(input.vouchers.clone(), "vouchers")?;
            let survivor = require(input.survivor.clone(), "survivor")?;
            let draft = require(input.draft.clone(), "draft")?;
            for snapshot in &snapshots {
                draft_with_guard(
                    ledger,
                    snapshot.id().as_str(),
                    draft.clone(),
                    "merge",
                )?;
            }
            let req = MergeVoucherRequest {
                change: meta,
                snapshots,
                survivor_entry_id: survivor.id().clone(),
                draft,
                policy_set,
            };
            if dry_run {
                Ok(ledger.preview_merge_vouchers(&req, &deps)?)
            } else {
                Ok(ledger.apply_journal_change_guarded(
                    JournalChangeRequest::Merge {
                        request: &req,
                        dependencies: &deps,
                    },
                    expected_state,
                )?)
            }
        }
        "void" => {
            let snapshot = require(input.voucher.clone(), "voucher")?;
            let req = VoidVoucherRequest {
                change: meta,
                snapshot,
            };
            if dry_run {
                Ok(ledger.preview_void_voucher(&req, &deps)?)
            } else {
                Ok(ledger.apply_journal_change_guarded(
                    JournalChangeRequest::Void {
                        request: &req,
                        dependencies: &deps,
                    },
                    expected_state,
                )?)
            }
        }
        "undo" => {
            let seq = input
                .changeset
                .or(input.changeset_seq)
                .ok_or_else(|| {
                    CliError::user(
                        "INVALID_CHANGE_REQUEST",
                        "undo requires \"changeset\" (or \"changeset_seq\")",
                    )
                })?;
            let hash = match &input.changeset_hash {
                Some(hash) => hash.clone(),
                None => ledger.journal_changeset(seq)?.hash,
            };
            let req = aggountant_ledger::UndoChangesetRequest {
                change: meta,
                target_changeset_seq: seq,
                target_changeset_hash: hash,
            };
            if dry_run {
                Ok(ledger.preview_undo_changeset(&req)?)
            } else {
                Ok(ledger.apply_journal_change_guarded(
                    JournalChangeRequest::Undo { request: &req },
                    expected_state,
                )?)
            }
        }
        "rebook" => {
            let retired = require(input.voucher.clone(), "voucher")?;
            let siblings = input.siblings.clone().unwrap_or_default();
            let draft = require(input.draft.clone(), "draft")?;
            let draft = draft_with_guard(ledger, retired.id().as_str(), draft, "rebook")?;
            let missing_amount = require(input.missing_amount.clone(), "missing_amount")?;
            let req = RebookVoucherRequest {
                change: meta,
                retired,
                siblings,
                draft,
                missing_amount,
                policy_set,
            };
            if dry_run {
                Ok(ledger.preview_rebook_voucher(&req)?)
            } else {
                Ok(ledger.apply_journal_change_guarded(
                    JournalChangeRequest::Rebook { request: &req },
                    expected_state,
                )?)
            }
        }
        "evidence" => {
            let snapshot = require(input.voucher.clone(), "voucher")?;
            let view = ledger.journal_voucher(snapshot.id())?.ok_or_else(|| {
                CliError::user(
                    "VOUCHER_NOT_FOUND",
                    format!("no voucher exists with id {}", snapshot.id()),
                )
            })?;
            let document_id = match &input.document_id {
                Some(raw) => DocumentId::parse(raw)
                    .map_err(|e| CliError::user(e.error_code(), e.to_string()))?,
                None => DocumentId::parse(&view.document_id)
                    .map_err(|e| CliError::user(e.error_code(), e.to_string()))?,
            };
            let hash_text = input
                .evidence_hash
                .as_deref()
                .or(input.attachment_ref.as_deref())
                .ok_or_else(|| {
                    CliError::user(
                        "INVALID_CHANGE_REQUEST",
                        "evidence requires \"evidence_hash\" (or \"attachment_ref\")",
                    )
                })?;
            let evidence_hash = Hash::parse_hex(hash_text)
                .map_err(|e| CliError::user(e.error_code(), e.to_string()))?;
            let reference = require(input.reference.clone(), "reference")?;
            let req = AttachEvidenceRequest {
                change: meta,
                document_id,
                entry: snapshot,
                evidence_hash,
                reference,
            };
            if dry_run {
                Ok(ledger.preview_attach_evidence(&req)?)
            } else {
                Ok(ledger.apply_journal_change_guarded(
                    JournalChangeRequest::AttachEvidence { request: &req },
                    expected_state,
                )?)
            }
        }
        other => Err(CliError::user(
            "INVALID_CHANGE_REQUEST",
            format!("unknown voucher change action {other:?}; expected edit, split, merge, void, undo, rebook or evidence"),
        )),
    }
}

fn approval_hash(raw: &Value, state: &JournalState) -> Result<String, CliError> {
    let envelope = json!({
        "format_version": 1,
        "change": raw,
        "preview_state": state,
    });
    Ok(aggountant_ledger::journal_request_digest(&envelope)?)
}

pub(crate) fn account_names_for_views(ledger: &Ledger, views: &[Value]) -> Result<Value, CliError> {
    let mut wanted = BTreeSet::new();
    fn collect(view: &Value, wanted: &mut BTreeSet<String>) {
        if view.is_null() {
            return;
        }
        if let Some(postings) = view["body"]["body"]["postings"].as_array() {
            for posting in postings {
                if let Some(account) = posting["account"].as_str() {
                    wanted.insert(account.to_string());
                }
            }
        }
        if let Some(target) = view["reversal_of"].as_object() {
            let _ = target;
        }
    }
    for view in views {
        collect(view, &mut wanted);
        collect(&view["reversal_of"], &mut wanted);
        collect(&view["reversed_by"], &mut wanted);
    }
    let mut map = serde_json::Map::new();
    for account in ledger.chart_list(None)? {
        if wanted.contains(account.id.as_str()) {
            map.insert(account.id.as_str().to_string(), json!(account.name));
        }
    }
    Ok(Value::Object(map))
}

fn stated_dependencies(input: &ChangeInput) -> Value {
    let mut obj = serde_json::Map::new();
    if let Some(obligation) = &input.obligation {
        obj.insert(
            "obligation".into(),
            serde_json::to_value(obligation).expect("disposition serializes"),
        );
    }
    if let Some(receipt) = &input.matched_receipt {
        obj.insert(
            "matched_receipt".into(),
            serde_json::to_value(receipt).expect("disposition serializes"),
        );
    }
    if let Some(index) = input.transfer_target_index {
        obj.insert("transfer_target_index".into(), json!(index));
    }
    if let Some(indices) = &input.target_indices {
        obj.insert(
            "target_indices".into(),
            serde_json::to_value(indices).expect("indices serialize"),
        );
    }
    Value::Object(obj)
}

pub(crate) fn run_change(
    cli: &crate::Cli,
    dry_run: bool,
    approved_change_hash: Option<&str>,
) -> Result<Value, CliError> {
    let home = crate::existing_home(cli)?;
    let ledger = crate::open_ledger_at(&home)?;
    if !ledger.journal_enabled() {
        return Err(CliError::user(
            "TRIAL_HOME_REQUIRED",
            "TRIAL_HOME_REQUIRED: voucher change commands exist only on a trial home; create one with `aggountant init --trial`",
        ));
    }
    let text = crate::read_stdin_text()?;
    let raw: Value = serde_json::from_str(&text)
        .map_err(|e| CliError::user("INVALID_INPUT", format!("could not parse stdin JSON: {e}")))?;
    let input: ChangeInput = serde_json::from_value(raw.clone())
        .map_err(|e| CliError::user("INVALID_INPUT", format!("could not parse stdin JSON: {e}")))?;
    if input.reason.trim().is_empty() {
        return Err(CliError::user(
            "INVALID_CHANGE_REQUEST",
            "voucher change requires a non-blank \"reason\"",
        ));
    }
    validate_change_fields(&input)?;
    let input_digest = aggountant_ledger::journal_request_digest(&raw)?;
    if dry_run && approved_change_hash.is_some() {
        return Err(CliError::user(
            "INVALID_INPUT",
            "--dry-run and --approved-change-hash cannot be combined",
        ));
    }
    let request_id = input
        .request_id
        .clone()
        .filter(|id| !id.trim().is_empty())
        .unwrap_or_else(|| format!("voucher-change-{}", &input_digest[..32]));
    let target_seq = input.changeset.or(input.changeset_seq);
    let before = before_views_for(&ledger, &input, target_seq)?;
    let open_dependencies = dependencies_for_views(&ledger, &before)?;
    let meta = change_meta(&input, request_id.clone());

    if dry_run {
        let state = ledger.journal_state()?;
        let change_hash = approval_hash(&raw, &state)?;
        let preview = match execute_change(&ledger, &input, meta.clone(), true, None) {
            Ok(result) => result,
            Err(error) if error.code == "DEPENDENCY_STATEMENT_REQUIRED" => {
                let mut value = json!({
                    "schema_version": 1,
                    "dry_run": true,
                    "applicable": false,
                    "action": input.action,
                    "reason": input.reason,
                    "request_id": request_id,
                    "preview_state": state,
                    "before": before.iter().map(view_summary).collect::<Vec<_>>(),
                    "after": [],
                    "dependencies": {
                        "open": open_dependencies,
                        "stated": stated_dependencies(&input),
                    },
                    "blocker": {
                        "error_code": error.code,
                        "message": error.message,
                    },
                    "account_names": account_names_for_views(
                        &ledger,
                        &before.iter().map(view_summary).collect::<Vec<_>>(),
                    )?,
                });
                value["message"] = json!(
                    "dry run: the change needs a statement about an open obligation or matched receipt before it can apply; nothing was written"
                );
                return Ok(value);
            }
            Err(error) => return Err(error),
        };
        let (impact, after, retired, reversals) = if preview.replayed {
            let after: Vec<Value> = before.iter().map(view_summary).collect();
            (
                aggountant_ledger::JournalChangeImpact {
                    vat: Vec::new(),
                    months: Vec::new(),
                },
                after,
                Vec::new(),
                Vec::new(),
            )
        } else {
            let impact = ledger.journal_change_impact(&preview)?;
            let mut after: Vec<Value> = preview.created.iter().map(view_summary).collect();
            if input.action == "evidence" && after.is_empty() {
                after = before.iter().map(view_summary).collect();
            }
            (
                impact,
                after,
                preview.retired.iter().map(view_summary).collect(),
                preview.reversals.iter().map(view_summary).collect(),
            )
        };
        let mut value = json!({
            "schema_version": 1,
            "dry_run": true,
            "applicable": true,
            "action": input.action,
            "reason": input.reason,
            "change_hash": change_hash,
            "request_id": request_id,
            "preview_state": state,
            "replayed": preview.replayed,
            "changeset_seq": preview.replayed.then_some(preview.changeset_seq),
            "changeset_hash": (!preview.changeset_hash.is_empty()).then_some(preview.changeset_hash),
            "before": before.iter().map(view_summary).collect::<Vec<_>>(),
            "after": after,
            "retired": retired,
            "reversals": reversals,
            "dependencies": {
                "open": open_dependencies,
                "stated": stated_dependencies(&input),
            },
            "vat": impact.vat,
            "months": impact.months,
            "account_names": account_names_for_views(
                &ledger,
                &before
                    .iter()
                    .chain(preview.created.iter())
                    .chain(preview.retired.iter())
                    .map(view_summary)
                    .collect::<Vec<_>>(),
            )?,
        });
        value["message"] = json!(format!(
            "dry run: {} voucher {} — nothing written",
            input.action,
            describe_targets(&value["before"])
        ));
        return Ok(value);
    }

    let approved = approved_change_hash.ok_or_else(|| {
        CliError::user(
            "APPROVAL_REQUIRED",
            "voucher change requires --dry-run first, then --approved-change-hash from that preview; nothing was written",
        )
    })?;
    let recorded = ledger.journal_request_exists(&request_id)?;
    let applied = if recorded {
        execute_change(&ledger, &input, meta.clone(), false, None)?
    } else {
        let state = ledger.journal_state()?;
        let expected_hash = approval_hash(&raw, &state)?;
        if approved != expected_hash {
            // If the target itself is stale, keep its specific refusal naming
            // what is current; otherwise the approval itself is stale.
            return match execute_change(&ledger, &input, meta.clone(), true, None) {
                Err(error) => Err(error),
                Ok(_) => Err(CliError::user(
                    "CHANGE_PREPARATION_CHANGED",
                    format!(
                        "approved change hash {approved:?} does not match this input and the current books at changeset {} ({}); the input or books changed after the dry run — run --dry-run again and approve the new change_hash",
                        state.changeset_seq, state.changeset_head
                    ),
                )),
            };
        }
        execute_change(&ledger, &input, meta.clone(), false, Some(&state))?
    };
    let mut value = json!({
        "schema_version": 1,
        "dry_run": false,
        "action": input.action,
        "reason": input.reason,
        "change_hash": approved,
        "request_id": request_id,
        "replayed": applied.replayed,
        "changeset_seq": applied.changeset_seq,
        "changeset_hash": applied.changeset_hash,
        "entries": applied.entries.iter().map(view_summary).collect::<Vec<_>>(),
        "created": applied.created.iter().map(view_summary).collect::<Vec<_>>(),
        "retired": applied.retired.iter().map(view_summary).collect::<Vec<_>>(),
        "reversals": applied.reversals.iter().map(view_summary).collect::<Vec<_>>(),
        "account_names": account_names_for_views(
            &ledger,
            &before
                .iter()
                .chain(applied.created.iter())
                .chain(applied.retired.iter())
                .map(view_summary)
                .collect::<Vec<_>>(),
        )?,
    });
    value["message"] = json!(if input.action == "evidence" {
        format!(
            "{} evidence on voucher {} in changeset {} (replayed={})",
            if applied.replayed {
                "already attached"
            } else {
                "attached"
            },
            describe_targets(
                &serde_json::to_value(before.iter().map(view_summary).collect::<Vec<_>>())
                    .expect("before serializes")
            ),
            applied.changeset_seq,
            applied.replayed
        )
    } else {
        format!(
            "{} {} in changeset {}: retired {}, created {} (replayed={})",
            if applied.replayed {
                "already applied"
            } else {
                "applied"
            },
            input.action,
            applied.changeset_seq,
            describe_targets(
                &serde_json::to_value(applied.retired.iter().map(view_summary).collect::<Vec<_>>())
                    .expect("retired serializes")
            ),
            describe_targets(
                &serde_json::to_value(applied.created.iter().map(view_summary).collect::<Vec<_>>())
                    .expect("created serializes")
            ),
            applied.replayed
        )
    });
    Ok(value)
}

fn state_label(state: &str) -> &str {
    if state == "void" {
        "retired"
    } else {
        state
    }
}

fn describe_targets(views: &Value) -> String {
    let Some(items) = views.as_array() else {
        return "?".into();
    };
    if items.is_empty() {
        return "none".into();
    }
    items
        .iter()
        .map(|view| {
            let number = view["number"]
                .as_u64()
                .map(|n| format!("#{n}"))
                .unwrap_or_else(|| view["id"].as_str().unwrap_or("?").to_string());
            let state = state_label(view["state"].as_str().unwrap_or("?"));
            format!("{number} {state} v{}", view["version"])
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn postings_lines(view: &Value, account_names: Option<&Value>) -> Vec<String> {
    let body = &view["body"];
    if body["kind"].as_str() == Some("reversal") {
        let target = &body["body"]["target"];
        return vec![format!(
            "    reversal of {} version {}",
            body["body"]["target"]["id"]
                .as_str()
                .or_else(|| target.get("id").and_then(Value::as_str))
                .unwrap_or("?"),
            body["body"]["target"]["version"].as_u64().unwrap_or(0)
        )];
    }
    let ordinary = &body["body"];
    let mut lines = Vec::new();
    for posting in ordinary["postings"].as_array().into_iter().flatten() {
        let account = posting["account"].as_str().unwrap_or("?");
        let name = account_names
            .and_then(|names| names.get(account))
            .and_then(Value::as_str)
            .unwrap_or("");
        let side = posting["side"].as_str().unwrap_or("?");
        let amount = posting["amount"]["amount"].as_str().unwrap_or("?");
        let currency = posting["amount"]["currency"].as_str().unwrap_or("EUR");
        if name.is_empty() {
            lines.push(format!(
                "    {account:<6} {side:<6} {amount:>10} {currency}"
            ));
        } else {
            lines.push(format!(
                "    {account} {name:<34} {side:<6} {amount:>10} {currency}"
            ));
        }
    }
    lines
}

fn describe_view(view: &Value, account_names: Option<&Value>) -> Vec<String> {
    let number = view["number"]
        .as_u64()
        .map(|n| format!("#{n}"))
        .unwrap_or_else(|| view["id"].as_str().unwrap_or("?").to_string());
    let state = state_label(view["state"].as_str().unwrap_or("?"));
    let version = view["version"].as_u64().unwrap_or(0);
    let body = &view["body"]["body"];
    let posting_date = body["posting_date"].as_str().unwrap_or("?");
    let description = body["description"].as_str().unwrap_or("");
    let mut lines = vec![format!(
        "  {number} {state} v{version} ({posting_date}) {description}"
    )];
    lines.extend(postings_lines(view, account_names));
    lines
}

fn describe_entry_state(state: &Value) -> String {
    let number = state["number"]
        .as_u64()
        .map(|n| format!("#{n}"))
        .unwrap_or_else(|| state["id"].as_str().unwrap_or("?").to_string());
    format!(
        "{number} {} v{}",
        state_label(state["state"].as_str().unwrap_or("?")),
        state["version"].as_u64().unwrap_or(0)
    )
}

fn field_amounts(value: &Value) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for row in value.as_array().into_iter().flatten() {
        let code = row["code"].as_str().unwrap_or("?").to_string();
        let amount = row["amount"]["amount"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| row["amount"].as_str().unwrap_or("?").to_string());
        map.insert(code, amount);
    }
    map
}

pub(crate) fn change_human(value: &Value) -> String {
    if value["dry_run"].as_bool() == Some(true) {
        let applicable = value["applicable"].as_bool().unwrap_or(true);
        if !applicable {
            let mut out = format!(
                "dry run: {} voucher {} — needs a statement before it can change (nothing written)",
                value["action"].as_str().unwrap_or("?"),
                describe_targets(&value["before"])
            );
            for dep in value["dependencies"]["open"]
                .as_array()
                .into_iter()
                .flatten()
            {
                out.push_str(&format!(
                    "\n  {}: {}",
                    dep["kind"].as_str().unwrap_or("?").to_lowercase(),
                    dep["reference"].as_str().unwrap_or("?")
                ));
            }
            if let Some(message) = value["blocker"]["message"].as_str() {
                let message = message
                    .strip_prefix("DEPENDENCY_STATEMENT_REQUIRED: ")
                    .or_else(|| message.strip_prefix("DEPENDENCY_PROTECTED: "))
                    .unwrap_or(message);
                out.push_str(&format!("\n  {message}"));
            }
            out.push_str("\napply: not ready — nothing was written");
            return out;
        }
        let names = value.get("account_names");
        let mut out = format!(
            "dry run: {} voucher {} — nothing written",
            value["action"].as_str().unwrap_or("?"),
            describe_targets(&value["before"])
        );
        if value["replayed"].as_bool() == Some(true) {
            out = format!(
                "dry run: {} voucher {} was already applied in changeset {} — nothing would change",
                value["action"].as_str().unwrap_or("?"),
                describe_targets(&value["before"]),
                value["changeset_seq"]
            );
        }
        if let Some(hash) = value["change_hash"].as_str() {
            out.push_str(&format!("\nchange_hash {hash}"));
        }
        out.push_str("\nbefore:");
        let before = value["before"].as_array().cloned().unwrap_or_default();
        if before.is_empty() {
            out.push_str("\n  (no live entry)");
        }
        for view in &before {
            out.push_str(&format!("\n{}", describe_view(view, names).join("\n")));
        }
        out.push_str("\nafter:");
        let after = value["after"].as_array().cloned().unwrap_or_default();
        if after.is_empty() {
            let retired = describe_targets(&value["retired"]);
            if retired == "none" {
                out.push_str("\n  (none)");
            } else {
                out.push_str(&format!("\n  (none; {retired} retired)"));
            }
        }
        for view in &after {
            out.push_str(&format!("\n{}", describe_view(view, names).join("\n")));
        }
        if value["replayed"].as_bool() == Some(true) {
            out.push_str("\nVAT and month result: unchanged (the request was already applied)");
        }
        for vat in value["vat"].as_array().into_iter().flatten() {
            let period = vat["period"].as_str().unwrap_or("?");
            if vat["changed"].as_bool() == Some(true) {
                let b = &vat["before"];
                let a = &vat["after"];
                let mut changes = Vec::new();
                for (label, key) in [
                    ("sales", "sales_vat"),
                    ("purchase", "purchase_vat"),
                    ("net", "net_vat"),
                ] {
                    let before_value = b[key].as_str().unwrap_or("?");
                    let after_value = a[key].as_str().unwrap_or("?");
                    if before_value != after_value {
                        changes.push(format!("{label} {before_value} -> {after_value}"));
                    }
                }
                if changes.is_empty() {
                    changes.push(format!(
                        "sales {}, purchase {}, net {}",
                        a["sales_vat"].as_str().unwrap_or("?"),
                        a["purchase_vat"].as_str().unwrap_or("?"),
                        a["net_vat"].as_str().unwrap_or("?")
                    ));
                }
                out.push_str(&format!("\nVAT return {period}: {}", changes.join(", ")));
                let before_fields = field_amounts(&b["return_fields"]);
                let after_fields = field_amounts(&a["return_fields"]);
                let codes: BTreeSet<&String> =
                    before_fields.keys().chain(after_fields.keys()).collect();
                for code in codes {
                    let left = before_fields
                        .get(code)
                        .map(String::as_str)
                        .unwrap_or("0.00");
                    let right = after_fields.get(code).map(String::as_str).unwrap_or("0.00");
                    if left != right {
                        out.push_str(&format!("\n  field {code} {left} -> {right}"));
                    }
                }
            } else {
                out.push_str(&format!(
                    "\nVAT return {period}: unchanged (sales {}, purchase {}, net {})",
                    vat["before"]["sales_vat"].as_str().unwrap_or("?"),
                    vat["before"]["purchase_vat"].as_str().unwrap_or("?"),
                    vat["before"]["net_vat"].as_str().unwrap_or("?")
                ));
            }
        }
        for month in value["months"].as_array().into_iter().flatten() {
            let period = month["period"].as_str().unwrap_or("?");
            if month["changed"].as_bool() == Some(true) {
                out.push_str(&format!(
                    "\nresult of month {period}: {} -> {}",
                    month["before_result"].as_str().unwrap_or("?"),
                    month["after_result"].as_str().unwrap_or("?")
                ));
            } else {
                out.push_str(&format!(
                    "\nresult of month {period}: unchanged ({})",
                    month["before_result"].as_str().unwrap_or("?")
                ));
            }
        }
        let open_deps = value["dependencies"]["open"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let stated = &value["dependencies"]["stated"];
        if open_deps.is_empty() && stated.as_object().is_none_or(|o| o.is_empty()) {
            out.push_str("\ndependencies: none");
        } else {
            out.push_str("\ndependencies:");
            for dep in &open_deps {
                out.push_str(&format!(
                    "\n  {}: {} ({}, {})",
                    dep["kind"].as_str().unwrap_or("?").to_lowercase(),
                    dep["reference"].as_str().unwrap_or("?"),
                    dep["dep_id"].as_str().unwrap_or("?"),
                    dep["state"].as_str().unwrap_or("?")
                ));
            }
            if let Some(object) = stated.as_object() {
                for (key, value) in object {
                    out.push_str(&format!("\n  stated {key}: {value}"));
                }
            }
        }
        if let Some(hash) = value["change_hash"].as_str() {
            if value["replayed"].as_bool() != Some(true) {
                out.push_str(&format!(
                    "\napply with: aggountant voucher change --approved-change-hash {hash} < change.json"
                ));
            }
        }
        out
    } else {
        let mut out = value["message"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| {
                format!(
                    "applied {} in changeset {}",
                    value["action"].as_str().unwrap_or("?"),
                    value["changeset_seq"]
                )
            });
        if let Some(hash) = value["change_hash"].as_str() {
            out.push_str(&format!(
                "\nchange_hash {hash} (replayed={})",
                value["replayed"]
            ));
        }
        out
    }
}

pub(crate) fn show_human(value: &Value) -> String {
    if value.get("selector").is_none() {
        return format!(
            "voucher #{} hash {}",
            value["number"], value["voucher_hash"]
        );
    }
    let selector = value["selector"].as_str().unwrap_or("?");
    let names = value.get("account_names");
    let entry = value.get("entry").filter(|v| !v.is_null());
    let last_entry = value.get("last_entry").filter(|v| !v.is_null());
    let slot = &value["slot"];
    let number = entry
        .and_then(|e| e["number"].as_u64())
        .or_else(|| last_entry.and_then(|e| e["number"].as_u64()))
        .or_else(|| slot["number"].as_u64());
    let mut out = match entry.or(last_entry) {
        None => format!(
            "voucher{} — retired (no current live entry)",
            number.map(|n| format!(" #{n}")).unwrap_or_default()
        ),
        Some(view) => {
            let lines = describe_view(view, names);
            let mut text = format!("voucher {}", lines[0].trim_start());
            if entry.is_none() {
                text.push_str(" (retired; no current live entry)");
            }
            for line in lines.into_iter().skip(1) {
                text.push('\n');
                text.push_str(&line);
            }
            text
        }
    };
    let shown_entry = entry.or(last_entry);
    if let Some(entry) = shown_entry {
        if let (Some(reason), Some(time)) = (
            entry["retired_reason"].as_str(),
            entry["retired_time"].as_str(),
        ) {
            out.push_str(&format!("\nretired {time}: {reason}"));
        }
    }
    if let Some(reversal) = value.get("reversal_of").filter(|v| !v.is_null()) {
        out.push_str(&format!(
            "\nreversal of {}",
            describe_targets(&json!([reversal]))
        ));
    }
    if let Some(reversal) = value.get("reversed_by").filter(|v| !v.is_null()) {
        out.push_str(&format!(
            "\nreversed by {}",
            describe_targets(&json!([reversal]))
        ));
    }
    if let Some(document) = value.get("document").filter(|v| !v.is_null()) {
        let live = document["live_entries"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if live.is_empty() {
            out.push_str("\ndocument live entries: none");
        } else {
            out.push_str(&format!(
                "\ndocument live entries: {}",
                describe_targets(&Value::Array(live))
            ));
        }
        let all = document["all_entries"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if all.len() > 1
            || all
                .iter()
                .any(|entry| entry["state"].as_str() != Some("live"))
        {
            out.push_str("\ndocument entries:");
            for entry in &all {
                out.push_str(&format!("\n  {}", describe_entry_state(entry)));
                if let Some(reason) = entry["retired_reason"].as_str() {
                    out.push_str(&format!(" — {reason}"));
                }
            }
        }
        let evidence = document["evidence"].as_array().cloned().unwrap_or_default();
        if !evidence.is_empty() {
            out.push_str(&format!("\nevidence: {} attachment(s)", evidence.len()));
        }
    }
    if selector.starts_with("v-") || selector.starts_with("legacy-") {
        if let Some(entry) = entry {
            out.push_str(&format!(
                "\nsnapshot id {} version {} content_hash {}",
                entry["id"].as_str().unwrap_or("?"),
                entry["version"],
                entry["content_hash"].as_str().unwrap_or("?")
            ));
        }
    }
    if value["history"].as_array().is_some_and(|h| h.len() > 1) {
        out.push_str(&format!(
            "\nhistory steps: {} (see `voucher history {selector}`)",
            value["history"].as_array().map_or(0, Vec::len)
        ));
    }
    out
}

pub(crate) fn history_human(value: &Value) -> String {
    let selector = value["selector"].as_str().unwrap_or("?");
    let mut out = format!("voucher {selector} history");
    if let Some(entry) = value.get("entry").filter(|v| !v.is_null()) {
        out = format!(
            "voucher {} history",
            entry["number"]
                .as_u64()
                .map(|n| format!("#{n}"))
                .unwrap_or_else(|| selector.to_string())
        );
    }
    let events = value["events"].as_array().cloned().unwrap_or_default();
    if events.is_empty() {
        out.push_str("\n(no history)");
    }
    let mut last_cs: Option<u64> = None;
    for event in &events {
        let cs = event["changeset_seq"].as_u64().unwrap_or(0);
        if last_cs != Some(cs) {
            last_cs = Some(cs);
            out.push_str(&format!(
                "\nchangeset {cs}  {}  {} {}  \"{}\"",
                event["time"].as_str().unwrap_or("?"),
                event["actor_kind"].as_str().unwrap_or("?"),
                event["actor_id"].as_str().unwrap_or("?"),
                event["reason"].as_str().unwrap_or("")
            ));
        }
        let before = event.get("before").filter(|v| !v.is_null());
        let after = event.get("after").filter(|v| !v.is_null());
        let label = match (before, after) {
            (Some(b), Some(a)) => {
                format!("{} -> {}", describe_entry_state(b), describe_entry_state(a))
            }
            (None, Some(a)) => describe_entry_state(a),
            (Some(b), None) => format!("{} -> (none)", describe_entry_state(b)),
            (None, None) => String::new(),
        };
        out.push_str(&format!(
            "\n  {} {}",
            event["kind"].as_str().unwrap_or("?"),
            label
        ));
    }
    out
}

pub(crate) fn changes_list_human(value: &Value) -> String {
    let changes = value["changes"].as_array().cloned().unwrap_or_default();
    let mut out = format!("changes: {}", changes.len());
    for change in &changes {
        let targets = describe_targets(
            &change["changes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|unit| unit["after"].as_object().map(|_| unit["after"].clone()))
                .collect::<Vec<_>>()
                .into(),
        );
        out.push_str(&format!(
            "\nchangeset {}  {}  {} {}  \"{}\"  {}  {}",
            change["seq"],
            change["time"].as_str().unwrap_or("?"),
            change["actor_kind"].as_str().unwrap_or("?"),
            change["actor_id"].as_str().unwrap_or("?"),
            change["reason"].as_str().unwrap_or(""),
            change["kind"].as_str().unwrap_or("?"),
            targets
        ));
    }
    out
}

pub(crate) fn changeset_human(value: &Value) -> String {
    let mut out = format!(
        "changeset {}  {}  {}  {}\nrequest {}  actor {} {}  {}\nreason: {}",
        value["seq"],
        value["hash"].as_str().unwrap_or("?"),
        value["kind"].as_str().unwrap_or("?"),
        value["time"].as_str().unwrap_or("?"),
        value["request_id"].as_str().unwrap_or("?"),
        value["actor_kind"].as_str().unwrap_or("?"),
        value["actor_id"].as_str().unwrap_or("?"),
        value["principal"].as_str().unwrap_or("?"),
        value["reason"].as_str().unwrap_or("")
    );
    for unit in value["changes"].as_array().into_iter().flatten() {
        let before = unit.get("before").filter(|v| !v.is_null());
        let after = unit.get("after").filter(|v| !v.is_null());
        match (before, after) {
            (Some(b), Some(a)) => out.push_str(&format!(
                "\n  {} -> {}",
                describe_entry_state(b),
                describe_entry_state(a)
            )),
            (None, Some(a)) => out.push_str(&format!("\n  created {}", describe_entry_state(a))),
            (Some(b), None) => out.push_str(&format!("\n  retired {}", describe_entry_state(b))),
            (None, None) => {}
        }
    }
    if let Some(ops) = value["ops"].as_array() {
        out.push_str(&format!("\noperations: {}", ops.len()));
        for op in ops {
            out.push_str(&format!(
                "\n  {}. {} {}",
                op["index"],
                op["kind"].as_str().unwrap_or("?"),
                op["id"].as_str().unwrap_or("")
            ));
        }
    }
    out
}

pub(crate) fn numbers_human(value: &Value) -> String {
    let numbers = value["numbers"].as_array().cloned().unwrap_or_default();
    let mut rows = vec!["number  state    voucher".to_string()];
    for entry in &numbers {
        let number = entry["number"].as_u64().unwrap_or(0);
        let state = if entry["live"].as_bool() == Some(true) {
            "live"
        } else {
            "retired"
        };
        let voucher = match entry.get("voucher").filter(|v| !v.is_null()) {
            Some(v) => format!(
                "#{} {}",
                v["number"].as_u64().unwrap_or(number),
                v["description"].as_str().unwrap_or("")
            )
            .trim_end()
            .to_string(),
            None => "(no current live entry)".to_string(),
        };
        let mut line = format!("{number:<7} {state:<8} {voucher}");
        if state == "retired" {
            for event in entry["history"].as_array().into_iter().flatten() {
                if event["kind"].as_str() == Some("voucher.retire")
                    || event["kind"].as_str() == Some("rebook.claimed")
                {
                    if let Some(reason) = event["reason"].as_str() {
                        line.push_str(&format!(
                            "\n        {}: {reason}",
                            event["kind"].as_str().unwrap_or("?")
                        ));
                    }
                    if let Some(replaced) = event["replaced_by_numbers"].as_array() {
                        if !replaced.is_empty() {
                            let list: Vec<String> = replaced
                                .iter()
                                .filter_map(Value::as_u64)
                                .map(|n| format!("#{n}"))
                                .collect();
                            if !list.is_empty() {
                                line.push_str(&format!(" (replaced by {})", list.join(", ")));
                            }
                        }
                    }
                }
            }
        }
        rows.push(line);
    }
    rows.join("\n")
}
