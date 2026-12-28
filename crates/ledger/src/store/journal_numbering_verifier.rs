//! Independent replay of journal period boundaries, slot tenures and number
//! locks (R4a). Reads the SQLite rows itself and shares no replay helper with
//! the writer; it proves reservations are the smallest free numbers at posting,
//! releases only unlocked tenures, locks never move a number, and every close
//! locks exactly the newly locked live membership its changeset binds.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde_json::Value;

use aggountant_model::{Date, Hash, PeriodId, VoucherId};

use crate::error::LedgerError;
use crate::store::sqlite_fiscal::period_transition_hash;

fn verify_error(message: impl Into<String>) -> LedgerError {
    LedgerError::HashChainBroken(message.into())
}

fn blob_hash(bytes: &[u8], what: &str) -> Result<Hash, LedgerError> {
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| verify_error(format!("{what} is {} bytes, expected 32", bytes.len())))?;
    Ok(Hash::from_bytes(arr))
}

fn parse_hash(text: &str, what: &str) -> Result<Hash, LedgerError> {
    Hash::parse_hex(text).map_err(|error| verify_error(format!("invalid {what}: {error}")))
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

fn expect_opt_str<'a>(v: &'a Value, key: &str) -> Result<Option<&'a str>, LedgerError> {
    match v.get(key) {
        Some(Value::Null) | None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        _ => Err(verify_error(format!(
            "payload {key} is not a string or null"
        ))),
    }
}

struct RawOp {
    idx: u64,
    kind: String,
    payload: Value,
}

struct RawCs {
    seq: u64,
    header: Value,
    ops: Vec<RawOp>,
}

struct ContentInfo {
    id: String,
    posting_date: Date,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SlotState {
    slot_id: String,
    document_id: String,
    origin_cs: u64,
    current_entry_id: Option<String>,
    number: Option<u64>,
    tenure_cs: Option<u64>,
    tenure_idx: Option<u64>,
    locked: bool,
    lock_kind: Option<String>,
    lock_ref: Option<String>,
    lock_cs: Option<u64>,
    lock_idx: Option<u64>,
}

impl SlotState {
    fn from_value(v: &Value) -> Result<Self, LedgerError> {
        Ok(SlotState {
            slot_id: expect_str(v, "slot_id")?.to_string(),
            document_id: expect_str(v, "document_id")?.to_string(),
            origin_cs: expect_u64(v, "origin_cs")?,
            current_entry_id: expect_opt_str(v, "current_entry_id")?.map(str::to_string),
            number: v.get("number").and_then(Value::as_u64),
            tenure_cs: v.get("tenure_cs").and_then(Value::as_u64),
            tenure_idx: v.get("tenure_idx").and_then(Value::as_u64),
            locked: v.get("locked").and_then(Value::as_bool).unwrap_or(false),
            lock_kind: expect_opt_str(v, "lock_kind")?.map(str::to_string),
            lock_ref: expect_opt_str(v, "lock_ref")?.map(str::to_string),
            lock_cs: v.get("lock_cs").and_then(Value::as_u64),
            lock_idx: v.get("lock_idx").and_then(Value::as_u64),
        })
    }

    fn tenure(&self) -> Option<(u64, u64)> {
        match (self.tenure_cs, self.tenure_idx) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        }
    }
}

#[derive(Clone)]
struct EntryState {
    state: String,
    version: u64,
    content_seq: u64,
    content_hash: Hash,
    slot_id: Option<String>,
    created_cs: u64,
    created_idx: u64,
}

struct Replay {
    slots: BTreeMap<String, SlotState>,
    entries: BTreeMap<String, EntryState>,
    last_for_slot: BTreeMap<String, (u64, u64, String, u64, u64, u64)>,
    last_for_number: BTreeMap<u64, (u64, u64, String, String)>,
    claimed_pt: BTreeSet<u64>,
    per_period_last: BTreeMap<String, (u64, Hash)>,
    last_pt_seq: u64,
    last_pt_hash: Hash,
    period_transitions: BTreeMap<u64, Value>,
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
        let header: Value = serde_json::from_slice(&header)
            .map_err(|e| verify_error(format!("changeset {seq} header is not JSON: {e}")))?;
        let mut ops_stmt = conn.prepare(
            "SELECT idx, kind, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx ASC",
        )?;
        let ops = ops_stmt
            .query_map([seq as i64], |r| {
                Ok((
                    r.get::<_, i64>(0)? as u64,
                    r.get::<_, String>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut parsed = Vec::new();
        for (idx, kind, payload) in ops {
            let payload: Value = serde_json::from_slice(&payload).map_err(|e| {
                verify_error(format!("changeset {seq} op {idx} payload is not JSON: {e}"))
            })?;
            parsed.push(RawOp { idx, kind, payload });
        }
        out.push(RawCs {
            seq,
            header,
            ops: parsed,
        });
    }
    Ok(out)
}

fn read_contents(conn: &Connection) -> Result<BTreeMap<u64, ContentInfo>, LedgerError> {
    let mut stmt = conn
        .prepare("SELECT seq, id, hash, canonical_bytes FROM voucher_content ORDER BY seq ASC")?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)? as u64,
                r.get::<_, String>(1)?,
                r.get::<_, Vec<u8>>(2)?,
                r.get::<_, Vec<u8>>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = BTreeMap::new();
    for (seq, id, _hash_blob, canonical) in rows {
        let owner = VoucherId::parse(&id)?;
        let body = aggountant_wire::decode_voucher_entry(&canonical, &owner)?;
        let posting_date = match body {
            aggountant_model::VoucherEntryBody::Ordinary(body) => body.posting_date(),
            aggountant_model::VoucherEntryBody::Reversal(_) => Date::parse("1970-01-01").unwrap(),
        };
        out.insert(seq, ContentInfo { id, posting_date });
    }
    Ok(out)
}

fn read_period_transitions(conn: &Connection) -> Result<BTreeMap<u64, Value>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT seq, period_id, period_seq, from_state, to_state, owning_run_id,
                sent_hash, receipt_unique_identifier, receipt_accepted_timestamp,
                manual_channel, manual_evidence_ref, remote_status_evidence_ref,
                actor, ts, hash, prev_hash FROM period_transition ORDER BY seq ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)? as u64,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)? as u64,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, Option<String>>(10)?,
                r.get::<_, Option<String>>(11)?,
                r.get::<_, String>(12)?,
                r.get::<_, String>(13)?,
                r.get::<_, Vec<u8>>(14)?,
                r.get::<_, Vec<u8>>(15)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = BTreeMap::new();
    for (
        seq,
        period_id,
        period_seq,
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
        hash,
        prev_hash,
    ) in rows
    {
        out.insert(
            seq,
            serde_json::json!({
                "seq": seq,
                "period_id": period_id,
                "period_seq": period_seq,
                "from": from_state,
                "to": to_state,
                "owning_run_id": owning_run_id,
                "sent_hash": sent_hash,
                "receipt_unique_identifier": receipt_unique_identifier,
                "receipt_accepted_timestamp": receipt_accepted_timestamp,
                "manual_channel": manual_channel,
                "manual_evidence_ref": manual_evidence_ref,
                "remote_status_evidence_ref": remote_status_evidence_ref,
                "actor": actor,
                "ts": ts,
                "hash": blob_hash(&hash, "transition hash")?.to_hex(),
                "prev_hash": blob_hash(&prev_hash, "transition prev_hash")?.to_hex(),
            }),
        );
    }
    Ok(out)
}

fn read_actual_slots(conn: &Connection) -> Result<BTreeMap<String, SlotState>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT slot_id, document_id, origin_cs, current_entry_id, number,
                tenure_cs, tenure_idx, locked, lock_kind, lock_ref, lock_cs, lock_idx
         FROM voucher_slot ORDER BY slot_id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(SlotState {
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
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = BTreeMap::new();
    for row in rows {
        out.insert(row.slot_id.clone(), row);
    }
    Ok(out)
}

fn smallest_free(slots: &BTreeMap<String, SlotState>) -> u64 {
    let used: BTreeSet<u64> = slots.values().filter_map(|s| s.number).collect();
    let mut n = 1;
    while used.contains(&n) {
        n += 1;
    }
    n
}

fn expected_close_members(
    replay: &Replay,
    contents: &BTreeMap<u64, ContentInfo>,
    period: &str,
) -> Result<Vec<Value>, LedgerError> {
    let period_id = PeriodId::parse(period)?;
    let mut rows = Vec::new();
    for entry in replay.entries.values() {
        if entry.state != "live" {
            continue;
        }
        let Some(slot_id) = &entry.slot_id else {
            continue;
        };
        let Some(slot) = replay.slots.get(slot_id) else {
            return Err(verify_error(format!(
                "live entry {} names missing slot {slot_id}",
                entry.content_seq
            )));
        };
        if slot.current_entry_id.as_deref()
            != Some(
                contents
                    .get(&entry.content_seq)
                    .map(|c| c.id.as_str())
                    .unwrap_or(""),
            )
        {
            continue;
        }
        let Some(content) = contents.get(&entry.content_seq) else {
            continue;
        };
        if !period_id.contains(content.posting_date) {
            continue;
        }
        if slot.locked {
            continue;
        }
        let (tenure_cs, tenure_idx) = slot.tenure().ok_or_else(|| {
            verify_error(format!(
                "unlocked live slot {slot_id} has no tenure at close of {period}"
            ))
        })?;
        let number = slot.number.ok_or_else(|| {
            verify_error(format!(
                "unlocked live slot {slot_id} has no number at close of {period}"
            ))
        })?;
        rows.push((
            content.posting_date,
            entry.created_cs,
            entry.created_idx,
            content.id.clone(),
            serde_json::json!({
                "slot_id": slot_id,
                "entry_id": content.id,
                "version": entry.version,
                "content_hash": entry.content_hash.to_hex(),
                "number": number,
                "tenure_cs": tenure_cs,
                "tenure_idx": tenure_idx,
            }),
        ));
    }
    rows.sort_by(|a, b| (a.0, a.1, a.2, &a.3).cmp(&(b.0, b.1, b.2, &b.3)));
    Ok(rows.into_iter().map(|r| r.4).collect())
}

pub(crate) fn verify_numbering(conn: &Connection) -> Result<u64, LedgerError> {
    let changesets = read_changesets(conn)?;
    let contents = read_contents(conn)?;
    let period_transitions = read_period_transitions(conn)?;

    let mut replay = Replay {
        slots: BTreeMap::new(),
        entries: BTreeMap::new(),
        last_for_slot: BTreeMap::new(),
        last_for_number: BTreeMap::new(),
        claimed_pt: BTreeSet::new(),
        per_period_last: BTreeMap::new(),
        last_pt_seq: 0,
        last_pt_hash: Hash::zero(),
        period_transitions: period_transitions.clone(),
    };

    for cs in &changesets {
        // Header period head must equal the exact transition head left by all
        // preceding changesets (R3 review C1).
        let period_head = cs
            .header
            .get("period_head")
            .ok_or_else(|| verify_error(format!("changeset {} lacks period_head", cs.seq)))?;
        let head_seq = expect_u64(period_head, "seq")?;
        let head_hash = parse_hash(expect_str(period_head, "hash")?, "period_head hash")?;
        if head_seq != replay.last_pt_seq || head_hash != replay.last_pt_hash {
            return Err(verify_error(format!(
                "changeset {} period_head is ({}, {}), but the preceding log head is ({}, {})",
                cs.seq, head_seq, head_hash, replay.last_pt_seq, replay.last_pt_hash
            )));
        }

        // A seal's newly locked subset is part of the period.transition op and header.
        let mut allowed_new_locks: Option<Vec<Value>> = None;
        let mut seen_new_locks = 0usize;
        let mut close_period: Option<String> = None;

        for op in &cs.ops {
            let payload = &op.payload;
            match op.kind.as_str() {
                "voucher.create" => {
                    let after = payload
                        .get("after")
                        .ok_or_else(|| verify_error("voucher.create lacks after"))?;
                    let id = expect_str(after, "id")?.to_string();
                    let state = expect_str(after, "state")?;
                    if state != "live" {
                        return Err(verify_error(format!(
                            "voucher.create {} records state {state}",
                            after.get("id").and_then(Value::as_str).unwrap_or("?")
                        )));
                    }
                    let content_seq = expect_u64(after, "content_seq")?;
                    let content_hash = parse_hash(expect_str(payload, "hash")?, "create hash")?;
                    let slot_id = expect_opt_str(after, "slot_id")?.map(str::to_string);
                    let entry = EntryState {
                        state: "live".into(),
                        version: expect_u64(after, "version")?,
                        content_seq,
                        content_hash,
                        slot_id: slot_id.clone(),
                        created_cs: expect_u64(after, "created_cs")?,
                        created_idx: expect_u64(after, "created_idx")?,
                    };
                    if replay.entries.contains_key(&id) {
                        return Err(verify_error(format!(
                            "changeset {} creates entry {id} twice",
                            cs.seq
                        )));
                    }
                    replay.entries.insert(id.clone(), entry);
                    let slot_id = slot_id
                        .ok_or_else(|| verify_error(format!("voucher.create {id} has no slot")))?;
                    let before = payload.get("slot_before").unwrap_or(&Value::Null);
                    let after_slot = payload
                        .get("slot_after")
                        .ok_or_else(|| verify_error("voucher.create lacks slot_after"))?;
                    let after_slot = SlotState::from_value(after_slot)?;
                    if before.is_null() {
                        if replay.slots.contains_key(&slot_id) {
                            return Err(verify_error(format!(
                                "changeset {} creates an existing slot {slot_id}",
                                cs.seq
                            )));
                        }
                        if after_slot.current_entry_id.as_deref() != Some(id.as_str()) {
                            return Err(verify_error(format!(
                                "new slot {slot_id} does not point at its creating entry {id}"
                            )));
                        }
                        if after_slot.number.is_some()
                            || after_slot.tenure_cs.is_some()
                            || after_slot.tenure_idx.is_some()
                            || after_slot.locked
                            || after_slot.lock_kind.is_some()
                            || after_slot.lock_ref.is_some()
                            || after_slot.lock_cs.is_some()
                            || after_slot.lock_idx.is_some()
                            || after_slot.current_entry_id.as_deref() != Some(id.as_str())
                        {
                            return Err(verify_error(format!(
                                "new slot {slot_id} already carries a number, lock or wrong representative"
                            )));
                        }
                        replay.slots.insert(slot_id, after_slot);
                    } else {
                        let expected_before = SlotState::from_value(before)?;
                        let current = replay.slots.get(&slot_id).ok_or_else(|| {
                            verify_error(format!(
                                "changeset {} names missing slot {slot_id}",
                                cs.seq
                            ))
                        })?;
                        if current != &expected_before {
                            return Err(verify_error(format!(
                                "changeset {} slot {slot_id} before state disagrees with replay",
                                cs.seq
                            )));
                        }
                        let mut expected_after = expected_before.clone();
                        expected_after.current_entry_id = Some(id.clone());
                        expected_after.origin_cs = after_slot.origin_cs;
                        if after_slot != expected_after
                            || after_slot.current_entry_id.as_deref() != Some(id.as_str())
                        {
                            return Err(verify_error(format!(
                                "changeset {} create on slot {slot_id} changes immutable slot/tenure/lock fields",
                                cs.seq
                            )));
                        }
                        replay.slots.insert(slot_id, after_slot);
                    }
                }
                "voucher.retire" => {
                    let id = expect_str(payload, "id")?.to_string();
                    let entry = replay.entries.get_mut(&id).ok_or_else(|| {
                        verify_error(format!("changeset {} retires unknown entry {id}", cs.seq))
                    })?;
                    if entry.state != "live" || entry.version != 1 {
                        return Err(verify_error(format!(
                            "changeset {} retires {id} from state {} version {}",
                            cs.seq, entry.state, entry.version
                        )));
                    }
                    let target = payload
                        .get("target_snapshot")
                        .ok_or_else(|| verify_error("voucher.retire lacks target_snapshot"))?;
                    if expect_str(target, "id")? != id
                        || expect_u64(target, "version")? != 1
                        || parse_hash(expect_str(target, "content_hash")?, "target hash")?
                            != entry.content_hash
                    {
                        return Err(verify_error(format!(
                            "changeset {} retire target snapshot for {id} disagrees with its live content",
                            cs.seq
                        )));
                    }
                    let after = payload
                        .get("after")
                        .ok_or_else(|| verify_error("voucher.retire lacks after"))?;
                    if expect_str(after, "state")? != "void"
                        || expect_u64(after, "version")? != entry.version + 1
                        || expect_u64(after, "content_seq")? != entry.content_seq
                    {
                        return Err(verify_error(format!(
                            "changeset {} retire after state for {id} is illegal",
                            cs.seq
                        )));
                    }
                    entry.state = "void".into();
                    entry.version += 1;
                    let slot_id = entry
                        .slot_id
                        .clone()
                        .ok_or_else(|| verify_error(format!("ordinary entry {id} has no slot")))?;
                    let before = payload
                        .get("slot_before")
                        .ok_or_else(|| verify_error("voucher.retire lacks slot_before"))?;
                    let expected_before = SlotState::from_value(before)?;
                    let current = replay.slots.get(&slot_id).ok_or_else(|| {
                        verify_error(format!("retire names missing slot {slot_id}"))
                    })?;
                    if current != &expected_before {
                        return Err(verify_error(format!(
                            "changeset {} retire slot {slot_id} before state disagrees with replay",
                            cs.seq
                        )));
                    }
                    let after_slot = SlotState::from_value(
                        payload
                            .get("slot_after")
                            .ok_or_else(|| verify_error("voucher.retire lacks slot_after"))?,
                    )?;
                    if after_slot.current_entry_id.is_some() {
                        return Err(verify_error(format!(
                            "changeset {} retire leaves slot {slot_id} with a live entry",
                            cs.seq
                        )));
                    }
                    if after_slot.origin_cs != expected_before.origin_cs
                        && after_slot.origin_cs != cs.seq
                    {
                        return Err(verify_error(format!(
                            "changeset {} retire slot {slot_id} sets an illegal origin {}",
                            cs.seq, after_slot.origin_cs
                        )));
                    }
                    let mut expected_after = expected_before.clone();
                    expected_after.current_entry_id = None;
                    expected_after.origin_cs = after_slot.origin_cs;
                    if after_slot != expected_after {
                        return Err(verify_error(format!(
                            "changeset {} retire changes slot {slot_id} beyond its representative/origin",
                            cs.seq
                        )));
                    }
                    replay.slots.insert(slot_id, after_slot);
                }
                "voucher.reverse" => {
                    let id = expect_str(payload, "id")?.to_string();
                    if replay.entries.contains_key(&id) {
                        return Err(verify_error(format!(
                            "changeset {} creates reversal {id} twice",
                            cs.seq
                        )));
                    }
                    let after = payload
                        .get("after")
                        .ok_or_else(|| verify_error("voucher.reverse lacks after"))?;
                    let content_seq = expect_u64(after, "content_seq")?;
                    let content_hash = parse_hash(expect_str(payload, "hash")?, "reversal hash")?;
                    let target = payload
                        .get("target_snapshot")
                        .ok_or_else(|| verify_error("voucher.reverse lacks target_snapshot"))?;
                    let target_id = expect_str(target, "id")?;
                    let target_entry = replay.entries.get(target_id).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} reversal {id} targets unknown entry {target_id}",
                            cs.seq
                        ))
                    })?;
                    if target_entry.state != "void"
                        || target_entry.version != 2
                        || target_entry.content_hash
                            != parse_hash(
                                expect_str(target, "content_hash")?,
                                "reversal target hash",
                            )?
                    {
                        return Err(verify_error(format!(
                            "changeset {} reversal {id} does not target an entry retired in this set",
                            cs.seq
                        )));
                    }
                    if expect_str(after, "state")? != "reversal"
                        || expect_u64(after, "version")? != 1
                        || expect_opt_str(after, "slot_id")?.is_some()
                    {
                        return Err(verify_error(format!(
                            "changeset {} reversal {id} registry row is illegal",
                            cs.seq
                        )));
                    }
                    replay.entries.insert(
                        id,
                        EntryState {
                            state: "reversal".into(),
                            version: 1,
                            content_seq,
                            content_hash,
                            slot_id: None,
                            created_cs: cs.seq,
                            created_idx: op.idx,
                        },
                    );
                }
                "number.reserve" => {
                    let slot_id = expect_str(payload, "slot_id")?.to_string();
                    let number = expect_u64(payload, "number")?;
                    let tenure_cs = expect_u64(payload, "tenure_cs")?;
                    let tenure_idx = expect_u64(payload, "tenure_idx")?;
                    if tenure_cs != cs.seq || tenure_idx != op.idx {
                        return Err(verify_error(format!(
                            "changeset {} op {} reserves tenure ({tenure_cs}, {tenure_idx})",
                            cs.seq, op.idx
                        )));
                    }
                    let free_now = |n: u64| replay.slots.values().all(|s| s.number != Some(n));
                    let former_free = replay.last_for_slot.get(&slot_id).and_then(
                        |(_, _, kind, old_number, _, _)| {
                            (kind == "number.release" && free_now(*old_number))
                                .then_some(*old_number)
                        },
                    );
                    let expected = former_free.unwrap_or_else(|| smallest_free(&replay.slots));
                    if number != expected {
                        return Err(verify_error(format!(
                            "changeset {} reserves number {number} for slot {slot_id}, expected {expected} (former free number or smallest free)",
                            cs.seq
                        )));
                    }
                    let slot = replay.slots.get_mut(&slot_id).ok_or_else(|| {
                        verify_error(format!("reserve names missing slot {slot_id}"))
                    })?;
                    if slot.number.is_some() || slot.locked {
                        return Err(verify_error(format!(
                            "changeset {} reserves a number on slot {slot_id} that already holds one",
                            cs.seq
                        )));
                    }
                    slot.number = Some(number);
                    slot.tenure_cs = Some(tenure_cs);
                    slot.tenure_idx = Some(tenure_idx);
                    replay.last_for_slot.insert(
                        slot_id.clone(),
                        (
                            cs.seq,
                            op.idx,
                            "number.reserve".into(),
                            number,
                            tenure_cs,
                            tenure_idx,
                        ),
                    );
                    replay
                        .last_for_number
                        .insert(number, (cs.seq, op.idx, "number.reserve".into(), slot_id));
                }
                "number.release" => {
                    let slot_id = expect_str(payload, "slot_id")?.to_string();
                    let number = expect_u64(payload, "number")?;
                    let tenure_cs = expect_u64(payload, "tenure_cs")?;
                    let tenure_idx = expect_u64(payload, "tenure_idx")?;
                    let slot = replay.slots.get_mut(&slot_id).ok_or_else(|| {
                        verify_error(format!("release names missing slot {slot_id}"))
                    })?;
                    if slot.locked {
                        return Err(verify_error(format!(
                            "changeset {} releases locked number {number} of slot {slot_id}",
                            cs.seq
                        )));
                    }
                    if slot.number != Some(number) || slot.tenure() != Some((tenure_cs, tenure_idx))
                    {
                        return Err(verify_error(format!(
                            "changeset {} releases tenure ({tenure_cs}, {tenure_idx}) from slot {slot_id}, which holds {:?}/{:?}",
                            cs.seq,
                            slot.number,
                            slot.tenure()
                        )));
                    }
                    slot.number = None;
                    slot.tenure_cs = None;
                    slot.tenure_idx = None;
                    replay.last_for_slot.insert(
                        slot_id.clone(),
                        (
                            cs.seq,
                            op.idx,
                            "number.release".into(),
                            number,
                            tenure_cs,
                            tenure_idx,
                        ),
                    );
                    replay
                        .last_for_number
                        .insert(number, (cs.seq, op.idx, "number.release".into(), slot_id));
                }
                "number.lock" => {
                    let slot_id = expect_str(payload, "slot_id")?.to_string();
                    let number = expect_u64(payload, "number")?;
                    let tenure_cs = expect_u64(payload, "tenure_cs")?;
                    let tenure_idx = expect_u64(payload, "tenure_idx")?;
                    let kind = expect_str(payload, "kind")?;
                    if !matches!(kind, "close" | "citation" | "manual") {
                        return Err(verify_error(format!(
                            "changeset {} has unknown lock kind {kind:?}",
                            cs.seq
                        )));
                    }
                    let snapshot = payload
                        .get("snapshot")
                        .ok_or_else(|| verify_error("number.lock lacks snapshot"))?;
                    let snap_id = expect_str(snapshot, "id")?.to_string();
                    let snap_hash =
                        parse_hash(expect_str(snapshot, "content_hash")?, "lock snapshot hash")?;
                    let slot_before = replay.slots.get(&slot_id).cloned().ok_or_else(|| {
                        verify_error(format!("lock names missing slot {slot_id}"))
                    })?;
                    if kind == "close" {
                        let allowed = allowed_new_locks.as_ref().ok_or_else(|| {
                            verify_error(format!(
                                "changeset {} closes a tenure outside a Closing→Sealed transition",
                                cs.seq
                            ))
                        })?;
                        let expected = allowed.get(seen_new_locks).ok_or_else(|| {
                            verify_error(format!(
                                "changeset {} locks more slots than its close subset names",
                                cs.seq
                            ))
                        })?;
                        seen_new_locks += 1;
                        if expect_str(expected, "slot_id")? != slot_id
                            || expect_u64(expected, "number")? != number
                            || expect_u64(expected, "tenure_cs")? != tenure_cs
                            || expect_u64(expected, "tenure_idx")? != tenure_idx
                            || expect_str(expected, "entry_id")? != snap_id
                        {
                            return Err(verify_error(format!(
                                "changeset {} close lock does not match its bound newly_locked subset",
                                cs.seq
                            )));
                        }
                    }
                    let late = payload
                        .get("late")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let mut expected_slot = slot_before.clone();
                    if late {
                        if slot_before.current_entry_id.is_some()
                            || slot_before.number.is_some()
                            || slot_before.locked
                        {
                            return Err(verify_error(format!(
                                "changeset {} late-locks slot {slot_id} that is not retired and free",
                                cs.seq
                            )));
                        }
                        let Some((last_cs, last_idx, last_kind, old_number, old_tcs, old_tidx)) =
                            replay.last_for_slot.get(&slot_id).cloned()
                        else {
                            return Err(verify_error(format!(
                                "changeset {} late-locks slot {slot_id} with no tenure history",
                                cs.seq
                            )));
                        };
                        if last_kind != "number.release"
                            || old_number != number
                            || old_tcs != tenure_cs
                            || old_tidx != tenure_idx
                        {
                            return Err(verify_error(format!(
                                "changeset {} late-lock for slot {slot_id} is not its latest released tenure",
                                cs.seq
                            )));
                        }
                        let Some((ncs, nidx, nkind, nslot)) =
                            replay.last_for_number.get(&number).cloned()
                        else {
                            return Err(verify_error(format!(
                                "changeset {} late-lock names number {number} with no history",
                                cs.seq
                            )));
                        };
                        if ncs != last_cs
                            || nidx != last_idx
                            || nkind != "number.release"
                            || nslot != slot_id
                        {
                            return Err(verify_error(format!(
                                "changeset {} late-lock number {number} is not the latest released tenure for the number",
                                cs.seq
                            )));
                        }
                        let entry = replay.entries.get(&snap_id).ok_or_else(|| {
                            verify_error(format!(
                                "changeset {} late-lock cites unknown entry {snap_id}",
                                cs.seq
                            ))
                        })?;
                        if entry.slot_id.as_deref() != Some(slot_id.as_str())
                            || entry.content_hash != snap_hash
                            || entry.created_cs < tenure_cs
                            || entry.created_cs > last_cs
                        {
                            return Err(verify_error(format!(
                                "changeset {} late-lock snapshot {snap_id} did not belong to slot {slot_id}'s released tenure",
                                cs.seq
                            )));
                        }
                        expected_slot.number = Some(number);
                        expected_slot.tenure_cs = Some(tenure_cs);
                        expected_slot.tenure_idx = Some(tenure_idx);
                    } else {
                        if slot_before.locked
                            || slot_before.number != Some(number)
                            || slot_before.tenure() != Some((tenure_cs, tenure_idx))
                        {
                            return Err(verify_error(format!(
                                "changeset {} locks slot {slot_id} not holding tenure ({tenure_cs}, {tenure_idx}) number {number}",
                                cs.seq
                            )));
                        }
                        let entry = replay.entries.get(&snap_id).ok_or_else(|| {
                            verify_error(format!(
                                "changeset {} lock cites unknown entry {snap_id}",
                                cs.seq
                            ))
                        })?;
                        if entry.slot_id.as_deref() != Some(slot_id.as_str())
                            || entry.content_hash != snap_hash
                            || entry.created_cs < tenure_cs
                            || entry.created_cs > cs.seq
                        {
                            return Err(verify_error(format!(
                                "changeset {} lock snapshot {snap_id} does not belong to slot {slot_id}'s current tenure",
                                cs.seq
                            )));
                        }
                    }
                    expected_slot.locked = true;
                    expected_slot.lock_kind = Some(kind.to_string());
                    expected_slot.lock_ref = payload
                        .get("reference")
                        .and_then(Value::as_str)
                        .or_else(|| payload.get("reference_id").and_then(Value::as_str))
                        .map(str::to_string);
                    expected_slot.lock_cs = Some(cs.seq);
                    expected_slot.lock_idx = Some(op.idx);
                    let after = SlotState::from_value(
                        payload
                            .get("after_slot")
                            .ok_or_else(|| verify_error("number.lock lacks after_slot"))?,
                    )?;
                    if after != expected_slot {
                        return Err(verify_error(format!(
                            "changeset {} lock after_slot disagrees with replayed slot state",
                            cs.seq
                        )));
                    }
                    replay.slots.insert(slot_id.clone(), expected_slot);
                    replay.last_for_slot.insert(
                        slot_id.clone(),
                        (
                            cs.seq,
                            op.idx,
                            "number.lock".into(),
                            number,
                            tenure_cs,
                            tenure_idx,
                        ),
                    );
                    replay
                        .last_for_number
                        .insert(number, (cs.seq, op.idx, "number.lock".into(), slot_id));
                }
                "number.citation" => {
                    let slot_id = expect_str(payload, "slot_id")?.to_string();
                    let number = expect_u64(payload, "number")?;
                    let tenure_cs = expect_u64(payload, "tenure_cs")?;
                    let tenure_idx = expect_u64(payload, "tenure_idx")?;
                    let slot = replay.slots.get(&slot_id).ok_or_else(|| {
                        verify_error(format!("citation names missing slot {slot_id}"))
                    })?;
                    if !slot.locked
                        || slot.number != Some(number)
                        || slot.tenure() != Some((tenure_cs, tenure_idx))
                    {
                        return Err(verify_error(format!(
                            "changeset {} citation evidence names slot {slot_id} not locked to that tenure",
                            cs.seq
                        )));
                    }
                    let snapshot = payload
                        .get("snapshot")
                        .ok_or_else(|| verify_error("number.citation lacks snapshot"))?;
                    let snap_id = expect_str(snapshot, "id")?;
                    let snap_hash =
                        parse_hash(expect_str(snapshot, "content_hash")?, "citation hash")?;
                    let entry = replay.entries.get(snap_id).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} citation names unknown entry {snap_id}",
                            cs.seq
                        ))
                    })?;
                    let tenure_start = slot.tenure_cs.ok_or_else(|| {
                        verify_error(format!("citation slot {slot_id} has no tenure"))
                    })?;
                    if entry.content_hash != snap_hash
                        || entry.slot_id.as_deref() != Some(slot_id.as_str())
                        || entry.created_cs < tenure_start
                        || entry.created_cs > cs.seq
                    {
                        return Err(verify_error(format!(
                            "changeset {} citation snapshot {snap_id} does not belong to slot {slot_id}'s tenure",
                            cs.seq
                        )));
                    }
                    replay.last_for_slot.insert(
                        slot_id.clone(),
                        (
                            cs.seq,
                            op.idx,
                            "number.citation".into(),
                            number,
                            tenure_cs,
                            tenure_idx,
                        ),
                    );
                    replay
                        .last_for_number
                        .insert(number, (cs.seq, op.idx, "number.citation".into(), slot_id));
                }
                "period.transition" => {
                    if op.idx != 0 {
                        return Err(verify_error(format!(
                            "changeset {} has period.transition at op {} instead of 0",
                            cs.seq, op.idx
                        )));
                    }
                    let log_seq = expect_u64(payload, "log_seq")?;
                    let row = replay
                        .period_transitions
                        .get(&log_seq)
                        .ok_or_else(|| {
                            verify_error(format!(
                                "changeset {} claims missing period transition row {log_seq}",
                                cs.seq
                            ))
                        })?
                        .clone();
                    if !replay.claimed_pt.insert(log_seq) {
                        return Err(verify_error(format!(
                            "period transition row {log_seq} is claimed twice"
                        )));
                    }
                    let period = expect_str(payload, "period")?;
                    let period_seq = expect_u64(payload, "period_seq")?;
                    let from = expect_str(payload, "from")?;
                    let to = expect_str(payload, "to")?;
                    let prev_hash =
                        parse_hash(expect_str(payload, "prev_hash")?, "transition prev")?;
                    let hash = parse_hash(expect_str(payload, "hash")?, "transition hash")?;
                    let run_id = expect_opt_str(payload, "run_id")?;
                    let sent_hash = expect_opt_str(payload, "sent_hash")?;
                    let receipt_unique = expect_opt_str(payload, "receipt_unique_identifier")?;
                    let receipt_accepted = expect_opt_str(payload, "receipt_accepted_timestamp")?;
                    let manual_channel = expect_opt_str(payload, "manual_channel")?;
                    let manual_evidence = expect_opt_str(payload, "manual_evidence_ref")?;
                    let remote_evidence = expect_opt_str(payload, "remote_status_evidence_ref")?;
                    let actor = expect_str(payload, "actor")?;
                    let ts = expect_str(payload, "ts")?;
                    let expected_prev = replay
                        .per_period_last
                        .get(period)
                        .map(|(_, h)| *h)
                        .unwrap_or_else(Hash::zero);
                    if prev_hash != expected_prev {
                        return Err(verify_error(format!(
                            "period {period} transition {period_seq} prev_hash does not continue its chain"
                        )));
                    }
                    let recomputed = period_transition_hash(
                        &prev_hash,
                        period,
                        period_seq,
                        from,
                        to,
                        run_id,
                        sent_hash,
                        receipt_unique,
                        receipt_accepted,
                        manual_channel,
                        manual_evidence,
                        remote_evidence,
                        actor,
                        ts,
                    );
                    if recomputed != hash {
                        return Err(verify_error(format!(
                            "period transition row {log_seq} hash does not recompute"
                        )));
                    }
                    if expect_u64(&row, "period_seq")? != period_seq
                        || expect_str(&row, "period_id")? != period
                        || expect_str(&row, "from")? != from
                        || expect_str(&row, "to")? != to
                        || parse_hash(expect_str(&row, "hash")?, "row hash")? != hash
                        || parse_hash(expect_str(&row, "prev_hash")?, "row prev")? != prev_hash
                    {
                        return Err(verify_error(format!(
                            "changeset {} period.transition payload disagrees with row {log_seq}",
                            cs.seq
                        )));
                    }
                    let header_pt = cs.header.get("period_transition").ok_or_else(|| {
                        verify_error("period_change header lacks period_transition")
                    })?;
                    if expect_u64(header_pt, "log_seq")? != log_seq
                        || parse_hash(expect_str(header_pt, "hash")?, "header transition hash")?
                            != hash
                        || expect_str(header_pt, "period")? != period
                    {
                        return Err(verify_error(format!(
                            "changeset {} header period_transition disagrees with its op",
                            cs.seq
                        )));
                    }
                    let newly_locked = payload
                        .get("newly_locked")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let header_locked = header_pt
                        .get("newly_locked")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    if newly_locked != header_locked {
                        return Err(verify_error(format!(
                            "changeset {} header newly_locked disagrees with period.transition",
                            cs.seq
                        )));
                    }
                    let expected_locked = if from == "Closing" && to == "Sealed" {
                        expected_close_members(&replay, &contents, period)?
                    } else {
                        Vec::new()
                    };
                    if newly_locked != expected_locked {
                        return Err(verify_error(format!(
                            "changeset {} close newly_locked set is not the exact unlocked live membership of {period}",
                            cs.seq
                        )));
                    }
                    if from == "Closing" && to == "Sealed" {
                        allowed_new_locks = Some(newly_locked);
                        close_period = Some(period.to_string());
                    }
                    replay
                        .per_period_last
                        .insert(period.to_string(), (period_seq, hash));
                    replay.last_pt_seq = log_seq;
                    replay.last_pt_hash = hash;
                }
                "bank.record" | "bank.dismiss" | "bank.reinstate" | "bank.transfer"
                | "changeset.undo" | "rebook.claimed" | "evidence.attached" => {}
                other => {
                    return Err(verify_error(format!(
                        "changeset {} has unknown journal operation kind {other}",
                        cs.seq
                    )));
                }
            }
        }
        for (slot_id, slot) in &replay.slots {
            if slot.current_entry_id.is_some() {
                if slot.number.is_none() || slot.tenure().is_none() {
                    return Err(verify_error(format!(
                        "changeset {} leaves live slot {slot_id} with no reserved number/tenure",
                        cs.seq
                    )));
                }
            } else if slot.locked {
                if slot.number.is_none()
                    || slot.tenure().is_none()
                    || slot.lock_kind.is_none()
                    || slot.lock_cs.is_none()
                    || slot.lock_idx.is_none()
                {
                    return Err(verify_error(format!(
                        "changeset {} leaves retired locked slot {slot_id} without its kept tenure/lock",
                        cs.seq
                    )));
                }
            } else if slot.number.is_some() || slot.tenure().is_some() {
                return Err(verify_error(format!(
                    "changeset {} leaves retired unlocked slot {slot_id} holding an unreleased number",
                    cs.seq
                )));
            }
        }
        if let Some(allowed) = allowed_new_locks {
            if seen_new_locks != allowed.len() {
                return Err(verify_error(format!(
                    "changeset {} close locks {} slots but binds {}",
                    cs.seq,
                    seen_new_locks,
                    allowed.len()
                )));
            }
            if close_period.is_none() {
                return Err(verify_error(format!(
                    "changeset {} carries close locks without a close transition",
                    cs.seq
                )));
            }
        }
    }

    if replay.claimed_pt.len() != replay.period_transitions.len() {
        return Err(verify_error(format!(
            "period transitions claimed {} rows but the table has {}",
            replay.claimed_pt.len(),
            replay.period_transitions.len()
        )));
    }

    let actual = read_actual_slots(conn)?;
    if actual != replay.slots {
        let missing: Vec<&String> = actual
            .keys()
            .filter(|k| !replay.slots.contains_key(*k))
            .collect();
        let extra: Vec<&String> = replay
            .slots
            .keys()
            .filter(|k| !actual.contains_key(*k))
            .collect();
        return Err(verify_error(format!(
            "voucher_slot projection disagrees with replayed tenures (store-only {:?}, log-only {:?})",
            missing, extra
        )));
    }
    for (slot_id, actual_slot) in &actual {
        let expected = &replay.slots[slot_id];
        if actual_slot != expected {
            return Err(verify_error(format!(
                "slot {slot_id} stored row disagrees with replayed tenure state"
            )));
        }
    }
    let _ = BTreeSet::<u8>::new();
    Ok(replay.slots.len() as u64)
}
