//! Independent verifier for the editable-voucher journal store (schema v11).
//!
//! This module deliberately does not call the writer's replay, apply, decode or
//! framing helpers. It reads the SQLite tables itself, implements its own
//! canonical-JSON encoder and framing hashes, replays the changeset log into
//! expected registry/key/link maps and compares them with the store both ways.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use aggountant_model::{
    Date, FiscalCalendar, FiscalYear, Hash, PeriodId, VoucherBodyV2, VoucherId,
};

use crate::error::LedgerError;
use crate::store::sqlite_fiscal::{
    attribution_hash, fiscal_year_transition_hash, period_transition_hash,
};

const OP_TAG: &str = "aggountant-journal-op-v1";
const CHANGESET_TAG: &str = "aggountant-journal-changeset-v1";
const FORMAT_VERSION: u64 = 1;

#[path = "journal_verifier_bank.rs"]
mod journal_verifier_bank;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalVerifyReport {
    pub ok: bool,
    pub changeset_count: u64,
    pub changeset_head: String,
    pub changeset_seq: u64,
    pub content_count: u64,
    pub content_head: String,
    pub voucher_count: u64,
    pub live_count: u64,
    pub void_count: u64,
    pub reversal_count: u64,
    pub idempotency_count: u64,
    pub link_count: u64,
    pub bank_event_count: u64,
    pub bank_link_count: u64,
    pub dismissed_count: u64,
    pub bank_observation_count: u64,
    pub rejection_count: u64,
    pub rejection_head: String,
    pub rejection_seq: u64,
    pub period_count: u64,
    pub fiscal_year_count: u64,
    pub attribution_count: u64,
    pub checkpoint_verified: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct RawCheckpoint {
    format_version: u64,
    changeset_seq: u64,
    changeset_head: String,
    rejection_seq: u64,
    rejection_head: String,
}

impl RawCheckpoint {
    fn zero() -> Self {
        RawCheckpoint {
            format_version: FORMAT_VERSION,
            changeset_seq: 0,
            changeset_head: Hash::zero().to_hex(),
            rejection_seq: 0,
            rejection_head: Hash::zero().to_hex(),
        }
    }
}

fn verify_error(message: impl Into<String>) -> LedgerError {
    LedgerError::HashChainBroken(message.into())
}

// --- independent canonical JSON and framing (no writer helpers) -------------

fn escape_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{0009}' => out.push_str("\\t"),
            '\u{000A}' => out.push_str("\\n"),
            '\u{000C}' => out.push_str("\\f"),
            '\u{000D}' => out.push_str("\\r"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_canonical(value: &Value, out: &mut String) -> Result<(), LedgerError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                out.push_str(&u.to_string());
            } else if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else {
                return Err(verify_error("non-integer number in journal JSON"));
            }
        }
        Value::String(s) => escape_string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out)?;
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                escape_string(key, out);
                out.push(':');
                write_canonical(&map[*key], out)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

fn canonical_json(value: &Value) -> Result<Vec<u8>, LedgerError> {
    let mut out = String::new();
    write_canonical(value, &mut out)?;
    Ok(out.into_bytes())
}

fn framed_hash(tag: &str, parts: &[&[u8]]) -> Hash {
    let mut hasher = Sha256::new();
    let mut update = |bytes: &[u8]| {
        hasher.update((bytes.len() as u64).to_be_bytes());
        hasher.update(bytes);
    };
    update(tag.as_bytes());
    for part in parts {
        update(part);
    }
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Hash::from_bytes(out)
}

fn op_digest(kind: &str, id: Option<&str>, payload: &[u8]) -> Hash {
    framed_hash(
        OP_TAG,
        &[
            kind.as_bytes(),
            if id.is_some() { b"1" } else { b"0" },
            id.unwrap_or("").as_bytes(),
            payload,
        ],
    )
}

fn changeset_digest(prev: &Hash, seq: u64, header: &[u8], digests: &[Hash]) -> Hash {
    let mut parts: Vec<Vec<u8>> = vec![
        prev.as_bytes().to_vec(),
        seq.to_be_bytes().to_vec(),
        header.to_vec(),
        (digests.len() as u64).to_be_bytes().to_vec(),
    ];
    for digest in digests {
        parts.push(digest.as_bytes().to_vec());
    }
    let refs: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
    framed_hash(CHANGESET_TAG, &refs)
}

fn content_hash(prev: &Hash, canonical: &[u8]) -> Hash {
    let mut hasher = Sha256::new();
    hasher.update(prev.as_bytes());
    hasher.update(canonical);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Hash::from_bytes(out)
}

fn rejection_hash(
    prev: &Hash,
    reason: &str,
    request: &str,
    actor: &str,
    target: &str,
    note: &str,
    ts: &str,
) -> Hash {
    let mut hasher = Sha256::new();
    hasher.update(prev.as_bytes());
    for field in [reason, request, actor, target, note, ts] {
        hasher.update((field.len() as u64).to_be_bytes());
        hasher.update(field.as_bytes());
    }
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Hash::from_bytes(out)
}

fn blob_hash(bytes: &[u8], what: &str) -> Result<Hash, LedgerError> {
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| verify_error(format!("{what} is {} bytes, expected 32", bytes.len())))?;
    Ok(Hash::from_bytes(arr))
}

fn parse_hex_hash(text: &str, what: &str) -> Result<Hash, LedgerError> {
    Hash::parse_hex(text).map_err(|error| verify_error(format!("invalid {what}: {error}")))
}

// --- raw snapshot types -----------------------------------------------------

#[derive(Debug, Clone)]
struct Content {
    seq: u64,
    id: String,
    prev_hash: Hash,
    hash: Hash,
    canonical: Vec<u8>,
    chart_version: String,
    sealed_at: String,
    actor: String,
    natural_key: String,
    request_hash: String,
    source_fingerprint: Option<String>,
    policy_set: String,
    software_version: String,
    sent_hash: Option<String>,
    cs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Link {
    correcting_id: String,
    target_id: String,
    target_version: u64,
    target_hash: Hash,
    origin_cs: u64,
}

struct Op {
    idx: u64,
    kind: String,
    id: Option<String>,
    payload: Vec<u8>,
}

struct Changeset {
    seq: u64,
    request_id: String,
    header: Vec<u8>,
    prev_hash: Hash,
    hash: Hash,
    ops: Vec<Op>,
}

struct Rejection {
    seq: u64,
    prev: Hash,
    reason: String,
    request: String,
    actor: String,
    target: String,
    note: String,
    ts: String,
    hash: Hash,
}

fn read_contents(conn: &Connection) -> Result<Vec<Content>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT seq, id, prev_hash, hash, canonical_bytes, chart_version, sealed_at,
                actor, natural_key, request_hash, source_fingerprint, policy_set,
                software_version, sent_hash, cs
         FROM voucher_content ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)? as u64,
            r.get::<_, String>(1)?,
            r.get::<_, Vec<u8>>(2)?,
            r.get::<_, Vec<u8>>(3)?,
            r.get::<_, Vec<u8>>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, String>(9)?,
            r.get::<_, Option<String>>(10)?,
            r.get::<_, String>(11)?,
            r.get::<_, String>(12)?,
            r.get::<_, Option<String>>(13)?,
            r.get::<_, i64>(14)? as u64,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (
            seq,
            id,
            prev,
            hash,
            canonical,
            chart_version,
            sealed_at,
            actor,
            natural_key,
            request_hash,
            source_fingerprint,
            policy_set,
            software_version,
            sent_hash,
            cs,
        ) = row.map_err(|e| verify_error(e.to_string()))?;
        out.push(Content {
            seq,
            id,
            prev_hash: blob_hash(&prev, "content prev_hash")?,
            hash: blob_hash(&hash, "content hash")?,
            canonical,
            chart_version,
            sealed_at,
            actor,
            natural_key,
            request_hash,
            source_fingerprint,
            policy_set,
            software_version,
            sent_hash,
            cs,
        });
    }
    Ok(out)
}

fn read_changesets(conn: &Connection) -> Result<Vec<Changeset>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT seq, request_id, header, prev_hash, hash FROM changeset ORDER BY seq ASC",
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
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| verify_error(e.to_string()))?;
    let mut out = Vec::new();
    for (seq, request_id, header, prev, hash) in rows {
        let mut op_stmt = conn.prepare(
            "SELECT idx, kind, id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx ASC",
        )?;
        let ops = op_stmt
            .query_map([seq as i64], |r| {
                Ok(Op {
                    idx: r.get::<_, i64>(0)? as u64,
                    kind: r.get(1)?,
                    id: r.get(2)?,
                    payload: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| verify_error(e.to_string()))?;
        out.push(Changeset {
            seq,
            request_id,
            header,
            prev_hash: blob_hash(&prev, "changeset prev_hash")?,
            hash: blob_hash(&hash, "changeset hash")?,
            ops,
        });
    }
    Ok(out)
}

// --- new schema types and readers -------------------------------------------

#[derive(Debug, Clone)]
struct Registry {
    id: String,
    state: String,
    version: u64,
    content_seq: u64,
    document_id: String,
    slot_id: Option<String>,
    created_cs: u64,
    created_idx: u64,
    last_cs: u64,
    origin_cs: u64,
    producer: String,
}

impl Registry {
    fn from_value(v: &Value) -> Result<Self, LedgerError> {
        Ok(Registry {
            id: expect_str(v, "id")?.to_string(),
            state: expect_str(v, "state")?.to_string(),
            version: expect_u64(v, "version")?,
            content_seq: expect_u64(v, "content_seq")?,
            document_id: expect_str(v, "document_id")?.to_string(),
            slot_id: expect_opt_str(v, "slot_id")?.map(str::to_string),
            created_cs: expect_u64(v, "created_cs")?,
            created_idx: expect_u64(v, "created_idx")?,
            last_cs: expect_u64(v, "last_cs")?,
            origin_cs: expect_u64(v, "origin_cs")?,
            producer: expect_str(v, "producer")?.to_string(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReversalOf {
    reversal_id: String,
    target_id: String,
    target_version: u64,
    target_hash: Hash,
    target_seq: u64,
    origin_cs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Evidence {
    entry_id: String,
    document_id: String,
    evidence_hash: String,
    reference: String,
    origin_cs: u64,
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

fn read_registry(conn: &Connection) -> Result<BTreeMap<String, Registry>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT id, state, version, content_seq, document_id, slot_id,
                created_cs, created_idx, last_cs, origin_cs, producer
         FROM voucher_registry ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Registry {
            id: r.get(0)?,
            state: r.get(1)?,
            version: r.get::<_, i64>(2)? as u64,
            content_seq: r.get::<_, i64>(3)? as u64,
            document_id: r.get(4)?,
            slot_id: r.get(5)?,
            created_cs: r.get::<_, i64>(6)? as u64,
            created_idx: r.get::<_, i64>(7)? as u64,
            last_cs: r.get::<_, i64>(8)? as u64,
            origin_cs: r.get::<_, i64>(9)? as u64,
            producer: r.get(10)?,
        })
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let row = row.map_err(|e| verify_error(e.to_string()))?;
        out.insert(row.id.clone(), row);
    }
    Ok(out)
}

fn read_reversal_of(conn: &Connection) -> Result<BTreeMap<String, ReversalOf>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT reversal_id, target_id, target_version, target_hash, target_seq, origin_cs
         FROM reversal_of ORDER BY reversal_id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)? as u64,
                r.get::<_, Vec<u8>>(3)?,
                r.get::<_, i64>(4)? as u64,
                r.get::<_, i64>(5)? as u64,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| verify_error(e.to_string()))?;
    let mut out = BTreeMap::new();
    for (reversal_id, target_id, target_version, hash, target_seq, origin_cs) in rows {
        out.insert(
            reversal_id.clone(),
            ReversalOf {
                reversal_id,
                target_id,
                target_version,
                target_hash: blob_hash(&hash, "reversal target hash")?,
                target_seq,
                origin_cs,
            },
        );
    }
    Ok(out)
}

fn read_evidence(conn: &Connection) -> Result<BTreeSet<Evidence>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT entry_id, document_id, evidence_hash, reference, origin_cs
         FROM voucher_evidence ORDER BY entry_id, evidence_hash, reference",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)? as u64,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| verify_error(e.to_string()))?;
    let mut out = BTreeSet::new();
    for (entry_id, document_id, evidence_hash, reference, origin_cs) in rows {
        out.insert(Evidence {
            entry_id,
            document_id,
            evidence_hash,
            reference,
            origin_cs,
        });
    }
    Ok(out)
}

// --- independent replay -----------------------------------------------------

#[derive(Clone)]
struct ExpectedRegistry {
    row: Registry,
    content_hash: Hash,
}

#[derive(Clone)]
struct PriorLog {
    id: String,
    slot_id: String,
    document_id: String,
    origin_cs: u64,
    content_seq: u64,
}

#[derive(Clone)]
struct CreatedLog {
    id: String,
    slot_id: String,
    document_id: String,
    origin_cs: u64,
    content_seq: u64,
    create_kind: String,
    replaces: Vec<String>,
}

struct ChangeSummary {
    touched_slots: BTreeSet<String>,
    prior: Vec<PriorLog>,
}

fn ordinary_body_draft(content: &Content) -> Result<aggountant_model::VoucherDraft, LedgerError> {
    let owner = VoucherId::parse(&content.id)?;
    match aggountant_wire::verify_voucher_entry(
        &content.canonical,
        &owner,
        &content.prev_hash,
        &content.hash,
    )? {
        aggountant_model::VoucherEntryBody::Ordinary(body) => Ok(body.draft()),
        aggountant_model::VoucherEntryBody::Reversal(_) => Err(verify_error(
            "a reversal cannot be a prior input of voucher changes",
        )),
    }
}

struct Replay {
    registry: BTreeMap<String, ExpectedRegistry>,
    idempotency: BTreeMap<String, (String, String)>,
    links: BTreeMap<String, Link>,
    reversals: BTreeMap<String, ReversalOf>,
    evidence: BTreeSet<Evidence>,
    content_claimed: BTreeSet<u64>,
    undo_targets: BTreeSet<u64>,
    rebooked_retired: BTreeSet<String>,
    rebooked_void_changesets: BTreeMap<u64, String>,
    changeset_kinds: BTreeMap<u64, String>,
}

fn posting_net(
    content: &Content,
) -> Result<BTreeMap<(String, String), rust_decimal::Decimal>, LedgerError> {
    let draft = ordinary_body_draft(content)?;
    let mut out: BTreeMap<(String, String), rust_decimal::Decimal> = BTreeMap::new();
    for posting in draft.postings() {
        *out.entry((
            posting.account.as_str().to_string(),
            posting.amount.currency().as_str().to_string(),
        ))
        .or_insert(rust_decimal::Decimal::ZERO) += posting.signed_amount();
    }
    Ok(out)
}

fn nets_equal(
    left: &BTreeMap<(String, String), rust_decimal::Decimal>,
    right: &BTreeMap<(String, String), rust_decimal::Decimal>,
) -> bool {
    let keys: BTreeSet<&(String, String)> = left.keys().chain(right.keys()).collect();
    keys.into_iter().all(|key| {
        left.get(key)
            .copied()
            .unwrap_or(rust_decimal::Decimal::ZERO)
            .normalize()
            == right
                .get(key)
                .copied()
                .unwrap_or(rust_decimal::Decimal::ZERO)
                .normalize()
    })
}

fn add_net(
    target: &mut BTreeMap<(String, String), rust_decimal::Decimal>,
    source: &BTreeMap<(String, String), rust_decimal::Decimal>,
) {
    for (key, value) in source {
        *target
            .entry(key.clone())
            .or_insert(rust_decimal::Decimal::ZERO) += *value;
    }
}

struct ReplayedState {
    registry: BTreeMap<String, Registry>,
    idempotency: BTreeMap<String, (String, String)>,
    links: BTreeMap<String, Link>,
    reversals: BTreeMap<String, ReversalOf>,
    evidence: BTreeSet<Evidence>,
}

fn check_not_protected_target(replay: &Replay, id: &str, cs: u64) -> Result<(), LedgerError> {
    for (correcting, link) in &replay.links {
        if link.target_id == id && correcting != id {
            let live = replay
                .registry
                .get(correcting)
                .is_some_and(|r| r.row.state == "live");
            if live {
                return Err(verify_error(format!(
                    "changeset {cs} changes voucher {id}, which live correction {correcting} names \
                     as its target"
                )));
            }
        }
    }
    Ok(())
}

fn check_content_fields_entry(
    content: &Content,
    payload: &Value,
    cs: u64,
    id: &str,
    body: &aggountant_model::VoucherEntryBody,
) -> Result<(), LedgerError> {
    if content.seq != expect_u64(payload, "content_seq")? {
        return Err(verify_error(format!(
            "content seq {} not bound by op",
            content.seq
        )));
    }
    if content.id != id {
        return Err(verify_error(format!(
            "content row {} belongs to {}, op names {id}",
            content.seq, content.id
        )));
    }
    if content.cs != cs {
        return Err(verify_error(format!(
            "content row {} claims changeset {}, verifier is replaying changeset {cs}",
            content.seq, content.cs
        )));
    }
    for (key, actual) in [
        ("chart_version", Some(content.chart_version.as_str())),
        ("sealed_at", Some(content.sealed_at.as_str())),
        ("actor", Some(content.actor.as_str())),
        ("natural_key", Some(content.natural_key.as_str())),
        ("request_hash", Some(content.request_hash.as_str())),
        ("source_fingerprint", content.source_fingerprint.as_deref()),
        ("policy_set", Some(content.policy_set.as_str())),
        ("software_version", Some(content.software_version.as_str())),
        ("sent_hash", content.sent_hash.as_deref()),
    ] {
        let logged = expect_opt_str(payload, key)?;
        if logged != actual {
            return Err(verify_error(format!(
                "content row {} metadata {key} is {:?}, op logged {:?}",
                content.seq, actual, logged
            )));
        }
    }
    match body {
        aggountant_model::VoucherEntryBody::Ordinary(body) => {
            if content.chart_version != body.chart_version() {
                return Err(verify_error(format!(
                    "content row {} chart_version disagrees with body",
                    content.seq
                )));
            }
            let expected_key = format!("internal:entry:{id}");
            if content.natural_key != expected_key {
                return Err(verify_error(format!(
                    "content row {} natural_key is not the reserved internal entry key",
                    content.seq
                )));
            }
        }
        aggountant_model::VoucherEntryBody::Reversal(_) => {
            if content.chart_version != "internal:reversal"
                || content.policy_set != "internal:reversal"
                || content.natural_key != format!("internal:reversal:{id}")
                || content.source_fingerprint.is_some()
                || content.sent_hash.is_some()
            {
                return Err(verify_error(format!(
                    "reversal content row {} is not reserved internal provenance",
                    content.seq
                )));
            }
        }
    }
    Ok(())
}

fn derive_link(
    replay: &Replay,
    body: &VoucherBodyV2,
    id: &str,
    cs: u64,
) -> Result<Option<Link>, LedgerError> {
    let Some(snapshot) = body.corrects() else {
        return Ok(None);
    };
    if snapshot.id().as_str() == id {
        return Err(verify_error(format!("voucher {id} corrects itself")));
    }
    let Some(target) = replay.registry.get(snapshot.id().as_str()) else {
        return Err(verify_error(format!(
            "correction target {} is not in the replayed registry",
            snapshot.id()
        )));
    };
    if target.row.state != "live" {
        return Err(verify_error(format!(
            "correction target {} is {} when {} corrects it",
            snapshot.id(),
            target.row.state,
            id
        )));
    }
    if target.row.version != snapshot.version() || target.content_hash != snapshot.content_hash() {
        return Err(verify_error(format!(
            "correction target {} snapshot does not match the live voucher",
            snapshot.id()
        )));
    }
    Ok(Some(Link {
        correcting_id: id.to_string(),
        target_id: snapshot.id().as_str().to_string(),
        target_version: snapshot.version(),
        target_hash: snapshot.content_hash(),
        origin_cs: cs,
    }))
}

fn check_closing_authority(
    payload: &Value,
    id: &str,
    cs: u64,
    body: &VoucherBodyV2,
    period_states: &BTreeMap<String, (String, bool, Option<String>)>,
    year_states: &BTreeMap<i32, String>,
    calendar: &FiscalCalendar,
) -> Result<(), LedgerError> {
    let authority = payload.get("closing_authority").and_then(|v| {
        if v.is_null() {
            None
        } else {
            v.get("run_id").and_then(Value::as_str).map(str::to_string)
        }
    });
    check_historical_posting_gate(
        id,
        cs,
        body,
        period_states,
        year_states,
        calendar,
        authority.as_deref(),
    )
}

fn replay_all(
    conn: &Connection,
    changesets: &[Changeset],
    contents: &BTreeMap<u64, Content>,
    rejections: &[Rejection],
    history: &GateHistory,
) -> Result<ReplayedState, LedgerError> {
    let mut replay = Replay {
        registry: BTreeMap::new(),
        idempotency: BTreeMap::new(),
        links: BTreeMap::new(),
        reversals: BTreeMap::new(),
        evidence: BTreeSet::new(),
        content_claimed: BTreeSet::new(),
        undo_targets: BTreeSet::new(),
        rebooked_retired: BTreeSet::new(),
        rebooked_void_changesets: BTreeMap::new(),
        changeset_kinds: BTreeMap::new(),
    };
    let rejection_by_seq: BTreeMap<u64, &Rejection> =
        rejections.iter().map(|r| (r.seq, r)).collect();
    let mut prev_rej_seq = 0u64;
    let mut prev_period_seq = 0u64;
    let mut prev_year_seq = 0u64;
    let mut prev_attr_seq = 0u64;
    let mut next_content_seq = 1u64;
    let mut content_head = Hash::zero();
    let mut expected_cs_prev = Hash::zero();
    let mut period_states: BTreeMap<String, (String, bool, Option<String>)> = BTreeMap::new();
    let mut year_states: BTreeMap<i32, String> = BTreeMap::new();
    let mut period_cursor = 0usize;
    let mut year_cursor = 0usize;
    let mut summaries: BTreeMap<u64, ChangeSummary> = BTreeMap::new();

    for (expected_cs_seq, cs) in (1u64..).zip(changesets.iter()) {
        if cs.seq != expected_cs_seq {
            return Err(verify_error(format!(
                "changeset sequence gap: expected {expected_cs_seq}, got {}",
                cs.seq
            )));
        }
        if cs.prev_hash != expected_cs_prev {
            return Err(verify_error(format!(
                "changeset {} prev_hash does not chain",
                cs.seq
            )));
        }
        expected_cs_prev = cs.hash;
        if cs.ops.is_empty() {
            return Err(verify_error(format!(
                "changeset {} has no operations",
                cs.seq
            )));
        }
        let header_value: Value = serde_json::from_slice(&cs.header)
            .map_err(|e| verify_error(format!("changeset {} header is not JSON: {e}", cs.seq)))?;
        if canonical_json(&header_value)? != cs.header {
            return Err(verify_error(format!(
                "changeset {} header is not canonical JSON",
                cs.seq
            )));
        }
        if expect_u64(&header_value, "format_version")? != FORMAT_VERSION {
            return Err(verify_error(format!(
                "changeset {} header has wrong format version",
                cs.seq
            )));
        }
        let header_kind = expect_str(&header_value, "kind")?.to_string();
        if !matches!(
            header_kind.as_str(),
            "voucher_change"
                | "period_change"
                | "changeset_undo"
                | "evidence_attachment"
                | "process_change"
                | "year_change"
        ) {
            return Err(verify_error(format!(
                "changeset {} header has wrong kind {header_kind:?}",
                cs.seq
            )));
        }
        replay.changeset_kinds.insert(cs.seq, header_kind.clone());
        if expect_str(&header_value, "request_id")? != cs.request_id {
            return Err(verify_error(format!(
                "changeset {} request_id disagrees with header",
                cs.seq
            )));
        }
        for key in [
            "actor_kind",
            "actor_id",
            "principal",
            "reason",
            "time",
            "software",
        ] {
            if expect_str(&header_value, key)?.trim().is_empty() {
                return Err(verify_error(format!(
                    "changeset {} header has blank {key}",
                    cs.seq
                )));
            }
        }
        let request_digest = expect_str(&header_value, "request_digest")?.to_string();
        let header_actor_id = expect_str(&header_value, "actor_id")?.to_string();
        let header_software = expect_str(&header_value, "software")?.to_string();
        parse_hex_hash(&request_digest, "request_digest")?;
        if request_digest.len() != 64 {
            return Err(verify_error(format!(
                "changeset {} has malformed request_digest",
                cs.seq
            )));
        }
        for (key, prev_seq, table) in [
            ("rejection_head", &mut prev_rej_seq, "rejections"),
            ("period_head", &mut prev_period_seq, "period"),
            ("year_head", &mut prev_year_seq, "year"),
            ("attribution_head", &mut prev_attr_seq, "attribution"),
        ] {
            let head = header_value
                .get(key)
                .ok_or_else(|| verify_error(format!("changeset {} header lacks {key}", cs.seq)))?;
            let seq = expect_u64(head, "seq")?;
            let hash_text = expect_str(head, "hash")?;
            let hash = parse_hex_hash(hash_text, key)?;
            if seq < *prev_seq {
                return Err(verify_error(format!(
                    "changeset {} {key} sequence went backwards",
                    cs.seq
                )));
            }
            *prev_seq = seq;
            match table {
                "rejections" => {
                    if seq == 0 {
                        if hash != Hash::zero() {
                            return Err(verify_error(format!(
                                "changeset {} rejection_head is non-zero at seq 0",
                                cs.seq
                            )));
                        }
                    } else {
                        let row = rejection_by_seq.get(&seq).ok_or_else(|| {
                            verify_error(format!(
                                "changeset {} binds missing rejection seq {seq}",
                                cs.seq
                            ))
                        })?;
                        if row.hash != hash {
                            return Err(verify_error(format!(
                                "changeset {} rejection_head hash disagrees with log",
                                cs.seq
                            )));
                        }
                    }
                }
                "period" | "year" | "attribution" => {
                    check_foreign_head(conn, table, key, seq, &hash)?
                }
                _ => {}
            }
        }
        // Advance historical period/year state to the header-bound verified prefixes.
        let period_prefix_seq = header_value
            .get("period_head")
            .and_then(|h| h.get("seq"))
            .and_then(Value::as_u64)
            .ok_or_else(|| verify_error("header lacks period_head.seq"))?
            as i64;
        while period_cursor < history.period_events.len()
            && history.period_events[period_cursor].0 <= period_prefix_seq
        {
            let (_, period_id, to_state, owner) = &history.period_events[period_cursor];
            let entry = period_states
                .entry(period_id.clone())
                .or_insert_with(|| ("Open".into(), false, None));
            if entry.0 == "Sealed" && to_state == "Sealed" {
                entry.1 = true;
            }
            entry.0 = to_state.clone();
            entry.2 = owner.clone();
            period_cursor += 1;
        }
        let year_prefix_seq = header_value
            .get("year_head")
            .and_then(|h| h.get("seq"))
            .and_then(Value::as_u64)
            .ok_or_else(|| verify_error("header lacks year_head.seq"))?
            as i64;
        while year_cursor < history.year_events.len()
            && history.year_events[year_cursor].0 <= year_prefix_seq
        {
            let (_, year, to_state) = &history.year_events[year_cursor];
            year_states.insert(*year, to_state.clone());
            year_cursor += 1;
        }
        // Recompute op digests and changeset hash.
        let mut digests = Vec::with_capacity(cs.ops.len());
        for (op_position, op) in cs.ops.iter().enumerate() {
            let expected_idx = op_position as u64;
            if op.idx != expected_idx {
                return Err(verify_error(format!(
                    "changeset {} op index gap: expected {expected_idx}, got {}",
                    cs.seq, op.idx
                )));
            }
            let payload_value: Value = serde_json::from_slice(&op.payload).map_err(|e| {
                verify_error(format!(
                    "changeset {} op {} payload is not JSON: {e}",
                    cs.seq, op.idx
                ))
            })?;
            if canonical_json(&payload_value)? != op.payload {
                return Err(verify_error(format!(
                    "changeset {} op {} payload is not canonical JSON",
                    cs.seq, op.idx
                )));
            }
            if expect_u64(&payload_value, "format_version")? != FORMAT_VERSION {
                return Err(verify_error(format!(
                    "changeset {} op {} has wrong format version",
                    cs.seq, op.idx
                )));
            }
            if let Ok(logged_id) = expect_str(&payload_value, "id") {
                if op.id.as_deref() != Some(logged_id) {
                    return Err(verify_error(format!(
                        "changeset {} op {} id column disagrees with payload",
                        cs.seq, op.idx
                    )));
                }
            }
            digests.push(op_digest(&op.kind, op.id.as_deref(), &op.payload));
        }
        let recomputed = changeset_digest(&cs.prev_hash, cs.seq, &cs.header, &digests);
        if recomputed != cs.hash {
            return Err(verify_error(format!(
                "changeset {} hash mismatch (log tampered or an operation was removed/added)",
                cs.seq
            )));
        }

        let mut retires: BTreeMap<String, String> = BTreeMap::new();
        let mut reverses: BTreeMap<String, String> = BTreeMap::new();
        let mut touched_slots: BTreeSet<String> = BTreeSet::new();
        let mut prior_logs: Vec<PriorLog> = Vec::new();
        let mut created_logs: Vec<CreatedLog> = Vec::new();
        let mut rebook_claims: Vec<String> = Vec::new();
        let mut undo_target: Option<u64> = None;
        for op in &cs.ops {
            let payload: Value =
                serde_json::from_slice(&op.payload).map_err(|e| verify_error(e.to_string()))?;
            match op.kind.as_str() {
                "voucher.create" => {
                    let id = op.id.clone().ok_or_else(|| {
                        verify_error(format!("changeset {} create lacks id", cs.seq))
                    })?;
                    if replay.registry.contains_key(&id) {
                        return Err(verify_error(format!(
                            "changeset {} creates voucher {id} a second time",
                            cs.seq
                        )));
                    }
                    let producer = expect_str(&payload, "producer")?;
                    if producer.trim().is_empty() {
                        return Err(verify_error(format!(
                            "changeset {} creates {id} with blank producer",
                            cs.seq
                        )));
                    }
                    let create_kind = payload
                        .get("create_kind")
                        .and_then(Value::as_str)
                        .unwrap_or("new");
                    let keys = payload
                        .get("natural_keys")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    if create_kind == "new" && keys.is_empty() {
                        return Err(verify_error("new document create has no natural keys"));
                    }
                    if create_kind != "new" && !keys.is_empty() {
                        return Err(verify_error("non-new create carries external natural keys"));
                    }
                    let mut seen_keys = BTreeSet::new();
                    for key in &keys {
                        let key = key
                            .as_str()
                            .ok_or_else(|| verify_error("natural key is not a string"))?;
                        if !seen_keys.insert(key.to_string()) {
                            return Err(verify_error("duplicate natural key in create op"));
                        }
                        if replay.idempotency.contains_key(key) {
                            return Err(verify_error(format!(
                                "changeset {} rebinds natural key {key:?}",
                                cs.seq
                            )));
                        }
                        replay
                            .idempotency
                            .insert(key.to_string(), (id.clone(), request_digest.clone()));
                    }
                    let content_seq = expect_u64(&payload, "content_seq")?;
                    let content = contents.get(&content_seq).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} create {id} names missing content seq {content_seq}",
                            cs.seq
                        ))
                    })?;
                    let prev_hash =
                        parse_hex_hash(expect_str(&payload, "prev_hash")?, "prev_hash")?;
                    let hash = parse_hex_hash(expect_str(&payload, "hash")?, "hash")?;
                    if content_seq != next_content_seq {
                        return Err(verify_error(format!(
                            "changeset {} appends content seq {content_seq}, expected {next_content_seq}",
                            cs.seq
                        )));
                    }
                    if prev_hash != content_head {
                        return Err(verify_error(format!(
                            "content seq {content_seq} prev_hash does not chain"
                        )));
                    }
                    if content.prev_hash != prev_hash || content.hash != hash {
                        return Err(verify_error(format!(
                            "content seq {content_seq} row hash/prev_hash disagrees with op"
                        )));
                    }
                    if content_hash(&prev_hash, &content.canonical) != hash {
                        return Err(verify_error(format!(
                            "content seq {content_seq} hash does not bind its canonical bytes"
                        )));
                    }
                    if !replay.content_claimed.insert(content_seq) {
                        return Err(verify_error(format!(
                            "content seq {content_seq} claimed twice"
                        )));
                    }
                    next_content_seq += 1;
                    content_head = hash;
                    let owner = VoucherId::parse(&content.id)?;
                    let body = aggountant_wire::verify_voucher_entry(
                        &content.canonical,
                        &owner,
                        &content.prev_hash,
                        &content.hash,
                    )?;
                    let body = match body {
                        aggountant_model::VoucherEntryBody::Ordinary(body) => body,
                        aggountant_model::VoucherEntryBody::Reversal(_) => {
                            return Err(verify_error(format!(
                                "voucher.create {id} carries a reversal body"
                            )))
                        }
                    };
                    check_content_fields_entry(
                        content,
                        &payload,
                        cs.seq,
                        &id,
                        &aggountant_model::VoucherEntryBody::Ordinary(body.clone()),
                    )?;
                    let first_key = keys.first().and_then(Value::as_str).unwrap_or("");
                    let _ = first_key;
                    if content.actor != header_actor_id
                        || content.request_hash != request_digest
                        || content.software_version != header_software
                    {
                        return Err(verify_error(format!(
                            "create {id} provenance disagrees with the changeset header"
                        )));
                    }
                    let after = payload
                        .get("after")
                        .ok_or_else(|| verify_error("voucher.create lacks after"))?;
                    let after = Registry::from_value(after)?;
                    let slot_id = after.slot_id.clone().ok_or_else(|| {
                        verify_error(format!("create {id} has no slot ownership"))
                    })?;
                    if after.id != id
                        || after.state != "live"
                        || after.version != 1
                        || after.content_seq != content_seq
                        || after.created_cs != cs.seq
                        || after.created_idx != op.idx
                        || after.last_cs != cs.seq
                        || after.origin_cs > cs.seq
                        || after.document_id.trim().is_empty()
                    {
                        return Err(verify_error(format!(
                            "changeset {} create {id} after registry state is illegal",
                            cs.seq
                        )));
                    }
                    if !payload.get("before").is_none_or(Value::is_null) {
                        return Err(verify_error(format!(
                            "create {id} has a non-null before state"
                        )));
                    }
                    let slot_after = payload
                        .get("slot_after")
                        .ok_or_else(|| verify_error("voucher.create lacks slot_after"))?;
                    if expect_str(slot_after, "slot_id")? != slot_id
                        || expect_str(slot_after, "document_id")? != after.document_id
                        || expect_opt_str(slot_after, "current_entry_id")? != Some(id.as_str())
                    {
                        return Err(verify_error(format!(
                            "create {id} slot_after disagrees with its registry row"
                        )));
                    }
                    let create_kind = payload
                        .get("create_kind")
                        .and_then(Value::as_str)
                        .unwrap_or("new");
                    if slot_after.get("origin_cs").and_then(Value::as_u64) != Some(after.origin_cs)
                    {
                        return Err(verify_error(format!(
                            "create {id} slot_after origin disagrees with its registry origin"
                        )));
                    }
                    if create_kind == "undo" {
                        if after.origin_cs >= cs.seq {
                            return Err(verify_error(format!(
                                "undo create {id} does not restore an earlier logical origin"
                            )));
                        }
                    } else if after.origin_cs != cs.seq {
                        return Err(verify_error(format!(
                            "create {id} kind {create_kind:?} has origin {} instead of {}",
                            after.origin_cs, cs.seq
                        )));
                    }
                    if create_kind == "new"
                        && !payload.get("slot_before").is_none_or(Value::is_null)
                    {
                        return Err(verify_error(format!(
                            "new document create {id} unexpectedly uses an existing slot"
                        )));
                    }
                    touched_slots.insert(slot_id.clone());
                    let replaces = payload
                        .get("replaces")
                        .and_then(Value::as_array)
                        .ok_or_else(|| verify_error(format!("create {id} lacks replaces array")))?
                        .iter()
                        .map(|value| {
                            value.as_str().map(str::to_string).ok_or_else(|| {
                                verify_error(format!("create {id} has a non-string replaces entry"))
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    created_logs.push(CreatedLog {
                        id: id.clone(),
                        slot_id: slot_id.clone(),
                        document_id: after.document_id.clone(),
                        origin_cs: after.origin_cs,
                        content_seq,
                        create_kind: create_kind.to_string(),
                        replaces,
                    });
                    // Correction links are derived from the body and validated against live state.
                    let link = derive_link(&replay, &body, &id, cs.seq)?;
                    let logged_link = payload.get("link_after").cloned().unwrap_or(Value::Null);
                    if logged_link.is_null() != link.is_none() {
                        return Err(verify_error(format!(
                            "create {id} link_after presence disagrees with body"
                        )));
                    }
                    if let Some(link) = &link {
                        if expect_str(&logged_link, "target_id")? != link.target_id
                            || expect_u64(&logged_link, "target_version")? != link.target_version
                            || parse_hex_hash(
                                expect_str(&logged_link, "target_hash")?,
                                "link hash",
                            )? != link.target_hash
                        {
                            return Err(verify_error(format!(
                                "create {id} link_after disagrees with the derived correction link"
                            )));
                        }
                        replay.links.insert(id.clone(), link.clone());
                    }
                    check_closing_authority(
                        &payload,
                        &id,
                        cs.seq,
                        &body,
                        &period_states,
                        &year_states,
                        &history.calendar,
                    )?;
                    for row in payload
                        .get("evidence_attached")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default()
                    {
                        let evidence = Evidence {
                            entry_id: expect_str(&row, "entry_id")?.to_string(),
                            document_id: expect_str(&row, "document_id")?.to_string(),
                            evidence_hash: expect_str(&row, "evidence_hash")?.to_string(),
                            reference: expect_str(&row, "reference")?.to_string(),
                            origin_cs: expect_u64(&row, "origin_cs")?,
                        };
                        if evidence.entry_id != id || evidence.origin_cs != cs.seq {
                            return Err(verify_error(format!(
                                "create {id} evidence row is not bound to the new entry and changeset"
                            )));
                        }
                        replay.evidence.insert(evidence);
                    }
                    replay.registry.insert(
                        id.clone(),
                        ExpectedRegistry {
                            row: after,
                            content_hash: hash,
                        },
                    );
                }
                "voucher.retire" => {
                    let id = op.id.clone().ok_or_else(|| {
                        verify_error(format!("changeset {} retire lacks id", cs.seq))
                    })?;
                    let reversal_id = expect_str(&payload, "reversal_id")?.to_string();
                    let existing = replay.registry.get(&id).cloned().ok_or_else(|| {
                        verify_error(format!("changeset {} retires unknown entry {id}", cs.seq))
                    })?;
                    if existing.row.state != "live" || existing.row.version != 1 {
                        return Err(verify_error(format!(
                            "changeset {} retires {id} which is {} version {}",
                            cs.seq, existing.row.state, existing.row.version
                        )));
                    }
                    let target = payload
                        .get("target_snapshot")
                        .ok_or_else(|| verify_error("voucher.retire lacks target_snapshot"))?;
                    if expect_str(target, "id")? != id
                        || expect_u64(target, "version")? != existing.row.version
                        || parse_hex_hash(expect_str(target, "content_hash")?, "retire target")?
                            != existing.content_hash
                        || expect_u64(&payload, "target_seq")? != existing.row.content_seq
                    {
                        return Err(verify_error(format!(
                            "changeset {} retire target snapshot for {id} disagrees with live state",
                            cs.seq
                        )));
                    }
                    let after = Registry::from_value(
                        payload
                            .get("after")
                            .ok_or_else(|| verify_error("voucher.retire lacks after"))?,
                    )?;
                    if after.state != "void"
                        || after.version != existing.row.version + 1
                        || after.content_seq != existing.row.content_seq
                        || after.document_id != existing.row.document_id
                        || after.slot_id != existing.row.slot_id
                        || after.created_cs != existing.row.created_cs
                        || after.created_idx != existing.row.created_idx
                        || after.last_cs != cs.seq
                        || after.origin_cs != existing.row.origin_cs
                        || after.producer != existing.row.producer
                    {
                        return Err(verify_error(format!(
                            "changeset {} retire after state for {id} is illegal",
                            cs.seq
                        )));
                    }
                    if replay.links.contains_key(&id) {
                        return Err(verify_error(format!(
                            "changeset {} retires structured correction {id}",
                            cs.seq
                        )));
                    }
                    check_not_protected_target(&replay, &id, cs.seq)?;
                    let content = contents.get(&existing.row.content_seq).ok_or_else(|| {
                        verify_error(format!("retire names missing content for {id}"))
                    })?;
                    let owner = VoucherId::parse(&content.id)?;
                    let body = match aggountant_wire::verify_voucher_entry(
                        &content.canonical,
                        &owner,
                        &content.prev_hash,
                        &content.hash,
                    )? {
                        aggountant_model::VoucherEntryBody::Ordinary(body) => body,
                        aggountant_model::VoucherEntryBody::Reversal(_) => {
                            return Err(verify_error(format!(
                                "voucher.retire {id} names a reversal entry"
                            )))
                        }
                    };
                    if body.corrects_vat_period().is_some() {
                        return Err(verify_error(format!(
                            "changeset {} retires VAT correction {id}",
                            cs.seq
                        )));
                    }
                    check_closing_authority(
                        &payload,
                        &id,
                        cs.seq,
                        &body,
                        &period_states,
                        &year_states,
                        &history.calendar,
                    )?;
                    let slot_before = payload
                        .get("slot_before")
                        .ok_or_else(|| verify_error("voucher.retire lacks slot_before"))?;
                    let slot_after = payload
                        .get("slot_after")
                        .ok_or_else(|| verify_error("voucher.retire lacks slot_after"))?;
                    if expect_str(slot_before, "slot_id")? != expect_str(slot_after, "slot_id")?
                        || expect_opt_str(slot_after, "current_entry_id")?.is_some()
                    {
                        return Err(verify_error(format!(
                            "retire {id} slot_after does not clear its current entry"
                        )));
                    }
                    if retires.insert(id.clone(), reversal_id.clone()).is_some() {
                        return Err(verify_error(format!(
                            "changeset {} retires {id} more than once",
                            cs.seq
                        )));
                    }
                    let retire_slot_id = expect_str(slot_before, "slot_id")?.to_string();
                    touched_slots.insert(retire_slot_id.clone());
                    prior_logs.push(PriorLog {
                        id: id.clone(),
                        slot_id: retire_slot_id,
                        document_id: existing.row.document_id.clone(),
                        origin_cs: existing.row.origin_cs,
                        content_seq: existing.row.content_seq,
                    });
                    replay.registry.insert(
                        id,
                        ExpectedRegistry {
                            row: after,
                            content_hash: existing.content_hash,
                        },
                    );
                }
                "voucher.reverse" => {
                    let id = op.id.clone().ok_or_else(|| {
                        verify_error(format!("changeset {} reverse lacks id", cs.seq))
                    })?;
                    if replay.registry.contains_key(&id) {
                        return Err(verify_error(format!(
                            "changeset {} creates reversal {id} a second time",
                            cs.seq
                        )));
                    }
                    let content_seq = expect_u64(&payload, "content_seq")?;
                    let content = contents.get(&content_seq).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} reverse {id} names missing content {content_seq}",
                            cs.seq
                        ))
                    })?;
                    let prev_hash =
                        parse_hex_hash(expect_str(&payload, "prev_hash")?, "prev_hash")?;
                    let hash = parse_hex_hash(expect_str(&payload, "hash")?, "hash")?;
                    if content_seq != next_content_seq
                        || prev_hash != content_head
                        || content.prev_hash != prev_hash
                        || content.hash != hash
                        || content_hash(&prev_hash, &content.canonical) != hash
                    {
                        return Err(verify_error(format!(
                            "reversal {id} content row does not continue the content chain"
                        )));
                    }
                    if !replay.content_claimed.insert(content_seq) {
                        return Err(verify_error(format!(
                            "content seq {content_seq} claimed twice"
                        )));
                    }
                    next_content_seq += 1;
                    content_head = hash;
                    let owner = VoucherId::parse(&content.id)?;
                    let body = aggountant_wire::verify_voucher_entry(
                        &content.canonical,
                        &owner,
                        &content.prev_hash,
                        &content.hash,
                    )?;
                    let reversal = match body {
                        aggountant_model::VoucherEntryBody::Reversal(body) => body,
                        aggountant_model::VoucherEntryBody::Ordinary(_) => {
                            return Err(verify_error(format!(
                                "voucher.reverse {id} carries an ordinary body"
                            )))
                        }
                    };
                    check_content_fields_entry(
                        content,
                        &payload,
                        cs.seq,
                        &id,
                        &aggountant_model::VoucherEntryBody::Reversal(reversal.clone()),
                    )?;
                    if content.actor != header_actor_id
                        || content.request_hash != request_digest
                        || content.software_version != header_software
                    {
                        return Err(verify_error(format!(
                            "reversal {id} provenance disagrees with changeset header"
                        )));
                    }
                    let logged_target = payload
                        .get("target_snapshot")
                        .ok_or_else(|| verify_error("voucher.reverse lacks target_snapshot"))?;
                    let body_target = reversal.target();
                    if expect_str(logged_target, "id")? != body_target.id().as_str()
                        || expect_u64(logged_target, "version")? != body_target.version()
                        || parse_hex_hash(
                            expect_str(logged_target, "content_hash")?,
                            "reverse target hash",
                        )? != body_target.content_hash()
                        || expect_u64(&payload, "target_seq")? != reversal.target_seq()
                    {
                        return Err(verify_error(format!(
                            "voucher.reverse {id} payload disagrees with its reversal body"
                        )));
                    }
                    if let Some(replayed_target) = replay.registry.get(body_target.id().as_str()) {
                        if replayed_target.row.state != "void"
                            || replayed_target.row.version != body_target.version() + 1
                            || replayed_target.content_hash != body_target.content_hash()
                        {
                            return Err(verify_error(format!(
                                "changeset {} reversal {id} target {} is not retired in this set",
                                cs.seq,
                                body_target.id()
                            )));
                        }
                    } else {
                        return Err(verify_error(format!(
                            "changeset {} reversal {id} targets unknown entry {}",
                            cs.seq,
                            body_target.id()
                        )));
                    }
                    if replay
                        .reversals
                        .values()
                        .any(|r| r.target_id == body_target.id().as_str())
                    {
                        return Err(verify_error(format!(
                            "entry {} is reversed twice",
                            body_target.id()
                        )));
                    }
                    let after = Registry::from_value(
                        payload
                            .get("after")
                            .ok_or_else(|| verify_error("voucher.reverse lacks after"))?,
                    )?;
                    let target_doc = replay
                        .registry
                        .get(body_target.id().as_str())
                        .map(|r| r.row.document_id.clone())
                        .unwrap_or_default();
                    if after.id != id
                        || after.state != "reversal"
                        || after.version != 1
                        || after.content_seq != content_seq
                        || after.slot_id.is_some()
                        || after.document_id != target_doc
                        || after.created_cs != cs.seq
                        || after.created_idx != op.idx
                        || after.last_cs != cs.seq
                        || after.origin_cs != cs.seq
                        || after.producer != "internal:reversal"
                    {
                        return Err(verify_error(format!(
                            "changeset {} reversal {id} registry state is illegal",
                            cs.seq
                        )));
                    }
                    let reversal_of = ReversalOf {
                        reversal_id: id.clone(),
                        target_id: body_target.id().as_str().to_string(),
                        target_version: body_target.version(),
                        target_hash: body_target.content_hash(),
                        target_seq: reversal.target_seq(),
                        origin_cs: cs.seq,
                    };
                    let logged = payload
                        .get("reversal_of")
                        .ok_or_else(|| verify_error("voucher.reverse lacks reversal_of"))?;
                    if expect_str(logged, "target_id")? != reversal_of.target_id
                        || expect_u64(logged, "target_version")? != reversal_of.target_version
                        || parse_hex_hash(expect_str(logged, "target_hash")?, "reversal_of hash")?
                            != reversal_of.target_hash
                        || expect_u64(logged, "target_seq")? != reversal_of.target_seq
                    {
                        return Err(verify_error(format!(
                            "reversal {id} reversal_of payload disagrees with body"
                        )));
                    }
                    replay.reversals.insert(id.clone(), reversal_of);
                    if let Some(reversal_id) = retires.get(body_target.id().as_str()) {
                        if reversal_id != &id {
                            return Err(verify_error(format!(
                                "changeset {} retirement of {} names reversal {reversal_id}, not {id}",
                                cs.seq,
                                body_target.id()
                            )));
                        }
                        reverses.insert(body_target.id().as_str().to_string(), id.clone());
                    }
                    replay.registry.insert(
                        id,
                        ExpectedRegistry {
                            row: after,
                            content_hash: hash,
                        },
                    );
                }
                "changeset.undo" => {
                    if op.id.is_some() {
                        return Err(verify_error("changeset.undo has a target id"));
                    }
                    let target_seq = expect_u64(&payload, "target_changeset_seq")?;
                    let target_hash = expect_str(&payload, "target_changeset_hash")?;
                    if header_kind != "changeset_undo"
                        || expect_u64(&header_value, "undo_of")? != target_seq
                        || expect_str(&header_value, "undo_of_hash")? != target_hash
                    {
                        return Err(verify_error(format!(
                            "changeset {} undo payload disagrees with header",
                            cs.seq
                        )));
                    }
                    let Some(target) = changesets.get((target_seq.saturating_sub(1)) as usize)
                    else {
                        return Err(verify_error(format!(
                            "changeset {} undoes missing changeset {target_seq}",
                            cs.seq
                        )));
                    };
                    if target.seq != target_seq || target.hash.to_hex() != target_hash {
                        return Err(verify_error(format!(
                            "changeset {} undo target hash disagrees",
                            cs.seq
                        )));
                    }
                    if replay
                        .changeset_kinds
                        .get(&target_seq)
                        .is_some_and(|k| k == "changeset_undo")
                    {
                        return Err(verify_error(format!(
                            "changeset {} undoes an undo changeset",
                            cs.seq
                        )));
                    }
                    if replay.rebooked_void_changesets.contains_key(&target_seq) {
                        return Err(verify_error(format!(
                            "changeset {} undoes void changeset {target_seq} after rebooking",
                            cs.seq
                        )));
                    }
                    for op in &target.ops {
                        if (op.kind.starts_with("bank.") && op.kind != "bank.transfer")
                            || op.kind.starts_with("period.")
                            || op.kind.starts_with("process.")
                            || op.kind.starts_with("year.")
                            || op.kind == "evidence.attached"
                            || op.kind == "changeset.undo"
                        {
                            return Err(verify_error(format!(
                                "changeset {} undoes target containing non-undoable {}",
                                cs.seq, op.kind
                            )));
                        }
                    }
                    if !replay.undo_targets.insert(target_seq) {
                        return Err(verify_error(format!(
                            "changeset {target_seq} is undone twice"
                        )));
                    }
                    undo_target = Some(target_seq);
                }
                "rebook.claimed" => {
                    if op.id.is_some() {
                        return Err(verify_error("rebook.claimed has a target id"));
                    }
                    let retired_id = expect_str(&payload, "retired_entry_id")?.to_string();
                    if !replay.rebooked_retired.insert(retired_id.clone()) {
                        return Err(verify_error(format!(
                            "void entry {retired_id} is rebooked twice"
                        )));
                    }
                    let retired = replay.registry.get(&retired_id).cloned().ok_or_else(|| {
                        verify_error(format!("rebook names unknown retired entry {retired_id}"))
                    })?;
                    if retired.row.state != "void" {
                        return Err(verify_error(format!(
                            "rebook names {retired_id} which is {}",
                            retired.row.state
                        )));
                    }
                    let void_seq = expect_u64(&payload, "void_changeset")?;
                    let Some(void_cs) = changesets.get((void_seq.saturating_sub(1)) as usize)
                    else {
                        return Err(verify_error(format!(
                            "rebook names missing void changeset {void_seq}"
                        )));
                    };
                    if void_cs.seq != void_seq
                        || replay.undo_targets.contains(&void_seq)
                        || replay.rebooked_void_changesets.contains_key(&void_seq)
                    {
                        return Err(verify_error(
                            "rebook names a void changeset that is not the effective standalone void",
                        ));
                    }
                    let mut retire_count = 0usize;
                    let mut reverse_count = 0usize;
                    for op in &void_cs.ops {
                        let p: Value = serde_json::from_slice(&op.payload)
                            .map_err(|e| verify_error(e.to_string()))?;
                        match op.kind.as_str() {
                            "voucher.retire" => {
                                if op.id.as_deref() != Some(retired_id.as_str()) {
                                    return Err(verify_error(
                                        "rebook void changeset retires another entry",
                                    ));
                                }
                                retire_count += 1;
                            }
                            "voucher.reverse" => {
                                let target = p
                                    .get("target_snapshot")
                                    .and_then(|v| v.get("id"))
                                    .and_then(Value::as_str);
                                if target != Some(retired_id.as_str()) {
                                    return Err(verify_error(
                                        "rebook void changeset reverses another entry",
                                    ));
                                }
                                reverse_count += 1;
                            }
                            _ => {
                                return Err(verify_error(
                                    "rebook void changeset is not a standalone void",
                                ))
                            }
                        }
                    }
                    if retire_count != 1 || reverse_count != 1 {
                        return Err(verify_error(
                            "rebook void changeset does not retire and reverse exactly the void entry",
                        ));
                    }
                    replay
                        .rebooked_void_changesets
                        .insert(void_seq, retired_id.clone());
                    let snapshot = payload
                        .get("retired_snapshot")
                        .ok_or_else(|| verify_error("rebook.claimed lacks retired_snapshot"))?;
                    if expect_str(snapshot, "id")? != retired_id
                        || expect_u64(snapshot, "version")? != retired.row.version
                        || parse_hex_hash(expect_str(snapshot, "content_hash")?, "rebook snapshot")?
                            != retired.content_hash
                    {
                        return Err(verify_error(
                            "rebook retired_snapshot does not match the void entry",
                        ));
                    }
                    let output_id = expect_str(&payload, "output_entry_id")?.to_string();
                    rebook_claims.push(output_id.clone());
                    let Some(created) = created_logs.iter().find(|c| c.id == output_id) else {
                        return Err(verify_error(format!(
                            "rebook output {output_id} was not created in the same changeset"
                        )));
                    };
                    if created.slot_id != output_id
                        || created.document_id != retired.row.document_id
                    {
                        return Err(verify_error(
                            "rebook must create a fresh slot in the retired entry's document",
                        ));
                    }
                    let old_content = contents
                        .get(&retired.row.content_seq)
                        .ok_or_else(|| verify_error("rebook retired content missing"))?;
                    let new_content = contents
                        .get(&created.content_seq)
                        .ok_or_else(|| verify_error("rebook output content missing"))?;
                    let old_draft = ordinary_body_draft(old_content)?;
                    let new_draft = ordinary_body_draft(new_content)?;
                    if new_draft.document_date() != old_draft.document_date()
                        || new_draft.description() != old_draft.description()
                        || new_draft.postings() != old_draft.postings()
                        || new_draft.attachment_ref() != old_draft.attachment_ref()
                        || new_draft.buyer_vat_id() != old_draft.buyer_vat_id()
                        || new_draft.vat_expansions() != old_draft.vat_expansions()
                        || new_draft.corrects_vat_period() != old_draft.corrects_vat_period()
                        || new_draft.corrects() != old_draft.corrects()
                    {
                        return Err(verify_error(
                            "rebook output changes fields other than its posting date",
                        ));
                    }
                    let mut live_siblings: Vec<Value> = replay
                        .registry
                        .values()
                        .filter(|r| {
                            r.row.document_id == retired.row.document_id
                                && r.row.state == "live"
                                && r.row.id != output_id
                        })
                        .map(|r| {
                            serde_json::json!({
                                "id": r.row.id,
                                "version": r.row.version,
                                "content_hash": r.content_hash.to_hex(),
                            })
                        })
                        .collect();
                    live_siblings.sort_by(|a, b| {
                        a.get("id")
                            .and_then(Value::as_str)
                            .cmp(&b.get("id").and_then(Value::as_str))
                    });
                    let mut logged_siblings = payload
                        .get("siblings")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    logged_siblings.sort_by(|a, b| {
                        a.get("id")
                            .and_then(Value::as_str)
                            .cmp(&b.get("id").and_then(Value::as_str))
                    });
                    if logged_siblings != live_siblings {
                        return Err(verify_error(
                            "rebook sibling snapshots are not the exact current live document entries",
                        ));
                    }
                }
                "evidence.attached" => {
                    if op.id.is_some() {
                        return Err(verify_error("evidence.attached has a target id"));
                    }
                    let entry = payload
                        .get("entry_snapshot")
                        .ok_or_else(|| verify_error("evidence.attached lacks entry_snapshot"))?;
                    let id = expect_str(entry, "id")?.to_string();
                    let version = expect_u64(entry, "version")?;
                    let hash = parse_hex_hash(expect_str(entry, "content_hash")?, "evidence hash")?;
                    let current = replay.registry.get(&id).ok_or_else(|| {
                        verify_error(format!("evidence names unknown entry {id}"))
                    })?;
                    if current.row.version != version || current.content_hash != hash {
                        return Err(verify_error(format!(
                            "evidence snapshot of {id} is not its exact current state"
                        )));
                    }
                    let row = payload
                        .get("evidence")
                        .ok_or_else(|| verify_error("evidence.attached lacks evidence row"))?;
                    let evidence = Evidence {
                        entry_id: expect_str(row, "entry_id")?.to_string(),
                        document_id: expect_str(row, "document_id")?.to_string(),
                        evidence_hash: expect_str(row, "evidence_hash")?.to_string(),
                        reference: expect_str(row, "reference")?.to_string(),
                        origin_cs: expect_u64(row, "origin_cs")?,
                    };
                    if evidence.entry_id != id
                        || evidence.document_id != current.row.document_id
                        || evidence.origin_cs != cs.seq
                    {
                        return Err(verify_error(format!(
                            "evidence attachment does not match entry {id}'s document"
                        )));
                    }
                    if !replay.evidence.insert(evidence) {
                        return Err(verify_error("evidence attached twice"));
                    }
                }
                "process.effect"
                | "process.adopt"
                | "process.completed"
                | "process.release"
                | "year.define"
                | "year.attribute"
                | "year.transition"
                | "dependency.transfer"
                | "dependency.release"
                | "dependency.restore" => {
                    if op.id.is_some() {
                        return Err(verify_error(format!(
                            "changeset {} {} has an entry id",
                            cs.seq, op.kind
                        )));
                    }
                }
                "period.transition" | "number.assign" | "bank.record" | "bank.dismiss"
                | "bank.reinstate" | "bank.transfer" => {
                    if matches!(
                        op.kind.as_str(),
                        "period.transition" | "number.assign" | "bank.transfer"
                    ) && op.id.is_some()
                    {
                        return Err(verify_error(format!(
                            "changeset {} {} has an entry id",
                            cs.seq, op.kind
                        )));
                    }
                    if op.kind == "bank.record" {
                        if let Some(alias) = payload.get("idempotency_added") {
                            if !alias.is_null() {
                                let key = expect_str(alias, "natural_key")?.to_string();
                                let id = expect_str(alias, "id")?.to_string();
                                let hash = expect_str(alias, "original_request_hash")?.to_string();
                                if hash != request_digest {
                                    return Err(verify_error(format!(
                                        "changeset {} bank.record alias request hash disagrees with header",
                                        cs.seq
                                    )));
                                }
                                if replay.idempotency.contains_key(&key) {
                                    return Err(verify_error(format!(
                                        "changeset {} bank.record rebinds alias {key:?}",
                                        cs.seq
                                    )));
                                }
                                replay.idempotency.insert(key, (id, hash));
                            }
                        }
                    }
                }
                other => {
                    return Err(verify_error(format!(
                        "changeset {} has unknown journal operation kind {other}",
                        cs.seq
                    )));
                }
            }
        }
        // Exact retirement/reversal pairing within this changeset set.
        if retires.len() != reverses.len() {
            return Err(verify_error(format!(
                "changeset {} retires {} entries but adds {} reversals",
                cs.seq,
                retires.len(),
                reverses.len()
            )));
        }
        for (target, reversal_id) in &retires {
            if reverses.get(target) != Some(reversal_id) {
                return Err(verify_error(format!(
                    "changeset {} retires {target} without its paired reversal {reversal_id}",
                    cs.seq
                )));
            }
        }
        for (target, reversal_id) in &reverses {
            if retires.get(target) != Some(reversal_id) {
                return Err(verify_error(format!(
                    "changeset {} reversal {reversal_id} does not pair with a retirement of {target}",
                    cs.seq
                )));
            }
        }
        if let Some(target_seq) = undo_target {
            let target = summaries.get(&target_seq).ok_or_else(|| {
                verify_error(format!(
                    "changeset {} undoes a changeset with no replay summary",
                    cs.seq
                ))
            })?;
            for log in &prior_logs {
                if log.origin_cs != target_seq {
                    return Err(verify_error(format!(
                        "undo of {target_seq} retires {} whose logical origin is {}, not the target",
                        log.id, log.origin_cs
                    )));
                }
                if !target.touched_slots.contains(&log.slot_id) {
                    return Err(verify_error(format!(
                        "undo of {target_seq} retires {} in untouched slot {}",
                        log.id, log.slot_id
                    )));
                }
            }
            if created_logs.len() != target.prior.len() {
                return Err(verify_error(format!(
                    "undo of {target_seq} creates {} entries but the target retired {} prior inputs",
                    created_logs.len(),
                    target.prior.len()
                )));
            }
            for (created, prior) in created_logs.iter().zip(target.prior.iter()) {
                if created.slot_id != prior.slot_id
                    || created.document_id != prior.document_id
                    || created.origin_cs != prior.origin_cs
                {
                    return Err(verify_error(format!(
                        "undo output {} does not restore prior input {}'s slot, document and logical origin",
                        created.id, prior.id
                    )));
                }
                let old_content = contents
                    .get(&prior.content_seq)
                    .ok_or_else(|| verify_error("undo prior input content is missing"))?;
                let new_content = contents
                    .get(&created.content_seq)
                    .ok_or_else(|| verify_error("undo output content is missing"))?;
                if ordinary_body_draft(old_content)? != ordinary_body_draft(new_content)? {
                    return Err(verify_error(format!(
                        "undo output {} does not carry prior input {}'s original fields and evidence",
                        created.id, prior.id
                    )));
                }
                let prior_evidence: Vec<&Evidence> = replay
                    .evidence
                    .iter()
                    .filter(|e| e.entry_id == prior.id)
                    .collect();
                let mut expected: BTreeSet<(String, String, String)> = prior_evidence
                    .iter()
                    .map(|e| {
                        (
                            e.document_id.clone(),
                            e.evidence_hash.clone(),
                            e.reference.clone(),
                        )
                    })
                    .collect();
                // Supplements attached to the current outputs after the target
                // (or to the outputs originally) apply to every recreated part;
                // evidence belonging to another prior input does not.
                let prior_keys: BTreeSet<(String, String)> = target
                    .prior
                    .iter()
                    .flat_map(|p| {
                        replay
                            .evidence
                            .iter()
                            .filter(move |e| e.entry_id == p.id)
                            .map(|e| (e.evidence_hash.clone(), e.reference.clone()))
                    })
                    .collect();
                for retired in &prior_logs {
                    for evidence in replay.evidence.iter().filter(|e| e.entry_id == retired.id) {
                        if !prior_keys
                            .contains(&(evidence.evidence_hash.clone(), evidence.reference.clone()))
                        {
                            expected.insert((
                                evidence.document_id.clone(),
                                evidence.evidence_hash.clone(),
                                evidence.reference.clone(),
                            ));
                        }
                    }
                }
                let actual: BTreeSet<(String, String, String)> = replay
                    .evidence
                    .iter()
                    .filter(|e| e.entry_id == created.id)
                    .map(|e| {
                        (
                            e.document_id.clone(),
                            e.evidence_hash.clone(),
                            e.reference.clone(),
                        )
                    })
                    .collect();
                if actual != expected {
                    return Err(verify_error(format!(
                        "undo output {} evidence does not match prior input {}'s own evidence plus post-target supplements",
                        created.id, prior.id
                    )));
                }
            }
            for (id, entry) in &replay.registry {
                if entry.row.state == "live" && entry.row.origin_cs == target_seq {
                    return Err(verify_error(format!(
                        "changeset {} undo of {target_seq} leaves live entry {id} still originating from the target",
                        cs.seq
                    )));
                }
            }
        }
        // Every create kind must be known, uniform in one changeset, and tied to
        // the entries it replaces (document, slot, conservation and fields).
        let kinds: BTreeSet<&str> = created_logs
            .iter()
            .map(|c| c.create_kind.as_str())
            .collect();
        if kinds.len() > 1 {
            return Err(verify_error(format!(
                "changeset {} mixes create kinds {:?}",
                cs.seq, kinds
            )));
        }
        if let Some(kind) = kinds.into_iter().next() {
            match kind {
                "new" => {
                    if !prior_logs.is_empty() {
                        return Err(verify_error(format!(
                            "changeset {} creates a new document while retiring entries",
                            cs.seq
                        )));
                    }
                }
                "edit" => {
                    if prior_logs.len() != 1 || created_logs.len() != 1 {
                        return Err(verify_error(format!(
                            "changeset {} edit must retire one entry and create one",
                            cs.seq
                        )));
                    }
                    let prior = &prior_logs[0];
                    let created = &created_logs[0];
                    if created.document_id != prior.document_id || created.slot_id != prior.slot_id
                    {
                        return Err(verify_error(format!(
                            "changeset {} edit must keep the input document and slot",
                            cs.seq
                        )));
                    }
                    let old = contents
                        .get(&prior.content_seq)
                        .ok_or_else(|| verify_error("edit prior content missing"))?;
                    let new = contents
                        .get(&created.content_seq)
                        .ok_or_else(|| verify_error("edit output content missing"))?;
                    if ordinary_body_draft(old)? == ordinary_body_draft(new)? {
                        return Err(verify_error(format!(
                            "changeset {} edit changes nothing",
                            cs.seq
                        )));
                    }
                }
                "split" => {
                    if prior_logs.len() != 1 || created_logs.len() < 2 {
                        return Err(verify_error(format!(
                            "changeset {} split must retire one entry and create at least two",
                            cs.seq
                        )));
                    }
                    let prior = &prior_logs[0];
                    let mut continuing = 0usize;
                    let mut created_net: BTreeMap<(String, String), rust_decimal::Decimal> =
                        BTreeMap::new();
                    for created in &created_logs {
                        if created.document_id != prior.document_id {
                            return Err(verify_error(format!(
                                "changeset {} split output {} leaves the input document",
                                cs.seq, created.id
                            )));
                        }
                        if created.slot_id == prior.slot_id {
                            continuing += 1;
                        } else if created.slot_id != created.id {
                            return Err(verify_error(format!(
                                "changeset {} split non-continuing output {} must use a fresh slot",
                                cs.seq, created.id
                            )));
                        }
                        let content = contents
                            .get(&created.content_seq)
                            .ok_or_else(|| verify_error("split output content missing"))?;
                        add_net(&mut created_net, &posting_net(content)?);
                    }
                    if continuing != 1 {
                        return Err(verify_error(format!(
                            "changeset {} split must name exactly one continuing slot",
                            cs.seq
                        )));
                    }
                    let old = contents
                        .get(&prior.content_seq)
                        .ok_or_else(|| verify_error("split prior content missing"))?;
                    if !nets_equal(&posting_net(old)?, &created_net) {
                        return Err(verify_error(format!(
                            "changeset {} split does not conserve account/currency net",
                            cs.seq
                        )));
                    }
                }
                "merge" => {
                    if prior_logs.len() < 2 || created_logs.len() != 1 {
                        return Err(verify_error(format!(
                            "changeset {} merge must retire at least two and create one",
                            cs.seq
                        )));
                    }
                    let created = &created_logs[0];
                    let mut survivor_slots = 0usize;
                    let mut prior_net: BTreeMap<(String, String), rust_decimal::Decimal> =
                        BTreeMap::new();
                    let mut prior_doc: Option<&str> = None;
                    for prior in &prior_logs {
                        if prior.document_id != created.document_id {
                            return Err(verify_error(format!(
                                "changeset {} merge output leaves the inputs' document",
                                cs.seq
                            )));
                        }
                        if prior_doc.is_some_and(|d| d != prior.document_id) {
                            return Err(verify_error(format!(
                                "changeset {} merge mixes documents",
                                cs.seq
                            )));
                        }
                        prior_doc = Some(&prior.document_id);
                        if created.slot_id == prior.slot_id {
                            survivor_slots += 1;
                        }
                        let content = contents
                            .get(&prior.content_seq)
                            .ok_or_else(|| verify_error("merge prior content missing"))?;
                        add_net(&mut prior_net, &posting_net(content)?);
                    }
                    if survivor_slots != 1 {
                        return Err(verify_error(format!(
                            "changeset {} merge must name exactly one survivor slot",
                            cs.seq
                        )));
                    }
                    let new = contents
                        .get(&created.content_seq)
                        .ok_or_else(|| verify_error("merge output content missing"))?;
                    if !nets_equal(&prior_net, &posting_net(new)?) {
                        return Err(verify_error(format!(
                            "changeset {} merge does not conserve account/currency net",
                            cs.seq
                        )));
                    }
                }
                "rebook" => {
                    if !prior_logs.is_empty() || created_logs.len() != 1 {
                        return Err(verify_error(format!(
                            "changeset {} rebook must create exactly one entry",
                            cs.seq
                        )));
                    }
                    if created_logs[0].slot_id != created_logs[0].id {
                        return Err(verify_error(format!(
                            "changeset {} rebook must create a fresh slot",
                            cs.seq
                        )));
                    }
                }
                "bank_restore" => {
                    if !prior_logs.is_empty() || created_logs.len() != 1 {
                        return Err(verify_error(format!(
                            "changeset {} bank restore must create exactly one entry",
                            cs.seq
                        )));
                    }
                }
                "undo" => {
                    // Undo relations were validated above against the target summary.
                }
                other => {
                    return Err(verify_error(format!(
                        "changeset {} has unknown create_kind {other:?}",
                        cs.seq
                    )));
                }
            }
        }
        let rebook_creates: Vec<&CreatedLog> = created_logs
            .iter()
            .filter(|c| c.create_kind == "rebook")
            .collect();
        if rebook_creates.len() > 1 {
            return Err(verify_error(format!(
                "changeset {} creates more than one rebook entry",
                cs.seq
            )));
        }
        if rebook_creates.len() == 1 {
            if rebook_claims.len() != 1 || rebook_claims[0] != rebook_creates[0].id {
                return Err(verify_error(format!(
                    "changeset {} rebook create does not carry exactly one matching rebook.claimed op",
                    cs.seq
                )));
            }
        } else if !rebook_claims.is_empty() {
            return Err(verify_error(format!(
                "changeset {} carries rebook.claimed without a rebook create",
                cs.seq
            )));
        }
        let has_undo_create = created_logs.iter().any(|c| c.create_kind == "undo");
        if header_kind == "changeset_undo" || has_undo_create {
            if undo_target.is_none() {
                return Err(verify_error(format!(
                    "changeset {} is an undo without a changeset.undo op",
                    cs.seq
                )));
            }
        } else if undo_target.is_some() {
            return Err(verify_error(format!(
                "changeset {} carries changeset.undo without an undo header",
                cs.seq
            )));
        }
        if !created_logs.is_empty() {
            let prior_ids: BTreeSet<String> = prior_logs.iter().map(|p| p.id.clone()).collect();
            for created in &created_logs {
                let actual: BTreeSet<String> = created.replaces.iter().cloned().collect();
                if actual.len() != created.replaces.len() {
                    return Err(verify_error(format!(
                        "changeset {} create {} has duplicate replaces entries",
                        cs.seq, created.id
                    )));
                }
                let expected: BTreeSet<String> = match created.create_kind.as_str() {
                    "new" | "rebook" => BTreeSet::new(),
                    "edit" | "split" | "merge" | "undo" => prior_ids.clone(),
                    "bank_restore" => actual.clone(),
                    other => {
                        return Err(verify_error(format!(
                            "changeset {} has unknown create_kind {other:?}",
                            cs.seq
                        )))
                    }
                };
                if actual != expected {
                    return Err(verify_error(format!(
                        "changeset {} create {} ({}) replaces {:?}, expected {:?}",
                        cs.seq, created.id, created.create_kind, actual, expected
                    )));
                }
            }
        }
        summaries.insert(
            cs.seq,
            ChangeSummary {
                touched_slots,
                prior: prior_logs,
            },
        );
    }
    for target in &replay.undo_targets {
        if let Some(cs) = changesets.get((target.saturating_sub(1)) as usize) {
            if cs.seq != *target {
                return Err(verify_error(format!(
                    "undo target changeset {target} missing"
                )));
            }
        }
    }
    Ok(ReplayedState {
        registry: replay
            .registry
            .into_iter()
            .map(|(k, v)| (k, v.row))
            .collect(),
        idempotency: replay.idempotency,
        links: replay.links,
        reversals: replay.reversals,
        evidence: replay.evidence,
    })
}

pub(crate) fn verify_journal(
    conn: &Connection,
    store_path: Option<&Path>,
) -> Result<JournalVerifyReport, LedgerError> {
    // --- content chain ---
    let contents = read_contents(conn)?;
    let mut content_by_seq = BTreeMap::new();
    let mut prev_content = Hash::zero();
    for (index, content) in contents.iter().enumerate() {
        let expected_seq = (index as u64) + 1;
        if content.seq != expected_seq {
            return Err(verify_error(format!(
                "voucher_content sequence gap: expected {expected_seq}, got {}",
                content.seq
            )));
        }
        if content.prev_hash != prev_content {
            return Err(verify_error(format!(
                "voucher_content seq {} prev_hash does not chain",
                content.seq
            )));
        }
        if content_hash(&content.prev_hash, &content.canonical) != content.hash {
            return Err(verify_error(format!(
                "voucher_content seq {} hash does not bind its canonical bytes",
                content.seq
            )));
        }
        let value: Value = serde_json::from_slice(&content.canonical).map_err(|e| {
            verify_error(format!(
                "voucher_content seq {} is not canonical JSON: {e}",
                content.seq
            ))
        })?;
        if canonical_json(&value)? != content.canonical {
            return Err(verify_error(format!(
                "voucher_content seq {} bytes are not canonical JSON",
                content.seq
            )));
        }
        let owner = VoucherId::parse(&content.id)?;
        aggountant_wire::verify_voucher_entry(
            &content.canonical,
            &owner,
            &content.prev_hash,
            &content.hash,
        )?;
        prev_content = content.hash;
        content_by_seq.insert(content.seq, content.clone());
    }
    let (head_hash_blob, head_seq): (Vec<u8>, i64) = conn
        .query_row(
            "SELECT head_hash, head_seq FROM chain_head WHERE series = 'main'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| verify_error("chain_head has no main row"))?;
    let head_hash = blob_hash(&head_hash_blob, "chain_head hash")?;
    if head_seq as u64 != contents.len() as u64 {
        return Err(verify_error(format!(
            "chain_head seq {head_seq} differs from content count {}",
            contents.len()
        )));
    }
    if head_hash != prev_content {
        return Err(verify_error(
            "chain_head hash does not match the last content row",
        ));
    }
    // --- rejection chain ---
    let rejections = read_rejections(conn)?;
    let mut prev_rej = Hash::zero();
    for (index, rej) in rejections.iter().enumerate() {
        let expected_seq = (index as u64) + 1;
        if rej.seq != expected_seq {
            return Err(verify_error(format!(
                "rejection sequence gap: expected {expected_seq}, got {}",
                rej.seq
            )));
        }
        if rej.prev != prev_rej {
            return Err(verify_error(format!(
                "rejection seq {} prev_hash does not chain",
                rej.seq
            )));
        }
        let recomputed = rejection_hash(
            &prev_rej,
            &rej.reason,
            &rej.request,
            &rej.actor,
            &rej.target,
            &rej.note,
            &rej.ts,
        );
        if recomputed != rej.hash {
            return Err(verify_error(format!(
                "rejection seq {} hash mismatch (log tampered)",
                rej.seq
            )));
        }
        prev_rej = rej.hash;
    }
    // --- changeset chain and replay ---
    let changesets = read_changesets(conn)?;
    let history = load_gate_history(conn)?;
    let expected = replay_all(conn, &changesets, &content_by_seq, &rejections, &history)?;

    crate::store::journal_numbering_verifier::verify_numbering(conn)?;

    // Every content row must be claimed exactly once.
    if content_by_seq.len() != expected.registry.len() {
        // content count equals create+reverse count; claimed set is checked in replay.
    }
    let mut claimed = BTreeSet::new();
    for cs in &changesets {
        for op in &cs.ops {
            if matches!(op.kind.as_str(), "voucher.create" | "voucher.reverse") {
                let payload: Value =
                    serde_json::from_slice(&op.payload).map_err(|e| verify_error(e.to_string()))?;
                claimed.insert(expect_u64(&payload, "content_seq")?);
            }
        }
    }
    for seq in content_by_seq.keys() {
        if !claimed.contains(seq) {
            return Err(verify_error(format!(
                "voucher_content seq {seq} is an orphan with no changeset operation"
            )));
        }
    }
    if claimed.len() != content_by_seq.len() {
        return Err(verify_error(
            "changeset log claims a content sequence that does not exist",
        ));
    }

    // Exact derived-state equality (both ways, every column).
    let actual_registry = read_registry(conn)?;
    if actual_registry.len() != expected.registry.len() {
        return Err(verify_error(format!(
            "voucher_registry count {} differs from replayed count {}",
            actual_registry.len(),
            expected.registry.len()
        )));
    }
    for (id, expected_row) in &expected.registry {
        let Some(actual) = actual_registry.get(id) else {
            return Err(verify_error(format!(
                "voucher_registry is missing replayed voucher {id}"
            )));
        };
        if actual.id != expected_row.id
            || actual.state != expected_row.state
            || actual.version != expected_row.version
            || actual.content_seq != expected_row.content_seq
            || actual.document_id != expected_row.document_id
            || actual.slot_id != expected_row.slot_id
            || actual.created_cs != expected_row.created_cs
            || actual.created_idx != expected_row.created_idx
            || actual.last_cs != expected_row.last_cs
            || actual.origin_cs != expected_row.origin_cs
            || actual.producer != expected_row.producer
        {
            return Err(verify_error(format!(
                "voucher_registry row {id} disagrees with the replayed change log"
            )));
        }
        let content = content_by_seq.get(&actual.content_seq).ok_or_else(|| {
            verify_error(format!(
                "voucher_registry {id} points at missing content seq {}",
                actual.content_seq
            ))
        })?;
        if content.id != *id {
            return Err(verify_error(format!(
                "voucher_registry {id} points at content {} owned by {}",
                actual.content_seq, content.id
            )));
        }
    }
    for id in actual_registry.keys() {
        if !expected.registry.contains_key(id) {
            return Err(verify_error(format!(
                "voucher_registry has a row {id} not produced by the change log"
            )));
        }
    }
    if read_idempotency(conn)? != expected.idempotency {
        return Err(verify_error(
            "idempotency table disagrees with the replayed change log",
        ));
    }
    if read_links(conn)? != expected.links {
        return Err(verify_error(
            "voucher_link table disagrees with the replayed change log",
        ));
    }
    if read_reversal_of(conn)? != expected.reversals {
        return Err(verify_error(
            "reversal_of table disagrees with the replayed change log",
        ));
    }
    if read_evidence(conn)? != expected.evidence {
        return Err(verify_error(
            "voucher_evidence table disagrees with the replayed change log",
        ));
    }

    let bank_counts = journal_verifier_bank::verify_bank_facts(conn)?;

    // --- existing period, fiscal-year and attribution chains still hold ---
    let period_count = verify_period_chains(conn)?;
    let fiscal_year_count = verify_fiscal_year_chains(conn)?;
    let attribution_count = verify_attribution_chains(conn)?;
    let process_year = crate::store::journal_process_verifier::verify_process_and_years(conn)?;

    let cs_head = match changesets.last() {
        Some(cs) => (cs.seq, cs.hash.to_hex()),
        None => (0, Hash::zero().to_hex()),
    };
    let rej_head = match rejections.last() {
        Some(r) => (r.seq, r.hash.to_hex()),
        None => (0, Hash::zero().to_hex()),
    };
    if let Some(store_path) = store_path {
        verify_checkpoint(store_path, cs_head.0, &cs_head.1, rej_head.0, &rej_head.1)?;
    }

    let live_count = actual_registry
        .values()
        .filter(|r| r.state == "live")
        .count() as u64;
    let void_count = actual_registry
        .values()
        .filter(|r| r.state == "void")
        .count() as u64;
    let reversal_count = actual_registry
        .values()
        .filter(|r| r.state == "reversal")
        .count() as u64;
    Ok(JournalVerifyReport {
        ok: true,
        changeset_count: changesets.len() as u64,
        changeset_head: cs_head.1,
        changeset_seq: cs_head.0,
        content_count: contents.len() as u64,
        content_head: prev_content.to_hex(),
        voucher_count: actual_registry.len() as u64,
        live_count,
        void_count,
        reversal_count,
        idempotency_count: expected.idempotency.len() as u64,
        link_count: expected.links.len() as u64,
        bank_event_count: bank_counts.event_count,
        bank_link_count: bank_counts.link_count,
        dismissed_count: bank_counts.dismissed_count,
        bank_observation_count: bank_counts.observation_count,
        rejection_count: rejections.len() as u64,
        rejection_head: rej_head.1,
        rejection_seq: rej_head.0,
        period_count,
        fiscal_year_count,
        attribution_count: attribution_count + process_year.journal_attribution_count,
        checkpoint_verified: store_path.is_some(),
    })
}
fn read_links(conn: &Connection) -> Result<BTreeMap<String, Link>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT correcting_id, target_id, target_version, target_hash, origin_cs
         FROM voucher_link ORDER BY correcting_id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)? as u64,
            r.get::<_, Vec<u8>>(3)?,
            r.get::<_, i64>(4)? as u64,
        ))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (correcting_id, target_id, target_version, hash, origin_cs) =
            row.map_err(|e| verify_error(e.to_string()))?;
        out.insert(
            correcting_id.clone(),
            Link {
                correcting_id,
                target_id,
                target_version,
                target_hash: blob_hash(&hash, "link target_hash")?,
                origin_cs,
            },
        );
    }
    Ok(out)
}

fn read_idempotency(conn: &Connection) -> Result<BTreeMap<String, (String, String)>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT natural_key, id, original_request_hash FROM idempotency ORDER BY natural_key",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (key, id, hash) = row.map_err(|e| verify_error(e.to_string()))?;
        out.insert(key, (id, hash));
    }
    Ok(out)
}

fn read_rejections(conn: &Connection) -> Result<Vec<Rejection>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT seq, prev_reject_hash, reason_code, request_hash, actor, target, note, ts, hash
         FROM rejections ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)? as u64,
            r.get::<_, Vec<u8>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, Vec<u8>>(8)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (seq, prev, reason, request, actor, target, note, ts, hash) =
            row.map_err(|e| verify_error(e.to_string()))?;
        out.push(Rejection {
            seq,
            prev: blob_hash(&prev, "rejection prev_hash")?,
            reason,
            request,
            actor,
            target,
            note,
            ts,
            hash: blob_hash(&hash, "rejection hash")?,
        });
    }
    Ok(out)
}

fn read_checkpoint(path: &Path) -> Result<Option<RawCheckpoint>, LedgerError> {
    match fs::read(path) {
        Ok(bytes) => {
            let cp: RawCheckpoint = serde_json::from_slice(&bytes)
                .map_err(|e| verify_error(format!("journal checkpoint is unreadable: {e}")))?;
            if cp.format_version != FORMAT_VERSION {
                return Err(verify_error(format!(
                    "unsupported checkpoint format {}",
                    cp.format_version
                )));
            }
            Ok(Some(cp))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(verify_error(format!(
            "cannot read journal checkpoint: {error}"
        ))),
    }
}

fn cp_path(store_path: &Path) -> PathBuf {
    let mut out = store_path.as_os_str().to_os_string();
    out.push(".journal-checkpoint");
    PathBuf::from(out)
}

fn pending_path(store_path: &Path) -> PathBuf {
    let mut out = store_path.as_os_str().to_os_string();
    out.push(".journal-checkpoint.pending");
    PathBuf::from(out)
}

fn cp_eq(a: &RawCheckpoint, b: &RawCheckpoint) -> bool {
    a.format_version == b.format_version
        && a.changeset_seq == b.changeset_seq
        && a.changeset_head == b.changeset_head
        && a.rejection_seq == b.rejection_seq
        && a.rejection_head == b.rejection_head
}

fn verify_checkpoint(
    store_path: &Path,
    db_cs_seq: u64,
    db_cs_head: &str,
    db_rej_seq: u64,
    db_rej_head: &str,
) -> Result<(), LedgerError> {
    let checkpoint = read_checkpoint(&cp_path(store_path))?.unwrap_or_else(RawCheckpoint::zero);
    let pending = read_checkpoint(&pending_path(store_path))?;
    let db = RawCheckpoint {
        format_version: FORMAT_VERSION,
        changeset_seq: db_cs_seq,
        changeset_head: db_cs_head.to_string(),
        rejection_seq: db_rej_seq,
        rejection_head: db_rej_head.to_string(),
    };
    let effective = if let Some(pending) = pending {
        if cp_eq(&pending, &db) {
            pending
        } else if cp_eq(&checkpoint, &db)
            && (pending.changeset_seq > db.changeset_seq
                || pending.rejection_seq > db.rejection_seq)
        {
            checkpoint
        } else {
            return Err(verify_error(format!(
                "pending journal checkpoint disagrees with the store and trusted checkpoint: \
                 store changeset {} rejection {}, pending changeset {} rejection {}, \
                 checkpoint changeset {} rejection {}",
                db.changeset_seq,
                db.rejection_seq,
                pending.changeset_seq,
                pending.rejection_seq,
                checkpoint.changeset_seq,
                checkpoint.rejection_seq
            )));
        }
    } else {
        checkpoint
    };
    if db.changeset_seq < effective.changeset_seq {
        return Err(verify_error(format!(
            "journal changeset log is truncated: trusted checkpoint has seq {} ({}), store has \
             seq {} ({})",
            effective.changeset_seq, effective.changeset_head, db.changeset_seq, db.changeset_head
        )));
    }
    if db.rejection_seq < effective.rejection_seq {
        return Err(verify_error(format!(
            "journal rejection log is truncated: trusted checkpoint has seq {} ({}), store has \
             seq {} ({})",
            effective.rejection_seq, effective.rejection_head, db.rejection_seq, db.rejection_head
        )));
    }
    if db.changeset_seq != effective.changeset_seq {
        return Err(verify_error(format!(
            "journal store is ahead of the trusted checkpoint for changesets: store seq {} \
             checkpoint seq {}",
            db.changeset_seq, effective.changeset_seq
        )));
    }
    if db.changeset_head != effective.changeset_head {
        return Err(verify_error(format!(
            "journal changeset head {} disagrees with trusted checkpoint {}",
            db.changeset_head, effective.changeset_head
        )));
    }
    if db.rejection_seq != effective.rejection_seq {
        return Err(verify_error(format!(
            "journal store is ahead of the trusted checkpoint for rejections: store seq {} \
             checkpoint seq {}",
            db.rejection_seq, effective.rejection_seq
        )));
    }
    if db.rejection_head != effective.rejection_head {
        return Err(verify_error(format!(
            "journal rejection head {} disagrees with trusted checkpoint {}",
            db.rejection_head, effective.rejection_head
        )));
    }
    Ok(())
}

// --- the independent replay -------------------------------------------------

fn check_foreign_head(
    conn: &Connection,
    table: &str,
    key: &str,
    seq: u64,
    hash: &Hash,
) -> Result<(), LedgerError> {
    if seq == 0 {
        if *hash != Hash::zero() {
            return Err(verify_error(format!("{key} is non-zero at seq 0")));
        }
        return Ok(());
    }
    let raw: Option<Vec<u8>> = match table {
        "period" => conn
            .query_row(
                "SELECT hash FROM period_transition WHERE seq = ?1",
                [seq as i64],
                |r| r.get(0),
            )
            .optional()?,
        "year" => conn
            .query_row(
                "SELECT hash FROM fiscal_year_transition WHERE seq = ?1",
                [seq as i64],
                |r| r.get(0),
            )
            .optional()?,
        "attribution" => conn
            .query_row(
                "SELECT hash FROM adjustment_attribution WHERE seq = ?1",
                [seq as i64],
                |r| r.get(0),
            )
            .optional()?,
        _ => None,
    };
    let raw = raw.ok_or_else(|| {
        verify_error(format!(
            "changeset header {key} names missing {table} log seq {seq}"
        ))
    })?;
    let stored = blob_hash(&raw, key)?;
    if stored != *hash {
        return Err(verify_error(format!(
            "changeset header {key} hash disagrees with {table} log seq {seq}"
        )));
    }
    Ok(())
}

struct GateHistory {
    period_events: Vec<(i64, String, String, Option<String>)>,
    year_events: Vec<(i64, i32, String)>,
    calendar: FiscalCalendar,
}

fn load_gate_history(conn: &Connection) -> Result<GateHistory, LedgerError> {
    let period_events = {
        let mut stmt = conn.prepare(
            "SELECT seq, period_id, to_state, owning_run_id FROM period_transition ORDER BY seq ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| verify_error(e.to_string()))?;
        rows
    };
    let year_events = {
        let mut stmt = conn
            .prepare("SELECT seq, year, to_state FROM fiscal_year_transition ORDER BY seq ASC")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i32>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| verify_error(e.to_string()))?;
        rows
    };
    let mut defined = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT start_date, end_date FROM fiscal_year_definition ORDER BY start_date",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| verify_error(e.to_string()))?;
        for (start, end) in rows {
            let start = Date::parse(&start)
                .map_err(|e| verify_error(format!("invalid fiscal year start {start:?}: {e}")))?;
            let end = Date::parse(&end)
                .map_err(|e| verify_error(format!("invalid fiscal year end {end:?}: {e}")))?;
            let year = FiscalYear::new(start, end)
                .map_err(|e| verify_error(format!("invalid fiscal year definition: {e}")))?;
            defined.push(year);
        }
    }
    let calendar = FiscalCalendar::new(defined).map_err(|e| {
        verify_error(format!(
            "fiscal year definitions do not form a calendar: {e}"
        ))
    })?;
    Ok(GateHistory {
        period_events,
        year_events,
        calendar,
    })
}

fn check_historical_posting_gate(
    id: &str,
    cs: u64,
    body: &VoucherBodyV2,
    period_states: &BTreeMap<String, (String, bool, Option<String>)>,
    year_states: &BTreeMap<i32, String>,
    calendar: &FiscalCalendar,
    closing_authority: Option<&str>,
) -> Result<(), LedgerError> {
    let posting = body.posting_date();
    let year = calendar.year_of(posting).map_err(|e| {
        verify_error(format!(
            "changeset {cs} voucher {id} posting date {posting} has no fiscal year: {e}"
        ))
    })?;
    for (sealed_year, state) in year_states {
        if *sealed_year >= year.year() && state == "Sealed" {
            return Err(verify_error(format!(
                "changeset {cs} voucher {id} is dated in fiscal year {} at or before sealed \
                 year {sealed_year}",
                year.year()
            )));
        }
    }
    for period in [
        PeriodId::month_containing(posting),
        PeriodId::containing(posting),
    ] {
        if let Some((state, _, owner)) = period_states.get(&period.to_string()) {
            if state == "Sealed" {
                return Err(verify_error(format!(
                    "changeset {cs} voucher {id} posts into Sealed period {period}"
                )));
            }
            if state == "Closing" {
                let owner_ok = closing_authority.is_some() && owner.as_deref() == closing_authority;
                if !owner_ok {
                    return Err(verify_error(format!(
                        "changeset {cs} voucher {id} posts into Closing period {period} without its owning authority"
                    )));
                }
            }
        }
    }
    if let Some(corrected) = body.corrects_vat_period() {
        let (state, filed, _) = period_states
            .get(&corrected.to_string())
            .cloned()
            .unwrap_or_else(|| ("Open".into(), false, None));
        if state != "Sealed" || !filed {
            return Err(verify_error(format!(
                "changeset {cs} voucher {id} corrects VAT period {corrected}, which is \
                 {state} with vat_filed={filed}"
            )));
        }
    }
    Ok(())
}

fn is_legal_period_edge(from: &str, to: &str) -> bool {
    matches!(
        (from, to),
        ("Open", "Closing")
            | ("Closing", "Sealed")
            | ("Closing", "Open")
            | ("Sealed", "Open")
            | ("Sealed", "Closing")
            | ("Sealed", "Sealed")
    )
}

fn verify_period_chains(conn: &Connection) -> Result<u64, LedgerError> {
    #[derive(Clone)]
    struct Pt {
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
    let mut stmt = conn.prepare(
        "SELECT period_id, period_seq, prev_hash, from_state, to_state, owning_run_id,
                sent_hash, receipt_unique_identifier, receipt_accepted_timestamp,
                manual_channel, manual_evidence_ref, remote_status_evidence_ref, actor,
                ts, hash
         FROM period_transition ORDER BY seq ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)? as u64,
                r.get::<_, Vec<u8>>(2)?,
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
            ))
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| verify_error(e.to_string()))?;
    let mut by_period: BTreeMap<String, Vec<Pt>> = BTreeMap::new();
    for row in rows {
        let (
            period_id,
            period_seq,
            prev,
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
        ) = row;
        by_period.entry(period_id.clone()).or_default().push(Pt {
            period_id,
            period_seq,
            prev_hash: blob_hash(&prev, "period transition prev_hash")?,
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
            hash: blob_hash(&hash, "period transition hash")?,
        });
    }
    let mut period_rows: BTreeMap<String, (String, Option<String>, bool, u64, Hash)> =
        BTreeMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT period_id, state, owning_run_id, vat_filed, head_seq, head_hash
             FROM period ORDER BY period_id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, i64>(3)? != 0,
                    r.get::<_, i64>(4)? as u64,
                    r.get::<_, Vec<u8>>(5)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| verify_error(e.to_string()))?;
        for (period_id, state, owner, filed, seq, hash) in rows {
            period_rows.insert(
                period_id,
                (
                    state,
                    owner,
                    filed,
                    seq,
                    blob_hash(&hash, "period head_hash")?,
                ),
            );
        }
    }
    for (pid, transitions) in &by_period {
        let mut prev = Hash::zero();
        let mut last_to = "Open";
        let mut folded_filed = false;
        for (i, t) in transitions.iter().enumerate() {
            let expected_seq = (i as u64) + 1;
            if t.period_id != *pid {
                return Err(verify_error(format!(
                    "period transition period_id mismatch for {pid}"
                )));
            }
            if t.period_seq != expected_seq {
                return Err(verify_error(format!(
                    "period {pid} transition seq gap: expected {expected_seq}, got {}",
                    t.period_seq
                )));
            }
            if t.from_state != last_to {
                return Err(verify_error(format!(
                    "period {pid} transition {} from_state {:?} does not follow {:?}",
                    t.period_seq, t.from_state, last_to
                )));
            }
            if !is_legal_period_edge(&t.from_state, &t.to_state) {
                return Err(verify_error(format!(
                    "period {pid} transition {} is an illegal edge {}→{}",
                    t.period_seq, t.from_state, t.to_state
                )));
            }
            if folded_filed && !(t.from_state == "Sealed" && t.to_state == "Sealed") {
                return Err(verify_error(format!(
                    "period {pid} transition {} follows an irreversible VAT filing",
                    t.period_seq
                )));
            }
            if t.prev_hash != prev {
                return Err(verify_error(format!(
                    "period {pid} transition {} prev_hash does not chain",
                    t.period_seq
                )));
            }
            let recomputed = period_transition_hash(
                &prev,
                &t.period_id,
                t.period_seq,
                &t.from_state,
                &t.to_state,
                t.owning_run_id.as_deref(),
                t.sent_hash.as_deref(),
                t.receipt_unique_identifier.as_deref(),
                t.receipt_accepted_timestamp.as_deref(),
                t.manual_channel.as_deref(),
                t.manual_evidence_ref.as_deref(),
                t.remote_status_evidence_ref.as_deref(),
                &t.actor,
                &t.ts,
            );
            if recomputed != t.hash {
                return Err(verify_error(format!(
                    "period {pid} transition {} hash mismatch (log tampered)",
                    t.period_seq
                )));
            }
            if t.from_state == "Sealed" && t.to_state == "Sealed" {
                folded_filed = true;
            }
            prev = t.hash;
            last_to = &t.to_state;
        }
        let Some((state, owner, filed, seq, hash)) = period_rows.get(pid) else {
            return Err(verify_error(format!(
                "period {pid} has a transition log but no materialized state row"
            )));
        };
        let folded_owner = transitions.last().and_then(|t| t.owning_run_id.clone());
        if state != last_to
            || *seq != transitions.len() as u64
            || *hash != prev
            || *owner != folded_owner
            || *filed != folded_filed
        {
            return Err(verify_error(format!(
                "period {pid} materialized row disagrees with fold(period_transition)"
            )));
        }
    }
    for pid in period_rows.keys() {
        if !by_period.contains_key(pid) {
            return Err(verify_error(format!(
                "period {pid} has a materialized state row but no transition log"
            )));
        }
    }
    Ok(period_rows.len() as u64)
}

fn verify_fiscal_year_chains(conn: &Connection) -> Result<u64, LedgerError> {
    #[derive(Clone)]
    struct Yt {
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
    let mut stmt = conn.prepare(
        "SELECT year, year_seq, prev_hash, from_state, to_state, statements_hash,
                owning_run_id, actor, ts, hash
         FROM fiscal_year_transition ORDER BY seq ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i32>(0)?,
                r.get::<_, i64>(1)? as u64,
                r.get::<_, Vec<u8>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, Vec<u8>>(9)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| verify_error(e.to_string()))?;
    let mut by_year: BTreeMap<i32, Vec<Yt>> = BTreeMap::new();
    for row in rows {
        let (year, year_seq, prev, from_state, to_state, sh, owner, actor, ts, hash) = row;
        by_year.entry(year).or_default().push(Yt {
            year,
            year_seq,
            prev_hash: blob_hash(&prev, "fiscal-year transition prev_hash")?,
            from_state,
            to_state,
            statements_hash: sh,
            owning_run_id: owner,
            actor,
            ts,
            hash: blob_hash(&hash, "fiscal-year transition hash")?,
        });
    }
    struct YearRow {
        state: String,
        statements_hash: Option<String>,
        owning_run_id: Option<String>,
        head_seq: u64,
        head_hash: Hash,
    }
    let mut year_rows: BTreeMap<i32, YearRow> = BTreeMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT year, state, statements_hash, owning_run_id, head_seq, head_hash
             FROM fiscal_year ORDER BY year",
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
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| verify_error(e.to_string()))?;
        for (year, state, sh, owner, seq, hash) in rows {
            year_rows.insert(
                year,
                YearRow {
                    state,
                    statements_hash: sh,
                    owning_run_id: owner,
                    head_seq: seq,
                    head_hash: blob_hash(&hash, "fiscal year head_hash")?,
                },
            );
        }
    }
    for (year, transitions) in &by_year {
        let mut prev = Hash::zero();
        let mut last_to = "Open";
        let mut folded_sh: Option<String> = None;
        let mut folded_owner: Option<String> = None;
        for (i, t) in transitions.iter().enumerate() {
            let expected_seq = (i as u64) + 1;
            if t.year != *year {
                return Err(verify_error(format!(
                    "fiscal-year transition year mismatch for {year}"
                )));
            }
            if t.year_seq != expected_seq {
                return Err(verify_error(format!(
                    "fiscal year {year} transition seq gap: expected {expected_seq}, got {}",
                    t.year_seq
                )));
            }
            if t.from_state != last_to {
                return Err(verify_error(format!(
                    "fiscal year {year} transition {} from_state {:?} does not follow {:?}",
                    t.year_seq, t.from_state, last_to
                )));
            }
            if !matches!(
                (t.from_state.as_str(), t.to_state.as_str()),
                ("Open", "Sealed")
            ) {
                return Err(verify_error(format!(
                    "fiscal year {year} transition {} is an illegal edge {}→{}",
                    t.year_seq, t.from_state, t.to_state
                )));
            }
            if t.prev_hash != prev {
                return Err(verify_error(format!(
                    "fiscal year {year} transition {} prev_hash does not chain",
                    t.year_seq
                )));
            }
            let recomputed = fiscal_year_transition_hash(
                &prev,
                t.year,
                t.year_seq,
                &t.from_state,
                &t.to_state,
                t.statements_hash.as_deref(),
                t.owning_run_id.as_deref(),
                &t.actor,
                &t.ts,
            );
            if recomputed != t.hash {
                return Err(verify_error(format!(
                    "fiscal year {year} transition {} hash mismatch (log tampered)",
                    t.year_seq
                )));
            }
            folded_sh = t.statements_hash.clone();
            folded_owner = t.owning_run_id.clone();
            prev = t.hash;
            last_to = &t.to_state;
        }
        let Some(row) = year_rows.get(year) else {
            return Err(verify_error(format!(
                "fiscal year {year} has a transition log but no materialized state row"
            )));
        };
        if row.state != last_to
            || row.head_seq != transitions.len() as u64
            || row.head_hash != prev
            || row.statements_hash != folded_sh
            || row.owning_run_id != folded_owner
        {
            return Err(verify_error(format!(
                "fiscal year {year} materialized row disagrees with fold(fiscal_year_transition)"
            )));
        }
    }
    for year in year_rows.keys() {
        if !by_year.contains_key(year) {
            return Err(verify_error(format!(
                "fiscal year {year} has a materialized state row but no transition log"
            )));
        }
    }
    Ok(year_rows.len() as u64)
}

fn verify_attribution_chains(conn: &Connection) -> Result<u64, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT seq, voucher_number, effective_year, prev_hash, owning_run_id, actor, ts, hash
         FROM adjustment_attribution ORDER BY seq ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)? as u64,
                r.get::<_, i64>(1)? as u64,
                r.get::<_, i32>(2)?,
                r.get::<_, Vec<u8>>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, Vec<u8>>(7)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| verify_error(e.to_string()))?;
    let mut prev = Hash::zero();
    let mut seen = BTreeSet::new();
    for (i, row) in rows.iter().enumerate() {
        let (seq, voucher_number, effective_year, prev_blob, run_id, actor, ts, hash) = row.clone();
        let expected_seq = (i as u64) + 1;
        if seq != expected_seq {
            return Err(verify_error(format!(
                "attribution seq gap: expected {expected_seq}, got {seq}"
            )));
        }
        let prev_hash = blob_hash(&prev_blob, "attribution prev_hash")?;
        if prev_hash != prev {
            return Err(verify_error(format!(
                "attribution seq {seq} prev_hash does not chain"
            )));
        }
        if !seen.insert(voucher_number) {
            return Err(verify_error(format!(
                "attribution seq {seq} re-attributes voucher {voucher_number}"
            )));
        }
        let recomputed = attribution_hash(
            &prev,
            seq,
            voucher_number,
            effective_year,
            &run_id,
            &actor,
            &ts,
        );
        let hash = blob_hash(&hash, "attribution hash")?;
        if recomputed != hash {
            return Err(verify_error(format!(
                "attribution seq {seq} hash mismatch (log tampered)"
            )));
        }
        prev = hash;
    }
    Ok(rows.len() as u64)
}
