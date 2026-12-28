//! Conditional voucher-number preview, close approval binding and permanent
//! number assignment at the posting-period `Closing → Sealed` transition (R3).
//!
//! Lives in its own module so the parallel R4 slice can extend the journal
//! schema/writer without conflicting with these operations. The writer reuses
//! the R2 journal transaction/checkpoint primitives; the independent replay
//! lives in `journal_numbering_verifier.rs`.

use std::collections::BTreeMap;

use rusqlite::{params, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use aggountant_model::{Date, Hash, Instant, PeriodId, VoucherId};

use crate::error::LedgerError;
use crate::period::{PeriodState, PeriodView};
use crate::store::sqlite_fiscal::{
    hash_from_blob, read_period_row, transition_period_in_tx, PeriodTransitionOutcome,
    SqliteFiscalStore,
};
use crate::store::voucher_journal::{
    canonical_json, changeset_hash, changeset_head, crash_at, insert_changeset_row, insert_op_row,
    log_head, op_digest, pending_checkpoint_from_conn, promote_checkpoint, publish_checkpoint,
    read_changeset_by_request_id, record_rejection_in_tx, recover_checkpoint, rejection_head,
    validate_meta, JournalLock, JournalVoucherView, Reject, StoredChangeset, VoucherChangeActor,
    VoucherChangeMeta,
};
use crate::store::{PeriodRow, TransitionRequest};

const FORMAT_VERSION: u64 = 1;

/// Ordering snapshot of one live voucher in a period, as bound by approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeriodCloseMember {
    pub id: String,
    pub version: u64,
    pub content_hash: String,
    pub final_number: Option<u64>,
}

/// What a `Closing → Sealed` approval binds. Built from a read of the period
/// and the live vouchers at the time the user approves it; rechecked inside the
/// writer transaction before any transition or number is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeriodCloseApproval {
    pub period: String,
    pub expected_state: String,
    pub expected_owner_run_id: String,
    pub expected_head_seq: u64,
    pub expected_head_hash: String,
    pub old_h: u64,
    pub members: Vec<PeriodCloseMember>,
    pub close_inputs_hash: Option<String>,
}

/// A conditional estimate shown on one live unnumbered voucher. Never stored as
/// a number and never accepted as a reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VoucherNumberPreview {
    pub period: String,
    pub label: String,
    pub snapshot_head: String,
}

/// One live voucher of the previewed period, in ranking order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PeriodClosePreviewMember {
    pub id: String,
    pub version: u64,
    pub content_hash: String,
    pub final_number: Option<u64>,
    pub posting_date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

/// Conditional number preview for one posting period. `snapshot_head` is the
/// journal changeset head of the state the labels were computed from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PeriodClosePreview {
    pub period: String,
    pub state: PeriodState,
    pub old_h: u64,
    pub snapshot_head: String,
    pub members: Vec<PeriodClosePreviewMember>,
    /// The approval image this exact preview would need to seal the period.
    pub approval: PeriodCloseApproval,
}

/// One permanent number assigned by a close changeset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NumberAssignment {
    pub id: String,
    pub version: u64,
    pub content_seq: u64,
    pub content_hash: String,
    pub number: u64,
}

/// Result of a journal period transition changeset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalPeriodChangeResult {
    pub changeset_seq: u64,
    pub changeset_hash: String,
    pub request_id: String,
    pub replayed: bool,
    pub period: PeriodView,
    pub assignments: Vec<NumberAssignment>,
}

#[derive(Debug, Clone)]
struct LiveMember {
    id: String,
    version: u64,
    content_seq: u64,
    content_hash: Hash,
    posting_date: Date,
    created_cs: u64,
    created_idx: u64,
    last_cs: u64,
    origin_cs: u64,
    producer: String,
    final_no: Option<u64>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn decode_posting_date(
    id: &str,
    prev_hash: &Hash,
    hash: &Hash,
    canonical: &[u8],
) -> Result<Date, LedgerError> {
    let owner = VoucherId::parse(id)?;
    let body = aggountant_wire::verify_voucher_body_v2(canonical, &owner, prev_hash, hash)?;
    Ok(body.posting_date())
}

fn load_live_members(
    conn: &Connection,
    period: &PeriodId,
) -> Result<(u64, Vec<LiveMember>), LedgerError> {
    let h: i64 = conn.query_row(
        "SELECT COALESCE(MAX(final_no), 0) FROM voucher_registry",
        [],
        |r| r.get(0),
    )?;
    let mut members = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT r.id, r.version, r.content_seq, r.created_cs, r.created_idx,
                    r.last_cs, r.origin_cs, r.producer, r.final_no,
                    c.prev_hash, c.hash, c.canonical_bytes
             FROM voucher_registry r
             JOIN voucher_content c ON c.seq = r.content_seq
             WHERE r.state = 'live'",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)? as u64,
                r.get::<_, i64>(2)? as u64,
                r.get::<_, i64>(3)? as u64,
                r.get::<_, i64>(4)? as u64,
                r.get::<_, i64>(5)? as u64,
                r.get::<_, i64>(6)? as u64,
                r.get::<_, String>(7)?,
                r.get::<_, Option<i64>>(8)?,
                r.get::<_, Vec<u8>>(9)?,
                r.get::<_, Vec<u8>>(10)?,
                r.get::<_, Vec<u8>>(11)?,
            ))
        })?;
        for row in rows {
            let (
                id,
                version,
                content_seq,
                created_cs,
                created_idx,
                last_cs,
                origin_cs,
                producer,
                final_no,
                prev_blob,
                hash_blob,
                canonical,
            ) = row?;
            let prev_hash = hash_from_blob(&prev_blob)?;
            let content_hash = hash_from_blob(&hash_blob)?;
            let posting_date = decode_posting_date(&id, &prev_hash, &content_hash, &canonical)?;
            if !period.contains(posting_date) {
                continue;
            }
            members.push(LiveMember {
                id,
                version,
                content_seq,
                content_hash,
                posting_date,
                created_cs,
                created_idx,
                last_cs,
                origin_cs,
                producer,
                final_no: final_no.map(|v| v as u64),
            });
        }
    }
    members.sort_by_key(|m| (m.posting_date, m.created_cs, m.created_idx));
    Ok((h.max(0) as u64, members))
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

fn approval_from_members(
    period: &str,
    row: &PeriodRow,
    h: u64,
    members: &[LiveMember],
    close_inputs_hash: Option<String>,
) -> PeriodCloseApproval {
    PeriodCloseApproval {
        period: period.to_string(),
        expected_state: row.state.as_str().to_string(),
        expected_owner_run_id: row.owning_run_id.clone().unwrap_or_default(),
        expected_head_seq: row.head_seq,
        expected_head_hash: row.head_hash.to_hex(),
        old_h: h,
        members: members
            .iter()
            .map(|m| PeriodCloseMember {
                id: m.id.clone(),
                version: m.version,
                content_hash: m.content_hash.to_hex(),
                final_number: m.final_no,
            })
            .collect(),
        close_inputs_hash,
    }
}

fn membership_period_for_date(date: Date, rows: &[PeriodRow]) -> Result<PeriodId, LedgerError> {
    let month = PeriodId::month_containing(date);
    let quarter = PeriodId::containing(date);
    let mut active_month_in_year = false;
    let mut active_quarter_in_year = false;
    let mut month_row = false;
    let mut quarter_row = false;
    for row in rows {
        let parsed = PeriodId::parse(&row.period_id).map_err(|error| {
            LedgerError::Store(format!(
                "invalid period_id {:?} in fiscal store: {error}",
                row.period_id
            ))
        })?;
        if parsed.year() != date.year() {
            continue;
        }
        let active = row.state != PeriodState::Open || row.vat_filed;
        if parsed.is_month() {
            if active {
                active_month_in_year = true;
            }
            if parsed == month {
                month_row = true;
            }
        } else {
            if active {
                active_quarter_in_year = true;
            }
            if parsed == quarter {
                quarter_row = true;
            }
        }
    }
    if active_quarter_in_year && !active_month_in_year {
        return Ok(quarter);
    }
    if active_month_in_year && !active_quarter_in_year {
        return Ok(month);
    }
    if active_month_in_year && active_quarter_in_year {
        return Ok(month);
    }
    if month_row && !quarter_row {
        Ok(month)
    } else if quarter_row {
        Ok(quarter)
    } else {
        Ok(month)
    }
}

/// Conditional number preview for one posting period.
pub(crate) fn period_close_preview(
    store: &SqliteFiscalStore,
    period: &PeriodId,
) -> Result<PeriodClosePreview, LedgerError> {
    if !store.is_journal() {
        return Err(LedgerError::JournalNotEnabled(
            "period number previews exist only on the gated editable-voucher journal store".into(),
        ));
    }
    let mut guard = store.conn.lock().unwrap();
    let tx = guard.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let (_, snapshot_hash) = changeset_head(&tx)?;
    let (old_h, members) = load_live_members(&tx, period)?;
    let row = read_period_row(&tx, &period.to_string())?;
    let mut next = old_h;
    let mut rows = Vec::with_capacity(members.len());
    for member in &members {
        let preview = if member.final_no.is_none() {
            next = next.checked_add(1).ok_or_else(|| {
                LedgerError::NumberAssignmentConflict("voucher number space exhausted".into())
            })?;
            Some(format!("~{period}:{next}"))
        } else {
            None
        };
        rows.push(PeriodClosePreviewMember {
            id: member.id.clone(),
            version: member.version,
            content_hash: member.content_hash.to_hex(),
            final_number: member.final_no,
            posting_date: member.posting_date.to_string(),
            preview,
        });
    }
    let approval = approval_from_members(&period.to_string(), &row, old_h, &members, None);
    tx.commit()?;
    Ok(PeriodClosePreview {
        period: period.to_string(),
        state: row.state,
        old_h,
        snapshot_head: snapshot_hash.to_hex(),
        members: rows,
        approval,
    })
}

/// Approval snapshot for `Closing → Sealed`, bound to the current period
/// predecessor and the ordered live membership of the period.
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
    let (old_h, members) = load_live_members(&tx, period)?;
    let row = read_period_row(&tx, &period.to_string())?;
    tx.commit()?;
    Ok(approval_from_members(
        &period.to_string(),
        &row,
        old_h,
        &members,
        None,
    ))
}

/// Fill the read-only conditional preview object on live unnumbered views.
/// One consistent read calculates `H` and ranks each open/closing posting
/// period independently; no preview is stored.
pub(crate) fn attach_vouchers_previews(
    conn: &Connection,
    views: &mut [JournalVoucherView],
) -> Result<(), LedgerError> {
    if views.is_empty() {
        return Ok(());
    }
    let (_, snapshot_hash) = changeset_head(conn)?;
    let h: i64 = conn.query_row(
        "SELECT COALESCE(MAX(final_no), 0) FROM voucher_registry",
        [],
        |r| r.get(0),
    )?;
    let old_h = h.max(0) as u64;
    struct Row {
        id: String,
        posting_date: Date,
        created_cs: u64,
        created_idx: u64,
    }
    let mut rows = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT r.id, r.created_cs, r.created_idx, c.prev_hash, c.hash, c.canonical_bytes
             FROM voucher_registry r
             JOIN voucher_content c ON c.seq = r.content_seq
             WHERE r.state = 'live' AND r.final_no IS NULL",
        )?;
        let mapped = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)? as u64,
                r.get::<_, i64>(2)? as u64,
                r.get::<_, Vec<u8>>(3)?,
                r.get::<_, Vec<u8>>(4)?,
                r.get::<_, Vec<u8>>(5)?,
            ))
        })?;
        for row in mapped {
            let (id, created_cs, created_idx, prev_blob, hash_blob, canonical) = row?;
            let prev_hash = hash_from_blob(&prev_blob)?;
            let content_hash = hash_from_blob(&hash_blob)?;
            let posting_date = decode_posting_date(&id, &prev_hash, &content_hash, &canonical)?;
            rows.push(Row {
                id,
                posting_date,
                created_cs,
                created_idx,
            });
        }
    }
    let period_rows = crate::store::sqlite_fiscal::read_all_period_rows(conn)?;
    let mut by_period: BTreeMap<PeriodId, Vec<Row>> = BTreeMap::new();
    for row in rows {
        let period = membership_period_for_date(row.posting_date, &period_rows)?;
        by_period.entry(period).or_default().push(row);
    }
    let mut previews: BTreeMap<String, VoucherNumberPreview> = BTreeMap::new();
    let head = snapshot_hash.to_hex();
    for (period, mut members) in by_period {
        let row = read_period_row(conn, &period.to_string())?;
        if row.state == PeriodState::Sealed {
            continue;
        }
        members.sort_by_key(|m| (m.posting_date, m.created_cs, m.created_idx));
        let mut next = old_h;
        for member in members {
            next = next.checked_add(1).ok_or_else(|| {
                LedgerError::NumberAssignmentConflict("voucher number space exhausted".into())
            })?;
            let label = format!("~{period}:{next}");
            previews.insert(
                member.id,
                VoucherNumberPreview {
                    period: period.to_string(),
                    label,
                    snapshot_head: head.clone(),
                },
            );
        }
    }
    for view in views {
        if view.state == "live" && view.final_number.is_none() {
            view.preview = previews.get(&view.id).cloned();
        } else {
            view.preview = None;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Journal period writer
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

fn intent_value(request: &PeriodChangeRequest<'_>) -> Result<Value, LedgerError> {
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

    let mut old_h: Option<u64> = None;
    let mut close_inputs_hash: Option<String> = None;
    let mut planned_assignments: Vec<(LiveMember, u64)> = Vec::new();

    if is_seal {
        let (h, members) = load_live_members(tx, &requested).map_err(storage)?;
        let current_period = read_period_row(tx, &req.period_id).map_err(storage)?;
        let approval = match request.approval {
            ApprovalMode::Given(given) => {
                let expected = approval_from_members(
                    &req.period_id,
                    &current_period,
                    h,
                    &members,
                    given.close_inputs_hash.clone(),
                );
                let mut comparable = given.clone();
                // The close-inputs hash is the caller's existing close content
                // binding; compare everything else exactly.
                comparable.close_inputs_hash = expected.close_inputs_hash.clone();
                if comparable != expected {
                    return Err(domain(LedgerError::NumberAssignmentConflict(
                        "period close approval is stale: period, predecessor, previous maximum or \
                         ordered live membership changed; refresh the preview and approve again"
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
        old_h = Some(approval.old_h);
        close_inputs_hash = approval.close_inputs_hash.clone();
        let unnumbered: Vec<&LiveMember> =
            members.iter().filter(|m| m.final_no.is_none()).collect();
        let count = unnumbered.len() as u64;
        if h.checked_add(count)
            .is_none_or(|total| total > i64::MAX as u64)
        {
            return Err(domain(LedgerError::NumberAssignmentConflict(
                "voucher number space exhausted: closing this period would overflow the maximum \
                 permanent number"
                    .into(),
            )));
        }
        let mut next = h.checked_add(1).ok_or_else(|| {
            domain(LedgerError::NumberAssignmentConflict(
                "voucher number space exhausted".into(),
            ))
        })?;
        for member in unnumbered {
            planned_assignments.push((member.clone(), next));
            next = next.checked_add(1).ok_or_else(|| {
                domain(LedgerError::NumberAssignmentConflict(
                    "voucher number space exhausted".into(),
                ))
            })?;
        }
    }

    let applied = match transition_period_in_tx(tx, req) {
        Ok(PeriodTransitionOutcome::Applied(applied)) => applied,
        Ok(PeriodTransitionOutcome::Refused { error, target }) => {
            return Err(BuildFailure::Domain(Reject { error, target }));
        }
        Err(error) => return Err(storage(error)),
    };

    let old_h_value = match old_h {
        Some(value) => json!(value),
        None => Value::Null,
    };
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
        "old_h": old_h_value,
        "close_inputs_hash": close_inputs_value,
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

    let mut assigned = Vec::with_capacity(planned_assignments.len());
    for (index, (member, number)) in planned_assignments.iter().enumerate() {
        let updated = tx
            .execute(
                "UPDATE voucher_registry SET final_no = ?1
                 WHERE id = ?2 AND final_no IS NULL AND state = 'live'
                   AND version = ?3 AND content_seq = ?4",
                params![
                    *number as i64,
                    member.id,
                    member.version as i64,
                    member.content_seq as i64
                ],
            )
            .map_err(|error| storage(error.into()))?;
        if updated != 1 {
            return Err(storage(LedgerError::CasConflict(format!(
                "voucher {} registry moved under the writer lock while assigning number {number}",
                member.id
            ))));
        }
        let before = json!({
            "id": member.id,
            "final_no": Value::Null,
            "state": "live",
            "version": member.version,
            "content_seq": member.content_seq,
            "created_cs": member.created_cs,
            "created_idx": member.created_idx,
            "last_cs": member.last_cs,
            "origin_cs": member.origin_cs,
            "producer": member.producer,
        });
        let after = json!({
            "id": member.id,
            "final_no": number,
            "state": "live",
            "version": member.version,
            "content_seq": member.content_seq,
            "created_cs": member.created_cs,
            "created_idx": member.created_idx,
            "last_cs": member.last_cs,
            "origin_cs": member.origin_cs,
            "producer": member.producer,
        });
        let payload = json!({
            "format_version": FORMAT_VERSION,
            "id": member.id,
            "period": req.period_id,
            "number": number,
            "old_h": old_h_value,
            "version": member.version,
            "content_seq": member.content_seq,
            "hash": member.content_hash.to_hex(),
            "before": before,
            "after": after,
        });
        let bytes = canonical_json(&payload).map_err(storage)?;
        let idx = index as u64 + 1;
        let digest = op_digest("number.assigned", Some(&member.id), &bytes);
        insert_op_row(tx, cs_seq, idx, "number.assigned", Some(&member.id), &bytes)
            .map_err(storage)?;
        ops.push((
            "number.assigned".to_string(),
            Some(member.id.clone()),
            bytes,
            digest,
        ));
        assigned.push(NumberAssignment {
            id: member.id.clone(),
            version: member.version,
            content_seq: member.content_seq,
            content_hash: member.content_hash.to_hex(),
            number: *number,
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
            "old_h": old_h_value,
            "close_inputs_hash": close_inputs_value,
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
            assignments: assigned,
        },
    })
}

fn replay_period_result(
    cs: &StoredChangeset,
    replayed: bool,
) -> Result<JournalPeriodChangeResult, LedgerError> {
    let mut period: Option<PeriodView> = None;
    let mut assignments = Vec::new();
    for op in &cs.ops {
        let payload: Value = serde_json::from_slice(&op.payload)
            .map_err(|error| LedgerError::Store(format!("op payload is not JSON: {error}")))?;
        match op.id.as_deref() {
            _ if payload.get("after_period").is_some() => {
                let after = payload.get("after_period").ok_or_else(|| {
                    LedgerError::Store("period transition op lacks after_period".into())
                })?;
                let state = after
                    .get("state")
                    .and_then(Value::as_str)
                    .and_then(PeriodState::parse)
                    .ok_or_else(|| {
                        LedgerError::Store("period transition state is invalid".into())
                    })?;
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
            }
            Some(id) if op_kind_is_assignment(&payload) => {
                assignments.push(NumberAssignment {
                    id: id.to_string(),
                    version: payload
                        .get("version")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| LedgerError::Store("assignment lacks version".into()))?,
                    content_seq: payload
                        .get("content_seq")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| LedgerError::Store("assignment lacks content_seq".into()))?,
                    content_hash: payload
                        .get("hash")
                        .and_then(Value::as_str)
                        .ok_or_else(|| LedgerError::Store("assignment lacks hash".into()))?
                        .to_string(),
                    number: payload
                        .get("number")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| LedgerError::Store("assignment lacks number".into()))?,
                });
            }
            _ => {}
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
        assignments,
    })
}

fn op_kind_is_assignment(payload: &Value) -> bool {
    payload.get("number").is_some() && payload.get("after").is_some()
}

fn apply_period_change(
    store: &SqliteFiscalStore,
    request: PeriodChangeRequest<'_>,
) -> Result<JournalPeriodChangeResult, LedgerError> {
    let meta = request.change;
    validate_meta(meta)?;
    let intent_digest = sha256_hex(&canonical_json(&intent_value(&request)?)?);
    let store_path = store.require_journal_path()?;
    let _file_lock = JournalLock::acquire(&store_path)?;
    let mut guard = store.conn.lock().unwrap();
    recover_checkpoint(&guard, &store_path)?;
    let mut tx = guard.transaction_with_behavior(TransactionBehavior::Immediate)?;

    if let Some(existing) = read_changeset_by_request_id(&tx, &meta.request_id)? {
        let stored_digest = crate::store::voucher_journal::header_request_digest(&existing.header)?;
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
        // Recheck the whole journal state inside the immediate transaction before
        // a close can assign permanent numbers.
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

/// Public helper used by the Ledger API to seal an approved close on a journal
/// home. The `TransitionRequest` is built from the existing close authority.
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

// Keep helper used by preview tests/consumers in this module.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::voucher_journal::set_crash_point;
    use crate::{CreateVoucherRequest, EditableVouchersGate, Ledger, VoucherChangeMeta};
    use aggountant_domain::PolicySet;
    use aggountant_model::{AccountId, Currency, Money, Posting, Side, VoucherDraft};

    fn eur() -> Currency {
        Currency::new("EUR").unwrap()
    }

    fn draft(amount: &str) -> VoucherDraft {
        let date = Date::parse("2026-01-15").unwrap();
        let line = |account: &str, side: Side| Posting {
            account: AccountId::new(account).unwrap(),
            amount: Money::parse(amount, eur()).unwrap(),
            side,
            vat_code: None,
        };
        VoucherDraft::new(
            date,
            date,
            "Synthetic close crash".into(),
            vec![line("7690", Side::Debit), line("1910", Side::Credit)],
            None,
        )
        .unwrap()
    }

    fn meta(request_id: &str) -> VoucherChangeMeta {
        VoucherChangeMeta {
            request_id: request_id.into(),
            actor: VoucherChangeActor {
                kind: "agent".into(),
                id: "test-closer".into(),
            },
            principal: "Esimerkki Oy".into(),
            reason: "close crash boundary".into(),
        }
    }

    fn seed_close(
        home: &std::path::Path,
    ) -> (
        Ledger,
        PeriodId,
        crate::ClosingAuthority,
        PeriodCloseApproval,
        VoucherId,
    ) {
        let ledger = Ledger::init_with_gate(home, EditableVouchersGate::Enabled).unwrap();
        let created = ledger
            .create_voucher(&CreateVoucherRequest {
                change: meta("create-1"),
                draft: draft("100.00"),
                natural_keys: vec!["synthetic:crash".into()],
                producer: "voucher".into(),
                policy_set: PolicySet::default(),
                source_fingerprint: None,
            })
            .unwrap();
        let id = VoucherId::parse(&created.vouchers[0].id).unwrap();
        let period = PeriodId::parse("2026-01").unwrap();
        let auth = ledger
            .begin_close(&period, "close-run", "test-closer")
            .unwrap();
        let approval = ledger.period_close_approval(&period).unwrap();
        (ledger, period, auth, approval, id)
    }

    #[test]
    fn crash_at_every_close_write_boundary_leaves_open_without_numbers_or_closed_with_all() {
        for point in [1u8, 2, 3, 4] {
            let home = tempfile::tempdir().unwrap();
            let (ledger, period, auth, approval, id) = seed_close(home.path());
            let meta = meta("close-crash");
            set_crash_point(point);
            let result = ledger.seal_period_with_approval(&period, &auth, &approval, &meta);
            set_crash_point(0);
            assert!(
                matches!(result, Err(LedgerError::Store(ref message)) if message.contains("simulated crash")),
                "point {point}: {result:?}"
            );
            drop(ledger);
            let ledger =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            assert!(ledger.verify_journal().unwrap().ok, "point {point}");
            let row = ledger.period_view(&period).unwrap();
            let view = ledger.journal_voucher(&id).unwrap().unwrap();
            if point <= 2 {
                assert_eq!(row.state, PeriodState::Closing, "point {point}");
                assert_eq!(view.final_number, None, "point {point}");
                let retry = ledger
                    .seal_period_with_approval(&period, &auth, &approval, &meta)
                    .unwrap();
                assert!(!retry.replayed, "point {point}");
                assert_eq!(retry.assignments.len(), 1, "point {point}");
            } else {
                assert_eq!(row.state, PeriodState::Sealed, "point {point}");
                assert_eq!(view.final_number, Some(1), "point {point}");
                let retry = ledger
                    .seal_period_with_approval(&period, &auth, &approval, &meta)
                    .unwrap();
                assert!(retry.replayed, "point {point}");
                assert_eq!(retry.assignments[0].number, 1, "point {point}");
            }
            assert_eq!(
                ledger.journal_voucher(&id).unwrap().unwrap().final_number,
                Some(1),
                "point {point}"
            );
            assert_eq!(ledger.verify_journal().unwrap().ok, true, "point {point}");
        }
    }

    #[test]
    fn crash_at_close_refusal_boundaries_logs_only_the_refusal() {
        for point in [11u8, 12, 13, 14] {
            let home = tempfile::tempdir().unwrap();
            let (ledger, period, auth, approval, id) = seed_close(home.path());
            // Make the approval stale by an owner posting while Closing.
            ledger
                .create_voucher_with_authority(
                    &CreateVoucherRequest {
                        change: meta("owner-post"),
                        draft: draft("20.00"),
                        natural_keys: vec!["synthetic:owner".into()],
                        producer: "close-period".into(),
                        policy_set: PolicySet::default(),
                        source_fingerprint: None,
                    },
                    &auth,
                )
                .unwrap();
            let before = ledger.verify_journal().unwrap().changeset_count;
            set_crash_point(point);
            let result =
                ledger.seal_period_with_approval(&period, &auth, &approval, &meta("close-stale"));
            set_crash_point(0);
            assert!(result.is_err(), "point {point}");
            drop(ledger);
            let ledger =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            assert!(ledger.verify_journal().unwrap().ok, "point {point}");
            let rejections = ledger.rejection_count().unwrap();
            if point <= 12 {
                assert_eq!(rejections, 0, "point {point}");
            } else {
                assert_eq!(rejections, 1, "point {point}");
            }
            assert_eq!(
                ledger.verify_journal().unwrap().changeset_count,
                before,
                "point {point}"
            );
            assert_eq!(
                ledger.period_view(&period).unwrap().state,
                PeriodState::Closing,
                "point {point}"
            );
            assert_eq!(
                ledger.journal_voucher(&id).unwrap().unwrap().final_number,
                None,
                "point {point}"
            );
            // A refreshed approval still closes cleanly with all numbers.
            let fresh = ledger.period_close_approval(&period).unwrap();
            let closed = ledger
                .seal_period_with_approval(&period, &auth, &fresh, &meta("close-fresh"))
                .unwrap();
            assert_eq!(closed.assignments.len(), 2, "point {point}");
            assert!(ledger.verify_journal().unwrap().ok, "point {point}");
        }
    }
}
