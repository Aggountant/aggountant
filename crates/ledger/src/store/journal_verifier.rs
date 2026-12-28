//! Independent verifier for the editable-voucher journal store (v10).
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

#[derive(Debug, Clone)]
struct Registry {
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

impl Registry {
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

fn read_registry(conn: &Connection) -> Result<BTreeMap<String, Registry>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT id, final_no, state, version, content_seq, created_cs, created_idx,
                last_cs, origin_cs, producer
         FROM voucher_registry ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Registry {
            id: r.get(0)?,
            final_no: r.get(1)?,
            state: r.get(2)?,
            version: r.get::<_, i64>(3)? as u64,
            content_seq: r.get::<_, i64>(4)? as u64,
            created_cs: r.get::<_, i64>(5)? as u64,
            created_idx: r.get::<_, i64>(6)? as u64,
            last_cs: r.get::<_, i64>(7)? as u64,
            origin_cs: r.get::<_, i64>(8)? as u64,
            producer: r.get(9)?,
        })
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let row = row.map_err(|e| verify_error(e.to_string()))?;
        out.insert(row.id.clone(), row);
    }
    Ok(out)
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

struct ExpectedRegistry {
    row: Registry,
    content_hash: Hash,
}

struct Replay {
    registry: BTreeMap<String, ExpectedRegistry>,
    idempotency: BTreeMap<String, (String, String)>,
    links: BTreeMap<String, Link>,
    last_op: BTreeMap<String, String>,
    content_claimed: BTreeSet<u64>,
}

fn expect_u64(v: &Value, key: &str) -> Result<u64, LedgerError> {
    v.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| verify_error(format!("op payload lacks integer {key}")))
}

fn expect_str<'a>(v: &'a Value, key: &str) -> Result<&'a str, LedgerError> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| verify_error(format!("op payload lacks string {key}")))
}

fn expect_opt_str<'a>(v: &'a Value, key: &str) -> Result<Option<&'a str>, LedgerError> {
    match v.get(key) {
        Some(Value::Null) | None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        _ => Err(verify_error(format!(
            "op payload {key} is not string or null"
        ))),
    }
}

fn value_matches(actual: &Value, expected: &Value, what: &str) -> Result<(), LedgerError> {
    if actual != expected {
        return Err(verify_error(format!(
            "{what} disagrees with the change log: store {}, log {}",
            actual, expected
        )));
    }
    Ok(())
}

fn parse_link_value(v: &Value) -> Result<Option<Link>, LedgerError> {
    if v.is_null() {
        return Ok(None);
    }
    Ok(Some(Link {
        correcting_id: expect_str(v, "correcting_id")?.to_string(),
        target_id: expect_str(v, "target_id")?.to_string(),
        target_version: expect_u64(v, "target_version")?,
        target_hash: parse_hex_hash(expect_str(v, "target_hash")?, "link target_hash")?,
        origin_cs: expect_u64(v, "origin_cs")?,
    }))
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
            "correction target {} snapshot version {} hash {} does not match live version {}              hash {}",
            snapshot.id(),
            snapshot.version(),
            snapshot.content_hash(),
            target.row.version,
            target.content_hash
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

fn check_content_fields(
    content: &Content,
    payload: &Value,
    cs: u64,
    id: &str,
    actual_body: &VoucherBodyV2,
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
    if actual_body.id().as_str() != id {
        return Err(verify_error(format!(
            "content row {} body id {} does not match {id}",
            content.seq,
            actual_body.id()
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
    if content.chart_version != actual_body.chart_version() {
        return Err(verify_error(format!(
            "content row {} chart_version disagrees with body",
            content.seq
        )));
    }
    Ok(())
}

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

type ReplayedState = (
    BTreeMap<String, Registry>,
    BTreeMap<String, (String, String)>,
    BTreeMap<String, Link>,
);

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
        last_op: BTreeMap::new(),
        content_claimed: BTreeSet::new(),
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
        // Header canonical, parsed, and request id bound.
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
        let header_kind = expect_str(&header_value, "kind")?;
        if header_kind != "voucher_change" && header_kind != "period_change" {
            return Err(verify_error(format!(
                "changeset {} header has wrong kind",
                cs.seq
            )));
        }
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
        // Header head bindings must exist and be monotone.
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
            if *prev_seq == 0 && cs.seq > 1 && seq < *prev_seq {
                return Err(verify_error("journal head regression"));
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

        // Advance the historical period and fiscal-year states to the
        // header-bound verified prefixes before replaying this changeset's ops.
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

        // Recompute op digests and changeset hash from the stored ops.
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

        let mut seen_targets = BTreeSet::new();
        for op in &cs.ops {
            let payload: Value =
                serde_json::from_slice(&op.payload).map_err(|e| verify_error(e.to_string()))?;
            if op.kind == "period.transition" {
                if op.id.is_some() {
                    return Err(verify_error(format!(
                        "changeset {} period.transition has a target voucher id",
                        cs.seq
                    )));
                }
                continue;
            }
            let id = op.id.clone().ok_or_else(|| {
                verify_error(format!(
                    "changeset {} op {} has no target id",
                    cs.seq, op.idx
                ))
            })?;
            if !seen_targets.insert(id.clone()) {
                return Err(verify_error(format!(
                    "changeset {} changes voucher {id} more than once",
                    cs.seq
                )));
            }
            match op.kind.as_str() {
                "voucher.create" => {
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
                    let keys = payload
                        .get("natural_keys")
                        .and_then(Value::as_array)
                        .ok_or_else(|| verify_error("create op lacks natural_keys"))?;
                    if keys.is_empty() {
                        return Err(verify_error("create op has no natural keys"));
                    }
                    let mut seen_keys = BTreeSet::new();
                    for key in keys {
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
                    if canonical_json(
                        &serde_json::from_slice::<Value>(&content.canonical)
                            .map_err(|e| verify_error(format!("content body is not JSON: {e}")))?,
                    )? != content.canonical
                    {
                        return Err(verify_error(format!(
                            "content seq {content_seq} is not canonical JSON"
                        )));
                    }
                    let owner = VoucherId::parse(&content.id)?;
                    let body = aggountant_wire::verify_voucher_body_v2(
                        &content.canonical,
                        &owner,
                        &content.prev_hash,
                        &content.hash,
                    )?;
                    check_content_fields(content, &payload, cs.seq, &id, &body)?;
                    let first_key = keys
                        .first()
                        .and_then(Value::as_str)
                        .ok_or_else(|| verify_error("create op has non-string natural key"))?;
                    if content.actor != header_actor_id
                        || content.request_hash != request_digest
                        || content.software_version != header_software
                        || content.natural_key != first_key
                    {
                        return Err(verify_error(format!(
                            "create {id} provenance disagrees with the changeset header or keys"
                        )));
                    }
                    let closing_authority = expect_opt_str(&payload, "closing_authority")?;
                    check_historical_posting_gate(
                        &id,
                        cs.seq,
                        &body,
                        &period_states,
                        &year_states,
                        &history.calendar,
                        closing_authority,
                    )?;
                    let before = payload.get("before").cloned().unwrap_or(Value::Null);
                    if !before.is_null() {
                        return Err(verify_error(format!(
                            "create {id} has a non-null before state"
                        )));
                    }
                    let link_before = payload.get("link_before").cloned().unwrap_or(Value::Null);
                    if !link_before.is_null() {
                        return Err(verify_error(format!(
                            "create {id} has a non-null link_before"
                        )));
                    }
                    let expected_link = derive_link(&replay, &body, &id, cs.seq)?;
                    let logged_link =
                        parse_link_value(payload.get("link_after").unwrap_or(&Value::Null))?;
                    if expected_link != logged_link {
                        return Err(verify_error(format!(
                            "create {id} link_after disagrees with correction snapshot"
                        )));
                    }
                    if let Some(link) = &expected_link {
                        replay.links.insert(id.clone(), link.clone());
                    }
                    let row = Registry {
                        id: id.clone(),
                        final_no: None,
                        state: "live".into(),
                        version: 1,
                        content_seq,
                        created_cs: cs.seq,
                        created_idx: op.idx,
                        last_cs: cs.seq,
                        origin_cs: cs.seq,
                        producer: producer.to_string(),
                    };
                    value_matches(
                        payload.get("after").unwrap_or(&Value::Null),
                        &row.to_value(),
                        &format!("create {id} after state"),
                    )?;
                    replay.registry.insert(
                        id.clone(),
                        ExpectedRegistry {
                            row,
                            content_hash: hash,
                        },
                    );
                    replay.last_op.insert(id.clone(), op.kind.clone());
                    replay.content_claimed.insert(content_seq);
                    next_content_seq += 1;
                    content_head = hash;
                }
                "voucher.revise" => {
                    let current = replay
                        .registry
                        .get(&id)
                        .ok_or_else(|| {
                            verify_error(format!(
                                "changeset {} revises unknown voucher {id}",
                                cs.seq
                            ))
                        })?
                        .row
                        .clone();
                    if current.state != "live" {
                        return Err(verify_error(format!(
                            "changeset {} revises {} voucher {id}",
                            cs.seq, current.state
                        )));
                    }
                    check_not_protected_target(&replay, &id, cs.seq)?;
                    value_matches(
                        payload.get("before").unwrap_or(&Value::Null),
                        &current.to_value(),
                        &format!("revise {id} before state"),
                    )?;
                    let content_seq = expect_u64(&payload, "content_seq")?;
                    let content = contents.get(&content_seq).ok_or_else(|| {
                        verify_error(format!(
                            "changeset {} revise {id} names missing content seq {content_seq}",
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
                    if canonical_json(
                        &serde_json::from_slice::<Value>(&content.canonical)
                            .map_err(|e| verify_error(format!("content body is not JSON: {e}")))?,
                    )? != content.canonical
                    {
                        return Err(verify_error(format!(
                            "content seq {content_seq} is not canonical JSON"
                        )));
                    }
                    let owner = VoucherId::parse(&content.id)?;
                    let body = aggountant_wire::verify_voucher_body_v2(
                        &content.canonical,
                        &owner,
                        &content.prev_hash,
                        &content.hash,
                    )?;
                    if body.corrects_vat_period().is_some() {
                        return Err(verify_error(format!(
                            "changeset {} revises {id} as a VAT correction; the creation-only \
                             correction exception forbids mutation",
                            cs.seq
                        )));
                    }
                    let old_content = contents.get(&current.content_seq).ok_or_else(|| {
                        verify_error(format!(
                            "revise {id} has missing previous content {}",
                            current.content_seq
                        ))
                    })?;
                    let old_body = aggountant_wire::verify_voucher_body_v2(
                        &old_content.canonical,
                        &VoucherId::parse(&old_content.id)?,
                        &old_content.prev_hash,
                        &old_content.hash,
                    )?;
                    if old_body.corrects_vat_period().is_some() {
                        return Err(verify_error(format!(
                            "changeset {} revises VAT correction {id}; the creation-only \
                             correction exception forbids mutation",
                            cs.seq
                        )));
                    }
                    check_content_fields(content, &payload, cs.seq, &id, &body)?;
                    if content.actor != header_actor_id
                        || content.request_hash != request_digest
                        || content.software_version != header_software
                        || content.natural_key != old_content.natural_key
                    {
                        return Err(verify_error(format!(
                            "revise {id} provenance disagrees with the changeset header or \
                             previous content"
                        )));
                    }
                    let closing_authority = expect_opt_str(&payload, "closing_authority")?;
                    check_historical_posting_gate(
                        &id,
                        cs.seq,
                        &old_body,
                        &period_states,
                        &year_states,
                        &history.calendar,
                        closing_authority,
                    )?;
                    check_historical_posting_gate(
                        &id,
                        cs.seq,
                        &body,
                        &period_states,
                        &year_states,
                        &history.calendar,
                        closing_authority,
                    )?;
                    let old_link = replay.links.get(&id).cloned();
                    let logged_before_link =
                        parse_link_value(payload.get("link_before").unwrap_or(&Value::Null))?;
                    if old_link != logged_before_link {
                        return Err(verify_error(format!(
                            "revise {id} link_before disagrees with replayed link"
                        )));
                    }
                    let new_link = derive_link(&replay, &body, &id, cs.seq)?;
                    let logged_after_link =
                        parse_link_value(payload.get("link_after").unwrap_or(&Value::Null))?;
                    if new_link != logged_after_link {
                        return Err(verify_error(format!(
                            "revise {id} link_after disagrees with correction snapshot"
                        )));
                    }
                    match &new_link {
                        Some(link) => {
                            replay.links.insert(id.clone(), link.clone());
                        }
                        None => {
                            replay.links.remove(&id);
                        }
                    }
                    let row = Registry {
                        id: id.clone(),
                        final_no: current.final_no,
                        state: "live".into(),
                        version: current.version + 1,
                        content_seq,
                        created_cs: current.created_cs,
                        created_idx: current.created_idx,
                        last_cs: cs.seq,
                        origin_cs: cs.seq,
                        producer: current.producer.clone(),
                    };
                    value_matches(
                        payload.get("after").unwrap_or(&Value::Null),
                        &row.to_value(),
                        &format!("revise {id} after state"),
                    )?;
                    if payload
                        .get("before")
                        .and_then(|b| b.get("version"))
                        .and_then(Value::as_u64)
                        != Some(current.version)
                    {
                        return Err(verify_error(format!("revise {id} base version mismatch")));
                    }
                    replay.registry.insert(
                        id.clone(),
                        ExpectedRegistry {
                            row,
                            content_hash: hash,
                        },
                    );
                    replay.last_op.insert(id.clone(), op.kind.clone());
                    replay.content_claimed.insert(content_seq);
                    next_content_seq += 1;
                    content_head = hash;
                }
                "voucher.void" => {
                    let current = replay
                        .registry
                        .get(&id)
                        .ok_or_else(|| {
                            verify_error(format!("changeset {} voids unknown voucher {id}", cs.seq))
                        })?
                        .row
                        .clone();
                    if current.state != "live" {
                        return Err(verify_error(format!(
                            "changeset {} voids {} voucher {id}",
                            cs.seq, current.state
                        )));
                    }
                    check_not_protected_target(&replay, &id, cs.seq)?;
                    value_matches(
                        payload.get("before").unwrap_or(&Value::Null),
                        &current.to_value(),
                        &format!("void {id} before state"),
                    )?;
                    let content = contents.get(&current.content_seq).ok_or_else(|| {
                        verify_error(format!(
                            "void {id} names missing content {}",
                            current.content_seq
                        ))
                    })?;
                    let void_body = aggountant_wire::verify_voucher_body_v2(
                        &content.canonical,
                        &VoucherId::parse(&content.id)?,
                        &content.prev_hash,
                        &content.hash,
                    )?;
                    if void_body.corrects_vat_period().is_some() {
                        return Err(verify_error(format!(
                            "changeset {} voids VAT correction {id}; the creation-only \
                             correction exception forbids mutation",
                            cs.seq
                        )));
                    }
                    check_historical_posting_gate(
                        &id,
                        cs.seq,
                        &void_body,
                        &period_states,
                        &year_states,
                        &history.calendar,
                        None,
                    )?;
                    let old_link = replay.links.get(&id).cloned();
                    if old_link
                        != parse_link_value(payload.get("link_before").unwrap_or(&Value::Null))?
                    {
                        return Err(verify_error(format!(
                            "void {id} link_before disagrees with replayed link"
                        )));
                    }
                    if old_link
                        != parse_link_value(payload.get("link_after").unwrap_or(&Value::Null))?
                    {
                        return Err(verify_error(format!(
                            "void {id} link_after disagrees with replayed link"
                        )));
                    }
                    let current_hash = replay
                        .registry
                        .get(&id)
                        .map(|e| e.content_hash)
                        .ok_or_else(|| {
                            verify_error(format!("void {id} has no replayed content hash"))
                        })?;
                    let row = Registry {
                        id: id.clone(),
                        final_no: current.final_no,
                        state: "void".into(),
                        version: current.version + 1,
                        content_seq: current.content_seq,
                        created_cs: current.created_cs,
                        created_idx: current.created_idx,
                        last_cs: cs.seq,
                        origin_cs: cs.seq,
                        producer: current.producer.clone(),
                    };
                    value_matches(
                        payload.get("after").unwrap_or(&Value::Null),
                        &row.to_value(),
                        &format!("void {id} after state"),
                    )?;
                    let content_hash_kept = current_hash;
                    replay.registry.insert(
                        id.clone(),
                        ExpectedRegistry {
                            row,
                            content_hash: content_hash_kept,
                        },
                    );
                    replay.last_op.insert(id.clone(), op.kind.clone());
                }
                "voucher.restore" => {
                    let current = replay
                        .registry
                        .get(&id)
                        .ok_or_else(|| {
                            verify_error(format!(
                                "changeset {} restores unknown voucher {id}",
                                cs.seq
                            ))
                        })?
                        .row
                        .clone();
                    if current.state != "void" {
                        return Err(verify_error(format!(
                            "changeset {} restores {} voucher {id}",
                            cs.seq, current.state
                        )));
                    }
                    if replay.last_op.get(&id).map(String::as_str) != Some("voucher.void") {
                        return Err(verify_error(format!(
                            "changeset {} restores {id} although its latest operation is not a \
                             standalone void",
                            cs.seq
                        )));
                    }
                    check_not_protected_target(&replay, &id, cs.seq)?;
                    value_matches(
                        payload.get("before").unwrap_or(&Value::Null),
                        &current.to_value(),
                        &format!("restore {id} before state"),
                    )?;
                    let content = contents.get(&current.content_seq).ok_or_else(|| {
                        verify_error(format!(
                            "restore {id} names missing content {}",
                            current.content_seq
                        ))
                    })?;
                    let body = aggountant_wire::verify_voucher_body_v2(
                        &content.canonical,
                        &VoucherId::parse(&content.id)?,
                        &content.prev_hash,
                        &content.hash,
                    )?;
                    if body.corrects_vat_period().is_some() {
                        return Err(verify_error(format!(
                            "changeset {} restores VAT correction {id}; the creation-only \
                             correction exception forbids mutation",
                            cs.seq
                        )));
                    }
                    check_historical_posting_gate(
                        &id,
                        cs.seq,
                        &body,
                        &period_states,
                        &year_states,
                        &history.calendar,
                        None,
                    )?;
                    let old_link = replay.links.get(&id).cloned();
                    if old_link
                        != parse_link_value(payload.get("link_before").unwrap_or(&Value::Null))?
                    {
                        return Err(verify_error(format!(
                            "restore {id} link_before disagrees with replayed link"
                        )));
                    }
                    let new_link = derive_link(&replay, &body, &id, cs.seq)?;
                    if new_link
                        != parse_link_value(payload.get("link_after").unwrap_or(&Value::Null))?
                    {
                        return Err(verify_error(format!(
                            "restore {id} link_after disagrees with correction snapshot"
                        )));
                    }
                    match &new_link {
                        Some(link) => {
                            replay.links.insert(id.clone(), link.clone());
                        }
                        None => {
                            replay.links.remove(&id);
                        }
                    }
                    let row = Registry {
                        id: id.clone(),
                        final_no: current.final_no,
                        state: "live".into(),
                        version: current.version + 1,
                        content_seq: current.content_seq,
                        created_cs: current.created_cs,
                        created_idx: current.created_idx,
                        last_cs: cs.seq,
                        origin_cs: cs.seq,
                        producer: current.producer.clone(),
                    };
                    value_matches(
                        payload.get("after").unwrap_or(&Value::Null),
                        &row.to_value(),
                        &format!("restore {id} after state"),
                    )?;
                    replay.registry.insert(
                        id.clone(),
                        ExpectedRegistry {
                            row,
                            content_hash: content.hash,
                        },
                    );
                    replay.last_op.insert(id.clone(), op.kind.clone());
                }
                "number.assigned" => {
                    let current = replay
                        .registry
                        .get(&id)
                        .ok_or_else(|| {
                            verify_error(format!(
                                "changeset {} assigns a number to unknown voucher {id}",
                                cs.seq
                            ))
                        })?
                        .row
                        .clone();
                    if current.final_no.is_some() {
                        return Err(verify_error(format!(
                            "changeset {} assigns a second number to {id}",
                            cs.seq
                        )));
                    }
                    if current.state != "live" {
                        return Err(verify_error(format!(
                            "changeset {} assigns a number to {} voucher {id}",
                            cs.seq, current.state
                        )));
                    }
                    if expect_u64(&payload, "version")? != current.version
                        || expect_u64(&payload, "content_seq")? != current.content_seq
                        || parse_hex_hash(expect_str(&payload, "hash")?, "assignment hash")?
                            != replay
                                .registry
                                .get(&id)
                                .map(|entry| entry.content_hash)
                                .unwrap_or(Hash::zero())
                    {
                        return Err(verify_error(format!(
                            "changeset {} assignment for {id} disagrees with the registry state",
                            cs.seq
                        )));
                    }
                    let number = expect_u64(&payload, "number")?;
                    if number == 0 || number > i64::MAX as u64 {
                        return Err(verify_error(format!(
                            "changeset {} assigns out-of-range number {number}",
                            cs.seq
                        )));
                    }
                    value_matches(
                        payload.get("before").unwrap_or(&Value::Null),
                        &current.to_value(),
                        &format!("assign {id} before state"),
                    )?;
                    let mut row = current;
                    row.final_no = Some(number);
                    value_matches(
                        payload.get("after").unwrap_or(&Value::Null),
                        &row.to_value(),
                        &format!("assign {id} after state"),
                    )?;
                    if let Some(entry) = replay.registry.get_mut(&id) {
                        entry.row.final_no = Some(number);
                    }
                    replay.last_op.insert(id.clone(), op.kind.clone());
                }
                other if other.starts_with("bank.") => {
                    journal_verifier_bank::replay_idempotency_alias_for_parent(
                        other,
                        &id,
                        &payload,
                        &request_digest,
                        &mut replay.idempotency,
                    )?;
                }
                other => {
                    return Err(verify_error(format!(
                        "changeset {} op {} has unknown kind {other:?}",
                        cs.seq, op.idx
                    )));
                }
            }
        }
    }
    Ok((
        replay
            .registry
            .into_iter()
            .map(|(k, v)| (k, v.row))
            .collect(),
        replay.idempotency,
        replay.links,
    ))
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

/// Verify a journal store independently. `store_path` is the fiscal SQLite path
/// (the checkpoint files sit beside it).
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
        aggountant_wire::verify_voucher_body_v2(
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
    let (expected_registry, expected_idempotency, expected_links) =
        replay_all(conn, &changesets, &content_by_seq, &rejections, &history)?;

    crate::store::journal_numbering_verifier::verify_numbering(conn)?;

    // Every content row must be claimed by an operation (no orphan content row).
    if replay_all_claimed_count(&changesets, &content_by_seq)? != content_by_seq.len() {
        let claimed = claimed_content_seqs(&changesets)?;
        for seq in content_by_seq.keys() {
            if !claimed.contains(seq) {
                return Err(verify_error(format!(
                    "voucher_content seq {seq} is an orphan with no changeset operation"
                )));
            }
        }
    }

    // Exact derived-state equality (both ways, every column).
    let actual_registry = read_registry(conn)?;
    if actual_registry.len() != expected_registry.len() {
        return Err(verify_error(format!(
            "voucher_registry count {} differs from replayed count {}",
            actual_registry.len(),
            expected_registry.len()
        )));
    }
    for (id, expected) in &expected_registry {
        let Some(actual) = actual_registry.get(id) else {
            return Err(verify_error(format!(
                "voucher_registry is missing replayed voucher {id}"
            )));
        };
        if actual.id != expected.id
            || actual.final_no != expected.final_no
            || actual.state != expected.state
            || actual.version != expected.version
            || actual.content_seq != expected.content_seq
            || actual.created_cs != expected.created_cs
            || actual.created_idx != expected.created_idx
            || actual.last_cs != expected.last_cs
            || actual.origin_cs != expected.origin_cs
            || actual.producer != expected.producer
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
        if !expected_registry.contains_key(id) {
            return Err(verify_error(format!(
                "voucher_registry has a row {id} not produced by the change log"
            )));
        }
    }

    let actual_idempotency = read_idempotency(conn)?;
    if actual_idempotency != expected_idempotency {
        return Err(verify_error(
            "idempotency table disagrees with the replayed change log",
        ));
    }

    let actual_links = read_links(conn)?;
    if actual_links != expected_links {
        return Err(verify_error(
            "voucher_link table disagrees with the replayed change log",
        ));
    }

    let bank_counts = journal_verifier_bank::verify_bank_facts(conn)?;

    // --- existing period, fiscal-year and attribution chains still hold ---
    let period_count = verify_period_chains(conn)?;
    let fiscal_year_count = verify_fiscal_year_chains(conn)?;
    let attribution_count = verify_attribution_chains(conn)?;

    // --- checkpoint against heads ---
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
        idempotency_count: actual_idempotency.len() as u64,
        link_count: actual_links.len() as u64,
        bank_event_count: bank_counts.event_count,
        bank_link_count: bank_counts.link_count,
        dismissed_count: bank_counts.dismissed_count,
        bank_observation_count: bank_counts.observation_count,
        rejection_count: rejections.len() as u64,
        rejection_head: rej_head.1,
        rejection_seq: rej_head.0,
        period_count,
        fiscal_year_count,
        attribution_count,
        checkpoint_verified: store_path.is_some(),
    })
}

fn claimed_content_seqs(changesets: &[Changeset]) -> Result<BTreeSet<u64>, LedgerError> {
    let mut out = BTreeSet::new();
    for cs in changesets {
        for op in &cs.ops {
            if matches!(op.kind.as_str(), "voucher.create" | "voucher.revise") {
                let payload: Value =
                    serde_json::from_slice(&op.payload).map_err(|e| verify_error(e.to_string()))?;
                out.insert(expect_u64(&payload, "content_seq")?);
            }
        }
    }
    Ok(out)
}

fn replay_all_claimed_count(
    changesets: &[Changeset],
    _contents: &BTreeMap<u64, Content>,
) -> Result<usize, LedgerError> {
    Ok(claimed_content_seqs(changesets)?.len())
}
