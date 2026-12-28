//! Independent replay of journal period boundaries and voucher-number
//! assignments (R3). Reads the SQLite rows itself and decodes posting dates
//! itself; it never calls the writer's preview, ranking or assignment helpers.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde_json::Value;

use aggountant_model::{Date, Hash, PeriodId, VoucherId};

use crate::error::LedgerError;
use crate::store::sqlite_fiscal::period_transition_hash;

fn verify_error(message: impl Into<String>) -> LedgerError {
    LedgerError::HashChainBroken(message.into())
}

fn parse_hash(text: &str, what: &str) -> Result<Hash, LedgerError> {
    Hash::parse_hex(text).map_err(|error| verify_error(format!("invalid {what}: {error}")))
}

fn blob_hash(bytes: &[u8], what: &str) -> Result<Hash, LedgerError> {
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| verify_error(format!("{what} is {} bytes, expected 32", bytes.len())))?;
    Ok(Hash::from_bytes(arr))
}

fn expect_u64(v: &Value, key: &str) -> Result<u64, LedgerError> {
    v.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| verify_error(format!("payload lacks integer {key}")))
}

fn expect_str<'a>(v: &'a Value, key: &str) -> Result<&'a str, LedgerError> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| verify_error(format!("payload lacks string {key}")))
}

fn expect_opt_str(v: &Value, key: &str) -> Result<Option<String>, LedgerError> {
    match v.get(key) {
        Some(Value::Null) | None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        _ => Err(verify_error(format!("{key} is not a string or null"))),
    }
}

fn expect_opt_u64(v: &Value, key: &str) -> Result<Option<u64>, LedgerError> {
    match v.get(key) {
        Some(Value::Null) | None => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or_else(|| verify_error(format!("{key} is not an integer or null"))),
    }
}

struct RawOp {
    idx: u64,
    kind: String,
    id: Option<String>,
    payload: Vec<u8>,
}

struct RawCs {
    seq: u64,
    header: Vec<u8>,
    ops: Vec<RawOp>,
}

struct ContentInfo {
    id: String,
    posting_date: Date,
    hash: Hash,
}

struct Pt {
    seq: u64,
    period_id: String,
    period_seq: u64,
    prev_hash: Hash,
    from_state: String,
    to_state: String,
    owning_run_id: Option<String>,
    sent_hash: Option<String>,
    receipt_unique_identifier: Option<String>,
    receipt_accepted_timestamp: Option<String>,
    manual_channel: Option<String>,
    manual_evidence_ref: Option<String>,
    remote_status_evidence_ref: Option<String>,
    actor: String,
    ts: String,
    hash: Hash,
}

#[derive(Clone)]
struct VoucherState {
    id: String,
    state: String,
    version: u64,
    content_seq: u64,
    content_hash: Hash,
    final_no: Option<u64>,
    created_cs: u64,
    created_idx: u64,
}

fn read_changesets(conn: &Connection) -> Result<Vec<RawCs>, LedgerError> {
    let mut stmt = conn.prepare("SELECT seq, header FROM changeset ORDER BY seq ASC")?;
    let seqs: Vec<(u64, Vec<u8>)> = stmt
        .query_map([], |r| {
            Ok((r.get::<_, i64>(0)? as u64, r.get::<_, Vec<u8>>(1)?))
        })?
        .collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for (seq, header) in seqs {
        let mut ops_stmt = conn.prepare(
            "SELECT idx, kind, id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx ASC",
        )?;
        let ops = ops_stmt
            .query_map([seq as i64], |r| {
                Ok(RawOp {
                    idx: r.get::<_, i64>(0)? as u64,
                    kind: r.get::<_, String>(1)?,
                    id: r.get::<_, Option<String>>(2)?,
                    payload: r.get::<_, Vec<u8>>(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        out.push(RawCs { seq, header, ops });
    }
    Ok(out)
}

fn read_contents(conn: &Connection) -> Result<BTreeMap<u64, ContentInfo>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT seq, id, prev_hash, hash, canonical_bytes FROM voucher_content ORDER BY seq ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)? as u64,
                r.get::<_, String>(1)?,
                r.get::<_, Vec<u8>>(2)?,
                r.get::<_, Vec<u8>>(3)?,
                r.get::<_, Vec<u8>>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = BTreeMap::new();
    for (seq, id, prev_blob, hash_blob, canonical) in rows {
        let prev_hash = blob_hash(&prev_blob, "content prev_hash")?;
        let hash = blob_hash(&hash_blob, "content hash")?;
        let owner = VoucherId::parse(&id)?;
        let body = aggountant_wire::verify_voucher_body_v2(&canonical, &owner, &prev_hash, &hash)?;
        out.insert(
            seq,
            ContentInfo {
                id,
                posting_date: body.posting_date(),
                hash,
            },
        );
    }
    Ok(out)
}

fn read_period_transitions(conn: &Connection) -> Result<Vec<Pt>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT seq, period_id, period_seq, prev_hash, from_state, to_state,
                owning_run_id, sent_hash, receipt_unique_identifier,
                receipt_accepted_timestamp, manual_channel, manual_evidence_ref,
                remote_status_evidence_ref, actor, ts, hash
         FROM period_transition ORDER BY seq ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)? as u64,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)? as u64,
                r.get::<_, Vec<u8>>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, Option<String>>(10)?,
                r.get::<_, Option<String>>(11)?,
                r.get::<_, Option<String>>(12)?,
                r.get::<_, String>(13)?,
                r.get::<_, String>(14)?,
                r.get::<_, Vec<u8>>(15)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for row in rows {
        let (
            seq,
            period_id,
            period_seq,
            prev_blob,
            from_state,
            to_state,
            owning_run_id,
            sent_hash,
            receipt_unique_identifier,
            receipt_accepted_timestamp,
            manual_channel,
            manual_evidence_ref,
            remote_status_evidence_ref,
            actor,
            ts,
            hash_blob,
        ) = row;
        out.push(Pt {
            seq,
            period_id,
            period_seq,
            prev_hash: blob_hash(&prev_blob, "period transition prev_hash")?,
            from_state,
            to_state,
            owning_run_id,
            sent_hash,
            receipt_unique_identifier,
            receipt_accepted_timestamp,
            manual_channel,
            manual_evidence_ref,
            remote_status_evidence_ref,
            actor,
            ts,
            hash: blob_hash(&hash_blob, "period transition hash")?,
        });
    }
    Ok(out)
}

fn read_actual_final_numbers(
    conn: &Connection,
) -> Result<BTreeMap<String, Option<u64>>, LedgerError> {
    let mut stmt = conn.prepare("SELECT id, final_no FROM voucher_registry ORDER BY id ASC")?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<i64>>(1)?.map(|v| v as u64),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().collect())
}

fn check_header_transition(
    header: &Value,
    payload: &Value,
    pt: &Pt,
    pre_log_seq: u64,
    pre_log_hash: Hash,
) -> Result<(), LedgerError> {
    let bound_head = header
        .get("period_head")
        .ok_or_else(|| verify_error("period change header lacks period_head"))?;
    if expect_u64(bound_head, "seq")? != pre_log_seq {
        return Err(verify_error(format!(
            "changeset period_head seq {} does not precede transition seq {}",
            expect_u64(bound_head, "seq")?,
            pt.seq
        )));
    }
    if parse_hash(expect_str(bound_head, "hash")?, "period_head")? != pre_log_hash {
        return Err(verify_error(format!(
            "changeset period_head hash does not precede transition seq {}",
            pt.seq
        )));
    }
    let header_pt = header
        .get("period_transition")
        .ok_or_else(|| verify_error("period change header lacks period_transition"))?;
    for (label, value) in [("header", header_pt), ("payload", payload)] {
        if expect_str(value, "period")? != pt.period_id
            || expect_u64(value, "period_seq")? != pt.period_seq
            || parse_hash(expect_str(value, "prev_hash")?, "prev_hash")? != pt.prev_hash
            || parse_hash(expect_str(value, "hash")?, "transition hash")? != pt.hash
            || expect_str(value, "from")? != pt.from_state
            || expect_str(value, "to")? != pt.to_state
            || expect_str(value, "run_id")? != pt.owning_run_id.as_deref().unwrap_or("")
        {
            return Err(verify_error(format!(
                "period transition {} {label} disagrees with the period transition log",
                pt.seq
            )));
        }
    }
    if expect_u64(payload, "log_seq")? != pt.seq || expect_u64(header_pt, "log_seq")? != pt.seq {
        return Err(verify_error(format!(
            "period transition {} op/header log_seq disagrees",
            pt.seq
        )));
    }
    if expect_str(payload, "actor")? != pt.actor || expect_str(payload, "ts")? != pt.ts {
        return Err(verify_error(format!(
            "period transition {} actor/time disagrees",
            pt.seq
        )));
    }
    for key in [
        "sent_hash",
        "receipt_unique_identifier",
        "receipt_accepted_timestamp",
        "manual_channel",
        "manual_evidence_ref",
        "remote_status_evidence_ref",
    ] {
        let row_value = match key {
            "sent_hash" => pt.sent_hash.clone(),
            "receipt_unique_identifier" => pt.receipt_unique_identifier.clone(),
            "receipt_accepted_timestamp" => pt.receipt_accepted_timestamp.clone(),
            "manual_channel" => pt.manual_channel.clone(),
            "manual_evidence_ref" => pt.manual_evidence_ref.clone(),
            _ => pt.remote_status_evidence_ref.clone(),
        };
        if expect_opt_str(payload, key)? != row_value {
            return Err(verify_error(format!(
                "period transition {} payload {key} disagrees with log",
                pt.seq
            )));
        }
    }
    if expect_opt_u64(header_pt, "old_h")? != expect_opt_u64(payload, "old_h")? {
        return Err(verify_error(format!(
            "period transition {} old_h disagrees between header and op",
            pt.seq
        )));
    }
    if expect_opt_str(header_pt, "close_inputs_hash")?
        != expect_opt_str(payload, "close_inputs_hash")?
    {
        return Err(verify_error(format!(
            "period transition {} close_inputs_hash disagrees between header and op",
            pt.seq
        )));
    }
    Ok(())
}

fn check_registry_final_numbers(
    conn: &Connection,
    vouchers: &BTreeMap<String, VoucherState>,
) -> Result<(), LedgerError> {
    let actual = read_actual_final_numbers(conn)?;
    if actual.len() != vouchers.len() {
        return Err(verify_error(format!(
            "voucher_registry count {} disagrees with number replay count {}",
            actual.len(),
            vouchers.len()
        )));
    }
    for (id, voucher) in vouchers {
        match actual.get(id) {
            Some(Some(number)) if Some(*number) == voucher.final_no => {}
            Some(None) if voucher.final_no.is_none() => {}
            Some(other) => {
                return Err(verify_error(format!(
                    "voucher {id} final_no {other:?} disagrees with replayed number {:?}",
                    voucher.final_no
                )));
            }
            None => {
                return Err(verify_error(format!(
                    "voucher_registry lacks replayed voucher {id}"
                )));
            }
        }
    }
    Ok(())
}

pub(crate) fn verify_numbering(conn: &Connection) -> Result<(), LedgerError> {
    let changesets = read_changesets(conn)?;
    let contents = read_contents(conn)?;
    let pts = read_period_transitions(conn)?;
    let mut pt_by_seq: BTreeMap<u64, &Pt> = BTreeMap::new();
    for pt in &pts {
        if pt_by_seq.insert(pt.seq, pt).is_some() {
            return Err(verify_error("duplicate period transition seq"));
        }
    }
    let mut vouchers: BTreeMap<String, VoucherState> = BTreeMap::new();
    let mut period_heads: BTreeMap<String, (u64, Hash, Option<String>, String, bool)> =
        BTreeMap::new();
    let mut claimed_pts: BTreeSet<u64> = BTreeSet::new();
    let mut last_log_seq = 0u64;
    let mut last_log_hash = Hash::zero();

    for cs in &changesets {
        let header: Value = serde_json::from_slice(&cs.header)
            .map_err(|e| verify_error(format!("changeset {} header is not JSON: {e}", cs.seq)))?;
        let header_kind = expect_str(&header, "kind")?;
        if header_kind != "voucher_change" && header_kind != "period_change" {
            return Err(verify_error(format!(
                "changeset {} has unknown kind {header_kind:?}",
                cs.seq
            )));
        }
        let header_head = header.get("period_head").ok_or_else(|| {
            verify_error(format!("changeset {} header lacks period_head", cs.seq))
        })?;
        let claimed_seq = expect_u64(header_head, "seq")?;
        let claimed_hash = parse_hash(expect_str(header_head, "hash")?, "period_head")?;
        if claimed_seq != last_log_seq || claimed_hash != last_log_hash {
            return Err(verify_error(format!(
                "changeset {} period_head (seq {claimed_seq}) does not equal the transition head established by preceding changesets (seq {last_log_seq})",
                cs.seq
            )));
        }
        let has_period_op = cs.ops.iter().any(|op| op.kind == "period.transition");
        let has_voucher_op = cs.ops.iter().any(|op| {
            matches!(
                op.kind.as_str(),
                "voucher.create" | "voucher.revise" | "voucher.void" | "voucher.restore"
            )
        });
        if has_period_op && has_voucher_op {
            return Err(verify_error(format!(
                "changeset {} mixes period and voucher operations",
                cs.seq
            )));
        }
        if header_kind == "period_change" && !has_period_op {
            return Err(verify_error(format!(
                "period_change changeset {} has no period.transition operation",
                cs.seq
            )));
        }
        if header_kind == "voucher_change" && has_period_op {
            return Err(verify_error(format!(
                "voucher_change changeset {} carries a period.transition operation",
                cs.seq
            )));
        }
        if header_kind == "period_change" && has_voucher_op {
            return Err(verify_error(format!(
                "period_change changeset {} carries a voucher operation",
                cs.seq
            )));
        }

        if header_kind == "voucher_change" {
            for op in &cs.ops {
                let payload: Value = serde_json::from_slice(&op.payload).map_err(|e| {
                    verify_error(format!(
                        "changeset {} op {} payload is not JSON: {e}",
                        cs.seq, op.idx
                    ))
                })?;
                if expect_u64(&payload, "format_version")? != 1 {
                    return Err(verify_error(format!(
                        "changeset {} op {} wrong format version",
                        cs.seq, op.idx
                    )));
                }
                match op.kind.as_str() {
                    "voucher.create" => {
                        let id = op.id.clone().ok_or_else(|| {
                            verify_error(format!("changeset {} create lacks id", cs.seq))
                        })?;
                        if vouchers.contains_key(&id) {
                            return Err(verify_error(format!(
                                "changeset {} creates voucher {id} twice",
                                cs.seq
                            )));
                        }
                        let content_seq = expect_u64(&payload, "content_seq")?;
                        let content = contents.get(&content_seq).ok_or_else(|| {
                            verify_error(format!(
                                "changeset {} create {id} names missing content {content_seq}",
                                cs.seq
                            ))
                        })?;
                        if content.id != id {
                            return Err(verify_error(format!(
                                "changeset {} create {id} content belongs to {}",
                                cs.seq, content.id
                            )));
                        }
                        let after = payload.get("after").ok_or_else(|| {
                            verify_error(format!("changeset {} create lacks after", cs.seq))
                        })?;
                        if expect_opt_u64(after, "final_no")?.is_some() {
                            return Err(verify_error(format!(
                                "changeset {} create {id} carries a number",
                                cs.seq
                            )));
                        }
                        vouchers.insert(
                            id.clone(),
                            VoucherState {
                                id,
                                state: "live".into(),
                                version: 1,
                                content_seq,
                                content_hash: content.hash,
                                final_no: None,
                                created_cs: cs.seq,
                                created_idx: op.idx,
                            },
                        );
                    }
                    "voucher.revise" => {
                        let id = op.id.clone().ok_or_else(|| {
                            verify_error(format!("changeset {} revise lacks id", cs.seq))
                        })?;
                        let current = vouchers.get(&id).cloned().ok_or_else(|| {
                            verify_error(format!("changeset {} revises unknown {id}", cs.seq))
                        })?;
                        let content_seq = expect_u64(&payload, "content_seq")?;
                        let content = contents.get(&content_seq).ok_or_else(|| {
                            verify_error(format!(
                                "changeset {} revise {id} names missing content {content_seq}",
                                cs.seq
                            ))
                        })?;
                        if content.id != id {
                            return Err(verify_error(format!(
                                "changeset {} revise {id} content belongs to {}",
                                cs.seq, content.id
                            )));
                        }
                        let after = payload.get("after").ok_or_else(|| {
                            verify_error(format!("changeset {} revise lacks after", cs.seq))
                        })?;
                        if expect_opt_u64(after, "final_no")? != current.final_no {
                            return Err(verify_error(format!(
                                "changeset {} revise {id} changes its final number",
                                cs.seq
                            )));
                        }
                        let version = expect_u64(after, "version")?;
                        if version != current.version + 1 {
                            return Err(verify_error(format!(
                                "changeset {} revise {id} version is not previous+1",
                                cs.seq
                            )));
                        }
                        vouchers.insert(
                            id.clone(),
                            VoucherState {
                                state: "live".into(),
                                version,
                                content_seq,
                                content_hash: content.hash,
                                ..current
                            },
                        );
                    }
                    "voucher.void" => {
                        let id = op.id.clone().ok_or_else(|| {
                            verify_error(format!("changeset {} void lacks id", cs.seq))
                        })?;
                        let current = vouchers.get(&id).cloned().ok_or_else(|| {
                            verify_error(format!("changeset {} voids unknown {id}", cs.seq))
                        })?;
                        let after = payload.get("after").ok_or_else(|| {
                            verify_error(format!("changeset {} void lacks after", cs.seq))
                        })?;
                        if expect_opt_u64(after, "final_no")? != current.final_no {
                            return Err(verify_error(format!(
                                "changeset {} void {id} changes its final number",
                                cs.seq
                            )));
                        }
                        let version = expect_u64(after, "version")?;
                        if version != current.version + 1 {
                            return Err(verify_error(format!(
                                "changeset {} void {id} version is not previous+1",
                                cs.seq
                            )));
                        }
                        vouchers.insert(
                            id.clone(),
                            VoucherState {
                                state: "void".into(),
                                version,
                                ..current
                            },
                        );
                    }
                    "voucher.restore" => {
                        let id = op.id.clone().ok_or_else(|| {
                            verify_error(format!("changeset {} restore lacks id", cs.seq))
                        })?;
                        let current = vouchers.get(&id).cloned().ok_or_else(|| {
                            verify_error(format!("changeset {} restores unknown {id}", cs.seq))
                        })?;
                        let after = payload.get("after").ok_or_else(|| {
                            verify_error(format!("changeset {} restore lacks after", cs.seq))
                        })?;
                        if expect_opt_u64(after, "final_no")? != current.final_no {
                            return Err(verify_error(format!(
                                "changeset {} restore {id} changes its final number",
                                cs.seq
                            )));
                        }
                        let version = expect_u64(after, "version")?;
                        if version != current.version + 1 {
                            return Err(verify_error(format!(
                                "changeset {} restore {id} version is not previous+1",
                                cs.seq
                            )));
                        }
                        vouchers.insert(
                            id.clone(),
                            VoucherState {
                                state: "live".into(),
                                version,
                                ..current
                            },
                        );
                    }
                    "number.assigned" => {
                        return Err(verify_error(format!(
                            "changeset {} assigns a number outside a period close",
                            cs.seq
                        )));
                    }
                    _ => {
                        // Other slices' voucher_change operations are verified by
                        // their own replay; this pass owns period/number state.
                    }
                }
            }
            continue;
        }

        // Period transition changeset: op 0 is the transition, the rest may only
        // be number.assigned operations of a Closing→Sealed close.
        if cs.ops.is_empty() || cs.ops[0].kind != "period.transition" {
            return Err(verify_error(format!(
                "period changeset {} does not start with period.transition",
                cs.seq
            )));
        }
        if cs.ops[0].id.is_some() {
            return Err(verify_error(format!(
                "period changeset {} transition op must not have a voucher id",
                cs.seq
            )));
        }
        let next_seq = last_log_seq + 1;
        let pt = pt_by_seq.get(&next_seq).copied().ok_or_else(|| {
            verify_error(format!(
                "period changeset {} records a transition missing from period_transition seq {next_seq}",
                cs.seq
            ))
        })?;
        if !claimed_pts.insert(pt.seq) {
            return Err(verify_error(format!(
                "period transition {} is claimed by two changesets",
                pt.seq
            )));
        }
        let payload: Value = serde_json::from_slice(&cs.ops[0].payload)
            .map_err(|e| verify_error(format!("changeset {} transition payload: {e}", cs.seq)))?;
        if expect_u64(&payload, "format_version")? != 1 {
            return Err(verify_error(format!(
                "changeset {} transition wrong format version",
                cs.seq
            )));
        }
        check_header_transition(&header, &payload, pt, last_log_seq, last_log_hash)?;

        let head = period_heads.get(&pt.period_id).cloned().unwrap_or((
            0,
            Hash::zero(),
            None,
            "Open".into(),
            false,
        ));
        if pt.period_seq != head.0 + 1 || pt.prev_hash != head.1 {
            return Err(verify_error(format!(
                "period {} transition {} does not chain from the previous period head",
                pt.period_id, pt.period_seq
            )));
        }
        if pt.from_state != head.3 {
            return Err(verify_error(format!(
                "period {} transition {} from_state {} does not follow {}",
                pt.period_id, pt.period_seq, pt.from_state, head.3
            )));
        }
        let legal = matches!(
            (pt.from_state.as_str(), pt.to_state.as_str()),
            ("Open", "Closing")
                | ("Closing", "Sealed")
                | ("Closing", "Open")
                | ("Sealed", "Open")
                | ("Sealed", "Closing")
                | ("Sealed", "Sealed")
        );
        if !legal {
            return Err(verify_error(format!(
                "period {} transition {} is an illegal edge {}→{}",
                pt.period_id, pt.period_seq, pt.from_state, pt.to_state
            )));
        }
        let owner_bound_edge = matches!(
            (pt.from_state.as_str(), pt.to_state.as_str()),
            ("Closing", "Sealed")
                | ("Closing", "Open")
                | ("Sealed", "Open")
                | ("Sealed", "Closing")
        );
        if owner_bound_edge && pt.owning_run_id.is_none() {
            return Err(verify_error(format!(
                "period {} transition {} requires an owning run",
                pt.period_id, pt.period_seq
            )));
        }
        if owner_bound_edge && pt.owning_run_id != head.2 {
            return Err(verify_error(format!(
                "period {} transition {} from {} to {} changes owner from {:?} to {:?} without authority",
                pt.period_id, pt.period_seq, pt.from_state, pt.to_state, head.2, pt.owning_run_id
            )));
        }
        let recomputed = period_transition_hash(
            &head.1,
            &pt.period_id,
            pt.period_seq,
            &pt.from_state,
            &pt.to_state,
            pt.owning_run_id.as_deref(),
            pt.sent_hash.as_deref(),
            pt.receipt_unique_identifier.as_deref(),
            pt.receipt_accepted_timestamp.as_deref(),
            pt.manual_channel.as_deref(),
            pt.manual_evidence_ref.as_deref(),
            pt.remote_status_evidence_ref.as_deref(),
            &pt.actor,
            &pt.ts,
        );
        if recomputed != pt.hash {
            return Err(verify_error(format!(
                "period transition {} hash does not bind its fields",
                pt.seq
            )));
        }
        let new_filed = head.4 || (pt.from_state == "Sealed" && pt.to_state == "Sealed");
        let after = payload.get("after_period").ok_or_else(|| {
            verify_error(format!("period transition {} lacks after_period", pt.seq))
        })?;
        if expect_str(after, "period_id")? != pt.period_id
            || expect_str(after, "state")? != pt.to_state
            || expect_opt_str(after, "owning_run_id")? != pt.owning_run_id
            || after.get("vat_filed").and_then(Value::as_bool) != Some(new_filed)
            || expect_u64(after, "head_seq")? != pt.period_seq
            || parse_hash(expect_str(after, "head_hash")?, "after_period head_hash")? != pt.hash
        {
            return Err(verify_error(format!(
                "period transition {} after_period disagrees with the transition row",
                pt.seq
            )));
        }
        period_heads.insert(
            pt.period_id.clone(),
            (
                pt.period_seq,
                pt.hash,
                pt.owning_run_id.clone(),
                pt.to_state.clone(),
                new_filed,
            ),
        );
        last_log_seq = pt.seq;
        last_log_hash = pt.hash;

        let header_pt = header
            .get("period_transition")
            .ok_or_else(|| verify_error("period change header lacks period_transition"))?;
        let observed_old_h = expect_opt_u64(header_pt, "old_h")?;
        let close_inputs_hash = expect_opt_str(header_pt, "close_inputs_hash")?;
        let is_close = pt.from_state == "Closing" && pt.to_state == "Sealed";
        let mut expected: Vec<(VoucherState, u64)> = Vec::new();
        if is_close {
            let h = vouchers
                .values()
                .filter_map(|v| v.final_no)
                .max()
                .unwrap_or(0);
            if observed_old_h != Some(h) {
                return Err(verify_error(format!(
                    "changeset {} close old_h {:?} disagrees with previous maximum {h}",
                    cs.seq, observed_old_h
                )));
            }
            let period = PeriodId::parse(&pt.period_id)?;
            let mut members: Vec<(&VoucherState, &ContentInfo)> = vouchers
                .values()
                .filter(|v| v.state == "live")
                .filter_map(|v| {
                    contents
                        .get(&v.content_seq)
                        .filter(|c| period.contains(c.posting_date))
                        .map(|c| (v, c))
                })
                .collect();
            members.sort_by_key(|(v, c)| (c.posting_date, v.created_cs, v.created_idx));
            let unnumbered: Vec<&VoucherState> = members
                .into_iter()
                .map(|(v, _)| v)
                .filter(|v| v.final_no.is_none())
                .collect();
            let count = unnumbered.len() as u64;
            if h.checked_add(count)
                .is_none_or(|last| last > i64::MAX as u64)
            {
                return Err(verify_error(format!(
                    "changeset {} close overflows the permanent number space",
                    cs.seq
                )));
            }
            for (rank, voucher) in unnumbered.into_iter().enumerate() {
                let number = h
                    .checked_add(rank as u64 + 1)
                    .ok_or_else(|| verify_error("number overflow"))?;
                expected.push((voucher.clone(), number));
            }
        } else {
            if observed_old_h.is_some() {
                return Err(verify_error(format!(
                    "changeset {} non-close transition carries old_h",
                    cs.seq
                )));
            }
            if close_inputs_hash.is_some() {
                return Err(verify_error(format!(
                    "changeset {} non-close transition carries close_inputs_hash",
                    cs.seq
                )));
            }
        }
        if close_inputs_hash
            .as_deref()
            .is_some_and(|s| s.trim().is_empty())
        {
            return Err(verify_error(format!(
                "changeset {} close_inputs_hash is blank",
                cs.seq
            )));
        }

        let assignment_ops = &cs.ops[1..];
        if assignment_ops.len() != expected.len() {
            return Err(verify_error(format!(
                "changeset {} assigns {} numbers for {} live unnumbered members of {}",
                cs.seq,
                assignment_ops.len(),
                expected.len(),
                pt.period_id
            )));
        }
        for (op, (expected_voucher, expected_number)) in assignment_ops.iter().zip(expected) {
            if op.kind != "number.assigned" {
                return Err(verify_error(format!(
                    "changeset {} has unexpected operation {} after close transition",
                    cs.seq, op.kind
                )));
            }
            let op_id = op.id.as_deref().ok_or_else(|| {
                verify_error(format!("changeset {} assignment lacks voucher id", cs.seq))
            })?;
            if op_id != expected_voucher.id {
                return Err(verify_error(format!(
                    "changeset {} assignments are not in required membership order: expected {}, got {op_id}",
                    cs.seq, expected_voucher.id
                )));
            }
            let payload: Value = serde_json::from_slice(&op.payload)
                .map_err(|e| verify_error(format!("assignment payload: {e}")))?;
            if expect_u64(&payload, "format_version")? != 1 {
                return Err(verify_error("assignment wrong format version"));
            }
            if expect_str(&payload, "id")? != expected_voucher.id
                || expect_str(&payload, "period")? != pt.period_id
                || expect_u64(&payload, "number")? != expected_number
                || expect_opt_u64(&payload, "old_h")? != observed_old_h
                || expect_u64(&payload, "version")? != expected_voucher.version
                || expect_u64(&payload, "content_seq")? != expected_voucher.content_seq
                || parse_hash(expect_str(&payload, "hash")?, "assignment hash")?
                    != expected_voucher.content_hash
            {
                return Err(verify_error(format!(
                    "changeset {} assignment for {} disagrees with recomputed membership/number {expected_number}",
                    cs.seq, expected_voucher.id
                )));
            }
            let before = payload
                .get("before")
                .ok_or_else(|| verify_error("assignment lacks before"))?;
            let after = payload
                .get("after")
                .ok_or_else(|| verify_error("assignment lacks after"))?;
            if expect_opt_u64(before, "final_no")?.is_some()
                || expect_opt_u64(after, "final_no")? != Some(expected_number)
            {
                return Err(verify_error(format!(
                    "changeset {} assignment for {} does not update null to {expected_number}",
                    cs.seq, expected_voucher.id
                )));
            }
            let voucher = vouchers.get_mut(&expected_voucher.id).ok_or_else(|| {
                verify_error(format!(
                    "changeset {} assignment names unknown voucher {}",
                    cs.seq, expected_voucher.id
                ))
            })?;
            if voucher.final_no.is_some() {
                return Err(verify_error(format!(
                    "changeset {} reassigns already numbered voucher {}",
                    cs.seq, expected_voucher.id
                )));
            }
            voucher.final_no = Some(expected_number);
        }
    }

    if claimed_pts.len() != pts.len() {
        return Err(verify_error(format!(
            "period_transition has {} rows but changesets bind {}",
            pts.len(),
            claimed_pts.len()
        )));
    }
    if last_log_seq != pts.len() as u64 {
        return Err(verify_error("period_transition global sequence has a gap"));
    }
    check_registry_final_numbers(conn, &vouchers)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CreateVoucherRequest, EditableVouchersGate, Ledger, VoucherChangeActor, VoucherChangeMeta,
    };
    use aggountant_domain::PolicySet;
    use aggountant_model::{AccountId, Currency, Money, Posting, Side, VoucherDraft};
    use rusqlite::params;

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
            "Synthetic verifier item".into(),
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
                id: "fictional-closer".into(),
            },
            principal: "Esimerkki Oy".into(),
            reason: "verifier tamper test".into(),
        }
    }

    fn closed_home() -> (tempfile::TempDir, u64, String, String) {
        let home = tempfile::tempdir().unwrap();
        let ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        let mut ids = Vec::new();
        for (index, amount) in ["10.00", "20.00"].iter().enumerate() {
            let created = ledger
                .create_voucher(&CreateVoucherRequest {
                    change: meta(&format!("create-{index}")),
                    draft: draft(amount),
                    natural_keys: vec![format!("synthetic:verify:{index}")],
                    producer: "voucher".into(),
                    policy_set: PolicySet::default(),
                    source_fingerprint: None,
                })
                .unwrap();
            ids.push(created.vouchers[0].id.clone());
        }
        let period = PeriodId::parse("2026-01").unwrap();
        let auth = ledger.begin_close(&period, "close-run", "closer").unwrap();
        let approval = ledger.period_close_approval(&period).unwrap();
        let closed = ledger
            .seal_period_with_approval(&period, &auth, &approval, &meta("close"))
            .unwrap();
        drop(ledger);
        (home, closed.changeset_seq, ids[0].clone(), ids[1].clone())
    }

    fn copy_home(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let dst = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_home(&entry.path(), &dst);
            } else {
                std::fs::copy(entry.path(), dst).unwrap();
            }
        }
    }

    fn opening_connection(home: &std::path::Path) -> Connection {
        let conn = Connection::open(home.join("fiscal.sqlite")).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys=OFF;
             DROP TRIGGER IF EXISTS changeset_no_update;
             DROP TRIGGER IF EXISTS changeset_op_no_update;
             DROP TRIGGER IF EXISTS changeset_op_no_delete;
             DROP TRIGGER IF EXISTS voucher_registry_immutable;
             DROP INDEX IF EXISTS changeset_op_one_state_per_id;",
        )
        .unwrap();
        conn
    }

    fn assignment_rows(conn: &Connection, cs: u64) -> Vec<(u64, String, Vec<u8>)> {
        conn.prepare(
            "SELECT idx, id, payload FROM changeset_op WHERE cs = ?1 AND kind = 'number.assigned' ORDER BY idx",
        )
        .unwrap()
        .query_map(params![cs as i64], |r| {
            Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?, r.get::<_, Vec<u8>>(2)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
    }

    fn write_payload(conn: &Connection, cs: u64, idx: u64, payload: &Value) {
        let bytes = serde_json::to_vec(payload).unwrap();
        conn.execute(
            "UPDATE changeset_op SET payload = ?1 WHERE cs = ?2 AND idx = ?3",
            params![bytes, cs as i64, idx as i64],
        )
        .unwrap();
    }

    #[test]
    fn verifier_rejects_swapped_dense_numbers() {
        let (base, cs, id_a, id_b) = closed_home();
        let dir = tempfile::tempdir().unwrap();
        copy_home(base.path(), dir.path());
        let conn = opening_connection(dir.path());
        let rows = assignment_rows(&conn, cs);
        let mut payload_a: Value = serde_json::from_slice(&rows[0].2).unwrap();
        let mut payload_b: Value = serde_json::from_slice(&rows[1].2).unwrap();
        payload_a["number"] = Value::from(2u64);
        payload_a["after"]["final_no"] = Value::from(2u64);
        payload_b["number"] = Value::from(1u64);
        payload_b["after"]["final_no"] = Value::from(1u64);
        write_payload(&conn, cs, rows[0].0, &payload_a);
        write_payload(&conn, cs, rows[1].0, &payload_b);
        conn.execute("UPDATE voucher_registry SET final_no = NULL", [])
            .unwrap();
        conn.execute(
            "UPDATE voucher_registry SET final_no = 2 WHERE id = ?1",
            params![id_a],
        )
        .unwrap();
        conn.execute(
            "UPDATE voucher_registry SET final_no = 1 WHERE id = ?1",
            params![id_b],
        )
        .unwrap();
        let err = verify_numbering(&conn).unwrap_err();
        assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN", "{err}");
    }

    #[test]
    fn verifier_rejects_omitted_duplicate_early_and_reassigned_numbers() {
        // Omitted: remove the second assignment and clear its registry number.
        let (base, cs, _id_a, id_b) = closed_home();
        let dir = tempfile::tempdir().unwrap();
        copy_home(base.path(), dir.path());
        let conn = opening_connection(dir.path());
        let rows = assignment_rows(&conn, cs);
        conn.execute(
            "DELETE FROM changeset_op WHERE cs = ?1 AND idx = ?2",
            params![cs as i64, rows[1].0 as i64],
        )
        .unwrap();
        conn.execute(
            "UPDATE voucher_registry SET final_no = NULL WHERE id = ?1",
            params![id_b],
        )
        .unwrap();
        assert!(verify_numbering(&conn).is_err());

        // Duplicate: insert a second assignment op for the same voucher.
        let dir = tempfile::tempdir().unwrap();
        copy_home(base.path(), dir.path());
        let conn = opening_connection(dir.path());
        let rows = assignment_rows(&conn, cs);
        let mut duplicate: Value = serde_json::from_slice(&rows[0].2).unwrap();
        duplicate["number"] = Value::from(2u64);
        duplicate["after"]["final_no"] = Value::from(2u64);
        conn.execute(
            "INSERT INTO changeset_op(cs, idx, kind, id, payload) VALUES(?1, ?2, 'number.assigned', ?3, ?4)",
            params![
                cs as i64,
                3i64,
                rows[0].1,
                serde_json::to_vec(&duplicate).unwrap()
            ],
        )
        .unwrap();
        assert!(verify_numbering(&conn).is_err());

        // Reassigned: change the first assignment to a later number.
        let dir = tempfile::tempdir().unwrap();
        copy_home(base.path(), dir.path());
        let conn = opening_connection(dir.path());
        let rows = assignment_rows(&conn, cs);
        let mut reassigned: Value = serde_json::from_slice(&rows[0].2).unwrap();
        reassigned["number"] = Value::from(3u64);
        reassigned["after"]["final_no"] = Value::from(3u64);
        write_payload(&conn, cs, rows[0].0, &reassigned);
        conn.execute(
            "UPDATE voucher_registry SET final_no = 3 WHERE id = ?1",
            params![rows[0].1],
        )
        .unwrap();
        assert!(verify_numbering(&conn).is_err());

        // Early: insert a number.assigned operation into the Open→Closing
        // changeset, which has no ranked members.
        let home = tempfile::tempdir().unwrap();
        let ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        let created = ledger
            .create_voucher(&CreateVoucherRequest {
                change: meta("create-1"),
                draft: draft("10.00"),
                natural_keys: vec!["synthetic:early".into()],
                producer: "voucher".into(),
                policy_set: PolicySet::default(),
                source_fingerprint: None,
            })
            .unwrap();
        let id = created.vouchers[0].id.clone();
        let period = PeriodId::parse("2026-01").unwrap();
        let begin = ledger.begin_close(&period, "close-run", "closer").unwrap();
        drop(begin);
        let begin_cs: u64 = Connection::open(home.path().join("fiscal.sqlite"))
            .unwrap()
            .query_row(
                "SELECT seq FROM changeset ORDER BY seq DESC LIMIT 1",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap() as u64;
        let conn = opening_connection(home.path());
        let payload = serde_json::json!({
            "format_version": 1,
            "id": id,
            "period": "2026-01",
            "number": 1,
            "old_h": null,
            "version": 1,
            "content_seq": 1,
            "hash": "0000000000000000000000000000000000000000000000000000000000000000",
            "before": {"final_no": null},
            "after": {"final_no": 1},
        });
        conn.execute(
            "INSERT INTO changeset_op(cs, idx, kind, id, payload) VALUES(?1, 1, 'number.assigned', ?2, ?3)",
            params![begin_cs as i64, id, serde_json::to_vec(&payload).unwrap()],
        )
        .unwrap();
        let err = verify_numbering(&conn).unwrap_err();
        assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN", "{err}");
    }
    #[test]
    fn verifier_rejects_a_stale_period_head_on_a_voucher_changeset() {
        let (base, _cs, _id_a, _id_b) = closed_home();
        // Add an ordinary February voucher changeset after the January close.
        let ledger = Ledger::open_with_gate(base.path(), EditableVouchersGate::Enabled).unwrap();
        let created = ledger
            .create_voucher(&CreateVoucherRequest {
                change: meta("create-feb"),
                draft: {
                    let date = Date::parse("2026-02-15").unwrap();
                    let line = |account: &str, side: Side| Posting {
                        account: AccountId::new(account).unwrap(),
                        amount: Money::parse("30.00", eur()).unwrap(),
                        side,
                        vat_code: None,
                    };
                    VoucherDraft::new(
                        date,
                        date,
                        "Synthetic February item".into(),
                        vec![line("7690", Side::Debit), line("1910", Side::Credit)],
                        None,
                    )
                    .unwrap()
                },
                natural_keys: vec!["synthetic:verify:feb".into()],
                producer: "voucher".into(),
                policy_set: PolicySet::default(),
                source_fingerprint: None,
            })
            .unwrap();
        drop(created);
        drop(ledger);
        let conn = opening_connection(base.path());
        let last_seq: u64 = conn
            .query_row("SELECT MAX(seq) FROM changeset", [], |r| r.get::<_, i64>(0))
            .unwrap() as u64;
        let header: Vec<u8> = conn
            .query_row(
                "SELECT header FROM changeset WHERE seq = ?1",
                params![last_seq as i64],
                |r| r.get(0),
            )
            .unwrap();
        let mut header_value: Value = serde_json::from_slice(&header).unwrap();
        header_value["period_head"] = serde_json::json!({
            "seq": 0,
            "hash": Hash::zero().to_hex(),
        });
        let bytes = crate::store::voucher_journal::canonical_json(&header_value).unwrap();
        conn.execute(
            "UPDATE changeset SET header = ?1 WHERE seq = ?2",
            params![bytes, last_seq as i64],
        )
        .unwrap();
        let err = verify_numbering(&conn).unwrap_err();
        assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN", "{err}");
        assert!(err.to_string().contains("period_head"), "{err}");
    }

    #[test]
    fn verifier_rejects_a_close_that_changes_the_owning_run() {
        let (base, cs, _id_a, _id_b) = closed_home();
        let conn = opening_connection(base.path());
        let (prev_hash_blob, period_id, seq_blob, from_state, to_state, actor, ts): (
            Vec<u8>,
            String,
            Vec<u8>,
            String,
            String,
            String,
            String,
        ) = conn
            .query_row(
                "SELECT prev_hash, period_id, hash, from_state, to_state, actor, ts
                 FROM period_transition WHERE period_id = '2026-01' AND from_state = 'Closing' AND to_state = 'Sealed'",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .unwrap();
        let prev_hash = blob_hash(&prev_hash_blob, "prev").unwrap();
        let old_hash = blob_hash(&seq_blob, "hash").unwrap();
        let new_hash = period_transition_hash(
            &prev_hash,
            &period_id,
            2,
            &from_state,
            &to_state,
            Some("run-intruder"),
            None,
            None,
            None,
            None,
            None,
            None,
            &actor,
            &ts,
        );
        conn.execute(
            "UPDATE period_transition SET owning_run_id = 'run-intruder', hash = ?1
             WHERE period_id = ?2 AND from_state = 'Closing' AND to_state = 'Sealed'",
            params![new_hash.as_bytes().as_slice(), period_id],
        )
        .unwrap();
        conn.execute(
            "UPDATE period SET owning_run_id = 'run-intruder', head_hash = ?1 WHERE period_id = ?2",
            params![new_hash.as_bytes().as_slice(), period_id],
        )
        .unwrap();
        let header: Vec<u8> = conn
            .query_row(
                "SELECT header FROM changeset WHERE seq = ?1",
                params![cs as i64],
                |r| r.get(0),
            )
            .unwrap();
        let mut header_value: Value = serde_json::from_slice(&header).unwrap();
        header_value["period_transition"]["run_id"] = Value::from("run-intruder");
        header_value["period_transition"]["hash"] = Value::from(new_hash.to_hex());
        conn.execute(
            "UPDATE changeset SET header = ?1 WHERE seq = ?2",
            params![
                crate::store::voucher_journal::canonical_json(&header_value).unwrap(),
                cs as i64
            ],
        )
        .unwrap();
        let ops: Vec<(u64, String, Vec<u8>)> = conn
            .prepare("SELECT idx, kind, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx")
            .unwrap()
            .query_map(params![cs as i64], |r| {
                Ok((r.get::<_, i64>(0)? as u64, r.get(1)?, r.get(2)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        for (idx, kind, payload) in ops {
            if kind != "period.transition" {
                continue;
            }
            let mut payload_value: Value = serde_json::from_slice(&payload).unwrap();
            payload_value["run_id"] = Value::from("run-intruder");
            payload_value["hash"] = Value::from(new_hash.to_hex());
            conn.execute(
                "UPDATE changeset_op SET payload = ?1 WHERE cs = ?2 AND idx = ?3",
                params![
                    crate::store::voucher_journal::canonical_json(&payload_value).unwrap(),
                    cs as i64,
                    idx as i64
                ],
            )
            .unwrap();
        }
        let _ = old_hash;
        let err = verify_numbering(&conn).unwrap_err();
        assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN", "{err}");
        assert!(err.to_string().contains("owner"), "{err}");
    }
}
