//! Independent verifier for the bank facts, links and observations of the
//! editable-voucher journal (R4). It reads SQLite directly and replays the
//! changeset log with its own state; it does not call writer replay/decode
//! helpers (only the shared strict V2 wire decoder, as the R2 verifier does).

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
    fn to_value(&self) -> Value {
        serde_json::json!({
            "event_key": self.event_key,
            "statement_identity": self.statement_identity,
            "bank_ref": self.bank_ref,
            "source_fingerprint": self.source_fingerprint,
            "account": self.account,
            "booking_date": self.booking_date,
            "value_date": self.value_date,
            "signed_amount": self.signed_amount,
            "currency": self.currency,
            "projection_hash": self.projection_hash,
            "resolution": self.resolution,
            "created_cs": self.created_cs,
            "created_idx": self.created_idx,
        })
    }

    fn from_value(v: &Value) -> Result<Self, LedgerError> {
        fn s(v: &Value, key: &str) -> Result<String, LedgerError> {
            v.get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| fail(format!("bank fact lacks string {key}")))
        }
        fn opt_s(v: &Value, key: &str) -> Result<Option<String>, LedgerError> {
            match v.get(key) {
                Some(Value::Null) | None => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.clone())),
                _ => Err(fail(format!("bank fact {key} is not string or null"))),
            }
        }
        fn u(v: &Value, key: &str) -> Result<u64, LedgerError> {
            v.get(key)
                .and_then(Value::as_u64)
                .ok_or_else(|| fail(format!("bank fact lacks integer {key}")))
        }
        Ok(Fact {
            event_key: s(v, "event_key")?,
            statement_identity: s(v, "statement_identity")?,
            bank_ref: s(v, "bank_ref")?,
            source_fingerprint: s(v, "source_fingerprint")?,
            account: s(v, "account")?,
            booking_date: s(v, "booking_date")?,
            value_date: opt_s(v, "value_date")?,
            signed_amount: s(v, "signed_amount")?,
            currency: s(v, "currency")?,
            projection_hash: s(v, "projection_hash")?,
            resolution: s(v, "resolution")?,
            created_cs: u(v, "created_cs")?,
            created_idx: u(v, "created_idx")?,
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct Observation {
    event_key: String,
    artifact_ref: String,
    origin: String,
    observed_at: String,
    cs: u64,
}

impl Observation {
    fn from_value(v: &Value) -> Result<Self, LedgerError> {
        fn s(v: &Value, key: &str) -> Result<String, LedgerError> {
            v.get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| fail(format!("bank observation lacks string {key}")))
        }
        Ok(Observation {
            event_key: s(v, "event_key")?,
            artifact_ref: s(v, "artifact_ref")?,
            origin: s(v, "origin")?,
            observed_at: s(v, "observed_at")?,
            cs: v
                .get("cs")
                .and_then(Value::as_u64)
                .ok_or_else(|| fail("bank observation lacks cs"))?,
        })
    }
}

#[derive(Debug, Clone)]
struct ContentInfo {
    id: String,
    prev_hash: Hash,
    hash: Hash,
    canonical: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RegState {
    id: String,
    final_no: Option<u64>,
    state: String,
    version: u64,
    content_seq: u64,
    created_cs: u64,
    created_idx: u64,
    last_cs: u64,
    origin_cs: u64,
    producer: String,
}

impl RegState {
    fn to_value(&self) -> Value {
        serde_json::json!({
            "id": self.id,
            "final_no": self.final_no,
            "state": self.state,
            "version": self.version,
            "content_seq": self.content_seq,
            "created_cs": self.created_cs,
            "created_idx": self.created_idx,
            "last_cs": self.last_cs,
            "origin_cs": self.origin_cs,
            "producer": self.producer,
        })
    }

    fn from_after(v: &Value, id: &str) -> Result<Self, LedgerError> {
        fn s(v: &Value, key: &str) -> Result<String, LedgerError> {
            v.get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| fail(format!("registry state lacks string {key}")))
        }
        fn u(v: &Value, key: &str) -> Result<u64, LedgerError> {
            v.get(key)
                .and_then(Value::as_u64)
                .ok_or_else(|| fail(format!("registry state lacks integer {key}")))
        }
        Ok(RegState {
            id: id.to_string(),
            final_no: v.get("final_no").and_then(Value::as_u64),
            state: s(v, "state")?,
            version: u(v, "version")?,
            content_seq: u(v, "content_seq")?,
            created_cs: u(v, "created_cs")?,
            created_idx: u(v, "created_idx")?,
            last_cs: u(v, "last_cs")?,
            origin_cs: u(v, "origin_cs")?,
            producer: s(v, "producer")?,
        })
    }

    fn matches_value(&self, v: &Value) -> Result<(), LedgerError> {
        if &self.to_value() != v {
            return Err(fail(format!(
                "bank op registry state for {} disagrees with replay: store {}, log {}",
                self.id,
                v,
                self.to_value()
            )));
        }
        Ok(())
    }
}

struct Op {
    idx: u64,
    kind: String,
    id: Option<String>,
    payload: Value,
}

struct Changeset {
    seq: u64,
    header: Value,
    ops: Vec<Op>,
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

fn read_contents(conn: &Connection) -> Result<BTreeMap<u64, ContentInfo>, LedgerError> {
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
        out.insert(
            seq,
            ContentInfo {
                id,
                prev_hash: hash32(&prev, "content prev_hash")?,
                hash: hash32(&hash, "content hash")?,
                canonical,
            },
        );
    }
    Ok(out)
}

fn hash32(bytes: &[u8], what: &str) -> Result<Hash, LedgerError> {
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| fail(format!("{what} is {} bytes", bytes.len())))?;
    Ok(Hash::from_bytes(arr))
}

fn read_changesets(conn: &Connection) -> Result<Vec<Changeset>, LedgerError> {
    let mut stmt = conn.prepare("SELECT seq, header FROM changeset ORDER BY seq")?;
    let rows = stmt
        .query_map([], |r| {
            Ok((r.get::<_, i64>(0)? as u64, r.get::<_, Vec<u8>>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for (seq, header_bytes) in rows {
        let header: Value = serde_json::from_slice(&header_bytes)
            .map_err(|e| fail(format!("changeset {seq} header is not JSON: {e}")))?;
        let mut op_stmt = conn.prepare(
            "SELECT idx, kind, id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx",
        )?;
        let ops = op_stmt
            .query_map([seq as i64], |r| {
                Ok((
                    r.get::<_, i64>(0)? as u64,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Vec<u8>>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut parsed = Vec::new();
        for (idx, kind, id, payload) in ops {
            let payload: Value = serde_json::from_slice(&payload)
                .map_err(|e| fail(format!("changeset {seq} op {idx} payload is not JSON: {e}")))?;
            parsed.push(Op {
                idx,
                kind,
                id,
                payload,
            });
        }
        out.push(Changeset {
            seq,
            header,
            ops: parsed,
        });
    }
    Ok(out)
}

fn read_stored_facts(conn: &Connection) -> Result<BTreeMap<String, Fact>, LedgerError> {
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

fn read_stored_links(conn: &Connection) -> Result<BTreeMap<String, Link>, LedgerError> {
    let mut stmt = conn.prepare("SELECT event_key, voucher_id, origin_cs FROM bank_link")?;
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

fn read_stored_observations(
    conn: &Connection,
) -> Result<BTreeMap<(String, String), Observation>, LedgerError> {
    let mut stmt = conn
        .prepare("SELECT event_key, artifact_ref, origin, observed_at, cs FROM bank_observation")?;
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
    Ok(rows
        .into_iter()
        .map(|o| ((o.event_key.clone(), o.artifact_ref.clone()), o))
        .collect())
}

fn body_for(contents: &BTreeMap<u64, ContentInfo>, seq: u64) -> Result<VoucherBodyV2, LedgerError> {
    let content = contents
        .get(&seq)
        .ok_or_else(|| fail(format!("replay names missing content seq {seq}")))?;
    let id = VoucherId::parse(&content.id)?;
    aggountant_wire::verify_voucher_body_v2(
        &content.canonical,
        &id,
        &content.prev_hash,
        &content.hash,
    )
    .map_err(|e| fail(format!("content seq {seq} does not decode: {e}")))
}

fn fact_signature(fact: &Fact) -> Result<(String, String, String, String), LedgerError> {
    let signed: rust_decimal::Decimal = fact.signed_amount.parse().map_err(|_| {
        fail(format!(
            "bank fact {:?} signed amount is invalid",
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

fn leg_matches_fact(body: &VoucherBodyV2, fact: &Fact) -> usize {
    let Ok((account, side, amount, currency)) = fact_signature(fact) else {
        return 0;
    };
    body.postings()
        .iter()
        .filter(|p| {
            let pside = match p.side {
                aggountant_model::Side::Debit => "debit",
                aggountant_model::Side::Credit => "credit",
            };
            p.account.as_str() == account
                && pside == side
                && p.amount.currency().as_str() == currency
                && p.amount.amount().normalize().to_string() == amount
        })
        .count()
}

fn check_active_links_for_voucher(
    voucher_id: &str,
    replay_links: &BTreeMap<String, Link>,
    facts: &BTreeMap<String, Fact>,
    contents: &BTreeMap<u64, ContentInfo>,
    registry: &BTreeMap<String, RegState>,
    cs: u64,
) -> Result<(), LedgerError> {
    let Some(reg) = registry.get(voucher_id) else {
        return Err(fail(format!(
            "changeset {cs} links bank event to missing voucher {voucher_id}"
        )));
    };
    if reg.state != "live" {
        return Err(fail(format!(
            "changeset {cs} leaves bank link to {} voucher {voucher_id}",
            reg.state
        )));
    }
    let body = body_for(contents, reg.content_seq)?;
    let mut by_sig: BTreeMap<(String, String, String, String), usize> = BTreeMap::new();
    let mut events_for_voucher = Vec::new();
    for link in replay_links.values() {
        if link.voucher_id.as_deref() == Some(voucher_id) {
            events_for_voucher.push(link.event_key.clone());
        }
    }
    for key in events_for_voucher {
        let fact = facts
            .get(&key)
            .ok_or_else(|| fail(format!("active bank link {key:?} has no fact")))?;
        *by_sig.entry(fact_signature(fact)?).or_insert(0) += 1;
    }
    for (sig, need) in by_sig {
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
                    && p.amount.amount().normalize().to_string() == sig.2
                    && p.amount.currency().as_str() == sig.3
            })
            .count();
        if need > available {
            return Err(fail(format!(
                "changeset {cs} leaves {need} active bank event(s) needing {sig:?} legs on voucher \
                 {voucher_id}, which has only {available} matching leg(s)"
            )));
        }
    }
    Ok(())
}

struct VerifyState {
    facts: BTreeMap<String, Fact>,
    links: BTreeMap<String, Link>,
    observations: BTreeMap<(String, String), Observation>,
    registry: BTreeMap<String, RegState>,
    idempotency: BTreeMap<String, (String, String)>,
    last_op: BTreeMap<String, String>,
    dismissed_owner_event: BTreeMap<String, String>,
}

/// Parent verifier calls this while replaying a changeset to keep its
/// idempotency map in step with aliases written by `bank.record`. The full
/// independent bank replay below checks the same alias semantics again.
pub(crate) fn replay_idempotency_alias_for_parent(
    kind: &str,
    id: &str,
    payload: &Value,
    request_digest: &str,
    idempotency: &mut BTreeMap<String, (String, String)>,
) -> Result<(), LedgerError> {
    if kind != "bank.record" {
        return Ok(());
    }
    let event_key = payload
        .get("event_key")
        .and_then(Value::as_str)
        .ok_or_else(|| fail("bank.record lacks event_key"))?;
    if event_key != id {
        return Err(fail(format!(
            "bank.record op id {id} differs from payload event_key {event_key}"
        )));
    }
    if let Some(alias) = payload.get("idempotency_added") {
        if !alias.is_null() {
            let natural_key = alias
                .get("natural_key")
                .and_then(Value::as_str)
                .ok_or_else(|| fail("bank.record alias lacks natural_key"))?;
            let voucher_id = alias
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| fail("bank.record alias lacks id"))?;
            let original = alias
                .get("original_request_hash")
                .and_then(Value::as_str)
                .ok_or_else(|| fail("bank.record alias lacks original_request_hash"))?;
            if natural_key != event_key {
                return Err(fail("bank.record alias key differs from event_key"));
            }
            if original != request_digest {
                return Err(fail(
                    "bank.record alias original_request_hash differs from header request_digest",
                ));
            }
            if idempotency.contains_key(natural_key) {
                return Err(fail(format!(
                    "bank.record rebinds existing natural key {natural_key:?}"
                )));
            }
            idempotency.insert(
                natural_key.to_string(),
                (voucher_id.to_string(), original.to_string()),
            );
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct BankVerifyCounts {
    pub event_count: u64,
    pub link_count: u64,
    pub dismissed_count: u64,
    pub observation_count: u64,
}

pub(crate) fn verify_bank_facts(conn: &Connection) -> Result<BankVerifyCounts, LedgerError> {
    let contents = read_contents(conn)?;
    let changesets = read_changesets(conn)?;
    let history = load_gate_history(conn)?;
    let mut gate_state = GateState {
        period_states: BTreeMap::new(),
        year_states: BTreeMap::new(),
        period_cursor: 0,
        year_cursor: 0,
    };
    let mut state = VerifyState {
        facts: BTreeMap::new(),
        links: BTreeMap::new(),
        observations: BTreeMap::new(),
        registry: BTreeMap::new(),
        idempotency: BTreeMap::new(),
        last_op: BTreeMap::new(),
        dismissed_owner_event: BTreeMap::new(),
    };

    for cs in &changesets {
        let period_seq = cs
            .header
            .get("period_head")
            .and_then(|h| h.get("seq"))
            .and_then(Value::as_i64)
            .ok_or_else(|| fail("changeset header lacks period_head.seq"))?;
        let year_seq = cs
            .header
            .get("year_head")
            .and_then(|h| h.get("seq"))
            .and_then(Value::as_i64)
            .ok_or_else(|| fail("changeset header lacks year_head.seq"))?;
        gate_state.advance(&history, period_seq, year_seq);
        let header_actor_kind = cs
            .header
            .get("actor_kind")
            .and_then(Value::as_str)
            .unwrap_or("");
        let header_request_digest = cs
            .header
            .get("request_digest")
            .and_then(Value::as_str)
            .unwrap_or("");

        let created_events: BTreeSet<String> = cs
            .ops
            .iter()
            .filter(|o| o.kind == "voucher.create")
            .filter_map(|o| o.payload.get("natural_keys").and_then(Value::as_array))
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        // Pre-scan voucher.void and voucher.restore ops of this changeset.
        let mut void_ops: BTreeMap<String, (Value, Value)> = BTreeMap::new();
        let mut restore_ops: BTreeMap<String, (Value, Value)> = BTreeMap::new();
        for op in &cs.ops {
            if op.kind == "voucher.void" {
                if let Some(id) = &op.id {
                    let before = op.payload.get("before").cloned().unwrap_or(Value::Null);
                    let after = op.payload.get("after").cloned().unwrap_or(Value::Null);
                    void_ops.insert(id.clone(), (before, after));
                }
            }
            if op.kind == "voucher.restore" {
                if let Some(id) = &op.id {
                    let before = op.payload.get("before").cloned().unwrap_or(Value::Null);
                    let after = op.payload.get("after").cloned().unwrap_or(Value::Null);
                    restore_ops.insert(id.clone(), (before, after));
                }
            }
        }

        for op in &cs.ops {
            match op.kind.as_str() {
                "voucher.create" | "voucher.revise" => {
                    let id = op.id.clone().ok_or_else(|| {
                        fail(format!("changeset {} voucher op has no id", cs.seq))
                    })?;
                    let after = op
                        .payload
                        .get("after")
                        .ok_or_else(|| fail(format!("voucher op {id} lacks after state")))?;
                    let reg = RegState::from_after(after, &id)?;
                    let content = contents.get(&reg.content_seq).ok_or_else(|| {
                        fail(format!(
                            "voucher op {id} names missing content seq {}",
                            reg.content_seq
                        ))
                    })?;
                    if content.id != id {
                        return Err(fail(format!(
                            "voucher op {id} names content owned by {}",
                            content.id
                        )));
                    }
                    state.registry.insert(id.clone(), reg);
                    if op.kind == "voucher.create" {
                        if let Some(keys) = op.payload.get("natural_keys").and_then(Value::as_array)
                        {
                            for key in keys {
                                let key = key
                                    .as_str()
                                    .ok_or_else(|| fail("create natural key is not a string"))?;
                                if state
                                    .idempotency
                                    .insert(
                                        key.to_string(),
                                        (id.clone(), header_request_digest.to_string()),
                                    )
                                    .is_some()
                                {
                                    return Err(fail(format!(
                                        "changeset {} rebinds natural key {key:?}",
                                        cs.seq
                                    )));
                                }
                            }
                        }
                    }
                    state.last_op.insert(id.clone(), op.kind.clone());
                    if op.kind == "voucher.revise" {
                        check_active_links_for_voucher(
                            &id,
                            &state.links,
                            &state.facts,
                            &contents,
                            &state.registry,
                            cs.seq,
                        )?;
                    }
                }
                "voucher.void" => {
                    let id = op
                        .id
                        .clone()
                        .ok_or_else(|| fail(format!("changeset {} void has no id", cs.seq)))?;
                    let after = op
                        .payload
                        .get("after")
                        .ok_or_else(|| fail(format!("voucher.void {id} lacks after")))?;
                    // Any active bank link to this voucher must be dismissed in this set.
                    let mut active_links = Vec::new();
                    for link in state.links.values() {
                        if link.voucher_id.as_deref() == Some(id.as_str()) {
                            active_links.push(link.event_key.clone());
                        }
                    }
                    let dismissed: BTreeSet<String> = cs
                        .ops
                        .iter()
                        .filter(|o| o.kind == "bank.dismiss")
                        .filter_map(|o| o.id.clone())
                        .collect();
                    for key in active_links {
                        if !dismissed.contains(&key) {
                            return Err(fail(format!(
                                "changeset {} voids voucher {id} while bank event {key:?} is \
                                 linked to it and not dismissed",
                                cs.seq
                            )));
                        }
                    }
                    let reg = RegState::from_after(after, &id)?;
                    state.registry.insert(id.clone(), reg);
                    state.last_op.insert(id.clone(), op.kind.clone());
                }
                "voucher.restore" => {
                    let id = op
                        .id
                        .clone()
                        .ok_or_else(|| fail(format!("changeset {} restore has no id", cs.seq)))?;
                    if let Some(event_key) = state.dismissed_owner_event.get(&id).cloned() {
                        let paired = cs.ops.iter().any(|o| {
                            o.kind == "bank.reinstate"
                                && o.id.as_deref() == Some(event_key.as_str())
                                && o.payload
                                    .get("link_after")
                                    .and_then(|l| l.get("voucher_id"))
                                    .and_then(Value::as_str)
                                    == Some(id.as_str())
                        });
                        if !paired {
                            return Err(fail(format!(
                                "changeset {} restores voucher {id}, which was voided by dismissal                                  of bank event {event_key:?}, without bank.reinstate in the same set",
                                cs.seq
                            )));
                        }
                    }
                    let after = op
                        .payload
                        .get("after")
                        .ok_or_else(|| fail(format!("voucher.restore {id} lacks after")))?;
                    let reg = RegState::from_after(after, &id)?;
                    state.registry.insert(id.clone(), reg);
                    state.last_op.insert(id.clone(), op.kind.clone());
                }
                "number.assigned" => {
                    let id = op.id.clone().ok_or_else(|| {
                        fail(format!("changeset {} assignment has no id", cs.seq))
                    })?;
                    let after = op
                        .payload
                        .get("after")
                        .ok_or_else(|| fail(format!("number.assigned {id} lacks after")))?;
                    let reg = RegState::from_after(after, &id)?;
                    state.registry.insert(id.clone(), reg);
                    state.last_op.insert(id.clone(), op.kind.clone());
                }
                "bank.record" => {
                    replay_bank_record(
                        cs.seq,
                        op,
                        &mut state,
                        &contents,
                        &gate_state,
                        &history,
                        header_request_digest,
                        &created_events,
                    )?;
                }
                "bank.dismiss" => {
                    if header_actor_kind != "human" {
                        return Err(fail(format!(
                            "changeset {} bank.dismiss was not performed by a human actor",
                            cs.seq
                        )));
                    }
                    replay_bank_dismiss(
                        cs.seq,
                        op,
                        &mut state,
                        &contents,
                        &void_ops,
                        &gate_state,
                        &history,
                    )?;
                }
                "bank.reinstate" => {
                    if header_actor_kind != "human" {
                        return Err(fail(format!(
                            "changeset {} bank.reinstate was not performed by a human actor",
                            cs.seq
                        )));
                    }
                    replay_bank_reinstate(
                        cs.seq,
                        op,
                        &mut state,
                        &contents,
                        &restore_ops,
                        &gate_state,
                        &history,
                    )?;
                }
                other if other.starts_with("bank.") => {
                    return Err(fail(format!(
                        "changeset {} op {} has unknown bank kind {other:?}",
                        cs.seq, op.idx
                    )));
                }
                _ => {}
            }
        }
    }

    // Final active-owner checks including leg distinctness.
    for link in state.links.values() {
        if let Some(id) = &link.voucher_id {
            check_active_links_for_voucher(
                id,
                &state.links,
                &state.facts,
                &contents,
                &state.registry,
                changesets.last().map(|c| c.seq).unwrap_or(0),
            )?;
        }
    }

    let stored_facts = read_stored_facts(conn)?;
    if stored_facts != state.facts {
        return Err(fail(
            "bank_event table disagrees with the replayed bank facts",
        ));
    }
    let stored_links = read_stored_links(conn)?;
    if stored_links != state.links {
        return Err(fail(
            "bank_link table disagrees with the replayed bank links",
        ));
    }
    let stored_observations = read_stored_observations(conn)?;
    if stored_observations != state.observations {
        return Err(fail(
            "bank_observation table disagrees with the replayed observations",
        ));
    }
    if let Some((key, _)) = state
        .links
        .iter()
        .find(|(k, _)| !state.facts.contains_key(*k))
    {
        return Err(fail(format!("bank_link {key:?} has no bank_event fact")));
    }
    if let Some((key, _)) = state
        .observations
        .iter()
        .find(|((k, _), _)| !state.facts.contains_key(k))
    {
        return Err(fail(format!("bank observation for {key:?} has no fact")));
    }
    let dismissed_count = state
        .links
        .values()
        .filter(|l| l.voucher_id.is_none())
        .count() as u64;
    Ok(BankVerifyCounts {
        event_count: state.facts.len() as u64,
        link_count: state.links.len() as u64,
        dismissed_count,
        observation_count: state.observations.len() as u64,
    })
}

fn parse_link_opt(v: Option<&Value>, what: &str) -> Result<Option<Link>, LedgerError> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(
            Link::from_value(v).map_err(|e| fail(format!("{what}: {e}")))?,
        )),
    }
}

fn check_idempotency_added(
    cs: u64,
    op: &Op,
    payload: &Value,
    state: &mut VerifyState,
    request_digest: &str,
    event_key: &str,
) -> Result<(), LedgerError> {
    let Some(alias) = payload.get("idempotency_added") else {
        return Ok(());
    };
    if alias.is_null() {
        return Ok(());
    }
    let natural_key = alias
        .get("natural_key")
        .and_then(Value::as_str)
        .ok_or_else(|| fail(format!("changeset {cs} alias lacks natural_key")))?;
    let voucher_id = alias
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| fail(format!("changeset {cs} alias lacks id")))?;
    let original = alias
        .get("original_request_hash")
        .and_then(Value::as_str)
        .ok_or_else(|| fail(format!("changeset {cs} alias lacks original_request_hash")))?;
    if natural_key != event_key {
        return Err(fail(format!(
            "changeset {cs} alias key {natural_key:?} differs from event {event_key:?}"
        )));
    }
    if original != request_digest {
        return Err(fail(format!(
            "changeset {cs} alias original_request_hash disagrees with header"
        )));
    }
    if !state.registry.contains_key(voucher_id) {
        return Err(fail(format!(
            "changeset {cs} alias names missing voucher {voucher_id}"
        )));
    }
    if state.idempotency.contains_key(natural_key) {
        return Err(fail(format!(
            "changeset {cs} rebinds natural key {natural_key:?}"
        )));
    }
    state.idempotency.insert(
        natural_key.to_string(),
        (voucher_id.to_string(), original.to_string()),
    );
    let _ = op;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn replay_bank_record(
    cs: u64,
    op: &Op,
    state: &mut VerifyState,
    contents: &BTreeMap<u64, ContentInfo>,
    gate_state: &GateState,
    history: &GateHistory,
    request_digest: &str,
    created_events: &BTreeSet<String>,
) -> Result<(), LedgerError> {
    let id = op
        .id
        .clone()
        .ok_or_else(|| fail(format!("changeset {cs} bank.record has no id")))?;
    let key = op
        .payload
        .get("event_key")
        .and_then(Value::as_str)
        .ok_or_else(|| fail(format!("changeset {cs} bank.record lacks event_key")))?;
    if key != id {
        return Err(fail(format!(
            "changeset {cs} bank.record id {id} differs from event_key {key}"
        )));
    }
    if op.payload.get("cs").and_then(Value::as_u64) != Some(cs) {
        return Err(fail(format!(
            "changeset {cs} bank.record payload cs disagrees"
        )));
    }
    let before_fact = match op.payload.get("fact_before") {
        None | Some(Value::Null) => None,
        Some(v) => Some(Fact::from_value(v)?),
    };
    let after_fact = Fact::from_value(
        op.payload
            .get("after_fact")
            .ok_or_else(|| fail(format!("changeset {cs} bank.record lacks after_fact")))?,
    )?;
    if after_fact.event_key != key {
        return Err(fail(format!(
            "changeset {cs} bank fact event key disagrees with op"
        )));
    }
    match (state.facts.get(key), &before_fact) {
        (None, None) => {
            if after_fact.created_cs != cs || after_fact.created_idx != op.idx {
                return Err(fail(format!(
                    "changeset {cs} new fact claims creation coordinates ({}, {})",
                    after_fact.created_cs, after_fact.created_idx
                )));
            }
            state.facts.insert(key.to_string(), after_fact.clone());
        }
        (Some(existing), Some(before)) => {
            if existing != before || existing != &after_fact {
                return Err(fail(format!(
                    "changeset {cs} mutates immutable bank fact {key:?}"
                )));
            }
        }
        _ => {
            return Err(fail(format!(
                "changeset {cs} bank.record fact_before disagrees with replayed facts for {key:?}"
            )));
        }
    }

    let link_before = parse_link_opt(op.payload.get("link_before"), "link_before")?;
    let link_after = parse_link_opt(op.payload.get("link_after"), "link_after")?;
    let old_link = state.links.get(key).cloned();
    if link_before != old_link {
        return Err(fail(format!(
            "changeset {cs} bank.record link_before disagrees with replayed link for {key:?}"
        )));
    }
    if let Some(link) = &link_after {
        if link.event_key != key {
            return Err(fail(format!(
                "changeset {cs} bank.record link_after names {}",
                link.event_key
            )));
        }
    }
    let link_changed = link_after != old_link;
    if link_changed && old_link.is_some() {
        return Err(fail(format!(
            "changeset {cs} bank.record changes the existing link of {key:?}"
        )));
    }
    if link_changed {
        let after = link_after.as_ref().ok_or_else(|| {
            fail(format!(
                "changeset {cs} bank.record cannot create a dismissed link for {key:?}"
            ))
        })?;
        if after.origin_cs != cs {
            return Err(fail(format!(
                "changeset {cs} bank.record new link origin_cs is {}",
                after.origin_cs
            )));
        }
    }
    if link_changed {
        if let Some(link) = &link_after {
            if let Some(voucher_id) = &link.voucher_id {
                let reg = state.registry.get(voucher_id).ok_or_else(|| {
                    fail(format!(
                        "changeset {cs} bank.record links {key:?} to missing voucher {voucher_id}"
                    ))
                })?;
                if reg.state != "live" {
                    return Err(fail(format!(
                        "changeset {cs} bank.record links {key:?} to {} voucher {voucher_id}",
                        reg.state
                    )));
                }
                let fact = state.facts.get(key).unwrap();
                let body = body_for(contents, reg.content_seq)?;
                if leg_matches_fact(&body, fact) == 0 {
                    return Err(fail(format!(
                        "changeset {cs} bank.record links {key:?} to voucher {voucher_id} with no \
                         matching leg"
                    )));
                }
                state.links.insert(key.to_string(), link.clone());
                check_active_links_for_voucher(
                    voucher_id,
                    &state.links,
                    &state.facts,
                    contents,
                    &state.registry,
                    cs,
                )?;
                let booking_date = Date::parse(&fact.booking_date)?;
                gate_state.check_date(booking_date, history, "bank link booking date")?;
                gate_state.check_date(body.posting_date(), history, "bank link voucher date")?;
            } else if state.facts.contains_key(key) && old_link.is_none() {
                return Err(fail(format!(
                    "changeset {cs} bank.record creates a dismissed link for new event {key:?}"
                )));
            }
        }
    }
    if !state.links.contains_key(key) {
        let after = link_after.clone().ok_or_else(|| {
            fail(format!(
                "changeset {cs} bank.record leaves event {key:?} without a link row"
            ))
        })?;
        state.links.insert(key.to_string(), after);
    }

    check_idempotency_added(cs, op, &op.payload, state, request_digest, key)?;
    let is_new_fact = before_fact.is_none();
    let expected_outcome = if is_new_fact {
        if created_events.contains(key) {
            "new_voucher"
        } else {
            "existing_voucher"
        }
    } else if state
        .links
        .get(key)
        .and_then(|l| l.voucher_id.as_ref())
        .is_none()
    {
        "dismissed"
    } else {
        "duplicate_observation"
    };
    if op.payload.get("entry_outcome").and_then(Value::as_str) != Some(expected_outcome) {
        return Err(fail(format!(
            "changeset {cs} bank.record outcome is not {expected_outcome} for {key:?}"
        )));
    }
    if is_new_fact {
        let owner_id = state
            .links
            .get(key)
            .and_then(|l| l.voucher_id.as_deref())
            .ok_or_else(|| {
                fail(format!(
                    "changeset {cs} new bank fact {key:?} has no live owner"
                ))
            })?;
        match state.idempotency.get(key) {
            Some((id, _)) if id == owner_id => {}
            _ => {
                return Err(fail(format!(
                    "changeset {cs} first bank binding for {key:?} has no alias to {owner_id}"
                )))
            }
        }
    }
    if let Some(obs_v) = op.payload.get("observation_added") {
        if !obs_v.is_null() {
            let obs = Observation::from_value(obs_v)?;
            if obs.event_key != key || obs.cs != cs {
                return Err(fail(format!(
                    "changeset {cs} observation disagrees with event or changeset"
                )));
            }
            if obs.origin != "import" && obs.origin != "backfill" {
                return Err(fail(format!(
                    "changeset {cs} observation has unknown origin {:?}",
                    obs.origin
                )));
            }
            let pk = (obs.event_key.clone(), obs.artifact_ref.clone());
            if state.observations.contains_key(&pk) {
                return Err(fail(format!(
                    "changeset {cs} adds duplicate observation for {key:?} in {}",
                    obs.artifact_ref
                )));
            }
            state.observations.insert(pk, obs);
        }
    }
    if let Some(owner) = op.payload.get("owner") {
        if !owner.is_null() {
            let owner_id = owner
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| fail(format!("changeset {cs} owner lacks id")))?;
            let version = owner
                .get("version")
                .and_then(Value::as_u64)
                .ok_or_else(|| fail(format!("changeset {cs} owner lacks version")))?;
            let hash = owner
                .get("content_hash")
                .and_then(Value::as_str)
                .ok_or_else(|| fail(format!("changeset {cs} owner lacks content_hash")))?;
            let reg = state.registry.get(owner_id).ok_or_else(|| {
                fail(format!(
                    "changeset {cs} owner payload names missing voucher {owner_id}"
                ))
            })?;
            let content = contents.get(&reg.content_seq).ok_or_else(|| {
                fail(format!(
                    "changeset {cs} owner voucher {owner_id} has missing content"
                ))
            })?;
            if reg.version != version || content.hash.to_hex() != hash {
                return Err(fail(format!(
                    "changeset {cs} owner snapshot for {owner_id} disagrees with registry"
                )));
            }
            if link_after.as_ref().and_then(|l| l.voucher_id.as_deref()) != Some(owner_id) {
                return Err(fail(format!(
                    "changeset {cs} bank.record owner {owner_id} differs from its link"
                )));
            }
            let registry_snapshot = owner.get("registry").ok_or_else(|| {
                fail(format!(
                    "changeset {cs} owner payload lacks registry snapshot"
                ))
            })?;
            let recorded = RegState::from_after(registry_snapshot, owner_id)?;
            if &recorded != reg {
                return Err(fail(format!(
                    "changeset {cs} recorded owner registry for {owner_id} disagrees with replay"
                )));
            }
        }
    }
    Ok(())
}

fn replay_bank_dismiss(
    cs: u64,
    op: &Op,
    state: &mut VerifyState,
    contents: &BTreeMap<u64, ContentInfo>,
    void_ops: &BTreeMap<String, (Value, Value)>,
    gate_state: &GateState,
    history: &GateHistory,
) -> Result<(), LedgerError> {
    let key = op
        .id
        .clone()
        .ok_or_else(|| fail(format!("changeset {cs} bank.dismiss has no id")))?;
    if op.payload.get("event_key").and_then(Value::as_str) != Some(key.as_str()) {
        return Err(fail(format!(
            "changeset {cs} bank.dismiss event_key disagrees with op id"
        )));
    }
    let fact = state
        .facts
        .get(&key)
        .ok_or_else(|| fail(format!("changeset {cs} dismisses unknown event {key:?}")))?
        .clone();
    let old_link = state.links.get(&key).cloned().ok_or_else(|| {
        fail(format!(
            "changeset {cs} bank.dismiss has no current link for {key:?}"
        ))
    })?;
    let link_before = parse_link_opt(op.payload.get("link_before"), "link_before")?
        .ok_or_else(|| fail(format!("changeset {cs} dismiss link_before is null")))?;
    if link_before != old_link {
        return Err(fail(format!(
            "changeset {cs} dismiss link_before disagrees for {key:?}"
        )));
    }
    let owner_id = link_before.voucher_id.clone().ok_or_else(|| {
        fail(format!(
            "changeset {cs} dismisses already dismissed event {key:?}"
        ))
    })?;
    if op.payload.get("voucher_id").and_then(Value::as_str) != Some(owner_id.as_str()) {
        return Err(fail(format!(
            "changeset {cs} dismiss voucher_id disagrees with link"
        )));
    }
    // No entangled active link to the same voucher.
    let others = state
        .links
        .values()
        .filter(|l| l.voucher_id.as_deref() == Some(owner_id.as_str()) && l.event_key != key)
        .count();
    if others > 0 {
        return Err(fail(format!(
            "changeset {cs} dismisses {key:?} while voucher {owner_id} owns {others} other active \
             bank event(s)"
        )));
    }
    let link_after = parse_link_opt(op.payload.get("link_after"), "link_after")?
        .ok_or_else(|| fail(format!("changeset {cs} dismiss link_after is missing")))?;
    if link_after.voucher_id.is_some() || link_after.origin_cs != cs || link_after.event_key != key
    {
        return Err(fail(format!(
            "changeset {cs} dismiss link_after is not a dismissal at this set"
        )));
    }
    let voucher_before = op
        .payload
        .get("voucher_before")
        .ok_or_else(|| fail(format!("changeset {cs} dismiss lacks voucher_before")))?;
    let voucher_after = op
        .payload
        .get("voucher_after")
        .ok_or_else(|| fail(format!("changeset {cs} dismiss lacks voucher_after")))?;
    let reg = state.registry.get(&owner_id).ok_or_else(|| {
        fail(format!(
            "changeset {cs} dismiss owner voucher {owner_id} is absent from replay"
        ))
    })?;
    reg.matches_value(voucher_before)?;
    let after = RegState::from_after(voucher_after, &owner_id)?;
    if after.state != "void"
        || after.version != reg.version + 1
        || after.content_seq != reg.content_seq
    {
        return Err(fail(format!(
            "changeset {cs} dismiss voucher_after is not the next void state"
        )));
    }
    let (void_before, void_after) = void_ops.get(&owner_id).ok_or_else(|| {
        fail(format!(
            "changeset {cs} dismisses bank event {key:?} without the owner's voucher.void"
        ))
    })?;
    if void_before != voucher_before || void_after != voucher_after {
        return Err(fail(format!(
            "changeset {cs} dismiss voucher state disagrees with paired voucher.void"
        )));
    }
    let body = body_for(contents, reg.content_seq)?;
    let booking_date = Date::parse(&fact.booking_date)?;
    gate_state.check_date(booking_date, history, "bank dismissal booking date")?;
    gate_state.check_date(body.posting_date(), history, "bank dismissal voucher date")?;
    let _ = fact;
    if op.payload.get("fact") != Some(&state.facts.get(&key).unwrap().to_value()) {
        return Err(fail(format!(
            "changeset {cs} dismiss fact disagrees with recorded bank fact"
        )));
    }
    state.links.insert(key.clone(), link_after);
    state.dismissed_owner_event.insert(owner_id, key);
    Ok(())
}

fn replay_bank_reinstate(
    cs: u64,
    op: &Op,
    state: &mut VerifyState,
    contents: &BTreeMap<u64, ContentInfo>,
    restore_ops: &BTreeMap<String, (Value, Value)>,
    gate_state: &GateState,
    history: &GateHistory,
) -> Result<(), LedgerError> {
    let key = op
        .id
        .clone()
        .ok_or_else(|| fail(format!("changeset {cs} bank.reinstate has no id")))?;
    if op.payload.get("event_key").and_then(Value::as_str) != Some(key.as_str()) {
        return Err(fail(format!(
            "changeset {cs} bank.reinstate event_key disagrees with op id"
        )));
    }
    let fact = state
        .facts
        .get(&key)
        .ok_or_else(|| fail(format!("changeset {cs} reinstates unknown event {key:?}")))?
        .clone();
    let old_link = state.links.get(&key).cloned().ok_or_else(|| {
        fail(format!(
            "changeset {cs} bank.reinstate has no current link for {key:?}"
        ))
    })?;
    if old_link.voucher_id.is_some() {
        return Err(fail(format!(
            "changeset {cs} reinstates active bank event {key:?}"
        )));
    }
    let link_before = parse_link_opt(op.payload.get("link_before"), "link_before")?
        .ok_or_else(|| fail(format!("changeset {cs} reinstate link_before is null")))?;
    if link_before != old_link {
        return Err(fail(format!(
            "changeset {cs} reinstate link_before disagrees for {key:?}"
        )));
    }
    let link_after = parse_link_opt(op.payload.get("link_after"), "link_after")?
        .ok_or_else(|| fail(format!("changeset {cs} reinstate link_after is missing")))?;
    let owner_id = link_after
        .voucher_id
        .clone()
        .ok_or_else(|| fail(format!("changeset {cs} reinstate link_after is dismissed")))?;
    if link_after.origin_cs != cs || link_after.event_key != key {
        return Err(fail(format!(
            "changeset {cs} reinstate link_after is not bound at this set"
        )));
    }
    let voucher_before = op
        .payload
        .get("voucher_before")
        .ok_or_else(|| fail(format!("changeset {cs} reinstate lacks voucher_before")))?;
    let voucher_after = op
        .payload
        .get("voucher_after")
        .ok_or_else(|| fail(format!("changeset {cs} reinstate lacks voucher_after")))?;
    let reg = state.registry.get(&owner_id).cloned().ok_or_else(|| {
        fail(format!(
            "changeset {cs} reinstate owner {owner_id} is absent from replay"
        ))
    })?;
    let restored = restore_ops.get(&owner_id);
    match restored {
        Some((restore_before, restore_after)) => {
            if restore_before != voucher_before || restore_after != voucher_after {
                return Err(fail(format!(
                    "changeset {cs} reinstate voucher state disagrees with paired voucher.restore"
                )));
            }
            if state
                .dismissed_owner_event
                .get(&owner_id)
                .map(String::as_str)
                != Some(key.as_str())
            {
                return Err(fail(format!(
                    "changeset {cs} reinstates voucher {owner_id}, which was not voided by \
                     dismissal of bank event {key:?}"
                )));
            }
            if reg.state != "live" || reg.matches_value(voucher_after).is_err() {
                return Err(fail(format!(
                    "changeset {cs} reinstate restore result disagrees with registry"
                )));
            }
            let before = RegState::from_after(voucher_before, &owner_id)?;
            if before.state != "void" || before.version + 1 != reg.version {
                return Err(fail(format!(
                    "changeset {cs} reinstate restore baseline is not the void state"
                )));
            }
            let snap = op
                .payload
                .get("voucher_snapshot")
                .ok_or_else(|| fail(format!("changeset {cs} reinstate lacks voucher_snapshot")))?;
            let snap_id = snap.get("id").and_then(Value::as_str).unwrap_or("");
            let snap_ver = snap.get("version").and_then(Value::as_u64).unwrap_or(0);
            let snap_hash = snap
                .get("content_hash")
                .and_then(Value::as_str)
                .unwrap_or("");
            let baseline_content = contents.get(&before.content_seq).ok_or_else(|| {
                fail(format!(
                    "changeset {cs} reinstate baseline content is missing"
                ))
            })?;
            if snap_id != owner_id
                || snap_ver != before.version
                || snap_hash != baseline_content.hash.to_hex()
            {
                return Err(fail(format!(
                    "changeset {cs} reinstate snapshot disagrees with the void voucher {owner_id}"
                )));
            }
        }
        None => {
            if voucher_before != voucher_after {
                return Err(fail(format!(
                    "changeset {cs} reinstate without voucher.restore changes voucher state"
                )));
            }
            if reg.state != "live" {
                return Err(fail(format!(
                    "changeset {cs} reinstate binds {} voucher {owner_id} without restore",
                    reg.state
                )));
            }
            reg.matches_value(voucher_before)?;
            let snap = op
                .payload
                .get("voucher_snapshot")
                .ok_or_else(|| fail(format!("changeset {cs} reinstate lacks voucher_snapshot")))?;
            let snap_id = snap.get("id").and_then(Value::as_str).unwrap_or("");
            let snap_ver = snap.get("version").and_then(Value::as_u64).unwrap_or(0);
            let snap_hash = snap
                .get("content_hash")
                .and_then(Value::as_str)
                .unwrap_or("");
            let content = contents
                .get(&reg.content_seq)
                .ok_or_else(|| fail(format!("changeset {cs} owner missing content")))?;
            if snap_id != owner_id || snap_ver != reg.version || snap_hash != content.hash.to_hex()
            {
                return Err(fail(format!(
                    "changeset {cs} reinstate snapshot disagrees with current voucher {owner_id}"
                )));
            }
        }
    }
    if op.payload.get("fact") != Some(&fact.to_value()) {
        return Err(fail(format!(
            "changeset {cs} reinstate fact disagrees with recorded bank fact"
        )));
    }
    let body = body_for(contents, reg.content_seq)?;
    if leg_matches_fact(&body, &fact) == 0 {
        return Err(fail(format!(
            "changeset {cs} reinstates {key:?} onto voucher {owner_id} with no matching leg"
        )));
    }
    state.links.insert(key.clone(), link_after);
    state.dismissed_owner_event.remove(&owner_id);
    check_active_links_for_voucher(
        &owner_id,
        &state.links,
        &state.facts,
        contents,
        &state.registry,
        cs,
    )?;
    let booking_date = Date::parse(&fact.booking_date)?;
    gate_state.check_date(booking_date, history, "bank reinstatement booking date")?;
    gate_state.check_date(
        body.posting_date(),
        history,
        "bank reinstatement voucher date",
    )?;
    Ok(())
}
