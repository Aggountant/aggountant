//! Slot reservations and citation/manual locks at posting, and close locks at
//! the posting-period `Closing → Sealed` transition (R4a).
//!
//! Numbers are reserved when an entry is posted (in the core writer). A close
//! only locks the tenures of its live membership; it never allocates, renumbers
//! or unlocks. The independent replay of tenures lives in
//! `journal_numbering_verifier.rs`.

use rusqlite::{params, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use aggountant_model::{Date, Hash, Instant, PeriodId, VoucherId};

use crate::error::LedgerError;
use crate::period::{PeriodState, PeriodView};
use crate::store::sqlite_fiscal::{
    read_period_row, transition_period_in_tx, PeriodTransitionOutcome, SqliteFiscalStore,
};
use crate::store::{PeriodRow, TransitionRequest};
use crate::store::voucher_journal::{
    canonical_json, changeset_hash, changeset_head, crash_at, header_request_digest,
    insert_changeset_row, insert_op_row, log_head, op_digest, pending_checkpoint_from_conn,
    promote_checkpoint, publish_checkpoint, read_changeset_by_request_id, read_content_opt,
    read_v2_body, record_rejection_in_tx, recover_checkpoint, rejection_head, validate_meta,
    JournalLock, NumberTenure, Reject, SlotRow, StoredChangeset, VoucherChangeActor,
    VoucherChangeMeta,
};

const FORMAT_VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeriodCloseMember {
    pub slot_id: String,
    pub entry_id: String,
    pub version: u64,
    pub content_hash: String,
    pub number: u64,
    pub tenure: NumberTenure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeriodCloseApproval {
    pub period: String,
    pub expected_state: String,
    pub expected_owner_run_id: String,
    pub expected_head_seq: u64,
    pub expected_head_hash: String,
    pub members: Vec<PeriodCloseMember>,
    pub close_inputs_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PeriodClosePreviewMember {
    pub slot_id: String,
    pub entry_id: String,
    pub version: u64,
    pub content_hash: String,
    pub number: u64,
    pub tenure: NumberTenure,
    pub posting_date: String,
    pub locked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PeriodClosePreview {
    pub period: String,
    pub state: PeriodState,
    pub snapshot_head: String,
    pub members: Vec<PeriodClosePreviewMember>,
    pub newly_locked: Vec<String>,
    pub approval: PeriodCloseApproval,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NumberLock {
    pub slot_id: String,
    pub entry_id: String,
    pub number: u64,
    pub tenure: NumberTenure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalPeriodChangeResult {
    pub changeset_seq: u64,
    pub changeset_hash: String,
    pub request_id: String,
    pub replayed: bool,
    pub period: PeriodView,
    pub locks: Vec<NumberLock>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalNumberEvent {
    pub changeset_seq: u64,
    pub op_index: u64,
    pub kind: String,
    pub slot_id: String,
    pub number: Option<u64>,
    pub tenure: Option<NumberTenure>,
    pub entry_id: Option<String>,
    pub reason: Option<String>,
    pub lock_kind: Option<String>,
    pub reference: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalNumberSeriesEntry {
    pub number: u64,
    pub holder_slot_id: Option<String>,
    pub current_entry_id: Option<String>,
    pub locked: bool,
    pub history: Vec<JournalNumberEvent>,
}

#[derive(Debug, Clone)]
struct LiveMember {
    slot_id: String,
    entry_id: String,
    version: u64,
    content_hash: Hash,
    number: u64,
    tenure: NumberTenure,
    posting_date: Date,
    created_cs: u64,
    created_idx: u64,
    locked: bool,
    slot: SlotRow,
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn load_period_members(
    conn: &Connection,
    period: &PeriodId,
) -> Result<Vec<LiveMember>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT s.slot_id, s.document_id, s.origin_cs, s.current_entry_id, s.number,
                s.tenure_cs, s.tenure_idx, s.locked, s.lock_kind, s.lock_ref, s.lock_cs,
                s.lock_idx, r.version, r.created_cs, r.created_idx, r.content_seq
         FROM voucher_slot s
         JOIN voucher_registry r ON r.id = s.current_entry_id
         WHERE s.current_entry_id IS NOT NULL AND r.state = 'live'
         ORDER BY s.slot_id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                SlotRow {
                    slot_id: r.get(0)?,
                    document_id: r.get(1)?,
                    origin_cs: r.get::<_, i64>(2)? as u64,
                    current_entry_id: r.get(3)?,
                    number: r.get::<_, Option<i64>>(4)?.map(|v| v as u64),
                    tenure_cs: r.get::<_, Option<i64>>(5)?.map(|v| v as u64),
                    tenure_idx: r.get::<_, Option<i64>>(6)?.map(|v| v as u64),
                    locked: r.get::<_, i64>(7)? != 0,
                    lock_kind: r.get(8)?,
                    lock_ref: r.get(9)?,
                    lock_cs: r.get::<_, Option<i64>>(10)?.map(|v| v as u64),
                    lock_idx: r.get::<_, Option<i64>>(11)?.map(|v| v as u64),
                },
                r.get::<_, i64>(12)? as u64,
                r.get::<_, i64>(13)? as u64,
                r.get::<_, i64>(14)? as u64,
                r.get::<_, i64>(15)? as u64,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut members = Vec::new();
    for (slot, version, created_cs, created_idx, content_seq) in rows {
        let content = read_content_opt(conn, content_seq)?.ok_or_else(|| {
            LedgerError::Store(format!(
                "registry entry of slot {} points at missing content {content_seq}",
                slot.slot_id
            ))
        })?;
        let body = read_v2_body(&content)?;
        if !period.contains(body.posting_date()) {
            continue;
        }
        let entry_id = slot.current_entry_id.clone().ok_or_else(|| {
            LedgerError::HashChainBroken(format!("slot {} has no current entry", slot.slot_id))
        })?;
        let number = slot.number.ok_or_else(|| {
            LedgerError::HashChainBroken(format!(
                "live slot {} has no reserved number",
                slot.slot_id
            ))
        })?;
        let tenure = slot.tenure().ok_or_else(|| {
            LedgerError::HashChainBroken(format!("slot {} has no tenure", slot.slot_id))
        })?;
        members.push(LiveMember {
            slot_id: slot.slot_id.clone(),
            entry_id,
            version,
            content_hash: content.hash,
            number,
            tenure,
            posting_date: body.posting_date(),
            created_cs,
            created_idx,
            locked: slot.locked,
            slot,
        });
    }
    members.sort_by_key(|m| {
        (
            m.posting_date,
            m.created_cs,
            m.created_idx,
            m.entry_id.clone(),
        )
    });
    Ok(members)
}

fn approval_from_members(
    period: &str,
    row: &PeriodRow,
    members: &[LiveMember],
    close_inputs_hash: Option<String>,
) -> PeriodCloseApproval {
    PeriodCloseApproval {
        period: period.to_string(),
        expected_state: row.state.as_str().to_string(),
        expected_owner_run_id: row.owning_run_id.clone().unwrap_or_default(),
        expected_head_seq: row.head_seq,
        expected_head_hash: row.head_hash.to_hex(),
        members: members
            .iter()
            .map(|m| PeriodCloseMember {
                slot_id: m.slot_id.clone(),
                entry_id: m.entry_id.clone(),
                version: m.version,
                content_hash: m.content_hash.to_hex(),
                number: m.number,
                tenure: m.tenure.clone(),
            })
            .collect(),
        close_inputs_hash,
    }
}

fn period_view(row: &PeriodRow) -> PeriodView {
    PeriodView {
        period: row.period_id.clone(),
        state: row.state,
        owning_run_id: row.owning_run_id.clone(),
        vat_filed: row.vat_filed,
        head_transition_seq: row.head_seq,
        head_transition_hash: row.head_hash.to_hex(),
    }
}

fn period_row_from_view(view: &PeriodView) -> Result<PeriodRow, LedgerError> {
    Ok(PeriodRow {
        period_id: view.period.clone(),
        state: view.state,
        owning_run_id: view.owning_run_id.clone(),
        vat_filed: view.vat_filed,
        head_seq: view.head_transition_seq,
        head_hash: Hash::parse_hex(&view.head_transition_hash)?,
    })
}

pub(crate) fn period_close_preview(
    store: &SqliteFiscalStore,
    period: &PeriodId,
) -> Result<PeriodClosePreview, LedgerError> {
    if !store.is_journal() {
        return Err(LedgerError::JournalNotEnabled(
            "period close previews exist only on the gated editable-voucher journal store".into(),
        ));
    }
    let mut guard = store.conn.lock().unwrap();
    let tx = guard.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let (_, snapshot_hash) = changeset_head(&tx)?;
    let members = load_period_members(&tx, period)?;
    let row = read_period_row(&tx, &period.to_string())?;
    let rows = members
        .iter()
        .map(|m| PeriodClosePreviewMember {
            slot_id: m.slot_id.clone(),
            entry_id: m.entry_id.clone(),
            version: m.version,
            content_hash: m.content_hash.to_hex(),
            number: m.number,
            tenure: m.tenure.clone(),
            posting_date: m.posting_date.to_string(),
            locked: m.locked,
        })
        .collect();
    let newly_locked = members
        .iter()
        .filter(|m| !m.locked)
        .map(|m| m.slot_id.clone())
        .collect();
    let approval = approval_from_members(&period.to_string(), &row, &members, None);
    tx.commit()?;
    Ok(PeriodClosePreview {
        period: period.to_string(),
        state: row.state,
        snapshot_head: snapshot_hash.to_hex(),
        members: rows,
        newly_locked,
        approval,
    })
}

pub(crate) fn period_close_approval(
    store: &SqliteFiscalStore,
    period: &PeriodId,
) -> Result<PeriodCloseApproval, LedgerError> {
    if !store.is_journal() {
        return Err(LedgerError::JournalNotEnabled(
            "period close approvals exist only on the gated editable-voucher journal store".into(),
        ));
    }
    let mut guard = store.conn.lock().unwrap();
    let tx = guard.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let members = load_period_members(&tx, period)?;
    let row = read_period_row(&tx, &period.to_string())?;
    tx.commit()?;
    Ok(approval_from_members(
        &period.to_string(),
        &row,
        &members,
        None,
    ))
}

// ---------------------------------------------------------------------------
// Period transition writer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub(crate) enum ApprovalMode<'a> {
    None,
    Given(&'a PeriodCloseApproval),
}

pub(crate) struct PeriodChangeRequest<'a> {
    pub(crate) change: &'a VoucherChangeMeta,
    pub(crate) req: &'a TransitionRequest,
    pub(crate) approval: ApprovalMode<'a>,
}

fn period_intent_value(request: &PeriodChangeRequest<'_>) -> Result<Value, LedgerError> {
    let change = request.change;
    let req = request.req;
    let approval = match request.approval {
        ApprovalMode::None => Value::Null,
        ApprovalMode::Given(approval) => json!({
            "mode": "given",
            "approval": serde_json::to_value(approval)
                .map_err(|error| LedgerError::Store(error.to_string()))?,
        }),
    };
    Ok(json!({
        "format_version": FORMAT_VERSION,
        "kind": "period.transition",
        "actor_kind": change.actor.kind,
        "actor_id": change.actor.id,
        "principal": change.principal,
        "reason": change.reason,
        "period": req.period_id,
        "run_id": req.run_id,
        "from": req.from.as_str(),
        "to": req.to.as_str(),
        "match_owner": req.match_owner,
        "require_unfiled": req.require_unfiled,
        "set_filed": req.set_filed,
        "replaces_filings": req.replaces_filings,
        "sent_hash": req.sent_hash,
        "receipt_unique_identifier": req.receipt_unique_identifier,
        "receipt_accepted_timestamp": req.receipt_accepted_timestamp,
        "manual_channel": req.manual_channel,
        "manual_evidence_ref": req.manual_evidence_ref,
        "remote_status_evidence_ref": req.remote_status_evidence_ref,
        "transition_actor": req.actor,
        "approval": approval,
    }))
}

enum BuildFailure {
    Domain(Reject),
    Rollback(LedgerError),
}

struct BuiltPeriod {
    result: JournalPeriodChangeResult,
}

fn build_period_change(
    tx: &Connection,
    request: &PeriodChangeRequest<'_>,
    cs_seq: u64,
    intent_digest: &str,
    prev_cs_hash: &Hash,
) -> Result<BuiltPeriod, BuildFailure> {
    let meta = request.change;
    let req = request.req;
    let target = format!("fiscal:period:{}", req.period_id);
    let domain = |error: LedgerError| {
        BuildFailure::Domain(Reject {
            error,
            target: target.clone(),
        })
    };
    let storage = |error: LedgerError| BuildFailure::Rollback(error);

    let requested = PeriodId::parse(&req.period_id).map_err(|error| {
        BuildFailure::Domain(Reject {
            error: LedgerError::PeriodTransitionConflict(format!(
                "invalid requested period_id {:?}: {error}",
                req.period_id
            )),
            target: target.clone(),
        })
    })?;
    let is_seal = req.from == PeriodState::Closing && req.to == PeriodState::Sealed;

    let pre_period_head = log_head(tx, "period_transition").map_err(storage)?;

    let mut close_inputs_hash: Option<String> = None;
    let mut planned_locks: Vec<LiveMember> = Vec::new();

    if is_seal {
        let members = load_period_members(tx, &requested).map_err(storage)?;
        let current_period = read_period_row(tx, &req.period_id).map_err(storage)?;
        let approval = match request.approval {
            ApprovalMode::Given(given) => {
                let expected = approval_from_members(
                    &req.period_id,
                    &current_period,
                    &members,
                    given.close_inputs_hash.clone(),
                );
                let mut comparable = given.clone();
                comparable.close_inputs_hash = expected.close_inputs_hash.clone();
                if comparable != expected {
                    return Err(domain(LedgerError::NumberAssignmentConflict(
                        "period close approval is stale: period, predecessor or ordered live \
                         membership changed; refresh the preview and approve again"
                            .into(),
                    )));
                }
                expected
            }
            ApprovalMode::None => {
                return Err(domain(LedgerError::NumberAssignmentConflict(
                    "a Closing→Sealed transition requires a close approval".into(),
                )));
            }
        };
        if approval
            .close_inputs_hash
            .as_deref()
            .is_some_and(|value| value.trim().is_empty())
        {
            return Err(domain(LedgerError::InvalidChangeRequest(
                "close_inputs_hash must be non-blank when supplied".into(),
            )));
        }
        close_inputs_hash = approval.close_inputs_hash.clone();
        // The newly locked subset is calculated in the transaction; a citation
        // lock that intervened does not change the approval, it only removes
        // that slot from the subset that this transaction locks.
        planned_locks = members.into_iter().filter(|m| !m.locked).collect();
    }

    let applied = match transition_period_in_tx(tx, req) {
        Ok(PeriodTransitionOutcome::Applied(applied)) => applied,
        Ok(PeriodTransitionOutcome::Refused { error, target }) => {
            return Err(BuildFailure::Domain(Reject { error, target }));
        }
        Err(error) => return Err(storage(error)),
    };

    let newly_locked_json: Vec<Value> = planned_locks
        .iter()
        .map(|m| {
            json!({
                "slot_id": m.slot_id,
                "entry_id": m.entry_id,
                "version": m.version,
                "content_hash": m.content_hash.to_hex(),
                "number": m.number,
                "tenure_cs": m.tenure.reserve_cs,
                "tenure_idx": m.tenure.reserve_idx,
            })
        })
        .collect();
    let close_inputs_value = match &close_inputs_hash {
        Some(value) => json!(value),
        None => Value::Null,
    };

    let transition_payload = json!({
        "format_version": FORMAT_VERSION,
        "period": req.period_id,
        "period_seq": applied.row.head_seq,
        "prev_hash": applied.prev_hash.to_hex(),
        "hash": applied.hash.to_hex(),
        "log_seq": applied.transition_seq,
        "from": req.from.as_str(),
        "to": req.to.as_str(),
        "run_id": req.run_id,
        "sent_hash": req.sent_hash,
        "receipt_unique_identifier": req.receipt_unique_identifier,
        "receipt_accepted_timestamp": req.receipt_accepted_timestamp,
        "manual_channel": req.manual_channel,
        "manual_evidence_ref": req.manual_evidence_ref,
        "remote_status_evidence_ref": req.remote_status_evidence_ref,
        "actor": req.actor,
        "ts": applied.ts,
        "close_inputs_hash": close_inputs_value,
        "newly_locked": newly_locked_json,
        "after_period": {
            "period_id": applied.row.period_id,
            "state": applied.row.state.as_str(),
            "owning_run_id": applied.row.owning_run_id,
            "vat_filed": applied.row.vat_filed,
            "head_seq": applied.row.head_seq,
            "head_hash": applied.row.head_hash.to_hex(),
        },
    });

    let mut ops: Vec<(String, Option<String>, Vec<u8>, Hash)> = Vec::new();
    let transition_bytes = canonical_json(&transition_payload).map_err(storage)?;
    let transition_digest = op_digest("period.transition", None, &transition_bytes);
    insert_op_row(tx, cs_seq, 0, "period.transition", None, &transition_bytes).map_err(storage)?;
    ops.push((
        "period.transition".to_string(),
        None,
        transition_bytes,
        transition_digest,
    ));

    let mut lock_results = Vec::with_capacity(planned_locks.len());
    for (i, member) in planned_locks.iter().enumerate() {
        let op_idx = (i as u64) + 1;
        let mut after = member.slot.clone();
        after.locked = true;
        after.lock_kind = Some("close".into());
        after.lock_ref = Some(req.period_id.clone());
        after.lock_cs = Some(cs_seq);
        after.lock_idx = Some(op_idx);
        let updated = tx
            .execute(
                "UPDATE voucher_slot SET locked = 1, lock_kind = 'close', lock_ref = ?1,
                    lock_cs = ?2, lock_idx = ?3
                 WHERE slot_id = ?4 AND locked = 0 AND number = ?5
                   AND tenure_cs = ?6 AND tenure_idx = ?7",
                params![
                    req.period_id,
                    cs_seq as i64,
                    op_idx as i64,
                    member.slot_id,
                    member.number as i64,
                    member.tenure.reserve_cs as i64,
                    member.tenure.reserve_idx as i64
                ],
            )
            .map_err(|e| storage(e.into()))?;
        if updated != 1 {
            return Err(storage(LedgerError::CasConflict(format!(
                "slot {} moved under the writer lock while locking its close tenure",
                member.slot_id
            ))));
        }
        let report = json!({
            "slot_id": member.slot_id,
            "entry_id": member.entry_id,
            "old_number": member.number,
            "new_number": member.number,
            "reason": "close_lock",
        });
        let payload = json!({
            "format_version": FORMAT_VERSION,
            "slot_id": member.slot_id,
            "number": member.number,
            "tenure_cs": member.tenure.reserve_cs,
            "tenure_idx": member.tenure.reserve_idx,
            "kind": "close",
            "period": req.period_id,
            "reference": req.period_id,
            "snapshot": {
                "id": member.entry_id,
                "version": member.version,
                "content_hash": member.content_hash.to_hex(),
            },
            "snapshot_before": member.slot.to_value(),
            "after_slot": after.to_value(),
            "number_reports": [report],
            "op_idx": op_idx,
        });
        let bytes = canonical_json(&payload).map_err(storage)?;
        let digest = op_digest("number.lock", None, &bytes);
        insert_op_row(tx, cs_seq, op_idx, "number.lock", None, &bytes).map_err(storage)?;
        ops.push(("number.lock".to_string(), None, bytes, digest));
        lock_results.push(NumberLock {
            slot_id: member.slot_id.clone(),
            entry_id: member.entry_id.clone(),
            number: member.number,
            tenure: member.tenure.clone(),
        });
    }

    let time = Instant::now().to_string();
    let (rej_seq, rej_hash) = rejection_head(tx).map_err(storage)?;
    let (year_seq, year_hash) = log_head(tx, "fiscal_year_transition").map_err(storage)?;
    let (attr_seq, attr_hash) = log_head(tx, "adjustment_attribution").map_err(storage)?;
    let header_value = json!({
        "format_version": FORMAT_VERSION,
        "kind": "period_change",
        "request_id": meta.request_id,
        "request_digest": intent_digest,
        "actor_kind": meta.actor.kind,
        "actor_id": meta.actor.id,
        "principal": meta.principal,
        "reason": meta.reason,
        "time": time,
        "software": crate::SOFTWARE_VERSION,
        "rejection_head": {"seq": rej_seq, "hash": rej_hash.to_hex()},
        "period_head": {"seq": pre_period_head.0, "hash": pre_period_head.1.to_hex()},
        "year_head": {"seq": year_seq, "hash": year_hash.to_hex()},
        "attribution_head": {"seq": attr_seq, "hash": attr_hash.to_hex()},
        "period_transition": {
            "period": req.period_id,
            "period_seq": applied.row.head_seq,
            "prev_hash": applied.prev_hash.to_hex(),
            "hash": applied.hash.to_hex(),
            "log_seq": applied.transition_seq,
            "from": req.from.as_str(),
            "to": req.to.as_str(),
            "run_id": req.run_id,
            "close_inputs_hash": close_inputs_value,
            "newly_locked": newly_locked_json,
        },
    });
    let header_bytes = canonical_json(&header_value).map_err(storage)?;
    let digests: Vec<Hash> = ops.iter().map(|(_, _, _, digest)| *digest).collect();
    let cs_hash = changeset_hash(prev_cs_hash, cs_seq, &header_bytes, &digests);
    insert_changeset_row(
        tx,
        cs_seq,
        &meta.request_id,
        &header_bytes,
        prev_cs_hash,
        &cs_hash,
    )
    .map_err(storage)?;

    Ok(BuiltPeriod {
        result: JournalPeriodChangeResult {
            changeset_seq: cs_seq,
            changeset_hash: cs_hash.to_hex(),
            request_id: meta.request_id.clone(),
            replayed: false,
            period: period_view(&applied.row),
            locks: lock_results,
        },
    })
}

fn replay_period_result(
    cs: &StoredChangeset,
    replayed: bool,
) -> Result<JournalPeriodChangeResult, LedgerError> {
    let mut period: Option<PeriodView> = None;
    let mut locks = Vec::new();
    for op in &cs.ops {
        let payload: Value = serde_json::from_slice(&op.payload)
            .map_err(|error| LedgerError::Store(format!("op payload is not JSON: {error}")))?;
        if payload.get("after_period").is_some() {
            let after = payload.get("after_period").ok_or_else(|| {
                LedgerError::Store("period transition op lacks after_period".into())
            })?;
            let state = after
                .get("state")
                .and_then(Value::as_str)
                .and_then(PeriodState::parse)
                .ok_or_else(|| LedgerError::Store("period transition state is invalid".into()))?;
            period = Some(PeriodView {
                period: after
                    .get("period_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| LedgerError::Store("period view lacks period_id".into()))?
                    .to_string(),
                state,
                owning_run_id: after
                    .get("owning_run_id")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                vat_filed: after
                    .get("vat_filed")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| LedgerError::Store("period view lacks vat_filed".into()))?,
                head_transition_seq: after
                    .get("head_seq")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| LedgerError::Store("period view lacks head_seq".into()))?,
                head_transition_hash: after
                    .get("head_hash")
                    .and_then(Value::as_str)
                    .ok_or_else(|| LedgerError::Store("period view lacks head_hash".into()))?
                    .to_string(),
            });
        } else if op.kind == "number.lock" {
            let snapshot = payload.get("snapshot").ok_or_else(|| {
                LedgerError::Store("close lock op lacks snapshot".into())
            })?;
            locks.push(NumberLock {
                slot_id: payload
                    .get("slot_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| LedgerError::Store("lock op lacks slot_id".into()))?
                    .to_string(),
                entry_id: snapshot
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| LedgerError::Store("lock snapshot lacks id".into()))?
                    .to_string(),
                number: payload
                    .get("number")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| LedgerError::Store("lock op lacks number".into()))?,
                tenure: NumberTenure {
                    reserve_cs: payload
                        .get("tenure_cs")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| LedgerError::Store("lock op lacks tenure_cs".into()))?,
                    reserve_idx: payload
                        .get("tenure_idx")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| LedgerError::Store("lock op lacks tenure_idx".into()))?,
                },
            });
        }
    }
    let period = period.ok_or_else(|| {
        LedgerError::Store("period changeset has no period.transition operation".into())
    })?;
    Ok(JournalPeriodChangeResult {
        changeset_seq: cs.seq,
        changeset_hash: cs.hash.to_hex(),
        request_id: cs.request_id.clone(),
        replayed,
        period,
        locks,
    })
}

fn apply_period_change(
    store: &SqliteFiscalStore,
    request: PeriodChangeRequest<'_>,
) -> Result<JournalPeriodChangeResult, LedgerError> {
    let meta = request.change;
    validate_meta(meta)?;
    let intent_digest = sha256_hex(&canonical_json(&period_intent_value(&request)?)?);
    let store_path = store.require_journal_path()?;
    let _file_lock = JournalLock::acquire(&store_path)?;
    let mut guard = store.conn.lock().unwrap();
    recover_checkpoint(&guard, &store_path)?;
    let mut tx = guard.transaction_with_behavior(TransactionBehavior::Immediate)?;

    if let Some(existing) = read_changeset_by_request_id(&tx, &meta.request_id)? {
        let stored_digest = header_request_digest(&existing.header)?;
        if stored_digest == intent_digest {
            let result = replay_period_result(&existing, true)?;
            tx.commit()?;
            return Ok(result);
        }
        let rejection = Reject {
            error: LedgerError::IdempotencyKeyReuse(format!(
                "request_id {:?} was already recorded for a different intent; use a fresh \
                 request_id",
                meta.request_id
            )),
            target: format!("fiscal:changeset:{}", meta.request_id),
        };
        record_rejection_in_tx(&tx, meta, &intent_digest, &rejection)?;
        crash_at(11)?;
        let pending = pending_checkpoint_from_conn(&tx)?;
        publish_checkpoint(&tx, &store_path, &pending)?;
        crash_at(12)?;
        tx.commit()?;
        crash_at(13)?;
        promote_checkpoint(&store_path)?;
        crash_at(14)?;
        return Err(rejection.error);
    }

    let is_seal = request.req.from == PeriodState::Closing && request.req.to == PeriodState::Sealed;
    if is_seal {
        crate::store::journal_verifier::verify_journal(&tx, Some(&store_path))?;
    }

    let (prev_cs_seq, prev_cs_hash) = changeset_head(&tx)?;
    let cs_seq = prev_cs_seq + 1;
    let mut savepoint = tx.savepoint()?;
    let built =
        match build_period_change(&savepoint, &request, cs_seq, &intent_digest, &prev_cs_hash) {
            Ok(built) => built,
            Err(BuildFailure::Domain(rejection)) => {
                savepoint.rollback()?;
                drop(savepoint);
                record_rejection_in_tx(&tx, meta, &intent_digest, &rejection)?;
                crash_at(11)?;
                let pending = pending_checkpoint_from_conn(&tx)?;
                publish_checkpoint(&tx, &store_path, &pending)?;
                crash_at(12)?;
                tx.commit()?;
                crash_at(13)?;
                promote_checkpoint(&store_path)?;
                crash_at(14)?;
                return Err(rejection.error);
            }
            Err(BuildFailure::Rollback(error)) => {
                savepoint.rollback()?;
                drop(savepoint);
                return Err(error);
            }
        };
    savepoint.commit()?;
    let result = built.result;

    crash_at(1)?;
    let pending = pending_checkpoint_from_conn(&tx)?;
    publish_checkpoint(&tx, &store_path, &pending)?;
    crash_at(2)?;
    tx.commit()?;
    crash_at(3)?;
    promote_checkpoint(&store_path)?;
    crash_at(4)?;
    let _ = &guard;
    Ok(result)
}

pub(crate) fn apply_period_transition_request(
    store: &SqliteFiscalStore,
    req: &TransitionRequest,
) -> Result<PeriodRow, LedgerError> {
    let generated = VoucherId::generate()?;
    let meta = VoucherChangeMeta {
        request_id: format!("period:{}", generated.as_str()),
        actor: VoucherChangeActor {
            kind: "system".into(),
            id: req.actor.clone(),
        },
        principal: req.actor.clone(),
        reason: format!(
            "period {} {}→{}",
            req.period_id,
            req.from.as_str(),
            req.to.as_str()
        ),
    };
    if req.from == PeriodState::Closing && req.to == PeriodState::Sealed {
        return Err(LedgerError::NumberAssignmentConflict(
            "a journal Closing→Sealed transition requires an explicit approved close image; \
             use seal_period_with_approval with a fresh preview/approval"
                .into(),
        ));
    }
    let result = apply_period_change(
        store,
        PeriodChangeRequest {
            change: &meta,
            req,
            approval: ApprovalMode::None,
        },
    )?;
    period_row_from_view(&result.period)
}

pub(crate) fn seal_period_with_approval(
    store: &SqliteFiscalStore,
    req: &TransitionRequest,
    approval: &PeriodCloseApproval,
    change: &VoucherChangeMeta,
) -> Result<JournalPeriodChangeResult, LedgerError> {
    if !store.is_journal() {
        return Err(LedgerError::JournalNotEnabled(
            "approved journal close numbering requires the editable-voucher journal store".into(),
        ));
    }
    apply_period_change(
        store,
        PeriodChangeRequest {
            change,
            req,
            approval: ApprovalMode::Given(approval),
        },
    )
}

pub(crate) fn seal_period_with_approval_request(
    store: &SqliteFiscalStore,
    period: &PeriodId,
    authority: &crate::period::ClosingAuthority,
    approval: &PeriodCloseApproval,
    change: &VoucherChangeMeta,
) -> Result<JournalPeriodChangeResult, LedgerError> {
    let req = TransitionRequest {
        period_id: period.to_string(),
        from: PeriodState::Closing,
        to: PeriodState::Sealed,
        run_id: authority.run_id().to_string(),
        match_owner: true,
        require_unfiled: false,
        set_filed: false,
        replaces_filings: None,
        sent_hash: None,
        receipt_unique_identifier: None,
        receipt_accepted_timestamp: None,
        manual_channel: None,
        manual_evidence_ref: None,
        remote_status_evidence_ref: None,
        actor: change.actor.id.clone(),
    };
    seal_period_with_approval(store, &req, approval, change)
}

// ---------------------------------------------------------------------------
// Number history and series register reads
// ---------------------------------------------------------------------------

fn number_events_from_ops(
    conn: &Connection,
    slot_filter: Option<&str>,
    number_filter: Option<u64>,
) -> Result<Vec<JournalNumberEvent>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT cs, idx, kind, payload FROM changeset_op
         WHERE kind IN ('number.reserve','number.release','number.lock','number.citation')
         ORDER BY cs, idx",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)? as u64,
                r.get::<_, i64>(1)? as u64,
                r.get::<_, String>(2)?,
                r.get::<_, Vec<u8>>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for (cs, idx, kind, bytes) in rows {
        let payload: Value = serde_json::from_slice(&bytes)
            .map_err(|e| LedgerError::Store(format!("number op payload is not JSON: {e}")))?;
        let slot_id = payload
            .get("slot_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let number = payload.get("number").and_then(Value::as_u64);
        if let Some(filter) = slot_filter {
            if slot_id != filter {
                continue;
            }
        }
        if let Some(filter) = number_filter {
            if number != Some(filter) {
                continue;
            }
        }
        let tenure = match (
            payload.get("tenure_cs").and_then(Value::as_u64),
            payload.get("tenure_idx").and_then(Value::as_u64),
        ) {
            (Some(reserve_cs), Some(reserve_idx)) => Some(NumberTenure {
                reserve_cs,
                reserve_idx,
            }),
            _ => None,
        };
        out.push(JournalNumberEvent {
            changeset_seq: cs,
            op_index: idx,
            kind,
            slot_id,
            number,
            tenure,
            entry_id: payload
                .get("entry_id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| {
                    payload
                        .get("snapshot")
                        .and_then(|s| s.get("id"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                }),
            reason: payload
                .get("reason")
                .and_then(Value::as_str)
                .map(str::to_string),
            lock_kind: payload
                .get("kind")
                .and_then(Value::as_str)
                .map(str::to_string),
            reference: payload
                .get("reference")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| {
                    payload
                        .get("reference_id")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                }),
        });
    }
    Ok(out)
}

pub(crate) fn slot_number_history(
    store: &SqliteFiscalStore,
    slot_id: &str,
) -> Result<Vec<JournalNumberEvent>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    number_events_from_ops(&guard, Some(slot_id), None)
}

pub(crate) fn number_history(
    store: &SqliteFiscalStore,
    number: u64,
) -> Result<Vec<JournalNumberEvent>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    number_events_from_ops(&guard, None, Some(number))
}

pub(crate) fn number_series(
    store: &SqliteFiscalStore,
) -> Result<Vec<JournalNumberSeriesEntry>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    let slot_max: i64 = guard.query_row(
        "SELECT COALESCE(MAX(number), 0) FROM voucher_slot",
        [],
        |r| r.get(0),
    )?;
    let events = number_events_from_ops(&guard, None, None)?;
    let event_max = events
        .iter()
        .filter_map(|e| e.number)
        .max()
        .unwrap_or(0);
    let max = (slot_max.max(0) as u64).max(event_max);
    let slots: Vec<SlotRow> = crate::store::voucher_journal::read_slots(&guard)?;
    let mut out = Vec::new();
    for number in 1..=max {
        let holder = slots.iter().find(|s| s.number == Some(number));
        out.push(JournalNumberSeriesEntry {
            number,
            holder_slot_id: holder.map(|s| s.slot_id.clone()),
            current_entry_id: holder.and_then(|s| s.current_entry_id.clone()),
            locked: holder.is_some_and(|s| s.locked),
            history: events
                .iter()
                .filter(|e| e.number == Some(number))
                .cloned()
                .collect(),
        });
    }
    Ok(out)
}
