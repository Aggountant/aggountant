//! Independent replay of period boundaries and voucher number assignments
//! (R4a). Reads the SQLite rows itself and shares no replay helper with the
//! writer; it proves each number is assigned once as the next number of the
//! series to one slot for ever, every retired number is explained by a
//! retirement, no two live vouchers share a number, and each close transition
//! binds its exact ordered live membership with snapshots and numbers.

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
}

impl SlotState {
    fn from_value(v: &Value) -> Result<Self, LedgerError> {
        for key in [
            "tenure_cs",
            "tenure_idx",
            "locked",
            "lock_kind",
            "lock_ref",
            "lock_cs",
            "lock_idx",
        ] {
            if v.get(key).is_some() {
                return Err(verify_error(format!(
                    "slot payload carries removed number lock field {key}"
                )));
            }
        }
        Ok(SlotState {
            slot_id: expect_str(v, "slot_id")?.to_string(),
            document_id: expect_str(v, "document_id")?.to_string(),
            origin_cs: expect_u64(v, "origin_cs")?,
            current_entry_id: expect_opt_str(v, "current_entry_id")?.map(str::to_string),
            number: v.get("number").and_then(Value::as_u64),
        })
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
    retired_cs: Option<u64>,
}

struct Replay {
    slots: BTreeMap<String, SlotState>,
    entries: BTreeMap<String, EntryState>,
    highest_assigned: u64,
    number_owners: BTreeMap<u64, String>,
    retired_slots: BTreeSet<String>,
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
        "SELECT slot_id, document_id, origin_cs, current_entry_id, number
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
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = BTreeMap::new();
    for row in rows {
        out.insert(row.slot_id.clone(), row);
    }
    Ok(out)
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
        let Some(content) = contents.get(&entry.content_seq) else {
            continue;
        };
        if slot.current_entry_id.as_deref() != Some(content.id.as_str()) {
            continue;
        }
        if !period_id.contains(content.posting_date) {
            continue;
        }
        let number = slot.number.ok_or_else(|| {
            verify_error(format!(
                "live slot {slot_id} has no number at close of {period}"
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
        highest_assigned: 0,
        number_owners: BTreeMap::new(),
        retired_slots: BTreeSet::new(),
        claimed_pt: BTreeSet::new(),
        per_period_last: BTreeMap::new(),
        last_pt_seq: 0,
        last_pt_hash: Hash::zero(),
        period_transitions: period_transitions.clone(),
    };

    for cs in &changesets {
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
                        retired_cs: None,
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
                        if after_slot.number.is_some() {
                            return Err(verify_error(format!(
                                "new slot {slot_id} already carries a number"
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
                                "changeset {} create on slot {slot_id} changes immutable slot/number fields",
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
                    let slot_id = entry
                        .slot_id
                        .clone()
                        .ok_or_else(|| verify_error(format!("ordinary entry {id} has no slot")))?;
                    entry.state = "void".into();
                    entry.version += 1;
                    entry.retired_cs = Some(cs.seq);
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
                    if after_slot != expected_after || after_slot.number != expected_before.number {
                        return Err(verify_error(format!(
                            "changeset {} retire changes slot {slot_id} beyond its representative/origin",
                            cs.seq
                        )));
                    }
                    replay.retired_slots.insert(slot_id.clone());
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
                        || target_entry.retired_cs != Some(cs.seq)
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
                            retired_cs: None,
                        },
                    );
                }
                "number.assign" => {
                    let slot_id = expect_str(payload, "slot_id")?.to_string();
                    let number = expect_u64(payload, "number")?;
                    let entry_id = expect_str(payload, "entry_id")?.to_string();
                    if number == 0 {
                        return Err(verify_error(format!(
                            "changeset {} assigns number 0 to slot {slot_id}",
                            cs.seq
                        )));
                    }
                    let expected = replay.highest_assigned.checked_add(1).ok_or_else(|| {
                        verify_error("number assignment overflow while verifying")
                    })?;
                    if number != expected {
                        return Err(verify_error(format!(
                            "changeset {} assigns number {number} to slot {slot_id}, expected next number {expected} without a skip or reuse",
                            cs.seq
                        )));
                    }
                    if replay.number_owners.contains_key(&number) {
                        return Err(verify_error(format!(
                            "changeset {} reassigns number {number} already owned by slot {}",
                            cs.seq, replay.number_owners[&number]
                        )));
                    }
                    let document_id = expect_str(payload, "document_id")?;
                    let slot = replay.slots.get_mut(&slot_id).ok_or_else(|| {
                        verify_error(format!("number.assign names missing slot {slot_id}"))
                    })?;
                    if document_id != slot.document_id {
                        return Err(verify_error(format!(
                            "changeset {} number.assign names document {document_id}, slot {slot_id} belongs to {}",
                            cs.seq, slot.document_id
                        )));
                    }
                    if slot.number.is_some() {
                        return Err(verify_error(format!(
                            "changeset {} assigns a second number to slot {slot_id}",
                            cs.seq
                        )));
                    }
                    if slot.current_entry_id.as_deref() != Some(entry_id.as_str()) {
                        return Err(verify_error(format!(
                            "changeset {} assigns number {number} to slot {slot_id} whose live entry is not {entry_id}",
                            cs.seq
                        )));
                    }
                    let entry = replay.entries.get(&entry_id).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} assigns number {number} to unknown entry {entry_id}",
                            cs.seq
                        ))
                    })?;
                    if entry.state != "live"
                        || entry.created_cs != cs.seq
                        || entry.slot_id.as_deref() != Some(slot_id.as_str())
                    {
                        return Err(verify_error(format!(
                            "changeset {} assigns number {number} to entry {entry_id} not created in this posting for slot {slot_id}",
                            cs.seq
                        )));
                    }
                    if entry.created_idx.checked_add(1) != Some(op.idx) {
                        return Err(verify_error(format!(
                            "changeset {} number.assign at op {} does not directly follow its create at op {} (assignments must follow posting request order)",
                            cs.seq, op.idx, entry.created_idx
                        )));
                    }
                    slot.number = Some(number);
                    replay.highest_assigned = number;
                    replay.number_owners.insert(number, slot_id);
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
                    let close_members = payload
                        .get("close_members")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let header_members = header_pt
                        .get("close_members")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    if close_members != header_members {
                        return Err(verify_error(format!(
                            "changeset {} header close_members disagrees with period.transition",
                            cs.seq
                        )));
                    }
                    let payload_inputs = expect_opt_str(payload, "close_inputs_hash")?;
                    let header_inputs = expect_opt_str(header_pt, "close_inputs_hash")?;
                    if payload_inputs != header_inputs {
                        return Err(verify_error(format!(
                            "changeset {} header close_inputs_hash disagrees with period.transition",
                            cs.seq
                        )));
                    }
                    if payload_inputs.is_some_and(|v| v.trim().is_empty()) {
                        return Err(verify_error(format!(
                            "changeset {} has blank close_inputs_hash",
                            cs.seq
                        )));
                    }
                    if from == "Closing" && to == "Sealed" {
                        let expected = expected_close_members(&replay, &contents, period)?;
                        if close_members != expected {
                            return Err(verify_error(format!(
                                "changeset {} close_members is not the exact ordered live membership of {period} with snapshots and numbers",
                                cs.seq
                            )));
                        }
                    } else if !close_members.is_empty() || payload_inputs.is_some() {
                        return Err(verify_error(format!(
                            "changeset {} non-seal transition carries close approval fields",
                            cs.seq
                        )));
                    }
                    replay
                        .per_period_last
                        .insert(period.to_string(), (period_seq, hash));
                    replay.last_pt_seq = log_seq;
                    replay.last_pt_hash = hash;
                }
                "bank.record"
                | "bank.dismiss"
                | "bank.reinstate"
                | "bank.transfer"
                | "changeset.undo"
                | "rebook.claimed"
                | "evidence.attached"
                | "process.effect"
                | "process.adopt"
                | "process.completed"
                | "process.release"
                | "year.define"
                | "year.attribute"
                | "year.transition"
                | "dependency.transfer"
                | "dependency.release"
                | "dependency.restore" => {}
                other => {
                    return Err(verify_error(format!(
                        "changeset {} has unknown journal operation kind {other}",
                        cs.seq
                    )));
                }
            }
        }

        for (slot_id, slot) in &replay.slots {
            if slot.number.is_none() {
                return Err(verify_error(format!(
                    "changeset {} leaves slot {slot_id} without an assigned number at posting",
                    cs.seq
                )));
            }
            if let Some(number) = slot.number {
                if replay.number_owners.get(&number).map(String::as_str) != Some(slot_id.as_str()) {
                    return Err(verify_error(format!(
                        "changeset {} number {number} of slot {slot_id} is not the unique assignment owner",
                        cs.seq
                    )));
                }
            }
            if slot.current_entry_id.is_some() {
                let entry_id = slot.current_entry_id.as_deref().unwrap_or("");
                let entry = replay.entries.get(entry_id).ok_or_else(|| {
                    verify_error(format!(
                        "changeset {} live slot {slot_id} points at unknown entry {entry_id}",
                        cs.seq
                    ))
                })?;
                if entry.state != "live" || entry.slot_id.as_deref() != Some(slot_id.as_str()) {
                    return Err(verify_error(format!(
                        "changeset {} live slot {slot_id} points at non-live or foreign entry {entry_id}",
                        cs.seq
                    )));
                }
            } else if !replay.retired_slots.contains(slot_id) {
                return Err(verify_error(format!(
                    "changeset {} retired slot {slot_id} has no retirement explanation",
                    cs.seq
                )));
            }
        }
        let mut live_numbers = BTreeSet::new();
        for slot in replay.slots.values() {
            if slot.current_entry_id.is_some() {
                if let Some(number) = slot.number {
                    if !live_numbers.insert(number) {
                        return Err(verify_error(format!(
                            "changeset {} has two live vouchers sharing number {number}",
                            cs.seq
                        )));
                    }
                }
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
            "voucher_slot projection disagrees with replayed number assignments (store-only {:?}, log-only {:?})",
            missing, extra
        )));
    }
    let mut assigned: BTreeSet<u64> = BTreeSet::new();
    for (slot_id, slot) in &actual {
        let expected = &replay.slots[slot_id];
        if slot != expected {
            return Err(verify_error(format!(
                "slot {slot_id} stored row disagrees with replayed number assignment"
            )));
        }
        if let Some(number) = slot.number {
            if number == 0 || number > replay.highest_assigned {
                return Err(verify_error(format!(
                    "slot {slot_id} holds out-of-series number {number}"
                )));
            }
            if !assigned.insert(number) {
                return Err(verify_error(format!(
                    "number {number} is held by two slots"
                )));
            }
        }
        if slot.current_entry_id.is_none() && !replay.retired_slots.contains(slot_id) {
            return Err(verify_error(format!(
                "retired slot {slot_id} holds number {:?} without a retirement explanation",
                slot.number
            )));
        }
    }
    if assigned.len() as u64 != replay.highest_assigned {
        return Err(verify_error(format!(
            "number series has {} assigned numbers but highest assigned is {}",
            assigned.len(),
            replay.highest_assigned
        )));
    }
    Ok(replay.slots.len() as u64)
}
