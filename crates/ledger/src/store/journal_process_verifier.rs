//! Independent replay of process references, dependencies, year attributions
//! and the journal year seal (R5). Reads the tables and changeset log itself
//! and shares no writer replay helper.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

use aggountant_model::{Date, FiscalCalendar, FiscalYear, Hash, PeriodId, VoucherId};

use crate::error::LedgerError;
use crate::store::sqlite_fiscal::fiscal_year_transition_hash;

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
    Hash::parse_hex(text).map_err(|e| verify_error(format!("invalid {what}: {e}")))
}

fn expect_u64(v: &Value, key: &str) -> Result<u64, LedgerError> {
    v.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| verify_error(format!("payload lacks integer {key}")))
}

fn expect_i64(v: &Value, key: &str) -> Result<i64, LedgerError> {
    v.get(key)
        .and_then(Value::as_i64)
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

#[derive(Clone)]
struct RawOp {
    kind: String,
    payload: Value,
}

#[derive(Clone)]
struct RawCs {
    seq: u64,
    header: Value,
    ops: Vec<RawOp>,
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
            parsed.push(RawOp { kind, payload });
        }
        out.push(RawCs {
            seq,
            header,
            ops: parsed,
        });
    }
    Ok(out)
}

#[derive(Clone)]
struct ContentInfo {
    id: String,
    hash: Hash,
    posting_date: Option<Date>,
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
    for (seq, id, hash_blob, canonical) in rows {
        let owner = VoucherId::parse(&id)?;
        let body = aggountant_wire::decode_voucher_entry(&canonical, &owner)?;
        let posting_date = match body {
            aggountant_model::VoucherEntryBody::Ordinary(body) => Some(body.posting_date()),
            aggountant_model::VoucherEntryBody::Reversal(_) => None,
        };
        out.insert(
            seq,
            ContentInfo {
                id,
                hash: blob_hash(&hash_blob, "content hash")?,
                posting_date,
            },
        );
    }
    Ok(out)
}

#[derive(Clone)]
struct LegacyAttribution {
    voucher_number: u64,
    effective_year: i32,
}

fn read_legacy_attributions(conn: &Connection) -> Result<Vec<LegacyAttribution>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT voucher_number, effective_year
         FROM adjustment_attribution ORDER BY seq ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(LegacyAttribution {
                voucher_number: r.get::<_, i64>(0)? as u64,
                effective_year: r.get::<_, i32>(1)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn legacy_attribution_head(conn: &Connection) -> Result<(u64, Hash), LedgerError> {
    let (count, hash): (i64, Option<Vec<u8>>) = conn.query_row(
        "SELECT COUNT(*), (SELECT hash FROM adjustment_attribution ORDER BY seq DESC LIMIT 1)
         FROM adjustment_attribution",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let hash = match hash {
        Some(bytes) => blob_hash(&bytes, "legacy attribution head")?,
        None => Hash::zero(),
    };
    Ok((count as u64, hash))
}

#[derive(Clone)]
struct PeriodTransition {
    seq: u64,
    period_id: String,
    to_state: String,
}

fn read_period_transitions(conn: &Connection) -> Result<Vec<PeriodTransition>, LedgerError> {
    let mut stmt =
        conn.prepare("SELECT seq, period_id, to_state FROM period_transition ORDER BY seq ASC")?;
    let rows = stmt
        .query_map([], |r| {
            Ok(PeriodTransition {
                seq: r.get::<_, i64>(0)? as u64,
                period_id: r.get::<_, String>(1)?,
                to_state: r.get::<_, String>(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[derive(Clone, PartialEq, Eq)]
struct EntryState {
    id: String,
    document_id: String,
    slot_id: Option<String>,
    version: u64,
    content_seq: u64,
    content_hash: Hash,
    state: String,
    producer: String,
    natural_keys: Vec<String>,
}

#[derive(Clone, PartialEq, Eq)]
struct SlotState {
    slot_id: String,
    document_id: String,
    origin_cs: u64,
    current_entry_id: Option<String>,
    number: Option<u64>,
}

impl SlotState {
    fn from_value(v: &Value) -> Result<Self, LedgerError> {
        Ok(Self {
            slot_id: expect_str(v, "slot_id")?.to_string(),
            document_id: expect_str(v, "document_id")?.to_string(),
            origin_cs: expect_u64(v, "origin_cs")?,
            current_entry_id: expect_opt_str(v, "current_entry_id")?.map(str::to_string),
            number: v.get("number").and_then(Value::as_u64),
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
struct ProcessEffectRow {
    run_id: String,
    effect_key: String,
    resume_key: String,
    producer: String,
    kind: String,
    entry_id: String,
    document_id: String,
    slot_id: String,
    snapshot_version: u64,
    snapshot_hash: Hash,
    state: String,
    origin_cs: u64,
    completed_cs: Option<u64>,
}

#[derive(Clone, PartialEq, Eq)]
struct DependencyRow {
    dep_id: String,
    entry_id: String,
    document_id: String,
    slot_id: String,
    snapshot_version: u64,
    snapshot_hash: Hash,
    kind: String,
    reference: String,
    state: String,
    origin_cs: u64,
    last_cs: u64,
    released_cs: Option<u64>,
    release_action: Option<String>,
    release_reason: Option<String>,
}

impl DependencyRow {
    fn from_value(v: &Value) -> Result<Self, LedgerError> {
        Ok(Self {
            dep_id: expect_str(v, "dep_id")?.to_string(),
            entry_id: expect_str(v, "entry_id")?.to_string(),
            document_id: expect_str(v, "document_id")?.to_string(),
            slot_id: expect_str(v, "slot_id")?.to_string(),
            snapshot_version: expect_u64(v, "snapshot_version")?,
            snapshot_hash: parse_hash(expect_str(v, "snapshot_hash")?, "dependency hash")?,
            kind: expect_str(v, "kind")?.to_string(),
            reference: expect_str(v, "reference")?.to_string(),
            state: expect_str(v, "state")?.to_string(),
            origin_cs: expect_u64(v, "origin_cs")?,
            last_cs: expect_u64(v, "last_cs")?,
            released_cs: v.get("released_cs").and_then(Value::as_u64),
            release_action: v
                .get("release_action")
                .and_then(Value::as_str)
                .map(str::to_string),
            release_reason: v
                .get("release_reason")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
struct JournalAttrRow {
    seq: u64,
    entry_id: String,
    document_id: String,
    slot_id: String,
    number: u64,
    snapshot_version: u64,
    snapshot_hash: Hash,
    effective_year: i32,
    run_id: String,
    actor: String,
    ts: String,
    origin_cs: u64,
}

#[derive(Clone, PartialEq, Eq)]
struct YearState {
    year: i32,
    state: String,
    statements_hash: Option<String>,
    owning_run_id: Option<String>,
    head_seq: u64,
    head_hash: Hash,
}

fn read_actual_process_effects(
    conn: &Connection,
) -> Result<BTreeMap<(String, String, String), ProcessEffectRow>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT run_id, effect_key, resume_key, producer, kind, entry_id, document_id,
                slot_id, snapshot_version, snapshot_hash, state, origin_cs, completed_cs
         FROM process_effect ORDER BY run_id, effect_key, resume_key",
    )?;
    let rows = stmt
        .query_map([], |r| {
            let hash: Vec<u8> = r.get(9)?;
            Ok((
                (
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ),
                (
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)? as u64,
                    hash,
                    r.get::<_, String>(10)?,
                    r.get::<_, i64>(11)? as u64,
                    r.get::<_, Option<i64>>(12)?.map(|v| v as u64),
                ),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = BTreeMap::new();
    for ((run_id, effect_key, resume_key), row) in rows {
        let (
            producer,
            kind,
            entry_id,
            document_id,
            slot_id,
            snapshot_version,
            hash,
            state,
            origin_cs,
            completed_cs,
        ) = row;
        out.insert(
            (run_id.clone(), effect_key.clone(), resume_key.clone()),
            ProcessEffectRow {
                run_id,
                effect_key,
                resume_key,
                producer,
                kind,
                entry_id,
                document_id,
                slot_id,
                snapshot_version,
                snapshot_hash: blob_hash(&hash, "process effect hash")?,
                state,
                origin_cs,
                completed_cs,
            },
        );
    }
    Ok(out)
}

fn read_actual_dependencies(
    conn: &Connection,
) -> Result<BTreeMap<String, DependencyRow>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT dep_id, entry_id, document_id, slot_id, snapshot_version, snapshot_hash,
                kind, reference, state, origin_cs, last_cs, released_cs, release_action,
                release_reason
         FROM voucher_dependency ORDER BY dep_id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)? as u64,
                r.get::<_, Vec<u8>>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, i64>(9)? as u64,
                r.get::<_, i64>(10)? as u64,
                r.get::<_, Option<i64>>(11)?,
                r.get::<_, Option<String>>(12)?,
                r.get::<_, Option<String>>(13)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (
            dep_id,
            entry_id,
            document_id,
            slot_id,
            version,
            hash,
            kind,
            reference,
            state,
            origin,
            last_cs,
            released,
            release_action,
            release_reason,
        ) = row;
        out.insert(
            dep_id.clone(),
            DependencyRow {
                dep_id,
                entry_id,
                document_id,
                slot_id,
                snapshot_version: version,
                snapshot_hash: blob_hash(&hash, "dependency hash")?,
                kind,
                reference,
                state,
                origin_cs: origin,
                last_cs,
                released_cs: released.map(|v| v as u64),
                release_action,
                release_reason,
            },
        );
    }
    Ok(out)
}

fn read_actual_journal_attributions(conn: &Connection) -> Result<Vec<JournalAttrRow>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT seq, entry_id, document_id, slot_id, number, snapshot_version, snapshot_hash,
                effective_year, run_id, actor, ts, origin_cs
         FROM journal_attribution ORDER BY seq ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)? as u64,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)? as u64,
                r.get::<_, i64>(5)? as u64,
                r.get::<_, Vec<u8>>(6)?,
                r.get::<_, i32>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, String>(10)?,
                r.get::<_, i64>(11)? as u64,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for row in rows {
        let (
            seq,
            entry_id,
            document_id,
            slot_id,
            number,
            snapshot_version,
            hash,
            effective_year,
            run_id,
            actor,
            ts,
            origin_cs,
        ) = row;
        out.push(JournalAttrRow {
            seq,
            entry_id,
            document_id,
            slot_id,
            number,
            snapshot_version,
            snapshot_hash: blob_hash(&hash, "journal attribution hash")?,
            effective_year,
            run_id,
            actor,
            ts,
            origin_cs,
        });
    }
    Ok(out)
}

fn read_actual_year_states(conn: &Connection) -> Result<BTreeMap<i32, YearState>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT year, state, statements_hash, owning_run_id, head_seq, head_hash
         FROM fiscal_year ORDER BY year ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i32>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, i64>(4)? as u64,
                r.get::<_, Vec<u8>>(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = BTreeMap::new();
    for (year, state, sh, owner, seq, hash) in rows {
        out.insert(
            year,
            YearState {
                year,
                state,
                statements_hash: sh,
                owning_run_id: owner,
                head_seq: seq,
                head_hash: blob_hash(&hash, "year head")?,
            },
        );
    }
    Ok(out)
}

fn read_actual_definitions(
    conn: &Connection,
) -> Result<BTreeMap<String, (String, String, String)>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT start_date, end_date, actor, recorded_at FROM fiscal_year_definition
         ORDER BY start_date",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().collect())
}

fn read_actual_year_asset_registers(
    conn: &Connection,
) -> Result<BTreeMap<i32, String>, LedgerError> {
    let mut stmt = conn.prepare("SELECT year, register_json FROM fiscal_year_asset_register")?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, i32>(0)?, r.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().collect())
}

#[derive(Clone)]
struct YearTransitionRow {
    year: i32,
    year_seq: u64,
    prev_hash: Hash,
    from_state: String,
    to_state: String,
    statements_hash: Option<String>,
    owning_run_id: Option<String>,
    actor: String,
    ts: String,
    hash: Hash,
}

fn read_year_transition_rows(
    conn: &Connection,
) -> Result<BTreeMap<u64, YearTransitionRow>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT seq, year, year_seq, prev_hash, from_state, to_state, statements_hash,
                owning_run_id, actor, ts, hash
         FROM fiscal_year_transition ORDER BY seq ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)? as u64,
                r.get::<_, i32>(1)?,
                r.get::<_, i64>(2)? as u64,
                r.get::<_, Vec<u8>>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, Vec<u8>>(10)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (seq, year, year_seq, prev, from_state, to_state, sh, owner, actor, ts, hash) = row;
        out.insert(
            seq,
            YearTransitionRow {
                year,
                year_seq,
                prev_hash: blob_hash(&prev, "year transition prev")?,
                from_state,
                to_state,
                statements_hash: sh,
                owning_run_id: owner,
                actor,
                ts,
                hash: blob_hash(&hash, "year transition hash")?,
            },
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
    Ok(rows.into_iter().map(|s| (s.slot_id.clone(), s)).collect())
}

struct Replay {
    entries: BTreeMap<String, EntryState>,
    slots: BTreeMap<String, SlotState>,
    effects: BTreeMap<(String, String, String), ProcessEffectRow>,
    dependencies: BTreeMap<String, DependencyRow>,
    attributions: Vec<JournalAttrRow>,
    definitions: BTreeMap<String, (String, String, String)>,
    years: BTreeMap<i32, YearState>,
    claimed_year_transitions: BTreeSet<u64>,
    year_transition_rows: BTreeMap<u64, YearTransitionRow>,
    legacy_attributions: BTreeMap<u64, LegacyAttribution>,
}

impl Replay {
    fn calendar(&self) -> Result<FiscalCalendar, LedgerError> {
        let mut defs = Vec::new();
        for (start, (end, _, _)) in &self.definitions {
            let start_date = Date::parse(start)
                .map_err(|e| verify_error(format!("bad definition {start}: {e}")))?;
            let end_date =
                Date::parse(end).map_err(|e| verify_error(format!("bad definition {end}: {e}")))?;
            let fy = FiscalYear::new(start_date, end_date)
                .map_err(|e| verify_error(format!("invalid definition: {e}")))?;
            defs.push(fy);
        }
        FiscalCalendar::new(defs)
            .map_err(|e| verify_error(format!("definitions do not form a calendar: {e}")))
    }

    fn check_protected(&self, id: &str, operation: &str) -> Result<(), LedgerError> {
        for effect in self.effects.values() {
            if effect.entry_id == id && effect.state == "pending" {
                return Err(verify_error(format!(
                    "{operation} retires or rebooks entry {id} protected by pending process effect {} of run {}",
                    effect.effect_key, effect.run_id
                )));
            }
        }
        for dep in self.dependencies.values() {
            if dep.entry_id == id
                && dep.state == "open"
                && !matches!(dep.kind.as_str(), "Obligation" | "MatchedReceipt")
            {
                return Err(verify_error(format!(
                    "{operation} retires or rebooks entry {id} with open {} dependency {}",
                    dep.kind, dep.dep_id
                )));
            }
        }
        if self.attributions.iter().any(|a| a.entry_id == id) {
            return Err(verify_error(format!(
                "{operation} retires or rebooks attributed entry {id}"
            )));
        }
        if let Some(entry) = self.entries.get(id) {
            if let Some(slot_id) = &entry.slot_id {
                if let Some(slot) = self.slots.get(slot_id) {
                    if let Some(number) = slot.number {
                        if self.legacy_attributions.contains_key(&number) {
                            return Err(verify_error(format!(
                                "{operation} retires or rebooks entry {id} attributed in the legacy numeric log"
                            )));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

pub(crate) struct ProcessYearVerifyReport {
    pub journal_attribution_count: u64,
}

pub(crate) fn verify_process_and_years(
    conn: &Connection,
) -> Result<ProcessYearVerifyReport, LedgerError> {
    let changesets = read_changesets(conn)?;
    let contents = read_contents(conn)?;
    let legacy = read_legacy_attributions(conn)?;
    // Legacy numeric attributions are a frozen prefix. Fresh journal homes
    // start empty; a migrated home's first changeset binds that exact head, and
    // every later changeset keeps it because the journal writer never extends
    // the legacy table. Any extension beyond that prefix is refused.
    let actual_legacy_head = legacy_attribution_head(conn)?;
    if changesets.is_empty() {
        if actual_legacy_head != (0, Hash::zero()) {
            return Err(verify_error(format!(
                "frozen legacy attribution prefix disagrees with the empty changeset log \
                 (legacy rows {})",
                actual_legacy_head.0
            )));
        }
    } else {
        let mut bound: Option<(u64, Hash)> = None;
        for cs in &changesets {
            let head = cs.header.get("attribution_head").ok_or_else(|| {
                verify_error(format!("changeset {} lacks attribution_head", cs.seq))
            })?;
            let seq = expect_u64(head, "seq")?;
            let hash = parse_hash(expect_str(head, "hash")?, "attribution_head hash")?;
            if let Some(prev) = bound {
                if prev != (seq, hash) {
                    return Err(verify_error(format!(
                        "changeset {} moves the frozen legacy attribution prefix from {:?} to ({seq}, {hash})",
                        cs.seq, prev
                    )));
                }
            } else {
                bound = Some((seq, hash));
            }
        }
        if bound != Some(actual_legacy_head) {
            return Err(verify_error(format!(
                "frozen legacy attribution prefix in the changeset headers {:?} disagrees with \
                 the legacy attribution table ({}, {}) — the table was extended or changed \
                 outside the frozen prefix",
                bound, actual_legacy_head.0, actual_legacy_head.1
            )));
        }
    }
    let legacy_by_number: BTreeMap<u64, LegacyAttribution> = legacy
        .iter()
        .cloned()
        .map(|a| (a.voucher_number, a))
        .collect();
    let period_transitions = read_period_transitions(conn)?;
    let year_transition_rows = read_year_transition_rows(conn)?;
    let mut replay = Replay {
        entries: BTreeMap::new(),
        slots: BTreeMap::new(),
        effects: BTreeMap::new(),
        dependencies: BTreeMap::new(),
        attributions: Vec::new(),
        definitions: BTreeMap::new(),
        years: BTreeMap::new(),
        claimed_year_transitions: BTreeSet::new(),
        year_transition_rows: year_transition_rows.clone(),
        legacy_attributions: legacy_by_number,
    };
    let mut last_year_log_seq = 0u64;

    for cs in &changesets {
        let header_kind = cs.header.get("kind").and_then(Value::as_str).unwrap_or("");
        let period_head_seq = cs
            .header
            .get("period_head")
            .and_then(|h| h.get("seq"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let mut period_states: BTreeMap<String, String> = BTreeMap::new();
        for pt in &period_transitions {
            if pt.seq <= period_head_seq {
                period_states.insert(pt.period_id.clone(), pt.to_state.clone());
            }
        }
        let mut process_effect_count_in_cs = 0usize;
        let mut completed_count = 0usize;
        let mut released_count = 0usize;
        let mut year_op_count = 0usize;
        let mut retired_in_cs: BTreeSet<String> = BTreeSet::new();
        let mut created_in_cs: BTreeSet<String> = BTreeSet::new();
        let mut undo_target_in_cs: Option<u64> = None;
        let mut undo_required_deps: Option<BTreeSet<String>> = None;
        let mut restored_deps: BTreeSet<String> = BTreeSet::new();
        let mut release_shapes: Vec<(String, String, String)> = Vec::new();
        for op in &cs.ops {
            let payload = &op.payload;
            match op.kind.as_str() {
                "voucher.create" => {
                    let after = payload
                        .get("after")
                        .ok_or_else(|| verify_error("voucher.create lacks after"))?;
                    let id = expect_str(after, "id")?.to_string();
                    let content_seq = expect_u64(after, "content_seq")?;
                    let content = contents.get(&content_seq).ok_or_else(|| {
                        verify_error(format!("create {id} names missing content {content_seq}"))
                    })?;
                    let content_hash = parse_hash(expect_str(payload, "hash")?, "create hash")?;
                    if content.hash != content_hash || content.id != id {
                        return Err(verify_error(format!(
                            "changeset {} create {id} content row disagrees",
                            cs.seq
                        )));
                    }
                    let natural_keys = payload
                        .get("natural_keys")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|v| {
                            v.as_str()
                                .map(str::to_string)
                                .ok_or_else(|| verify_error("natural key not a string"))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let entry = EntryState {
                        id: id.clone(),
                        document_id: expect_str(after, "document_id")?.to_string(),
                        slot_id: expect_opt_str(after, "slot_id")?.map(str::to_string),
                        version: expect_u64(after, "version")?,
                        content_seq,
                        content_hash,
                        state: expect_str(after, "state")?.to_string(),
                        producer: expect_str(payload, "producer")?.to_string(),
                        natural_keys: natural_keys.clone(),
                    };
                    if replay.entries.contains_key(&id) {
                        return Err(verify_error(format!(
                            "changeset {} creates entry {id} twice",
                            cs.seq
                        )));
                    }
                    replay.entries.insert(id.clone(), entry);
                    created_in_cs.insert(id.clone());
                    let slot_id = after
                        .get("slot_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| verify_error(format!("create {id} has no slot")))?;
                    if !payload.get("slot_before").is_none_or(Value::is_null) {
                        let before = SlotState::from_value(
                            payload.get("slot_before").unwrap_or(&Value::Null),
                        )?;
                        if replay.slots.get(slot_id) != Some(&before) {
                            return Err(verify_error(format!(
                                "changeset {} create {id} slot_before disagrees",
                                cs.seq
                            )));
                        }
                    }
                    let after_slot = SlotState::from_value(
                        payload
                            .get("slot_after")
                            .ok_or_else(|| verify_error("voucher.create lacks slot_after"))?,
                    )?;
                    if after_slot.current_entry_id.as_deref() != Some(id.as_str()) {
                        return Err(verify_error(format!(
                            "changeset {} create {id} slot_after current disagrees",
                            cs.seq
                        )));
                    }
                    replay.slots.insert(slot_id.to_string(), after_slot);
                    let deps = payload
                        .get("dependencies_added")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let mut expected_correction = false;
                    let mut actual_payroll: BTreeMap<String, String> = BTreeMap::new();
                    let content_body = {
                        let owner = VoucherId::parse(&id)?;
                        let canonical = conn
                            .query_row(
                                "SELECT canonical_bytes FROM voucher_content WHERE seq = ?1",
                                params![content_seq as i64],
                                |r| r.get::<_, Vec<u8>>(0),
                            )
                            .optional()?
                            .ok_or_else(|| verify_error("content vanished"))?;
                        aggountant_wire::decode_voucher_entry(&canonical, &owner)?
                    };
                    if let aggountant_model::VoucherEntryBody::Ordinary(body) = &content_body {
                        expected_correction = body.draft().corrects().is_some();
                    }
                    let mut saw_correction = false;
                    for dep_value in deps {
                        let dep = DependencyRow::from_value(&dep_value)?;
                        if dep.entry_id != id
                            || dep.document_id
                                != after
                                    .get("document_id")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                            || dep.slot_id != slot_id
                            || dep.snapshot_version != 1
                            || dep.snapshot_hash != content_hash
                            || dep.state != "open"
                            || dep.origin_cs != cs.seq
                            || dep.last_cs != cs.seq
                            || dep.released_cs.is_some()
                            || dep.release_action.is_some()
                            || dep.release_reason.is_some()
                        {
                            return Err(verify_error(format!(
                                "changeset {} create {id} has an illegal implicit dependency",
                                cs.seq
                            )));
                        }
                        match dep.kind.as_str() {
                            "Correction" => saw_correction = true,
                            "Payroll" => {
                                actual_payroll
                                    .insert(dep.dep_id.clone(), dep.reference.clone());
                            }
                            other => {
                                return Err(verify_error(format!(
                                    "changeset {} create {id} has unknown implicit dependency kind {other}",
                                    cs.seq
                                )))
                            }
                        }
                        if replay.dependencies.contains_key(&dep.dep_id) {
                            return Err(verify_error(format!(
                                "changeset {} repeats dependency {}",
                                cs.seq, dep.dep_id
                            )));
                        }
                        replay.dependencies.insert(dep.dep_id.clone(), dep);
                    }
                    if saw_correction != expected_correction {
                        return Err(verify_error(format!(
                            "changeset {} create {id} correction dependency disagrees with the body",
                            cs.seq
                        )));
                    }
                    let expected_payroll: BTreeMap<String, String> = natural_keys
                        .iter()
                        .enumerate()
                        .filter(|(_, key)| key.starts_with("hourly-pay:"))
                        .map(|(index, key)| (format!("payroll:{id}:{index}"), key.clone()))
                        .collect();
                    if actual_payroll != expected_payroll {
                        return Err(verify_error(format!(
                            "changeset {} create {id} payroll dependencies disagree with its hourly-pay keys",
                            cs.seq
                        )));
                    }
                }
                "voucher.retire" => {
                    let id = expect_str(payload, "id")?.to_string();
                    replay.check_protected(&id, "voucher.retire")?;
                    retired_in_cs.insert(id.clone());
                    let entry = replay.entries.get_mut(&id).ok_or_else(|| {
                        verify_error(format!("changeset {} retires unknown {id}", cs.seq))
                    })?;
                    if entry.slot_id.is_some() {
                        let _ = &entry.slot_id;
                    }
                    entry.state = "void".into();
                    entry.version += 1;
                    let slot_id = entry
                        .slot_id
                        .clone()
                        .ok_or_else(|| verify_error(format!("retire {id} has no slot")))?;
                    let after = SlotState::from_value(
                        payload
                            .get("slot_after")
                            .ok_or_else(|| verify_error("voucher.retire lacks slot_after"))?,
                    )?;
                    replay.slots.insert(slot_id, after);
                }
                "voucher.reverse" => {
                    let after = payload
                        .get("after")
                        .ok_or_else(|| verify_error("voucher.reverse lacks after"))?;
                    let id = expect_str(after, "id")?.to_string();
                    let content_seq = expect_u64(after, "content_seq")?;
                    let content = contents
                        .get(&content_seq)
                        .ok_or_else(|| verify_error("reversal content missing"))?;
                    replay.entries.insert(
                        id.clone(),
                        EntryState {
                            id,
                            document_id: expect_str(after, "document_id")?.to_string(),
                            slot_id: None,
                            version: 1,
                            content_seq,
                            content_hash: content.hash,
                            state: "reversal".into(),
                            producer: "internal:reversal".into(),
                            natural_keys: Vec::new(),
                        },
                    );
                }
                "number.assign" => {
                    let slot_id = expect_str(payload, "slot_id")?.to_string();
                    let number = expect_u64(payload, "number")?;
                    if let Some(slot) = replay.slots.get_mut(&slot_id) {
                        if slot.number.is_some() && slot.number != Some(number) {
                            return Err(verify_error(format!(
                                "changeset {} reassigns slot {slot_id} number",
                                cs.seq
                            )));
                        }
                        slot.number = Some(number);
                    }
                }
                "process.adopt" => {
                    if header_kind != "process_change" {
                        return Err(verify_error(format!(
                            "changeset {} carries process.adopt without process_change header",
                            cs.seq
                        )));
                    }
                    if process_effect_count_in_cs > 0 {
                        return Err(verify_error(format!(
                            "changeset {} carries more than one process effect op",
                            cs.seq
                        )));
                    }
                    process_effect_count_in_cs += 1;
                    let run_id = expect_str(payload, "run_id")?.to_string();
                    let effect_key = expect_str(payload, "effect_key")?.to_string();
                    let resume_key = expect_str(payload, "resume_key")?.to_string();
                    let producer = expect_str(payload, "producer")?.to_string();
                    let kind = expect_str(payload, "kind")?.to_string();
                    let entry_id = expect_str(payload, "entry_id")?.to_string();
                    let document_id = expect_str(payload, "document_id")?.to_string();
                    let slot_id = expect_str(payload, "slot_id")?.to_string();
                    let snapshot = payload
                        .get("snapshot")
                        .ok_or_else(|| verify_error("process.adopt lacks snapshot"))?;
                    if expect_str(snapshot, "id")? != entry_id {
                        return Err(verify_error("process.adopt snapshot id disagrees"));
                    }
                    let version = expect_u64(snapshot, "version")?;
                    let hash = parse_hash(expect_str(snapshot, "content_hash")?, "adopt snapshot")?;
                    let origin_cs = expect_u64(payload, "origin_cs")?;
                    if origin_cs != cs.seq || expect_str(payload, "state")? != "pending" {
                        return Err(verify_error(format!(
                            "changeset {} process.adopt origin/state is illegal",
                            cs.seq
                        )));
                    }
                    let entry = replay.entries.get(&entry_id).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} process.adopt names unknown entry {entry_id}",
                            cs.seq
                        ))
                    })?;
                    if entry.state != "live"
                        || entry.document_id != document_id
                        || entry.slot_id.as_deref() != Some(slot_id.as_str())
                        || entry.version != version
                        || entry.content_hash != hash
                    {
                        return Err(verify_error(format!(
                            "changeset {} process.adopt disagrees with live entry {entry_id}",
                            cs.seq
                        )));
                    }
                    let key = (run_id.clone(), effect_key.clone(), resume_key.clone());
                    if replay.effects.contains_key(&key) {
                        return Err(verify_error(format!(
                            "changeset {} records process effect {} twice",
                            cs.seq, effect_key
                        )));
                    }
                    replay.effects.insert(
                        key,
                        ProcessEffectRow {
                            run_id,
                            effect_key,
                            resume_key,
                            producer,
                            kind,
                            entry_id: entry_id.clone(),
                            document_id: document_id.clone(),
                            slot_id: slot_id.clone(),
                            snapshot_version: version,
                            snapshot_hash: hash,
                            state: "pending".into(),
                            origin_cs,
                            completed_cs: None,
                        },
                    );
                    for dep_value in payload
                        .get("dependencies")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default()
                    {
                        let dep = DependencyRow::from_value(&dep_value)?;
                        if dep.entry_id != entry_id
                            || dep.document_id != document_id
                            || dep.slot_id != slot_id
                            || dep.snapshot_version != version
                            || dep.snapshot_hash != hash
                            || dep.state != "open"
                            || dep.origin_cs != cs.seq
                            || dep.last_cs != cs.seq
                            || dep.released_cs.is_some()
                            || dep.release_action.is_some()
                            || dep.release_reason.is_some()
                            || !matches!(
                                dep.kind.as_str(),
                                "Obligation"
                                    | "MatchedReceipt"
                                    | "Proposal"
                                    | "YearClose"
                                    | "Payroll"
                                    | "Correction"
                                    | "Attribution"
                            )
                        {
                            return Err(verify_error(format!(
                                "changeset {} process.adopt dependency {} is illegal",
                                cs.seq, dep.dep_id
                            )));
                        }
                        if replay.dependencies.contains_key(&dep.dep_id) {
                            return Err(verify_error(format!(
                                "changeset {} repeats dependency {}",
                                cs.seq, dep.dep_id
                            )));
                        }
                        replay.dependencies.insert(dep.dep_id.clone(), dep);
                    }
                }
                "process.effect" => {
                    if op.kind != "process.effect" || process_effect_count_in_cs > 0 {
                        return Err(verify_error(format!(
                            "changeset {} carries more than one process.effect",
                            cs.seq
                        )));
                    }
                    if header_kind != "voucher_change" {
                        return Err(verify_error(format!(
                            "changeset {} carries process.effect without voucher_change header",
                            cs.seq
                        )));
                    }
                    process_effect_count_in_cs += 1;
                    let run_id = expect_str(payload, "run_id")?.to_string();
                    let effect_key = expect_str(payload, "effect_key")?.to_string();
                    let resume_key = expect_str(payload, "resume_key")?.to_string();
                    let producer = expect_str(payload, "producer")?.to_string();
                    let kind = expect_str(payload, "kind")?.to_string();
                    let entry_id = expect_str(payload, "entry_id")?.to_string();
                    let document_id = expect_str(payload, "document_id")?.to_string();
                    let slot_id = expect_str(payload, "slot_id")?.to_string();
                    let snapshot = payload
                        .get("snapshot")
                        .ok_or_else(|| verify_error("process.effect lacks snapshot"))?;
                    if expect_str(snapshot, "id")? != entry_id {
                        return Err(verify_error("process.effect snapshot id disagrees"));
                    }
                    let version = expect_u64(snapshot, "version")?;
                    let hash =
                        parse_hash(expect_str(snapshot, "content_hash")?, "process snapshot")?;
                    let origin_cs = expect_u64(payload, "origin_cs")?;
                    if origin_cs != cs.seq || expect_str(payload, "state")? != "pending" {
                        return Err(verify_error(format!(
                            "changeset {} process.effect origin/state is illegal",
                            cs.seq
                        )));
                    }
                    let entry = replay.entries.get(&entry_id).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} process.effect names unknown entry {entry_id}",
                            cs.seq
                        ))
                    })?;
                    if entry.document_id != document_id
                        || entry.slot_id.as_deref() != Some(slot_id.as_str())
                        || entry.version != version
                        || entry.content_hash != hash
                        || entry.producer != producer
                        || !entry.natural_keys.iter().any(|k| k == &resume_key)
                    {
                        return Err(verify_error(format!(
                            "changeset {} process.effect disagrees with entry {entry_id}",
                            cs.seq
                        )));
                    }
                    let key = (run_id.clone(), effect_key.clone(), resume_key.clone());
                    if replay.effects.contains_key(&key) {
                        return Err(verify_error(format!(
                            "changeset {} records process effect {} twice",
                            cs.seq, effect_key
                        )));
                    }
                    replay.effects.insert(
                        key,
                        ProcessEffectRow {
                            run_id,
                            effect_key,
                            resume_key,
                            producer,
                            kind,
                            entry_id: entry_id.clone(),
                            document_id: document_id.clone(),
                            slot_id: slot_id.clone(),
                            snapshot_version: version,
                            snapshot_hash: hash,
                            state: "pending".into(),
                            origin_cs,
                            completed_cs: None,
                        },
                    );
                    for dep_value in payload
                        .get("dependencies")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default()
                    {
                        let dep = DependencyRow::from_value(&dep_value)?;
                        if dep.entry_id != entry_id
                            || dep.document_id != document_id
                            || dep.slot_id != slot_id
                            || dep.snapshot_version != version
                            || dep.snapshot_hash != hash
                            || dep.state != "open"
                            || dep.origin_cs != cs.seq
                            || dep.last_cs != cs.seq
                            || dep.released_cs.is_some()
                            || dep.release_action.is_some()
                            || dep.release_reason.is_some()
                            || !matches!(
                                dep.kind.as_str(),
                                "Obligation"
                                    | "MatchedReceipt"
                                    | "Proposal"
                                    | "YearClose"
                                    | "Payroll"
                                    | "Correction"
                                    | "Attribution"
                            )
                        {
                            return Err(verify_error(format!(
                                "changeset {} process.effect dependency {} is illegal",
                                cs.seq, dep.dep_id
                            )));
                        }
                        if replay.dependencies.contains_key(&dep.dep_id) {
                            return Err(verify_error(format!(
                                "changeset {} repeats dependency {}",
                                cs.seq, dep.dep_id
                            )));
                        }
                        replay.dependencies.insert(dep.dep_id.clone(), dep);
                    }
                }
                "process.completed" => {
                    if header_kind != "process_change" {
                        return Err(verify_error(format!(
                            "changeset {} carries process.completed without process_change header",
                            cs.seq
                        )));
                    }
                    completed_count += 1;
                    let run_id = expect_str(payload, "run_id")?.to_string();
                    let effect_key = expect_str(payload, "effect_key")?.to_string();
                    let entries = payload
                        .get("entries")
                        .and_then(Value::as_array)
                        .cloned()
                        .ok_or_else(|| verify_error("process.completed lacks entries"))?;
                    if entries.is_empty() {
                        return Err(verify_error("process.completed has no entries"));
                    }
                    for entry in entries {
                        let row_run = expect_str(&entry, "run_id")?;
                        let row_effect = expect_str(&entry, "effect_key")?;
                        let resume = expect_str(&entry, "resume_key")?;
                        let entry_id = expect_str(&entry, "entry_id")?;
                        let version = expect_u64(&entry, "snapshot_version")?;
                        let hash =
                            parse_hash(expect_str(&entry, "snapshot_hash")?, "completed snapshot")?;
                        if row_run != run_id || row_effect != effect_key {
                            return Err(verify_error(
                                "process.completed entry disagrees with its run/effect",
                            ));
                        }
                        let key = (run_id.clone(), effect_key.clone(), resume.to_string());
                        let effect = replay.effects.get_mut(&key).ok_or_else(|| {
                            verify_error(format!("process.completed names unknown effect {resume}"))
                        })?;
                        if effect.state != "pending"
                            || effect.entry_id != entry_id
                            || effect.snapshot_version != version
                            || effect.snapshot_hash != hash
                        {
                            return Err(verify_error(format!(
                                "process.completed does not match pending effect {resume}"
                            )));
                        }
                        effect.state = "completed".into();
                        effect.completed_cs = Some(cs.seq);
                    }
                }
                "process.release" => {
                    if header_kind != "process_change" {
                        return Err(verify_error(format!(
                            "changeset {} carries process.release without process_change header",
                            cs.seq
                        )));
                    }
                    released_count += 1;
                    let dep_value = payload
                        .get("dependency")
                        .ok_or_else(|| verify_error("process.release lacks dependency"))?;
                    let dep = DependencyRow::from_value(dep_value)?;
                    if dep.state != "released"
                        || dep.released_cs != Some(cs.seq)
                        || dep.last_cs != cs.seq
                        || dep.release_action.as_deref() != Some("settled")
                        || dep
                            .release_reason
                            .as_deref()
                            .is_none_or(|r| r.trim().is_empty())
                    {
                        return Err(verify_error("process.release dependency state is illegal"));
                    }
                    let current = replay.dependencies.get_mut(&dep.dep_id).ok_or_else(|| {
                        verify_error(format!("process.release names unknown {}", dep.dep_id))
                    })?;
                    if current.kind != "Obligation" {
                        return Err(verify_error(format!(
                            "process.release releases permanent {} dependency {}",
                            current.kind, dep.dep_id
                        )));
                    }
                    if current.state != "open"
                        || current.entry_id != dep.entry_id
                        || current.document_id != dep.document_id
                        || current.slot_id != dep.slot_id
                        || current.snapshot_version != dep.snapshot_version
                        || current.snapshot_hash != dep.snapshot_hash
                        || current.kind != dep.kind
                        || current.reference != dep.reference
                        || current.origin_cs != dep.origin_cs
                    {
                        return Err(verify_error(format!(
                            "process.release disagrees with dependency {}",
                            dep.dep_id
                        )));
                    }
                    current.state = "released".into();
                    current.released_cs = Some(cs.seq);
                    current.last_cs = cs.seq;
                    current.release_action = dep.release_action.clone();
                    current.release_reason = dep.release_reason.clone();
                }
                "dependency.transfer" => {
                    if header_kind != "voucher_change" {
                        return Err(verify_error(format!(
                            "changeset {} dependency.transfer is not in a voucher change",
                            cs.seq
                        )));
                    }
                    let from = DependencyRow::from_value(
                        payload
                            .get("from")
                            .ok_or_else(|| verify_error("dependency.transfer lacks from"))?,
                    )?;
                    let to = DependencyRow::from_value(
                        payload
                            .get("to")
                            .ok_or_else(|| verify_error("dependency.transfer lacks to"))?,
                    )?;
                    if replay.dependencies.get(&from.dep_id) != Some(&from) {
                        return Err(verify_error(format!(
                            "changeset {} dependency.transfer from state disagrees for {}",
                            cs.seq, from.dep_id
                        )));
                    }
                    if from.state != "open"
                        || !matches!(from.kind.as_str(), "Obligation" | "MatchedReceipt")
                    {
                        return Err(verify_error(format!(
                            "changeset {} transfers non-transferable dependency {}",
                            cs.seq, from.dep_id
                        )));
                    }
                    if to.dep_id != from.dep_id
                        || to.document_id != from.document_id
                        || to.kind != from.kind
                        || to.reference != from.reference
                        || to.origin_cs != from.origin_cs
                        || to.state != "open"
                        || to.last_cs != cs.seq
                        || to.released_cs.is_some()
                        || to.release_action.is_some()
                        || to.release_reason.is_some()
                        || to.entry_id == from.entry_id
                    {
                        return Err(verify_error(format!(
                            "changeset {} dependency.transfer to state is illegal for {}",
                            cs.seq, from.dep_id
                        )));
                    }
                    if !retired_in_cs.contains(&from.entry_id) {
                        return Err(verify_error(format!(
                            "changeset {} transfers dependency {} off non-retired entry {}",
                            cs.seq, from.dep_id, from.entry_id
                        )));
                    }
                    let entry = replay.entries.get(&to.entry_id).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} transfers dependency {} to unknown entry {}",
                            cs.seq, from.dep_id, to.entry_id
                        ))
                    })?;
                    if !created_in_cs.contains(&to.entry_id)
                        || entry.state != "live"
                        || entry.document_id != to.document_id
                        || entry.slot_id.as_deref() != Some(to.slot_id.as_str())
                        || entry.version != to.snapshot_version
                        || entry.content_hash != to.snapshot_hash
                    {
                        return Err(verify_error(format!(
                            "changeset {} transfers dependency {} to an invalid entry snapshot {}",
                            cs.seq, from.dep_id, to.entry_id
                        )));
                    }
                    replay.dependencies.insert(to.dep_id.clone(), to);
                }
                "dependency.release" => {
                    if header_kind != "voucher_change" {
                        return Err(verify_error(format!(
                            "changeset {} dependency.release is not in a voucher change",
                            cs.seq
                        )));
                    }
                    let from = DependencyRow::from_value(
                        payload
                            .get("from")
                            .ok_or_else(|| verify_error("dependency.release lacks from"))?,
                    )?;
                    let dep = DependencyRow::from_value(
                        payload
                            .get("dependency")
                            .ok_or_else(|| verify_error("dependency.release lacks dependency"))?,
                    )?;
                    if replay.dependencies.get(&from.dep_id) != Some(&from) {
                        return Err(verify_error(format!(
                            "changeset {} dependency.release from state disagrees for {}",
                            cs.seq, from.dep_id
                        )));
                    }
                    if from.state != "open"
                        || !matches!(from.kind.as_str(), "Obligation" | "MatchedReceipt")
                    {
                        return Err(verify_error(format!(
                            "changeset {} releases non-releasable dependency {}",
                            cs.seq, from.dep_id
                        )));
                    }
                    let action = dep.release_action.as_deref().unwrap_or("");
                    let action_ok = match dep.kind.as_str() {
                        "Obligation" => matches!(action, "settled" | "ended"),
                        "MatchedReceipt" => matches!(action, "unmatched" | "discarded"),
                        _ => false,
                    };
                    if dep.dep_id != from.dep_id
                        || dep.entry_id != from.entry_id
                        || dep.document_id != from.document_id
                        || dep.slot_id != from.slot_id
                        || dep.snapshot_version != from.snapshot_version
                        || dep.snapshot_hash != from.snapshot_hash
                        || dep.kind != from.kind
                        || dep.reference != from.reference
                        || dep.origin_cs != from.origin_cs
                        || dep.state != "released"
                        || dep.last_cs != cs.seq
                        || dep.released_cs != Some(cs.seq)
                        || !action_ok
                        || dep
                            .release_reason
                            .as_deref()
                            .is_none_or(|r| r.trim().is_empty() || r.len() > 1000)
                    {
                        return Err(verify_error(format!(
                            "changeset {} dependency.release payload is illegal for {}",
                            cs.seq, from.dep_id
                        )));
                    }
                    if !retired_in_cs.contains(&from.entry_id) {
                        return Err(verify_error(format!(
                            "changeset {} releases dependency {} without retiring entry {}",
                            cs.seq, from.dep_id, from.entry_id
                        )));
                    }
                    release_shapes.push((dep.dep_id.clone(), dep.kind.clone(), action.to_string()));
                    replay.dependencies.insert(dep.dep_id.clone(), dep);
                }
                "dependency.restore" => {
                    if header_kind != "changeset_undo" {
                        return Err(verify_error(format!(
                            "changeset {} dependency.restore is not in an undo",
                            cs.seq
                        )));
                    }
                    let from = DependencyRow::from_value(
                        payload
                            .get("from")
                            .ok_or_else(|| verify_error("dependency.restore lacks from"))?,
                    )?;
                    let to = DependencyRow::from_value(
                        payload
                            .get("to")
                            .ok_or_else(|| verify_error("dependency.restore lacks to"))?,
                    )?;
                    let undo_of = expect_u64(payload, "undo_of_cs")?;
                    if undo_target_in_cs != Some(undo_of) {
                        return Err(verify_error(format!(
                            "changeset {} dependency.restore target {undo_of} disagrees with its undo",
                            cs.seq
                        )));
                    }
                    if replay.dependencies.get(&from.dep_id) != Some(&from) {
                        return Err(verify_error(format!(
                            "changeset {} dependency.restore from state disagrees for {}",
                            cs.seq, from.dep_id
                        )));
                    }
                    if to.dep_id != from.dep_id
                        || to.document_id != from.document_id
                        || to.kind != from.kind
                        || to.reference != from.reference
                        || to.origin_cs != from.origin_cs
                        || to.state != "open"
                        || to.last_cs != cs.seq
                        || to.released_cs.is_some()
                        || to.release_action.is_some()
                        || to.release_reason.is_some()
                    {
                        return Err(verify_error(format!(
                            "changeset {} dependency.restore to state is illegal for {}",
                            cs.seq, from.dep_id
                        )));
                    }
                    let entry = replay.entries.get(&to.entry_id).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} restores dependency {} to unknown entry {}",
                            cs.seq, from.dep_id, to.entry_id
                        ))
                    })?;
                    if !created_in_cs.contains(&to.entry_id)
                        || entry.state != "live"
                        || entry.document_id != to.document_id
                        || entry.slot_id.as_deref() != Some(to.slot_id.as_str())
                        || entry.version != to.snapshot_version
                        || entry.content_hash != to.snapshot_hash
                    {
                        return Err(verify_error(format!(
                            "changeset {} restores dependency {} to an invalid entry snapshot {}",
                            cs.seq, from.dep_id, to.entry_id
                        )));
                    }
                    let target = changesets
                        .iter()
                        .find(|c| c.seq == undo_of)
                        .ok_or_else(|| verify_error("restore names missing undo target"))?;
                    if from.state == "open" {
                        if !retired_in_cs.contains(&from.entry_id) {
                            return Err(verify_error(format!(
                                "changeset {} restores open dependency {} without retiring {}",
                                cs.seq, from.dep_id, from.entry_id
                            )));
                        }
                        let matched = target.ops.iter().any(|op| {
                            if op.kind != "dependency.transfer" {
                                return false;
                            }
                            let p = &op.payload;
                            let (Some(tfrom), Some(tto)) = (
                                p.get("from")
                                    .and_then(|v| DependencyRow::from_value(v).ok()),
                                p.get("to").and_then(|v| DependencyRow::from_value(v).ok()),
                            ) else {
                                return false;
                            };
                            tfrom.dep_id == from.dep_id
                                && tfrom.slot_id == to.slot_id
                                && tto.slot_id == from.slot_id
                        });
                        if !matched {
                            return Err(verify_error(format!(
                                "changeset {} restores dependency {} without its target transfer",
                                cs.seq, from.dep_id
                            )));
                        }
                    } else if from.state == "released" {
                        if from.released_cs != Some(undo_of) {
                            return Err(verify_error(format!(
                                "changeset {} restores released dependency {} not released by target {undo_of}",
                                cs.seq, from.dep_id
                            )));
                        }
                        let matched = target.ops.iter().any(|op| {
                            if op.kind != "dependency.release" {
                                return false;
                            }
                            let p = &op.payload;
                            let Some(tdep) = p
                                .get("dependency")
                                .and_then(|v| DependencyRow::from_value(v).ok())
                            else {
                                return false;
                            };
                            tdep.dep_id == from.dep_id
                                && tdep.entry_id == from.entry_id
                                && tdep.state == "released"
                                && to.slot_id == from.slot_id
                        });
                        if !matched {
                            return Err(verify_error(format!(
                                "changeset {} restores dependency {} without its target release",
                                cs.seq, from.dep_id
                            )));
                        }
                    } else {
                        return Err(verify_error(format!(
                            "changeset {} restores dependency {} from illegal state {}",
                            cs.seq, from.dep_id, from.state
                        )));
                    }
                    restored_deps.insert(to.dep_id.clone());
                    replay.dependencies.insert(to.dep_id.clone(), to);
                }
                "year.define" => {
                    if header_kind != "year_change" {
                        return Err(verify_error(format!(
                            "changeset {} carries year.define without year_change header",
                            cs.seq
                        )));
                    }
                    year_op_count += 1;
                    let start = expect_str(payload, "start_date")?.to_string();
                    let end = expect_str(payload, "end_date")?.to_string();
                    let actor = expect_str(payload, "actor")?.to_string();
                    let recorded_at = expect_str(payload, "recorded_at")?.to_string();
                    if expect_u64(payload, "origin_cs")? != cs.seq {
                        return Err(verify_error("year.define origin_cs disagrees"));
                    }
                    if replay.definitions.contains_key(&start) {
                        return Err(verify_error(format!(
                            "changeset {} repeats definition {start}",
                            cs.seq
                        )));
                    }
                    let old_calendar = replay.calendar()?;
                    let start_date = Date::parse(&start)
                        .map_err(|e| verify_error(format!("invalid start_date {start}: {e}")))?;
                    let end_date = Date::parse(&end)
                        .map_err(|e| verify_error(format!("invalid end_date {end}: {e}")))?;
                    let fy = FiscalYear::new(start_date, end_date)
                        .map_err(|e| verify_error(format!("invalid definition: {e}")))?;
                    let mut defs = Vec::new();
                    for (s, (e, _, _)) in replay.definitions.iter() {
                        let sd = Date::parse(s).map_err(|e| verify_error(e.to_string()))?;
                        let ed = Date::parse(e).map_err(|e| verify_error(e.to_string()))?;
                        defs.push(
                            FiscalYear::new(sd, ed).map_err(|e| verify_error(e.to_string()))?,
                        );
                    }
                    defs.push(fy);
                    let new_calendar = FiscalCalendar::new(defs)
                        .map_err(|e| verify_error(format!("definitions invalid: {e}")))?;
                    // no ordinary entry moves year
                    for entry in replay.entries.values() {
                        if entry.state == "reversal" {
                            continue;
                        }
                        let content = contents.get(&entry.content_seq).ok_or_else(|| {
                            verify_error(format!("entry {} content missing", entry.id))
                        })?;
                        if let Some(date) = content.posting_date {
                            let before = old_calendar.year_of(date).ok().map(|y| y.year());
                            let after = new_calendar.year_of(date).ok().map(|y| y.year());
                            if before != after {
                                return Err(verify_error(format!(
                                    "changeset {} definition moves entry {} between fiscal years",
                                    cs.seq, entry.id
                                )));
                            }
                        }
                    }
                    // recorded year labels keep their dates
                    for year in replay.years.keys() {
                        if old_calendar.year(*year).ok() != new_calendar.year(*year).ok() {
                            return Err(verify_error(format!(
                                "changeset {} definition changes recorded fiscal year {year}",
                                cs.seq
                            )));
                        }
                    }
                    for attr in &replay.attributions {
                        let y = attr.effective_year;
                        if old_calendar.year(y).ok() != new_calendar.year(y).ok() {
                            return Err(verify_error(format!(
                                "changeset {} definition changes attributed year {y}",
                                cs.seq
                            )));
                        }
                    }
                    for attr in replay.legacy_attributions.values() {
                        let y = attr.effective_year;
                        if old_calendar.year(y).ok() != new_calendar.year(y).ok() {
                            return Err(verify_error(format!(
                                "changeset {} definition changes legacy attributed year {y}",
                                cs.seq
                            )));
                        }
                    }
                    // Active periods as of this changeset must remain representable.
                    for (id, state) in &period_states {
                        if state == "Open" {
                            continue;
                        }
                        let period = PeriodId::parse(id)
                            .map_err(|e| verify_error(format!("bad period {id}: {e}")))?;
                        if !period.is_month() {
                            let mut ok = true;
                            for month in 1..=12 {
                                let day = Date::from_ymd(period.year(), month, 1)
                                    .map_err(|e| verify_error(e.to_string()))?;
                                if !new_calendar
                                    .year_of(day)
                                    .is_ok_and(|fy| fy.is_calendar_year())
                                {
                                    ok = false;
                                    break;
                                }
                            }
                            if !ok {
                                return Err(verify_error(format!(
                                    "changeset {} definition strands active quarter {id}",
                                    cs.seq
                                )));
                            }
                        }
                    }
                    replay.definitions.insert(start, (end, actor, recorded_at));
                }
                "year.attribute" => {
                    if header_kind != "year_change" {
                        return Err(verify_error(format!(
                            "changeset {} carries year.attribute without year_change header",
                            cs.seq
                        )));
                    }
                    year_op_count += 1;
                    let seq = expect_u64(payload, "seq")?;
                    if seq != replay.attributions.len() as u64 + 1 {
                        return Err(verify_error(format!(
                            "changeset {} attribution seq {seq} is not contiguous",
                            cs.seq
                        )));
                    }
                    let entry_id = expect_str(payload, "entry_id")?.to_string();
                    let document_id = expect_str(payload, "document_id")?.to_string();
                    let slot_id = expect_str(payload, "slot_id")?.to_string();
                    let number = expect_u64(payload, "number")?;
                    let snapshot = payload
                        .get("snapshot")
                        .ok_or_else(|| verify_error("year.attribute lacks snapshot"))?;
                    if expect_str(snapshot, "id")? != entry_id {
                        return Err(verify_error("year.attribute snapshot id disagrees"));
                    }
                    let version = expect_u64(snapshot, "version")?;
                    let hash = parse_hash(expect_str(snapshot, "content_hash")?, "attr snapshot")?;
                    let effective_year = expect_i64(payload, "effective_year")? as i32;
                    let run_id = expect_str(payload, "run_id")?.to_string();
                    let actor = expect_str(payload, "actor")?.to_string();
                    let ts = expect_str(payload, "ts")?.to_string();
                    let origin_cs = expect_u64(payload, "origin_cs")?;
                    if origin_cs != cs.seq {
                        return Err(verify_error(format!(
                            "changeset {} attribution origin_cs disagrees",
                            cs.seq
                        )));
                    }
                    let entry = replay.entries.get(&entry_id).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} attribution names unknown entry {entry_id}",
                            cs.seq
                        ))
                    })?;
                    if entry.state != "live"
                        || entry.document_id != document_id
                        || entry.slot_id.as_deref() != Some(slot_id.as_str())
                        || entry.version != version
                        || entry.content_hash != hash
                    {
                        return Err(verify_error(format!(
                            "changeset {} attribution snapshot disagrees with live entry {entry_id}",
                            cs.seq
                        )));
                    }
                    let slot = replay.slots.get(&slot_id).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} attribution names missing slot {slot_id}",
                            cs.seq
                        ))
                    })?;
                    if slot.number != Some(number)
                        || slot.current_entry_id.as_deref() != Some(entry_id.as_str())
                    {
                        return Err(verify_error(format!(
                            "changeset {} attribution number/current disagrees with slot {slot_id}",
                            cs.seq
                        )));
                    }
                    let content = contents.get(&entry.content_seq).ok_or_else(|| {
                        verify_error(format!("attribution entry {entry_id} content missing"))
                    })?;
                    let posting_date = content.posting_date.ok_or_else(|| {
                        verify_error(format!("attribution entry {entry_id} is not ordinary"))
                    })?;
                    let calendar = replay.calendar()?;
                    let posting_year = calendar
                        .year_of(posting_date)
                        .map_err(|e| verify_error(format!("posting year: {e}")))?
                        .year();
                    if effective_year > posting_year {
                        return Err(verify_error(format!(
                            "changeset {} attribution {entry_id} targets later year {effective_year}",
                            cs.seq
                        )));
                    }
                    calendar
                        .year(effective_year)
                        .map_err(|e| verify_error(format!("target year missing: {e}")))?;
                    if let Some((sealed, _)) = replay
                        .years
                        .iter()
                        .find(|(year, row)| **year >= effective_year && row.state == "Sealed")
                    {
                        return Err(verify_error(format!(
                            "changeset {} attribution {entry_id} into effective year {effective_year} after year {sealed} sealed",
                            cs.seq
                        )));
                    }
                    if replay.legacy_attributions.contains_key(&number) {
                        return Err(verify_error(format!(
                            "changeset {} attributes entry {entry_id} (#{number}) which the legacy numeric log already attributes",
                            cs.seq
                        )));
                    }
                    if replay.attributions.iter().any(|a| {
                        a.entry_id == entry_id || a.number == number || a.slot_id == slot_id
                    }) {
                        return Err(verify_error(format!(
                            "changeset {} attributes entry {entry_id} a second time",
                            cs.seq
                        )));
                    }
                    let dep_value = payload
                        .get("dependency")
                        .ok_or_else(|| verify_error("year.attribute lacks dependency"))?;
                    let dep = DependencyRow::from_value(dep_value)?;
                    if dep.dep_id != format!("attribution:{entry_id}")
                        || dep.kind != "Attribution"
                        || dep.entry_id != entry_id
                        || dep.document_id != document_id
                        || dep.slot_id != slot_id
                        || dep.snapshot_version != version
                        || dep.snapshot_hash != hash
                        || dep.state != "open"
                        || dep.origin_cs != cs.seq
                        || dep.last_cs != cs.seq
                        || dep.released_cs.is_some()
                        || dep.release_action.is_some()
                        || dep.release_reason.is_some()
                    {
                        return Err(verify_error(format!(
                            "changeset {} attribution dependency is illegal",
                            cs.seq
                        )));
                    }
                    if replay.dependencies.contains_key(&dep.dep_id) {
                        return Err(verify_error(format!(
                            "changeset {} repeats dependency {}",
                            cs.seq, dep.dep_id
                        )));
                    }
                    replay.dependencies.insert(dep.dep_id.clone(), dep);
                    replay.attributions.push(JournalAttrRow {
                        seq,
                        entry_id,
                        document_id,
                        slot_id,
                        number,
                        snapshot_version: version,
                        snapshot_hash: hash,
                        effective_year,
                        run_id,
                        actor,
                        ts,
                        origin_cs,
                    });
                }
                "year.transition" => {
                    if header_kind != "year_change" {
                        return Err(verify_error(format!(
                            "changeset {} carries year.transition without year_change header",
                            cs.seq
                        )));
                    }
                    year_op_count += 1;
                    let year = expect_i64(payload, "year")? as i32;
                    let year_seq = expect_u64(payload, "year_seq")?;
                    let prev_hash = parse_hash(expect_str(payload, "prev_hash")?, "year prev")?;
                    let hash = parse_hash(expect_str(payload, "hash")?, "year hash")?;
                    let log_seq = expect_u64(payload, "log_seq")?;
                    let from = expect_str(payload, "from")?.to_string();
                    let to = expect_str(payload, "to")?.to_string();
                    let statements_hash =
                        expect_opt_str(payload, "statements_hash")?.map(str::to_string);
                    let asset_register_json =
                        payload.get("asset_register_json").and_then(|v| match v {
                            Value::Null => None,
                            Value::String(s) => Some(s.clone()),
                            _ => None,
                        });
                    let run_id = expect_str(payload, "run_id")?.to_string();
                    let actor = expect_str(payload, "actor")?.to_string();
                    let ts = expect_str(payload, "ts")?.to_string();
                    if expect_u64(payload, "origin_cs")? != cs.seq {
                        return Err(verify_error("year.transition origin_cs disagrees"));
                    }
                    if from != "Open" || to != "Sealed" {
                        return Err(verify_error("year.transition is not Open→Sealed"));
                    }
                    if log_seq != last_year_log_seq + 1 {
                        return Err(verify_error(format!(
                            "changeset {} year transition log seq {log_seq} is not next after {last_year_log_seq}",
                            cs.seq
                        )));
                    }
                    let calendar_for_check = replay.calendar()?;
                    let fiscal_for_check = calendar_for_check.year(year).map_err(|e| {
                        verify_error(format!("year transition target missing: {e}"))
                    })?;
                    let expected_periods =
                        expected_year_close_periods(&fiscal_for_check, &period_states)?;
                    let required = payload
                        .get("required_sealed_periods")
                        .and_then(Value::as_array)
                        .ok_or_else(|| {
                            verify_error("year.transition lacks required_sealed_periods")
                        })?
                        .iter()
                        .map(|v| {
                            v.as_str()
                                .map(str::to_string)
                                .ok_or_else(|| verify_error("period id not string"))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    if required != expected_periods {
                        return Err(verify_error(format!(
                            "changeset {} year {year} required sealed periods {:?} are not the year's coverage {:?}",
                            cs.seq, required, expected_periods
                        )));
                    }
                    for pid in &required {
                        if period_states.get(pid).map(String::as_str) != Some("Sealed") {
                            return Err(verify_error(format!(
                                "changeset {} seals year {year} while subperiod {pid} is not Sealed",
                                cs.seq
                            )));
                        }
                    }
                    let cur = replay.years.get(&year).cloned().unwrap_or(YearState {
                        year,
                        state: "Open".into(),
                        statements_hash: None,
                        owning_run_id: None,
                        head_seq: 0,
                        head_hash: Hash::zero(),
                    });
                    if cur.state != "Open"
                        || cur.head_seq.checked_add(1) != Some(year_seq)
                        || cur.head_hash != prev_hash
                    {
                        return Err(verify_error(format!(
                            "changeset {} year transition predecessor disagrees for {year}",
                            cs.seq
                        )));
                    }
                    let recomputed = fiscal_year_transition_hash(
                        &prev_hash,
                        year,
                        year_seq,
                        &from,
                        &to,
                        statements_hash.as_deref(),
                        Some(run_id.as_str()),
                        &actor,
                        &ts,
                    );
                    if recomputed != hash {
                        return Err(verify_error(format!(
                            "changeset {} year transition hash does not recompute",
                            cs.seq
                        )));
                    }
                    let row = replay.year_transition_rows.get(&log_seq).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} year transition names missing log row {log_seq}",
                            cs.seq
                        ))
                    })?;
                    if row.year != year
                        || row.year_seq != year_seq
                        || row.prev_hash != prev_hash
                        || row.from_state != from
                        || row.to_state != to
                        || row.statements_hash != statements_hash
                        || row.owning_run_id.as_deref() != Some(run_id.as_str())
                        || row.actor != actor
                        || row.ts != ts
                        || row.hash != hash
                    {
                        return Err(verify_error(format!(
                            "changeset {} year transition payload disagrees with log row {log_seq}",
                            cs.seq
                        )));
                    }
                    if !replay.claimed_year_transitions.insert(log_seq) {
                        return Err(verify_error(format!(
                            "year transition row {log_seq} claimed twice"
                        )));
                    }
                    // header binding
                    let header_yt = cs
                        .header
                        .get("year_transition")
                        .ok_or_else(|| verify_error("year_change header lacks year_transition"))?;
                    if expect_i64(header_yt, "year")? as i32 != year
                        || expect_u64(header_yt, "year_seq")? != year_seq
                        || expect_u64(header_yt, "log_seq")? != log_seq
                        || parse_hash(expect_str(header_yt, "hash")?, "header yt hash")? != hash
                        || expect_str(header_yt, "from")? != from
                        || expect_str(header_yt, "to")? != to
                        || expect_str(header_yt, "run_id")? != run_id
                    {
                        return Err(verify_error(format!(
                            "changeset {} header year_transition disagrees with op",
                            cs.seq
                        )));
                    }
                    let calendar = replay.calendar()?;
                    let fiscal_year = calendar.year(year).map_err(|e| {
                        verify_error(format!("year transition target missing: {e}"))
                    })?;
                    let (expected_source, expected_opening) =
                        year_members_for_replay(&replay, &contents, &calendar, year)?;
                    let actual_source = payload
                        .get("source_members")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let actual_opening = payload
                        .get("opening_members")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    if actual_source != expected_source || actual_opening != expected_opening {
                        return Err(verify_error(format!(
                            "changeset {} year {year} source/opening members disagree with the replayed live books",
                            cs.seq
                        )));
                    }
                    let expected_opening_input = match calendar.previous(&fiscal_year) {
                        Ok(previous) => match replay.years.get(&previous.year()) {
                            Some(row) => serde_json::json!({
                                "prior_year": previous.year(),
                                "prior_state": row.state,
                                "prior_head_seq": row.head_seq,
                                "prior_head_hash": row.head_hash.to_hex(),
                                "prior_statements_hash": row.statements_hash,
                            }),
                            None => serde_json::json!({
                                "prior_year": previous.year(),
                                "prior_state": "Open",
                                "prior_head_seq": 0,
                                "prior_head_hash": Hash::zero().to_hex(),
                                "prior_statements_hash": Value::Null,
                            }),
                        },
                        Err(_) => serde_json::json!({
                            "prior_year": Value::Null,
                            "prior_state": "None",
                            "prior_head_seq": 0,
                            "prior_head_hash": Hash::zero().to_hex(),
                            "prior_statements_hash": Value::Null,
                        }),
                    };
                    if payload.get("opening_input") != Some(&expected_opening_input) {
                        return Err(verify_error(format!(
                            "changeset {} year {year} opening input disagrees with the replayed prior year",
                            cs.seq
                        )));
                    }
                    if let Some(register) = &asset_register_json {
                        if let Some(stored) = read_actual_year_asset_registers(conn)?.get(&year) {
                            if stored != register {
                                return Err(verify_error(format!(
                                    "changeset {} year {year} asset register disagrees with stored row",
                                    cs.seq
                                )));
                            }
                        } else {
                            return Err(verify_error(format!(
                                "changeset {} year {year} asset register row missing",
                                cs.seq
                            )));
                        }
                    }
                    replay.years.insert(
                        year,
                        YearState {
                            year,
                            state: to,
                            statements_hash,
                            owning_run_id: Some(run_id),
                            head_seq: year_seq,
                            head_hash: hash,
                        },
                    );
                    last_year_log_seq = log_seq;
                }
                "rebook.claimed" => {
                    let retired_id = expect_str(payload, "retired_entry_id")?.to_string();
                    replay.check_protected(&retired_id, "rebook")?;
                }
                "changeset.undo" => {
                    let target_seq = expect_u64(payload, "target_changeset_seq")?;
                    undo_target_in_cs = Some(target_seq);
                    if let Some(target) = changesets.iter().find(|c| c.seq == target_seq) {
                        for op in &target.ops {
                            if op.kind.starts_with("process.") || op.kind.starts_with("year.") {
                                return Err(verify_error(format!(
                                    "changeset {} undoes changeset {target_seq} carrying {}",
                                    cs.seq, op.kind
                                )));
                            }
                        }
                        let mut required = BTreeSet::new();
                        for op in &target.ops {
                            let dep_id = match op.kind.as_str() {
                                "dependency.transfer" => op
                                    .payload
                                    .get("to")
                                    .and_then(|v| v.get("dep_id"))
                                    .and_then(Value::as_str),
                                "dependency.release" => op
                                    .payload
                                    .get("dependency")
                                    .and_then(|v| v.get("dep_id"))
                                    .and_then(Value::as_str),
                                _ => None,
                            };
                            if let Some(dep_id) = dep_id {
                                required.insert(dep_id.to_string());
                            }
                        }
                        undo_required_deps = Some(required);
                    }
                }
                _ => {}
            }
        }
        if let Some(required) = undo_required_deps {
            for dep_id in required {
                if !restored_deps.contains(&dep_id) {
                    return Err(verify_error(format!(
                        "changeset {} undo does not restore dependency {}",
                        cs.seq, dep_id
                    )));
                }
            }
        }
        for (dep_id, kind, action) in &release_shapes {
            let void_only = kind == "MatchedReceipt" || (kind == "Obligation" && action == "ended");
            if void_only && !created_in_cs.is_empty() {
                return Err(verify_error(format!(
                    "changeset {} releases {} dependency {} during a replacement; only a void may do that",
                    cs.seq, kind, dep_id
                )));
            }
            if kind == "Obligation" && action == "settled" && created_in_cs.is_empty() {
                return Err(verify_error(format!(
                    "changeset {} settles obligation {} without a replacement entry",
                    cs.seq, dep_id
                )));
            }
        }
        for id in &retired_in_cs {
            if let Some(dep) = replay
                .dependencies
                .values()
                .find(|dep| dep.entry_id == *id && dep.state == "open")
            {
                return Err(verify_error(format!(
                    "changeset {} retires entry {id} while open dependency {} still points at it",
                    cs.seq, dep.dep_id
                )));
            }
        }
        for dep in replay.dependencies.values() {
            match dep.state.as_str() {
                "open" => {
                    let entry = replay.entries.get(&dep.entry_id).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} open dependency {} points at missing entry {}",
                            cs.seq, dep.dep_id, dep.entry_id
                        ))
                    })?;
                    if entry.state != "live"
                        || entry.document_id != dep.document_id
                        || entry.slot_id.as_deref() != Some(dep.slot_id.as_str())
                        || entry.version != dep.snapshot_version
                        || entry.content_hash != dep.snapshot_hash
                    {
                        return Err(verify_error(format!(
                            "changeset {} open dependency {} points at retired or changed entry {}",
                            cs.seq, dep.dep_id, dep.entry_id
                        )));
                    }
                    if dep.released_cs.is_some()
                        || dep.release_action.is_some()
                        || dep.release_reason.is_some()
                    {
                        return Err(verify_error(format!(
                            "changeset {} open dependency {} carries release fields",
                            cs.seq, dep.dep_id
                        )));
                    }
                }
                "released" => {
                    let action = dep.release_action.as_deref().unwrap_or("");
                    let action_ok = match dep.kind.as_str() {
                        "Obligation" => matches!(action, "settled" | "ended"),
                        "MatchedReceipt" => matches!(action, "unmatched" | "discarded"),
                        _ => false,
                    };
                    if dep.released_cs.is_none()
                        || dep.released_cs != Some(dep.last_cs)
                        || !action_ok
                        || dep
                            .release_reason
                            .as_deref()
                            .is_none_or(|r| r.trim().is_empty())
                    {
                        return Err(verify_error(format!(
                            "changeset {} released dependency {} vanished without a valid reason",
                            cs.seq, dep.dep_id
                        )));
                    }
                }
                other => {
                    return Err(verify_error(format!(
                        "changeset {} dependency {} has illegal state {other}",
                        cs.seq, dep.dep_id
                    )));
                }
            }
        }
        if completed_count > 1 || released_count > 1 || year_op_count > 1 {
            return Err(verify_error(format!(
                "changeset {} carries more than one process/year completion op",
                cs.seq
            )));
        }
    }

    if replay.claimed_year_transitions.len() != replay.year_transition_rows.len() {
        return Err(verify_error(format!(
            "fiscal_year_transition has {} rows but year.transition ops claim {}",
            replay.year_transition_rows.len(),
            replay.claimed_year_transitions.len()
        )));
    }

    // Exact projection equality both ways.
    let actual_effects = read_actual_process_effects(conn)?;
    if actual_effects != replay.effects {
        return Err(verify_error(
            "process_effect projection disagrees with the replayed change log",
        ));
    }
    let actual_deps = read_actual_dependencies(conn)?;
    if actual_deps != replay.dependencies {
        return Err(verify_error(
            "voucher_dependency projection disagrees with the replayed change log",
        ));
    }
    let actual_attrs = read_actual_journal_attributions(conn)?;
    if actual_attrs != replay.attributions {
        return Err(verify_error(
            "journal_attribution projection disagrees with the replayed change log",
        ));
    }
    let actual_defs = read_actual_definitions(conn)?;
    if actual_defs != replay.definitions {
        return Err(verify_error(
            "fiscal_year_definition projection disagrees with year.define ops",
        ));
    }
    let actual_registers = read_actual_year_asset_registers(conn)?;
    let mut expected_registers = BTreeMap::new();
    for cs in &changesets {
        for op in &cs.ops {
            if op.kind == "year.transition" {
                if let Some(Value::String(text)) = op.payload.get("asset_register_json") {
                    let year = expect_i64(&op.payload, "year")? as i32;
                    expected_registers.insert(year, text.clone());
                }
            }
        }
    }
    if actual_registers != expected_registers {
        return Err(verify_error(
            "fiscal_year_asset_register disagrees with year.transition ops",
        ));
    }
    let actual_years = read_actual_year_states(conn)?;
    for (year, expected) in &replay.years {
        let actual = actual_years.get(year).ok_or_else(|| {
            verify_error(format!(
                "fiscal_year {year} row missing after replayed transitions"
            ))
        })?;
        if actual != expected {
            return Err(verify_error(format!(
                "fiscal_year {year} stored row disagrees with the replayed transitions"
            )));
        }
    }
    for year in actual_years.keys() {
        if !replay.years.contains_key(year) {
            return Err(verify_error(format!(
                "fiscal_year {year} row has no replayed year.transition"
            )));
        }
    }
    // Legacy number attribution must still map to a slot number and must not
    // duplicate a journal attribution.
    let actual_slots = read_actual_slots(conn)?;
    let numbers: BTreeSet<u64> = actual_slots.values().filter_map(|s| s.number).collect();
    for legacy in legacy {
        if !numbers.contains(&legacy.voucher_number) {
            return Err(verify_error(format!(
                "legacy attribution names voucher_number {} which no slot owns",
                legacy.voucher_number
            )));
        }
    }
    Ok(ProcessYearVerifyReport {
        journal_attribution_count: replay.attributions.len() as u64,
    })
}

fn expected_year_close_periods(
    fiscal_year: &FiscalYear,
    period_states: &BTreeMap<String, String>,
) -> Result<Vec<String>, LedgerError> {
    if !fiscal_year.is_calendar_year() {
        for (id, state) in period_states {
            if state == "Open" {
                continue;
            }
            let period =
                PeriodId::parse(id).map_err(|e| verify_error(format!("bad period {id}: {e}")))?;
            if !period.is_month() {
                let (first, last) = period.month_bounds();
                let overlaps = (first..=last).any(|month| {
                    Date::from_ymd(period.year(), month.into(), 1)
                        .is_ok_and(|day| fiscal_year.contains(day))
                });
                if overlaps {
                    return Err(verify_error(format!(
                        "fiscal year {} is closed by month but quarter {id} inside it is {}",
                        fiscal_year.year(),
                        state
                    )));
                }
            }
        }
        return Ok(fiscal_year
            .month_periods()
            .map_err(|e| verify_error(format!("year month periods: {e}")))?
            .into_iter()
            .map(|p| p.to_string())
            .collect());
    }
    let year = fiscal_year.year();
    let uses_months = period_states.iter().any(|(id, state)| {
        if state == "Open" {
            return false;
        }
        PeriodId::parse(id).is_ok_and(|period| period.year() == year && period.is_month())
    });
    if uses_months {
        (1..=12)
            .map(|month| {
                PeriodId::new_month(year, month)
                    .map(|p| p.to_string())
                    .map_err(|e| verify_error(format!("month period: {e}")))
            })
            .collect()
    } else {
        (1..=4)
            .map(|quarter| {
                PeriodId::new(year, quarter)
                    .map(|p| p.to_string())
                    .map_err(|e| verify_error(format!("quarter period: {e}")))
            })
            .collect()
    }
}

fn year_members_for_replay(
    replay: &Replay,
    contents: &BTreeMap<u64, ContentInfo>,
    calendar: &FiscalCalendar,
    year: i32,
) -> Result<(Vec<Value>, Vec<Value>), LedgerError> {
    let journal_attr: BTreeMap<String, i32> = replay
        .attributions
        .iter()
        .map(|a| (a.entry_id.clone(), a.effective_year))
        .collect();
    let legacy_attr: BTreeMap<u64, i32> = replay
        .legacy_attributions
        .iter()
        .map(|(number, attr)| (*number, attr.effective_year))
        .collect();
    let mut pairs: Vec<(u64, String)> = replay
        .entries
        .values()
        .filter(|e| e.state == "live" && e.slot_id.is_some())
        .map(|e| {
            let number = e
                .slot_id
                .as_ref()
                .and_then(|s| replay.slots.get(s))
                .and_then(|s| s.number)
                .unwrap_or(0);
            (number, e.id.clone())
        })
        .collect();
    pairs.sort();
    let mut source = Vec::new();
    let mut opening = Vec::new();
    for (number, id) in pairs {
        let entry = replay
            .entries
            .get(&id)
            .ok_or_else(|| verify_error("entry vanished"))?;
        let content = contents
            .get(&entry.content_seq)
            .ok_or_else(|| verify_error(format!("entry {id} content missing")))?;
        let posting_date = content
            .posting_date
            .ok_or_else(|| verify_error(format!("live entry {id} is not ordinary")))?;
        let posting_year = calendar
            .year_of(posting_date)
            .map_err(|e| verify_error(format!("posting year: {e}")))?
            .year();
        let effective_year = journal_attr
            .get(&id)
            .copied()
            .or_else(|| legacy_attr.get(&number).copied())
            .unwrap_or(posting_year);
        let member = serde_json::json!({
            "slot_id": entry.slot_id.as_deref().unwrap_or(""),
            "entry_id": id,
            "document_id": entry.document_id,
            "number": number,
            "version": entry.version,
            "content_hash": entry.content_hash.to_hex(),
            "effective_year": effective_year,
            "posting_date": posting_date.to_string(),
        });
        if effective_year == year {
            source.push(member);
        } else if effective_year < year {
            opening.push(member);
        }
    }
    Ok((source, opening))
}
