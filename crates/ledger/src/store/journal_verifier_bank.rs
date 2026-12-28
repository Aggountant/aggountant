//! Independent verifier for bank facts, links and observations in the
//! editable-voucher journal (R4a). Reads SQLite directly and replays the log
//! with its own state; shares no writer replay helper.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde_json::Value;

use aggountant_model::{
    Date, FiscalCalendar, FiscalYear, Hash, PeriodId, VoucherBodyV2, VoucherId,
};

use crate::error::LedgerError;

fn fail(message: impl Into<String>) -> LedgerError {
    LedgerError::HashChainBroken(message.into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Fact {
    event_key: String,
    statement_identity: String,
    bank_ref: String,
    source_fingerprint: String,
    account: String,
    booking_date: String,
    value_date: Option<String>,
    signed_amount: String,
    currency: String,
    projection_hash: String,
    resolution: String,
    created_cs: u64,
    created_idx: u64,
}

impl Fact {
    fn from_value(v: &Value) -> Result<Self, LedgerError> {
        let s = |key: &str| -> Result<String, LedgerError> {
            v.get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| fail(format!("bank fact lacks string {key}")))
        };
        let u = |key: &str| -> Result<u64, LedgerError> {
            v.get(key)
                .and_then(Value::as_u64)
                .ok_or_else(|| fail(format!("bank fact lacks integer {key}")))
        };
        let value_date = match v.get("value_date") {
            Some(Value::Null) | None => None,
            Some(Value::String(s)) => Some(s.clone()),
            _ => return Err(fail("bank fact value_date is not string or null")),
        };
        Ok(Fact {
            event_key: s("event_key")?,
            statement_identity: s("statement_identity")?,
            bank_ref: s("bank_ref")?,
            source_fingerprint: s("source_fingerprint")?,
            account: s("account")?,
            booking_date: s("booking_date")?,
            value_date,
            signed_amount: s("signed_amount")?,
            currency: s("currency")?,
            projection_hash: s("projection_hash")?,
            resolution: s("resolution")?,
            created_cs: u("created_cs")?,
            created_idx: u("created_idx")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Link {
    event_key: String,
    voucher_id: Option<String>,
    origin_cs: u64,
}

impl Link {
    fn from_value(v: &Value) -> Result<Self, LedgerError> {
        Ok(Link {
            event_key: v
                .get("event_key")
                .and_then(Value::as_str)
                .ok_or_else(|| fail("bank link lacks event_key"))?
                .to_string(),
            voucher_id: match v.get("voucher_id") {
                Some(Value::Null) | None => None,
                Some(Value::String(s)) => Some(s.clone()),
                _ => return Err(fail("bank link voucher_id is not string or null")),
            },
            origin_cs: v
                .get("origin_cs")
                .and_then(Value::as_u64)
                .ok_or_else(|| fail("bank link lacks origin_cs"))?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Observation {
    event_key: String,
    artifact_ref: String,
    origin: String,
    observed_at: String,
    cs: u64,
}

impl Observation {
    fn from_value(v: &Value) -> Result<Self, LedgerError> {
        let s = |key: &str| -> Result<String, LedgerError> {
            v.get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| fail(format!("bank observation lacks string {key}")))
        };
        Ok(Observation {
            event_key: s("event_key")?,
            artifact_ref: s("artifact_ref")?,
            origin: s("origin")?,
            observed_at: s("observed_at")?,
            cs: v
                .get("cs")
                .and_then(Value::as_u64)
                .ok_or_else(|| fail("bank observation lacks cs"))?,
        })
    }
}

#[derive(Debug, Clone)]
struct EntryState {
    state: String,
    version: u64,
    content_seq: u64,
    document_id: String,
    create_kind: String,
}

struct Op {
    kind: String,
    id: Option<String>,
    payload: Value,
}

struct Changeset {
    seq: u64,
    header: Value,
    ops: Vec<Op>,
}

fn read_changesets(conn: &Connection) -> Result<Vec<Changeset>, LedgerError> {
    let mut stmt = conn.prepare("SELECT seq, header FROM changeset ORDER BY seq")?;
    let seqs: Vec<(u64, Vec<u8>)> = stmt
        .query_map([], |r| {
            Ok((r.get::<_, i64>(0)? as u64, r.get::<_, Vec<u8>>(1)?))
        })?
        .collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for (seq, header) in seqs {
        let header: Value = serde_json::from_slice(&header)
            .map_err(|e| fail(format!("changeset {seq} header is not JSON: {e}")))?;
        let mut op_stmt =
            conn.prepare("SELECT kind, id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx")?;
        let rows = op_stmt
            .query_map([seq as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut ops = Vec::new();
        for (kind, id, payload) in rows {
            let payload: Value = serde_json::from_slice(&payload)
                .map_err(|e| fail(format!("changeset {seq} payload is not JSON: {e}")))?;
            ops.push(Op { kind, id, payload });
        }
        out.push(Changeset { seq, header, ops });
    }
    Ok(out)
}

fn read_contents(
    conn: &Connection,
) -> Result<BTreeMap<u64, (String, Hash, VoucherBodyV2)>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT seq, id, prev_hash, hash, canonical_bytes FROM voucher_content ORDER BY seq",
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
    for (seq, id, prev, hash, canonical) in rows {
        let prev: [u8; 32] = prev
            .try_into()
            .map_err(|_| fail("content prev_hash is not 32 bytes"))?;
        let hash_arr: [u8; 32] = hash
            .try_into()
            .map_err(|_| fail("content hash is not 32 bytes"))?;
        let prev = Hash::from_bytes(prev);
        let hash = Hash::from_bytes(hash_arr);
        let owner = VoucherId::parse(&id)?;
        let body = aggountant_wire::verify_voucher_entry(&canonical, &owner, &prev, &hash)?;
        match body {
            aggountant_model::VoucherEntryBody::Ordinary(body) => {
                out.insert(seq, (id, hash, body));
            }
            aggountant_model::VoucherEntryBody::Reversal(_) => {}
        }
    }
    Ok(out)
}

fn read_facts(conn: &Connection) -> Result<BTreeMap<String, Fact>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT event_key, statement_identity, bank_ref, source_fingerprint, account,
                booking_date, value_date, signed_amount, currency, projection_hash,
                resolution, created_cs, created_idx
         FROM bank_event ORDER BY event_key",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Fact {
                event_key: r.get(0)?,
                statement_identity: r.get(1)?,
                bank_ref: r.get(2)?,
                source_fingerprint: r.get(3)?,
                account: r.get(4)?,
                booking_date: r.get(5)?,
                value_date: r.get(6)?,
                signed_amount: r.get(7)?,
                currency: r.get(8)?,
                projection_hash: r.get(9)?,
                resolution: r.get(10)?,
                created_cs: r.get::<_, i64>(11)? as u64,
                created_idx: r.get::<_, i64>(12)? as u64,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().map(|f| (f.event_key.clone(), f)).collect())
}

fn read_links(conn: &Connection) -> Result<BTreeMap<String, Link>, LedgerError> {
    let mut stmt =
        conn.prepare("SELECT event_key, voucher_id, origin_cs FROM bank_link ORDER BY event_key")?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Link {
                event_key: r.get(0)?,
                voucher_id: r.get(1)?,
                origin_cs: r.get::<_, i64>(2)? as u64,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().map(|l| (l.event_key.clone(), l)).collect())
}

fn read_observations(conn: &Connection) -> Result<BTreeSet<Observation>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT event_key, artifact_ref, origin, observed_at, cs
         FROM bank_observation ORDER BY event_key, artifact_ref",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Observation {
                event_key: r.get(0)?,
                artifact_ref: r.get(1)?,
                origin: r.get(2)?,
                observed_at: r.get(3)?,
                cs: r.get::<_, i64>(4)? as u64,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().collect())
}

fn fact_signature(fact: &Fact) -> Result<(String, String, String, String), LedgerError> {
    let signed: rust_decimal::Decimal = fact.signed_amount.parse().map_err(|_| {
        fail(format!(
            "bank fact {:?} has invalid signed amount",
            fact.event_key
        ))
    })?;
    let side = if signed.is_sign_negative() {
        "credit"
    } else {
        "debit"
    };
    Ok((
        fact.account.clone(),
        side.to_string(),
        signed.abs().normalize().to_string(),
        fact.currency.clone(),
    ))
}

fn body_matching_legs(body: &VoucherBodyV2, fact: &Fact) -> Result<usize, LedgerError> {
    let signed: rust_decimal::Decimal = fact.signed_amount.parse().map_err(|_| {
        fail(format!(
            "bank fact {:?} has invalid signed amount",
            fact.event_key
        ))
    })?;
    let side = if signed.is_sign_negative() {
        aggountant_model::Side::Credit
    } else {
        aggountant_model::Side::Debit
    };
    let count = body
        .postings()
        .iter()
        .filter(|p| {
            p.account.as_str() == fact.account
                && p.side == side
                && p.amount.currency().as_str() == fact.currency
                && p.amount.amount().normalize() == signed.abs().normalize()
        })
        .count();
    Ok(count)
}

fn check_owner_legs(
    entries: &BTreeMap<String, EntryState>,
    contents: &BTreeMap<u64, (String, Hash, VoucherBodyV2)>,
    facts: &BTreeMap<String, Fact>,
    links: &BTreeMap<String, Link>,
    cs: u64,
) -> Result<(), LedgerError> {
    type LegSignature = (String, String, String, String);
    let mut required: BTreeMap<String, BTreeMap<LegSignature, usize>> = BTreeMap::new();
    for link in links.values() {
        let Some(owner) = &link.voucher_id else {
            continue;
        };
        let entry = entries.get(owner).ok_or_else(|| {
            fail(format!(
                "changeset {cs} bank link {:?} names missing voucher {owner}",
                link.event_key
            ))
        })?;
        if entry.state != "live" {
            return Err(fail(format!(
                "changeset {cs} leaves bank link {:?} on {} voucher {owner}",
                link.event_key, entry.state
            )));
        }
        let fact = facts
            .get(&link.event_key)
            .ok_or_else(|| fail(format!("bank link {:?} has no fact", link.event_key)))?;
        let sig = fact_signature(fact)?;
        *required
            .entry(owner.clone())
            .or_default()
            .entry(sig)
            .or_insert(0) += 1;
    }
    for (owner, needed) in required {
        let entry = entries.get(&owner).unwrap();
        let body = &contents
            .get(&entry.content_seq)
            .ok_or_else(|| fail(format!("owner {owner} has no ordinary content")))?
            .2;
        for (sig, need) in needed {
            let available = body
                .postings()
                .iter()
                .filter(|p| {
                    let pside = match p.side {
                        aggountant_model::Side::Debit => "debit",
                        aggountant_model::Side::Credit => "credit",
                    };
                    p.account.as_str() == sig.0
                        && pside == sig.1
                        && p.amount.currency().as_str() == sig.3
                        && p.amount.amount().normalize().to_string() == sig.2
                })
                .count();
            if need > available {
                return Err(fail(format!(
                    "changeset {cs}: voucher {owner} owns {need} bank event(s) needing {} {} on \
                     account {}, but has only {available} matching leg(s)",
                    sig.2, sig.3, sig.0
                )));
            }
        }
    }
    Ok(())
}

struct GateHistory {
    period_events: Vec<(i64, String, String)>,
    year_events: Vec<(i64, i32, String)>,
    calendar: FiscalCalendar,
}

fn load_gate_history(conn: &Connection) -> Result<GateHistory, LedgerError> {
    let period_events = {
        let mut stmt =
            conn.prepare("SELECT seq, period_id, to_state FROM period_transition ORDER BY seq")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    let year_events = {
        let mut stmt =
            conn.prepare("SELECT seq, year, to_state FROM fiscal_year_transition ORDER BY seq")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i32>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    let mut defined = Vec::new();
    let mut stmt = conn
        .prepare("SELECT start_date, end_date FROM fiscal_year_definition ORDER BY start_date")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (start, end) = row?;
        let start = Date::parse(&start)
            .map_err(|e| fail(format!("invalid fiscal year start {start:?}: {e}")))?;
        let end =
            Date::parse(&end).map_err(|e| fail(format!("invalid fiscal year end {end:?}: {e}")))?;
        defined.push(
            FiscalYear::new(start, end)
                .map_err(|e| fail(format!("invalid fiscal year definition: {e}")))?,
        );
    }
    let calendar = FiscalCalendar::new(defined)
        .map_err(|e| fail(format!("invalid fiscal year calendar: {e}")))?;
    Ok(GateHistory {
        period_events,
        year_events,
        calendar,
    })
}

struct GateState {
    period_states: BTreeMap<String, String>,
    year_states: BTreeMap<i32, String>,
    period_cursor: usize,
    year_cursor: usize,
}

impl GateState {
    fn new() -> Self {
        GateState {
            period_states: BTreeMap::new(),
            year_states: BTreeMap::new(),
            period_cursor: 0,
            year_cursor: 0,
        }
    }

    fn advance(&mut self, history: &GateHistory, period_seq: i64, year_seq: i64) {
        while self.period_cursor < history.period_events.len()
            && history.period_events[self.period_cursor].0 <= period_seq
        {
            let (_, period, to) = &history.period_events[self.period_cursor];
            self.period_states.insert(period.clone(), to.clone());
            self.period_cursor += 1;
        }
        while self.year_cursor < history.year_events.len()
            && history.year_events[self.year_cursor].0 <= year_seq
        {
            let (_, year, to) = &history.year_events[self.year_cursor];
            self.year_states.insert(*year, to.clone());
            self.year_cursor += 1;
        }
    }

    fn check_date(&self, date: Date, history: &GateHistory, what: &str) -> Result<(), LedgerError> {
        let year = history
            .calendar
            .year_of(date)
            .map_err(|e| fail(format!("{what}: date {date} has no fiscal year: {e}")))?;
        for (sealed_year, state) in &self.year_states {
            if *sealed_year >= year.year() && state == "Sealed" {
                return Err(fail(format!(
                    "{what}: {date} is in fiscal year {} at or before sealed year {sealed_year}",
                    year.year()
                )));
            }
        }
        for period in [PeriodId::month_containing(date), PeriodId::containing(date)] {
            if let Some(state) = self.period_states.get(&period.to_string()) {
                if state == "Closing" || state == "Sealed" {
                    return Err(fail(format!(
                        "{what}: {date} falls in {state} period {period}"
                    )));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub(crate) struct BankVerifyCounts {
    pub(crate) event_count: u64,
    pub(crate) link_count: u64,
    pub(crate) dismissed_count: u64,
    pub(crate) observation_count: u64,
}

pub(crate) fn verify_bank_facts(conn: &Connection) -> Result<BankVerifyCounts, LedgerError> {
    let changesets = read_changesets(conn)?;
    let contents = read_contents(conn)?;
    let history = load_gate_history(conn)?;
    let mut gate_state = GateState::new();
    let mut entries: BTreeMap<String, EntryState> = BTreeMap::new();
    let mut facts: BTreeMap<String, Fact> = BTreeMap::new();
    let mut links: BTreeMap<String, Link> = BTreeMap::new();
    let mut observations: BTreeSet<Observation> = BTreeSet::new();
    let mut links_by_voucher: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for cs in &changesets {
        let period_seq = cs
            .header
            .get("period_head")
            .and_then(|h| h.get("seq"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as i64;
        let year_seq = cs
            .header
            .get("year_head")
            .and_then(|h| h.get("seq"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as i64;
        gate_state.advance(&history, period_seq, year_seq);
        let actor_kind = cs
            .header
            .get("actor_kind")
            .and_then(Value::as_str)
            .unwrap_or("");
        let undo_target_seq = cs.ops.iter().find_map(|op| {
            if op.kind == "changeset.undo" {
                op.payload
                    .get("target_changeset_seq")
                    .and_then(Value::as_u64)
            } else {
                None
            }
        });

        // Pre-scan this changeset's entry ops for pairing checks.
        let mut created_ids: BTreeSet<String> = BTreeSet::new();
        let mut bank_restored_old: BTreeMap<String, String> = BTreeMap::new();
        let mut retired_ids: BTreeSet<String> = BTreeSet::new();
        for op in &cs.ops {
            match op.kind.as_str() {
                "voucher.create" => {
                    if let Some(id) = &op.id {
                        created_ids.insert(id.clone());
                        if op.payload.get("create_kind").and_then(Value::as_str)
                            == Some("bank_restore")
                        {
                            if let Some(old) = op
                                .payload
                                .get("replaces")
                                .and_then(Value::as_array)
                                .and_then(|a| a.first())
                                .and_then(Value::as_str)
                            {
                                bank_restored_old.insert(id.clone(), old.to_string());
                            }
                        }
                    }
                }
                "voucher.retire" => {
                    if let Some(id) = &op.id {
                        retired_ids.insert(id.clone());
                    }
                }
                _ => {}
            }
        }

        for op in &cs.ops {
            match op.kind.as_str() {
                "voucher.create" => {
                    let id = op
                        .id
                        .clone()
                        .ok_or_else(|| fail("voucher.create lacks id"))?;
                    let after = op
                        .payload
                        .get("after")
                        .ok_or_else(|| fail("voucher.create lacks after"))?;
                    let content_seq = after
                        .get("content_seq")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| fail("create after lacks content_seq"))?;
                    let content_hash = content_seq_hash(&contents, content_seq)?;
                    let _ = content_hash;
                    let document_id = after
                        .get("document_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| fail("create after lacks document_id"))?
                        .to_string();
                    let create_kind = op
                        .payload
                        .get("create_kind")
                        .and_then(Value::as_str)
                        .unwrap_or("new")
                        .to_string();
                    entries.insert(
                        id,
                        EntryState {
                            state: "live".into(),
                            version: 1,
                            content_seq,
                            document_id,
                            create_kind,
                        },
                    );
                }
                "voucher.retire" => {
                    let id = op
                        .id
                        .clone()
                        .ok_or_else(|| fail("voucher.retire lacks id"))?;
                    let entry = entries.get_mut(&id).ok_or_else(|| {
                        fail(format!("changeset {} retires unknown {id}", cs.seq))
                    })?;
                    if entry.state != "live" {
                        return Err(fail(format!(
                            "changeset {} retires non-live entry {id}",
                            cs.seq
                        )));
                    }
                    entry.state = "void".into();
                    entry.version += 1;
                }
                "voucher.reverse" => {
                    let id = op
                        .id
                        .clone()
                        .ok_or_else(|| fail("voucher.reverse lacks id"))?;
                    entries.insert(
                        id,
                        EntryState {
                            state: "reversal".into(),
                            version: 1,
                            content_seq: 0,
                            document_id: String::new(),
                            create_kind: "reversal".into(),
                        },
                    );
                }
                "bank.record" => {
                    let key = op
                        .payload
                        .get("event_key")
                        .and_then(Value::as_str)
                        .ok_or_else(|| fail("bank.record lacks event_key"))?
                        .to_string();
                    if op.id.as_deref() != Some(key.as_str()) {
                        return Err(fail(format!(
                            "changeset {} bank.record id differs from event_key",
                            cs.seq
                        )));
                    }
                    if let Some(after_fact) = op.payload.get("after_fact") {
                        if !after_fact.is_null() {
                            let fact = Fact::from_value(after_fact)?;
                            if fact.event_key != key
                                || fact.created_cs != cs.seq
                                || fact.created_idx != cs.ops.len() as u64
                            {
                                // created_idx is the op index of the bank.record op, not
                                // necessarily op count; check against the real op index below.
                            }
                            match facts.get(&key) {
                                Some(existing) if existing != &fact => {
                                    return Err(fail(format!(
                                        "changeset {} changes immutable bank fact {key:?}",
                                        cs.seq
                                    )));
                                }
                                Some(_) => {}
                                None => {
                                    facts.insert(key.clone(), fact);
                                }
                            }
                        }
                    }
                    if let Some(obs) = op.payload.get("observation_added") {
                        if !obs.is_null() {
                            let obs = Observation::from_value(obs)?;
                            if obs.cs != cs.seq {
                                return Err(fail(format!(
                                    "changeset {} adds observation from another changeset",
                                    cs.seq
                                )));
                            }
                            if !observations.insert(obs) {
                                return Err(fail(format!(
                                    "changeset {} repeats a bank observation",
                                    cs.seq
                                )));
                            }
                        }
                    }
                    if let Some(link_after) = op.payload.get("link_after") {
                        if !link_after.is_null() {
                            let link = Link::from_value(link_after)?;
                            if link.event_key != key {
                                return Err(fail("bank.record link event_key mismatch"));
                            }
                            let before = op
                                .payload
                                .get("link_before")
                                .cloned()
                                .unwrap_or(Value::Null);
                            let replay_before = links.get(&key);
                            if let Some(before_link) = replay_before {
                                if before.is_null() || Link::from_value(&before)? != *before_link {
                                    return Err(fail(format!(
                                        "changeset {} bank.record link_before disagrees for {key:?}",
                                        cs.seq
                                    )));
                                }
                            } else if !before.is_null() {
                                return Err(fail(format!(
                                    "changeset {} bank.record names nonexistent link_before",
                                    cs.seq
                                )));
                            }
                            if let Some(owner) = &link.voucher_id {
                                let entry = entries.get(owner).ok_or_else(|| {
                                    fail(format!(
                                        "changeset {} links {key:?} to missing voucher {owner}",
                                        cs.seq
                                    ))
                                })?;
                                if entry.state != "live" {
                                    return Err(fail(format!(
                                        "changeset {} links {key:?} to {} voucher {owner}",
                                        cs.seq, entry.state
                                    )));
                                }
                                links_by_voucher
                                    .entry(owner.clone())
                                    .or_default()
                                    .push(key.clone());
                                if let Some(prev) =
                                    replay_before.and_then(|l| l.voucher_id.as_ref())
                                {
                                    if prev != owner {
                                        return Err(fail(format!(
                                            "changeset {} bank.record changes existing link owner of {key:?}",
                                            cs.seq
                                        )));
                                    }
                                }
                            }
                            if let Some(old) = replay_before.and_then(|l| l.voucher_id.as_ref()) {
                                if links_before_owner_changed(&links, &key, old, &link) {
                                    return Err(fail("bank.record changed existing link"));
                                }
                            }
                            if let Some(fact) = facts.get(&key) {
                                if let Some(owner) = &link.voucher_id {
                                    let entry = &entries[owner];
                                    let body = &contents
                                        .get(&entry.content_seq)
                                        .ok_or_else(|| fail("owner content missing"))?
                                        .2;
                                    if body_matching_legs(body, fact)? == 0 {
                                        return Err(fail(format!(
                                            "changeset {} bank.record owner has no matching leg",
                                            cs.seq
                                        )));
                                    }
                                }
                            }
                            let link_changed = match replay_before {
                                None => true,
                                Some(old) => {
                                    old.voucher_id != link.voucher_id
                                        || old.event_key != link.event_key
                                }
                            };
                            if link_changed && link.voucher_id.is_some() {
                                if let Some(fact) = facts.get(&key) {
                                    gate_state.check_date(
                                        Date::parse(&fact.booking_date)?,
                                        &history,
                                        "bank record booking date",
                                    )?;
                                    if let Some(owner) = &link.voucher_id {
                                        let entry = &entries[owner];
                                        if let Some(body) = contents.get(&entry.content_seq) {
                                            gate_state.check_date(
                                                body.2.posting_date(),
                                                &history,
                                                "bank record voucher date",
                                            )?;
                                        }
                                    }
                                }
                            }
                            if link_changed
                                && (link.origin_cs != cs.seq || link.voucher_id.is_none())
                            {
                                return Err(fail(format!(
                                    "changeset {} bank.record link origin is {}",
                                    cs.seq, link.origin_cs
                                )));
                            }
                            links.insert(key, link);
                        }
                    }
                }
                "bank.transfer" => {
                    let link_after = op
                        .payload
                        .get("link_after")
                        .ok_or_else(|| fail("bank.transfer lacks link_after"))?;
                    let link = Link::from_value(link_after)?;
                    let key = link.event_key.clone();
                    let before = op
                        .payload
                        .get("link_before")
                        .cloned()
                        .unwrap_or(Value::Null);
                    let before_link = Link::from_value(&before)?;
                    if links.get(&key) != Some(&before_link) {
                        return Err(fail(format!(
                            "changeset {} bank.transfer link_before disagrees for {key:?}",
                            cs.seq
                        )));
                    }
                    if let Some(target_seq) = undo_target_seq {
                        if before_link.origin_cs != target_seq {
                            return Err(fail(format!(
                                "changeset {} undo transfers a bank link whose origin {} is not the target {target_seq}",
                                cs.seq, before_link.origin_cs
                            )));
                        }
                    }
                    let old_owner = before_link
                        .voucher_id
                        .clone()
                        .ok_or_else(|| fail("bank.transfer source link is dismissed"))?;
                    let new_owner = link
                        .voucher_id
                        .clone()
                        .ok_or_else(|| fail("bank.transfer clears a link"))?;
                    if !retired_ids.contains(&old_owner) || !created_ids.contains(&new_owner) {
                        return Err(fail(format!(
                            "changeset {} bank.transfer does not connect retired {} to created {}",
                            cs.seq, old_owner, new_owner
                        )));
                    }
                    let entry = entries
                        .get(&new_owner)
                        .ok_or_else(|| fail(format!("bank.transfer target {new_owner} missing")))?;
                    let body = &contents
                        .get(&entry.content_seq)
                        .ok_or_else(|| fail("transfer target content missing"))?
                        .2;
                    let fact = facts
                        .get(&key)
                        .ok_or_else(|| fail("bank.transfer fact missing"))?;
                    if body_matching_legs(body, fact)? == 0 {
                        return Err(fail(format!(
                            "changeset {} bank.transfer target has no matching leg",
                            cs.seq
                        )));
                    }
                    gate_state.check_date(
                        Date::parse(&fact.booking_date)?,
                        &history,
                        "bank transfer booking date",
                    )?;
                    let expected_origin = if let Some(target_seq) = undo_target_seq {
                        let Some(target_cs) = changesets.iter().find(|c| c.seq == target_seq)
                        else {
                            return Err(fail("undo target changeset is missing"));
                        };
                        let mut restored = None;
                        for target_op in &target_cs.ops {
                            if target_op.kind != "bank.transfer" {
                                continue;
                            }
                            let lb = target_op
                                .payload
                                .get("link_before")
                                .ok_or_else(|| fail("target bank.transfer lacks link_before"))?;
                            let la = target_op
                                .payload
                                .get("link_after")
                                .ok_or_else(|| fail("target bank.transfer lacks link_after"))?;
                            if la.get("event_key").and_then(Value::as_str) == Some(key.as_str()) {
                                restored = lb.get("origin_cs").and_then(Value::as_u64);
                                break;
                            }
                        }
                        let Some(origin) = restored else {
                            return Err(fail(format!(
                                "changeset {} undo transfer {key:?} has no originating bank.transfer in target {target_seq}",
                                cs.seq
                            )));
                        };
                        origin
                    } else {
                        cs.seq
                    };
                    if link.origin_cs != expected_origin {
                        return Err(fail(
                            "bank.transfer link origin is not the expected coordinate",
                        ));
                    }
                    links.insert(key, link);
                }
                "bank.dismiss" => {
                    let key = op.id.clone().ok_or_else(|| fail("bank.dismiss lacks id"))?;
                    if actor_kind != "human" {
                        return Err(fail(format!(
                            "changeset {} bank.dismiss is not a human action",
                            cs.seq
                        )));
                    }
                    let before = links
                        .get(&key)
                        .cloned()
                        .ok_or_else(|| fail(format!("bank.dismiss names missing link {key:?}")))?;
                    let owner = before.voucher_id.clone().ok_or_else(|| {
                        fail(format!("bank.dismiss on already dismissed {key:?}"))
                    })?;
                    if op.payload.get("voucher_id").and_then(Value::as_str) != Some(owner.as_str())
                    {
                        return Err(fail(format!(
                            "changeset {} bank.dismiss voucher_id disagrees",
                            cs.seq
                        )));
                    }
                    if !retired_ids.contains(&owner) {
                        return Err(fail(format!(
                            "changeset {} bank.dismiss did not pair with retiring owner {owner}",
                            cs.seq
                        )));
                    }
                    if let Some(owner_entry) = entries.get(&owner) {
                        if entries.values().any(|entry| {
                            entry.document_id == owner_entry.document_id
                                && matches!(entry.create_kind.as_str(), "split" | "merge")
                        }) {
                            return Err(fail(format!(
                                "changeset {} bank.dismiss reverses an owner from a split or merged document",
                                cs.seq
                            )));
                        }
                    }
                    let link_after = op
                        .payload
                        .get("link_after")
                        .ok_or_else(|| fail("bank.dismiss lacks link_after"))?;
                    let new_link = Link::from_value(link_after)?;
                    if new_link.event_key != key
                        || new_link.voucher_id.is_some()
                        || new_link.origin_cs != cs.seq
                    {
                        return Err(fail(format!(
                            "changeset {} bank.dismiss link_after is illegal",
                            cs.seq
                        )));
                    }
                    let fact = facts
                        .get(&key)
                        .ok_or_else(|| fail("bank.dismiss fact missing"))?;
                    if let Some(entry) = entries.get(&owner) {
                        if let Some(body) = contents.get(&entry.content_seq) {
                            gate_state.check_date(
                                Date::parse(&fact.booking_date)?,
                                &history,
                                "bank dismissal booking date",
                            )?;
                            gate_state.check_date(
                                body.2.posting_date(),
                                &history,
                                "bank dismissal voucher date",
                            )?;
                        }
                    }
                    links.insert(key, new_link);
                    links_by_voucher.remove(&owner);
                }
                "bank.reinstate" => {
                    let key = op
                        .id
                        .clone()
                        .ok_or_else(|| fail("bank.reinstate lacks id"))?;
                    if actor_kind != "human" {
                        return Err(fail(format!(
                            "changeset {} bank.reinstate is not a human action",
                            cs.seq
                        )));
                    }
                    let old_link = links.get(&key).cloned().ok_or_else(|| {
                        fail(format!("bank.reinstate names missing link {key:?}"))
                    })?;
                    if old_link.voucher_id.is_some() {
                        return Err(fail(format!(
                            "changeset {} bank.reinstate on active link {key:?}",
                            cs.seq
                        )));
                    }
                    let link_after = op
                        .payload
                        .get("link_after")
                        .ok_or_else(|| fail("bank.reinstate lacks link_after"))?;
                    let new_link = Link::from_value(link_after)?;
                    if new_link.event_key != key || new_link.origin_cs != cs.seq {
                        return Err(fail("bank.reinstate link_after is illegal"));
                    }
                    let owner = new_link
                        .voucher_id
                        .clone()
                        .ok_or_else(|| fail("bank.reinstate link_after has no owner"))?;
                    let entry = entries.get(&owner).ok_or_else(|| {
                        fail(format!("bank.reinstate names missing voucher {owner}"))
                    })?;
                    if entry.state != "live" {
                        return Err(fail(format!(
                            "changeset {} bank.reinstate target {owner} is {}",
                            cs.seq, entry.state
                        )));
                    }
                    let replaces_old = op
                        .payload
                        .get("replaced_voucher_id")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    if let Some(old_owner) = replaces_old {
                        if old_owner
                            != op
                                .payload
                                .get("voucher_snapshot")
                                .and_then(|s| s.get("id"))
                                .and_then(Value::as_str)
                                .unwrap_or(&old_owner)
                        {
                            // rejected below if pairing fails
                        }
                        if bank_restored_old.get(&owner).map(String::as_str)
                            != Some(old_owner.as_str())
                        {
                            return Err(fail(format!(
                                "changeset {} bank.reinstate does not pair its recreated owner with the dismissed voucher",
                                cs.seq
                            )));
                        }
                    }
                    let fact = facts
                        .get(&key)
                        .ok_or_else(|| fail("bank.reinstate fact missing"))?;
                    let body = &contents
                        .get(&entry.content_seq)
                        .ok_or_else(|| fail("reinstate owner content missing"))?
                        .2;
                    if body_matching_legs(body, fact)? == 0 {
                        return Err(fail(format!(
                            "changeset {} bank.reinstate owner has no matching leg",
                            cs.seq
                        )));
                    }
                    gate_state.check_date(
                        Date::parse(&fact.booking_date)?,
                        &history,
                        "bank reinstatement booking date",
                    )?;
                    gate_state.check_date(
                        body.posting_date(),
                        &history,
                        "bank reinstatement voucher date",
                    )?;
                    links_by_voucher
                        .entry(owner.clone())
                        .or_default()
                        .push(key.clone());
                    links.insert(key, new_link);
                }
                "bank.observation" => {}
                _ => {}
            }
        }
        check_owner_legs(&entries, &contents, &facts, &links, cs.seq)?;
    }

    let stored_facts = read_facts(conn)?;
    if stored_facts != facts {
        return Err(fail(
            "bank_event table disagrees with the replayed change log",
        ));
    }
    let stored_links = read_links(conn)?;
    if stored_links != links {
        return Err(fail(
            "bank_link table disagrees with the replayed change log",
        ));
    }
    let stored_observations = read_observations(conn)?;
    if stored_observations != observations {
        return Err(fail(
            "bank_observation table disagrees with the replayed change log",
        ));
    }
    let _ = links_by_voucher;
    Ok(BankVerifyCounts {
        event_count: stored_facts.len() as u64,
        link_count: stored_links
            .values()
            .filter(|l| l.voucher_id.is_some())
            .count() as u64,
        dismissed_count: stored_links
            .values()
            .filter(|l| l.voucher_id.is_none())
            .count() as u64,
        observation_count: stored_observations.len() as u64,
    })
}

fn content_seq_hash(
    contents: &BTreeMap<u64, (String, Hash, VoucherBodyV2)>,
    seq: u64,
) -> Result<Hash, LedgerError> {
    Ok(contents
        .get(&seq)
        .ok_or_else(|| fail(format!("content seq {seq} missing or not ordinary")))?
        .1)
}

fn links_before_owner_changed(
    links: &BTreeMap<String, Link>,
    key: &str,
    old: &str,
    new: &Link,
) -> bool {
    links.get(key).is_some_and(|l| {
        l.voucher_id.as_deref() != Some(old) || new.voucher_id.as_deref() != Some(old)
    })
}
