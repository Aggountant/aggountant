//! Bank facts, links and observations on the editable-voucher journal (R4).
//!
//! This is a child module of `voucher_journal` so it can use the one writer's
//! low-level primitives (lock, checkpoint, changeset framing, content chain and
//! posting gates) without copying or widening them. All public operations are
//! dispatched through `voucher_journal` or the Ledger.

use super::*;

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use aggountant_model::{
    AccountId, Date, Money, Side, VoucherBodyV2, VoucherDraft, VoucherId, VoucherSnapshot,
};

use crate::bank_event::{BankEventConflictCode, DATE_TOLERANCE_DAYS};

const BANK_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS bank_event(
    event_key TEXT PRIMARY KEY,
    statement_identity TEXT NOT NULL,
    bank_ref TEXT NOT NULL,
    source_fingerprint TEXT NOT NULL,
    account TEXT NOT NULL,
    booking_date TEXT NOT NULL,
    value_date TEXT,
    signed_amount TEXT NOT NULL,
    currency TEXT NOT NULL,
    projection_hash TEXT NOT NULL,
    resolution TEXT NOT NULL CHECK(resolution IN ('new_voucher','existing_voucher','backfilled','dismissed_import')),
    created_cs INTEGER NOT NULL,
    created_idx INTEGER NOT NULL CHECK(created_idx >= 0),
    FOREIGN KEY(created_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED
);
CREATE TABLE IF NOT EXISTS bank_link(
    event_key TEXT PRIMARY KEY,
    voucher_id TEXT,
    origin_cs INTEGER NOT NULL,
    FOREIGN KEY(event_key) REFERENCES bank_event(event_key) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(voucher_id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(origin_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS bank_link_by_voucher ON bank_link(voucher_id);
CREATE TABLE IF NOT EXISTS bank_observation(
    event_key TEXT NOT NULL,
    artifact_ref TEXT NOT NULL,
    origin TEXT NOT NULL CHECK(origin IN ('import','backfill')),
    observed_at TEXT NOT NULL,
    cs INTEGER NOT NULL,
    PRIMARY KEY(event_key, artifact_ref),
    FOREIGN KEY(event_key) REFERENCES bank_event(event_key) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS bank_observation_by_artifact ON bank_observation(artifact_ref);

CREATE TRIGGER IF NOT EXISTS bank_event_no_update BEFORE UPDATE ON bank_event
BEGIN SELECT RAISE(ABORT, 'bank_event is immutable'); END;
CREATE TRIGGER IF NOT EXISTS bank_event_no_delete BEFORE DELETE ON bank_event
BEGIN SELECT RAISE(ABORT, 'bank_event is immutable'); END;
CREATE TRIGGER IF NOT EXISTS bank_link_no_delete BEFORE DELETE ON bank_link
BEGIN SELECT RAISE(ABORT, 'bank_link row cannot be deleted'); END;
CREATE TRIGGER IF NOT EXISTS bank_observation_no_update BEFORE UPDATE ON bank_observation
BEGIN SELECT RAISE(ABORT, 'bank_observation is append-only'); END;
CREATE TRIGGER IF NOT EXISTS bank_observation_no_delete BEFORE DELETE ON bank_observation
BEGIN SELECT RAISE(ABORT, 'bank_observation is append-only'); END;
"#;

pub(crate) fn install_schema(conn: &Connection) -> Result<(), LedgerError> {
    conn.execute_batch(BANK_SCHEMA_SQL)?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FactRow {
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

impl FactRow {
    fn to_value(&self) -> Value {
        json!({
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
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BankLinkRow {
    event_key: String,
    voucher_id: Option<String>,
    origin_cs: u64,
}

impl BankLinkRow {
    fn to_value(&self) -> Value {
        json!({
            "event_key": self.event_key,
            "voucher_id": self.voucher_id,
            "origin_cs": self.origin_cs,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BankObservationRow {
    event_key: String,
    artifact_ref: String,
    origin: String,
    observed_at: String,
    cs: u64,
}

impl BankObservationRow {
    fn to_value(&self) -> Value {
        json!({
            "event_key": self.event_key,
            "artifact_ref": self.artifact_ref,
            "origin": self.origin,
            "observed_at": self.observed_at,
            "cs": self.cs,
        })
    }
}

fn read_fact_opt(conn: &Connection, key: &str) -> Result<Option<FactRow>, LedgerError> {
    Ok(conn
        .query_row(
            "SELECT event_key, statement_identity, bank_ref, source_fingerprint, account,
                    booking_date, value_date, signed_amount, currency, projection_hash,
                    resolution, created_cs, created_idx
             FROM bank_event WHERE event_key = ?1",
            params![key],
            |r| {
                Ok(FactRow {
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
            },
        )
        .optional()?)
}

fn read_link_opt(conn: &Connection, key: &str) -> Result<Option<BankLinkRow>, LedgerError> {
    Ok(conn
        .query_row(
            "SELECT event_key, voucher_id, origin_cs FROM bank_link WHERE event_key = ?1",
            params![key],
            |r| {
                Ok(BankLinkRow {
                    event_key: r.get(0)?,
                    voucher_id: r.get(1)?,
                    origin_cs: r.get::<_, i64>(2)? as u64,
                })
            },
        )
        .optional()?)
}

fn read_observation_opt(
    conn: &Connection,
    key: &str,
    artifact_ref: &str,
) -> Result<Option<BankObservationRow>, LedgerError> {
    Ok(conn
        .query_row(
            "SELECT event_key, artifact_ref, origin, observed_at, cs
             FROM bank_observation WHERE event_key = ?1 AND artifact_ref = ?2",
            params![key, artifact_ref],
            |r| {
                Ok(BankObservationRow {
                    event_key: r.get(0)?,
                    artifact_ref: r.get(1)?,
                    origin: r.get(2)?,
                    observed_at: r.get(3)?,
                    cs: r.get::<_, i64>(4)? as u64,
                })
            },
        )
        .optional()?)
}

fn list_facts(conn: &Connection) -> Result<Vec<FactRow>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT event_key, statement_identity, bank_ref, source_fingerprint, account,
                booking_date, value_date, signed_amount, currency, projection_hash,
                resolution, created_cs, created_idx
         FROM bank_event ORDER BY event_key",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(FactRow {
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
    Ok(rows)
}

fn list_links(conn: &Connection) -> Result<Vec<BankLinkRow>, LedgerError> {
    let mut stmt =
        conn.prepare("SELECT event_key, voucher_id, origin_cs FROM bank_link ORDER BY event_key")?;
    let rows = stmt
        .query_map([], |r| {
            Ok(BankLinkRow {
                event_key: r.get(0)?,
                voucher_id: r.get(1)?,
                origin_cs: r.get::<_, i64>(2)? as u64,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn list_observations(
    conn: &Connection,
    key: Option<&str>,
) -> Result<Vec<BankObservationRow>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT event_key, artifact_ref, origin, observed_at, cs
         FROM bank_observation
         WHERE ?1 IS NULL OR event_key = ?1
         ORDER BY event_key, artifact_ref",
    )?;
    let rows = stmt
        .query_map(params![key], |r| {
            Ok(BankObservationRow {
                event_key: r.get(0)?,
                artifact_ref: r.get(1)?,
                origin: r.get(2)?,
                observed_at: r.get(3)?,
                cs: r.get::<_, i64>(4)? as u64,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[derive(Debug, Clone, Serialize)]
pub struct JournalBankObservationView {
    pub artifact_ref: String,
    pub origin: String,
    pub observed_at: String,
    pub changeset_seq: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct JournalBankEventView {
    pub event_key: String,
    pub statement_identity: String,
    pub bank_ref: String,
    pub source_fingerprint: String,
    pub account: String,
    pub booking_date: Date,
    pub value_date: Option<Date>,
    pub signed_amount: String,
    pub currency: String,
    pub projection_hash: String,
    pub resolution: String,
    pub created_changeset: u64,
    pub voucher_id: Option<String>,
    pub voucher_version: Option<u64>,
    pub voucher_content_hash: Option<String>,
    pub link_origin_changeset: u64,
    pub observations: Vec<JournalBankObservationView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct JournalBankChangeResult {
    pub changeset_seq: u64,
    pub changeset_hash: String,
    pub request_id: String,
    pub replayed: bool,
    pub event: JournalBankEventView,
    pub voucher: Option<JournalVoucherView>,
    pub number_changes: Vec<NumberChange>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BankExceptionRequest {
    pub change: VoucherChangeMeta,
    pub event_key: String,
    pub voucher: VoucherSnapshot,
}

fn event_view_from_conn(conn: &Connection, key: &str) -> Result<JournalBankEventView, LedgerError> {
    let fact = read_fact_opt(conn, key)?.ok_or_else(|| {
        LedgerError::VoucherNotFound(format!("no bank event exists with key {key:?}"))
    })?;
    let link = read_link_opt(conn, key)?.ok_or_else(|| {
        LedgerError::HashChainBroken(format!("bank event {key:?} has no bank_link row"))
    })?;
    let (voucher_version, voucher_content_hash) = match &link.voucher_id {
        Some(id) => {
            let r = read_registry_opt(conn, id)?.ok_or_else(|| {
                LedgerError::HashChainBroken(format!(
                    "bank_link {key:?} points at missing voucher {id}"
                ))
            })?;
            let c = read_content_opt(conn, r.content_seq)?.ok_or_else(|| {
                LedgerError::HashChainBroken(format!(
                    "voucher {id} points at missing content {}",
                    r.content_seq
                ))
            })?;
            (Some(r.version), Some(c.hash.to_hex()))
        }
        None => (None, None),
    };
    let observations = list_observations(conn, Some(key))?
        .into_iter()
        .map(|o| JournalBankObservationView {
            artifact_ref: o.artifact_ref,
            origin: o.origin,
            observed_at: o.observed_at,
            changeset_seq: o.cs,
        })
        .collect();
    Ok(JournalBankEventView {
        event_key: fact.event_key.clone(),
        statement_identity: fact.statement_identity,
        bank_ref: fact.bank_ref,
        source_fingerprint: fact.source_fingerprint,
        account: fact.account,
        booking_date: Date::parse(&fact.booking_date)?,
        value_date: fact.value_date.as_deref().map(Date::parse).transpose()?,
        signed_amount: fact.signed_amount,
        currency: fact.currency,
        projection_hash: fact.projection_hash,
        resolution: fact.resolution,
        created_changeset: fact.created_cs,
        voucher_id: link.voucher_id,
        voucher_version,
        voucher_content_hash,
        link_origin_changeset: link.origin_cs,
        observations,
    })
}

pub(crate) fn read_bank_event(
    store: &SqliteFiscalStore,
    key: &str,
) -> Result<Option<JournalBankEventView>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    if read_fact_opt(&guard, key)?.is_none() {
        return Ok(None);
    }
    event_view_from_conn(&guard, key).map(Some)
}

pub(crate) fn list_bank_events(
    store: &SqliteFiscalStore,
) -> Result<Vec<JournalBankEventView>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    let keys = list_facts(&guard)?
        .into_iter()
        .map(|f| f.event_key)
        .collect::<Vec<_>>();
    keys.into_iter()
        .map(|key| event_view_from_conn(&guard, &key))
        .collect()
}

pub(crate) fn bank_observations(
    store: &SqliteFiscalStore,
    artifact_ref: Option<&str>,
) -> Result<Vec<crate::store::StoredObservation>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    let mut stmt = guard.prepare(
        "SELECT o.artifact_ref, o.event_key, l.voucher_id, o.observed_at, o.origin
         FROM bank_observation o LEFT JOIN bank_link l ON l.event_key = o.event_key
         WHERE ?1 IS NULL OR o.artifact_ref = ?1
         ORDER BY o.artifact_ref, o.event_key",
    )?;
    let rows = stmt
        .query_map(params![artifact_ref], |r| {
            Ok(crate::store::StoredObservation {
                artifact_ref: r.get(0)?,
                event_key: r.get(1)?,
                voucher_number: 0,
                voucher_id: r.get(2)?,
                observed_at: r.get(3)?,
                backfilled: r.get::<_, String>(4)? == "backfill",
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[derive(Debug, Clone)]
pub(crate) struct JournalBankVoucher {
    pub id: String,
    pub version: u64,
    pub content_hash: Hash,
    pub prev_hash: Hash,
    content: ContentRow,
    registry: RegistryRow,
}

impl JournalBankVoucher {
    fn from_rows(registry: RegistryRow, content: ContentRow) -> Self {
        Self {
            id: registry.id.clone(),
            version: registry.version,
            content_hash: content.hash,
            prev_hash: content.prev_hash,
            content,
            registry,
        }
    }

    pub(crate) fn into_sealed(self, replayed: bool) -> crate::SealedVoucher {
        crate::SealedVoucher {
            number: 0,
            voucher_id: Some(self.id.clone()),
            voucher_version: Some(self.version),
            hash: self.content_hash.to_hex(),
            prev_hash: self.prev_hash.to_hex(),
            chart_version: self.content.chart_version,
            policy_set: self.content.policy_set,
            software_version: self.content.software_version,
            source_fingerprint: self.content.source_fingerprint,
            natural_key: self.content.natural_key,
            actor: self.content.actor,
            sealed_at: self.content.sealed_at,
            replayed,
        }
    }
}

fn read_voucher_bank(
    conn: &Connection,
    id: &str,
) -> Result<Option<JournalBankVoucher>, LedgerError> {
    let Some(registry) = read_registry_opt(conn, id)? else {
        return Ok(None);
    };
    let content = read_content_opt(conn, registry.content_seq)?.ok_or_else(|| {
        LedgerError::Store(format!(
            "registry {id} points at missing content {}",
            registry.content_seq
        ))
    })?;
    Ok(Some(JournalBankVoucher::from_rows(registry, content)))
}

fn voucher_from_after(
    conn: &Connection,
    id: &str,
    after: &Value,
) -> Result<JournalBankVoucher, LedgerError> {
    let content_seq = after
        .get("content_seq")
        .and_then(Value::as_u64)
        .ok_or_else(|| LedgerError::Store("changeset result has no content_seq".into()))?;
    let content = read_content_opt(conn, content_seq)?.ok_or_else(|| {
        LedgerError::Store(format!(
            "changeset result names missing content seq {content_seq}"
        ))
    })?;
    let mut registry = RegistryRow::from_value(after)?;
    registry.id = id.to_string();
    if registry.content_seq != content_seq {
        return Err(LedgerError::Store(
            "changeset result content_seq disagrees with after state".into(),
        ));
    }
    Ok(JournalBankVoucher::from_rows(registry, content))
}

#[derive(Debug, Clone)]
pub(crate) enum JournalBankBooking {
    New {
        draft: VoucherDraft,
        not_booked_snapshots: Vec<VoucherSnapshot>,
        not_imported_accounts: Vec<AccountId>,
    },
    Existing {
        snapshot: VoucherSnapshot,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct JournalBankEntry {
    pub event_key: String,
    pub bank_ref: String,
    pub bank_account: AccountId,
    pub amount: Money,
    pub bank_side: Side,
    pub booking_date: Date,
    pub value_date: Option<Date>,
    pub source_fingerprint: String,
    pub projection_hash: String,
    pub booking: JournalBankBooking,
}

impl JournalBankEntry {
    fn signed_amount(&self) -> String {
        let amount = self.amount.amount_str();
        match self.bank_side {
            Side::Debit => amount,
            Side::Credit => format!("-{amount}"),
        }
    }

    fn leg_matches(&self, body: &VoucherBodyV2) -> usize {
        body.postings()
            .iter()
            .filter(|p| {
                p.account == self.bank_account
                    && p.side == self.bank_side
                    && p.amount.currency() == self.amount.currency()
                    && p.amount.amount() == self.amount.amount()
            })
            .count()
    }

    fn fact_for(
        &self,
        resolution: &str,
        cs_seq: u64,
        op_idx: u64,
        projection_hash: &str,
    ) -> FactRow {
        FactRow {
            event_key: self.event_key.clone(),
            statement_identity: self.event_key.clone(),
            bank_ref: self.bank_ref.clone(),
            source_fingerprint: self.source_fingerprint.clone(),
            account: self.bank_account.as_str().to_string(),
            booking_date: self.booking_date.to_string(),
            value_date: self.value_date.map(|d| d.to_string()),
            signed_amount: self.signed_amount(),
            currency: self.amount.currency().as_str().to_string(),
            projection_hash: projection_hash.to_string(),
            resolution: resolution.to_string(),
            created_cs: cs_seq,
            created_idx: op_idx,
        }
    }
}

pub(crate) struct JournalBankBatchRequest<'a> {
    pub change: &'a VoucherChangeMeta,
    pub artifact_ref: Hash,
    pub observed_at: String,
    pub event_key_prefix: &'a str,
    pub chart_version: &'a str,
    pub policy_set: &'a str,
    pub balance_sheet: &'a BTreeSet<AccountId>,
    pub validate: &'a dyn Fn(&VoucherDraft, &str) -> Result<(), LedgerError>,
    pub entries: Vec<JournalBankEntry>,
    pub unbooked: Vec<String>,
    pub write: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JournalBankEvidence {
    BankReference,
    AccountAmountDate,
}

#[derive(Debug, Clone)]
pub(crate) struct JournalBankConflictItem {
    pub code: BankEventConflictCode,
    pub voucher: Option<JournalBankVoucher>,
    pub evidence: Option<JournalBankEvidence>,
    pub message: String,
}

#[derive(Debug, Clone)]
pub(crate) enum JournalBankResolution {
    New(JournalBankVoucher),
    Duplicate(JournalBankVoucher),
    Bound(JournalBankVoucher),
    Dismissed,
    Conflict {
        code: BankEventConflictCode,
        voucher: Option<JournalBankVoucher>,
        message: String,
    },
    Conflicts(Vec<JournalBankConflictItem>),
}

pub(crate) struct JournalBankUnbookedConflict {
    pub event_key: String,
    pub voucher: Option<JournalBankVoucher>,
    pub request_hash: String,
    pub message: String,
}

pub(crate) struct JournalBankBatchOutcome {
    pub entries: Vec<JournalBankResolution>,
    pub unbooked_conflicts: Vec<JournalBankUnbookedConflict>,
    pub committed: bool,
    pub replayed: bool,
    pub backfilled: usize,
    pub request_hashes: Vec<String>,
}

fn batch_intent_value(req: &JournalBankBatchRequest<'_>) -> Result<Value, LedgerError> {
    let change = req.change;
    let entries = req
        .entries
        .iter()
        .map(|entry| -> Result<Value, LedgerError> {
            let booking = match &entry.booking {
                JournalBankBooking::New {
                    draft,
                    not_booked_snapshots,
                    not_imported_accounts,
                } => json!({
                    "kind": "new",
                    "draft": serde_json::to_value(draft)
                        .map_err(|e| LedgerError::Store(e.to_string()))?,
                    "not_booked_snapshots": not_booked_snapshots,
                    "not_imported_accounts": not_imported_accounts,
                }),
                JournalBankBooking::Existing { snapshot } => json!({
                    "kind": "existing",
                    "snapshot": snapshot,
                }),
            };
            let mut value = json!({
                "event_key": entry.event_key,
                "bank_ref": entry.bank_ref,
                "bank_account": entry.bank_account,
                "amount": entry.amount,
                "bank_side": entry.bank_side,
                "booking_date": entry.booking_date,
                "value_date": entry.value_date,
                "source_fingerprint": entry.source_fingerprint,
                "booking": booking,
            });
            if matches!(entry.booking, JournalBankBooking::New { .. }) {
                value
                    .as_object_mut()
                    .expect("object")
                    .insert("projection_hash".into(), json!(entry.projection_hash));
            }
            Ok(value)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({
        "format_version": FORMAT_VERSION,
        "kind": "bank.batch",
        "actor_kind": change.actor.kind,
        "actor_id": change.actor.id,
        "principal": change.principal,
        "reason": change.reason,
        "artifact_ref": req.artifact_ref.to_hex(),
        "event_key_prefix": req.event_key_prefix,
        "policy_set": req.policy_set,
        "entries": entries,
        "unbooked": req.unbooked,
    }))
}

fn entry_request_hash(entry: &JournalBankEntry) -> Result<String, LedgerError> {
    let value = match &entry.booking {
        JournalBankBooking::New { draft, .. } => json!({
            "kind": "new",
            "draft": serde_json::to_value(draft)
                .map_err(|e| LedgerError::Store(e.to_string()))?,
        }),
        JournalBankBooking::Existing { snapshot } => json!({
            "kind": "existing",
            "snapshot": snapshot,
        }),
    };
    Ok(sha256_hex(&canonical_json(&value)?))
}

fn snapshot_json(snapshot: &VoucherSnapshot) -> Value {
    json!({
        "id": snapshot.id().as_str(),
        "version": snapshot.version(),
        "content_hash": snapshot.content_hash().to_hex(),
    })
}

fn validate_negative_snapshots(
    tx: &Connection,
    snapshots: &[VoucherSnapshot],
) -> Result<(), LedgerError> {
    let mut seen = BTreeSet::new();
    for snapshot in snapshots {
        if !seen.insert(snapshot.id().as_str().to_string()) {
            return Err(LedgerError::InvalidChangeRequest(format!(
                "duplicate not_booked_by snapshot for voucher {}",
                snapshot.id()
            )));
        }
        let row = read_voucher_bank(tx, snapshot.id().as_str())?.ok_or_else(|| {
            LedgerError::StaleBankDecision(format!(
                "not_booked_by voucher {} does not exist",
                snapshot.id()
            ))
        })?;
        if row.registry.version != snapshot.version()
            || row.content_hash != snapshot.content_hash()
            || row.registry.state != "live"
        {
            return Err(LedgerError::StaleBankDecision(format!(
                "not_booked_by snapshot for voucher {} is version {} {}, but the live voucher is \
                 version {} {} ({})",
                snapshot.id(),
                snapshot.version(),
                snapshot.content_hash(),
                row.registry.version,
                row.content_hash,
                row.registry.state
            )));
        }
    }
    Ok(())
}

fn validate_existing_snapshot(
    tx: &Connection,
    snapshot: &VoucherSnapshot,
) -> Result<JournalBankVoucher, LedgerError> {
    let row = read_voucher_bank(tx, snapshot.id().as_str())?.ok_or_else(|| {
        LedgerError::StaleBankDecision(format!(
            "bank binding names missing voucher {}",
            snapshot.id()
        ))
    })?;
    if row.registry.version != snapshot.version() || row.content_hash != snapshot.content_hash() {
        return Err(LedgerError::StaleBankDecision(format!(
            "bank binding snapshot for voucher {} is version {} {}, but the voucher is version \
             {} {}",
            snapshot.id(),
            snapshot.version(),
            snapshot.content_hash(),
            row.registry.version,
            row.content_hash
        )));
    }
    Ok(row)
}

fn imported_bank_leg(body: &VoucherBodyV2) -> Option<AccountId> {
    if let Some(expansion) = body.vat_expansions().first() {
        return Some(expansion.contra_account().clone());
    }
    let (first, rest) = body.postings().split_first()?;
    rest.iter()
        .all(|p| p.side != first.side)
        .then(|| first.account.clone())
}

fn document_entry_ids(tx: &Connection, voucher_id: &str) -> Result<Vec<String>, LedgerError> {
    let Some(registry) = read_registry_opt(tx, voucher_id)? else {
        return Ok(vec![voucher_id.to_string()]);
    };
    let mut stmt =
        tx.prepare("SELECT id FROM voucher_registry WHERE document_id = ?1 ORDER BY id")?;
    let ids = stmt
        .query_map(params![registry.document_id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if ids.is_empty() {
        Ok(vec![voucher_id.to_string()])
    } else {
        Ok(ids)
    }
}

fn document_aliases(tx: &Connection, voucher_id: &str) -> Result<Vec<String>, LedgerError> {
    let ids = document_entry_ids(tx, voucher_id)?;
    let mut out = Vec::new();
    for id in ids {
        let mut stmt =
            tx.prepare("SELECT natural_key FROM idempotency WHERE id = ?1 ORDER BY natural_key")?;
        let keys = stmt
            .query_map(params![id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        out.extend(keys);
    }
    out.sort();
    out.dedup();
    Ok(out)
}

fn primary_alias_for_voucher(
    tx: &Connection,
    voucher_id: &str,
) -> Result<Option<String>, LedgerError> {
    Ok(document_aliases(tx, voucher_id)?.into_iter().next())
}

fn import_created_key(tx: &Connection, voucher_id: &str) -> Result<Option<String>, LedgerError> {
    for id in document_entry_ids(tx, voucher_id)? {
        let raw: Option<Vec<u8>> = tx
            .query_row(
                "SELECT payload FROM changeset_op WHERE id = ?1 AND kind = 'voucher.create' LIMIT 1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(bytes) = raw else {
            continue;
        };
        let payload: Value = serde_json::from_slice(&bytes)
            .map_err(|e| LedgerError::Store(format!("create payload is not JSON: {e}")))?;
        if payload.get("producer").and_then(Value::as_str) != Some("bank-import") {
            continue;
        }
        if let Some(key) = payload
            .get("natural_keys")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_str)
        {
            return Ok(Some(key.to_string()));
        }
    }
    Ok(None)
}

fn imported_bank_account(
    tx: &Connection,
    req: &JournalBankBatchRequest<'_>,
    content: &ContentRow,
    body: &VoucherBodyV2,
) -> Result<Option<AccountId>, LedgerError> {
    if let Some(key) = primary_alias_for_voucher(tx, &content.id)? {
        if let Some(fact) = read_fact_opt(tx, &key)? {
            let account = AccountId::new(&fact.account)?;
            return Ok(req.balance_sheet.contains(&account).then_some(account));
        }
    }
    Ok(imported_bank_leg(body).filter(|a| req.balance_sheet.contains(a)))
}

fn document_has_split_or_merge(tx: &Connection, document_id: &str) -> Result<bool, LedgerError> {
    let mut stmt = tx.prepare("SELECT id FROM voucher_registry WHERE document_id = ?1")?;
    let ids = stmt
        .query_map(params![document_id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for id in ids {
        let raw: Option<Vec<u8>> = tx
            .query_row(
                "SELECT payload FROM changeset_op WHERE id = ?1 AND kind = 'voucher.create' LIMIT 1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(bytes) = raw else {
            continue;
        };
        let payload: Value = serde_json::from_slice(&bytes)
            .map_err(|e| LedgerError::Store(format!("create payload is not JSON: {e}")))?;
        if matches!(
            payload.get("create_kind").and_then(Value::as_str),
            Some("split") | Some("merge")
        ) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn active_links_by_voucher(
    conn: &Connection,
) -> Result<BTreeMap<String, Vec<BankLinkRow>>, LedgerError> {
    let mut map: BTreeMap<String, Vec<BankLinkRow>> = BTreeMap::new();
    for link in list_links(conn)? {
        if let Some(id) = &link.voucher_id {
            map.entry(id.clone()).or_default().push(link);
        }
    }
    Ok(map)
}

fn signed_amount_for(side: Side, amount: &Money) -> rust_decimal::Decimal {
    match side {
        Side::Debit => amount.amount(),
        Side::Credit => -amount.amount(),
    }
}

fn fact_signed_decimal(fact: &FactRow) -> Result<rust_decimal::Decimal, LedgerError> {
    fact.signed_amount
        .parse::<rust_decimal::Decimal>()
        .map_err(|_| {
            LedgerError::Store(format!(
                "bank fact {:?} has invalid signed amount {:?}",
                fact.event_key, fact.signed_amount
            ))
        })
}

fn fact_leg_signature(fact: &FactRow) -> Result<(String, String, String, String), LedgerError> {
    let signed = fact_signed_decimal(fact)?;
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

fn used_legs_for(
    conn: &Connection,
    voucher_id: &str,
    account: &AccountId,
    side: Side,
    amount: &Money,
) -> Result<usize, LedgerError> {
    let mut used = 0;
    let wanted = signed_amount_for(side, amount);
    for link in list_links(conn)? {
        if link.voucher_id.as_deref() != Some(voucher_id) {
            continue;
        }
        let Some(fact) = read_fact_opt(conn, &link.event_key)? else {
            continue;
        };
        if fact.account == account.as_str()
            && fact.currency == amount.currency().as_str()
            && fact_signed_decimal(&fact)? == wanted
        {
            used += 1;
        }
    }
    Ok(used)
}

fn validate_body_owner_legs(
    tx: &Connection,
    voucher_id: &str,
    body: &VoucherBodyV2,
    entry: &JournalBankEntry,
) -> Result<(), LedgerError> {
    let available = entry.leg_matches(body);
    let used = used_legs_for(
        tx,
        voucher_id,
        &entry.bank_account,
        entry.bank_side,
        &entry.amount,
    )?;
    if available == 0 || used + 1 > available {
        return Err(LedgerError::BankLinkConflict(format!(
            "voucher {voucher_id} has {available} matching leg(s) for bank event {:?} and {used} \
             already used; two equal events need distinct matching legs",
            entry.event_key
        )));
    }
    Ok(())
}

fn validate_new_owner_legs(
    tx: &Connection,
    voucher_id: &str,
    entry: &JournalBankEntry,
) -> Result<(), LedgerError> {
    let view = read_voucher_bank(tx, voucher_id)?.ok_or_else(|| {
        LedgerError::StaleBankDecision(format!("bank owner voucher {voucher_id} does not exist"))
    })?;
    if view.registry.state != "live" {
        return Err(LedgerError::BankLinkConflict(format!(
            "voucher {voucher_id} is {}; only a live voucher can own bank event {:?}",
            view.registry.state, entry.event_key
        )));
    }
    let body = read_v2_body(&view.content)?;
    validate_body_owner_legs(tx, voucher_id, &body, entry)
}

fn validate_link_gate(
    tx: &Connection,
    entry: &JournalBankEntry,
    owner_posting_date: Option<Date>,
) -> Result<Option<(LedgerError, String)>, LedgerError> {
    for date in std::iter::once(entry.booking_date).chain(owner_posting_date) {
        let gate = PeriodGate {
            posting_date: date,
            authority: None,
            corrects_vat_period: None,
        };
        if let Some(refusal) = posting_gate_refusal(tx, &gate)? {
            return Ok(Some(refusal));
        }
    }
    Ok(None)
}

fn entry_bank_leg_body(
    _entry: &JournalBankEntry,
    draft: &VoucherDraft,
) -> Result<VoucherBodyV2, LedgerError> {
    let id = VoucherId::legacy(1).map_err(LedgerError::from)?;
    Ok(VoucherBodyV2::from_draft(
        draft,
        id,
        "bank-check".to_string(),
    )?)
}

fn bank_dates_near_entry(entry: &JournalBankEntry, body: &VoucherBodyV2) -> bool {
    let bank_dates: Vec<Date> = std::iter::once(entry.booking_date)
        .chain(entry.value_date)
        .collect();
    [body.posting_date(), body.document_date()]
        .into_iter()
        .any(|date| {
            bank_dates.iter().any(|bank_date| {
                date.inner()
                    .since(bank_date.inner())
                    .is_ok_and(|span| span.get_days().abs() <= DATE_TOLERANCE_DAYS)
            })
        })
}

fn check_import_candidates(
    tx: &Connection,
    req: &JournalBankBatchRequest<'_>,
    entry: &JournalBankEntry,
    not_booked: &[VoucherSnapshot],
) -> Result<Vec<JournalBankConflictItem>, LedgerError> {
    let facts = entry;
    let mut imported_accounts: BTreeMap<AccountId, String> = BTreeMap::new();
    type BankCandidate = (
        JournalBankVoucher,
        VoucherBodyV2,
        Option<AccountId>,
        bool,
        Vec<String>,
    );
    let mut candidates: Vec<BankCandidate> = Vec::new();
    let mut stmt = tx.prepare(
        "SELECT id, state, version, content_seq, document_id, slot_id,
                created_cs, created_idx, last_cs, origin_cs, producer
         FROM voucher_registry WHERE state != 'reversal' ORDER BY created_cs, created_idx, id",
    )?;
    let registries = stmt
        .query_map([], |r| {
            Ok(RegistryRow {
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
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for registry in registries {
        let content = read_content_opt(tx, registry.content_seq)?.ok_or_else(|| {
            LedgerError::Store(format!(
                "registry {} points at missing content {}",
                registry.id, registry.content_seq
            ))
        })?;
        let body = read_v2_body(&content)?;
        let aliases = document_aliases(tx, &registry.id)?;
        let from_import = import_created_key(tx, &registry.id)?.is_some();
        let imported_account = if from_import {
            let Some(account) = imported_bank_account(tx, req, &content, &body)? else {
                continue;
            };
            imported_accounts.insert(account.clone(), registry.id.clone());
            Some(account)
        } else {
            None
        };
        let voucher = JournalBankVoucher::from_rows(registry, content);
        candidates.push((voucher, body, imported_account, from_import, aliases));
    }

    let mut conflicts = Vec::new();
    for (voucher, body, imported_account, from_import, aliases) in candidates {
        let suppressed = not_booked.iter().any(|s| s.id().as_str() == voucher.id);
        if suppressed {
            continue;
        }
        if voucher.registry.state != "live" {
            continue;
        }
        if let Some(account) = &imported_account {
            if account == &facts.bank_account {
                continue;
            }
            if facts.leg_matches(&body) == 0 || !bank_dates_near_entry(facts, &body) {
                continue;
            }
            let id = voucher.id.clone();
            conflicts.push(JournalBankConflictItem {
                code: BankEventConflictCode::BankEntryPossiblyBooked,
                voucher: Some(voucher),
                evidence: Some(JournalBankEvidence::AccountAmountDate),
                message: format!(
                    "bank transaction {:?} may already be booked by voucher {id}, which the bank \
                     import sealed from the statement of account {account}, dated within \
                     {DATE_TOLERANCE_DAYS} days",
                    facts.event_key
                ),
            });
            continue;
        }
        if from_import {
            continue;
        }
        let content_natural_key = aliases
            .iter()
            .find(|key| bank_ref_named_in(&facts.bank_ref, key))
            .cloned()
            .unwrap_or_default();
        let body_text = body.description();
        let named =
            !content_natural_key.is_empty() || bank_ref_named_in(&facts.bank_ref, body_text);
        let matching = facts.leg_matches(&body);
        let used = used_legs_for(
            tx,
            &voucher.id,
            &facts.bank_account,
            facts.bank_side,
            &facts.amount,
        )?;
        let available_match = matching > used && bank_dates_near_entry(facts, &body);
        if !named && !available_match {
            continue;
        }
        let (evidence, why) = if named {
            (
                JournalBankEvidence::BankReference,
                format!(
                    "its natural key {content_natural_key:?} or its description names bank \
                     reference {:?}",
                    facts.bank_ref
                ),
            )
        } else {
            (
                JournalBankEvidence::AccountAmountDate,
                format!(
                    "it posts {} on account {} dated within {DATE_TOLERANCE_DAYS} days of the \
                     bank dates",
                    facts.amount.amount_str(),
                    facts.bank_account
                ),
            )
        };
        let id = voucher.id.clone();
        conflicts.push(JournalBankConflictItem {
            code: BankEventConflictCode::BankEntryPossiblyBooked,
            voucher: Some(voucher),
            evidence: Some(evidence),
            message: format!(
                "bank transaction {:?} may already be booked by voucher {id}: {why}",
                facts.event_key
            ),
        });
    }

    let _ = imported_accounts;
    Ok(conflicts)
}

fn bank_ref_named_in(reference: &str, text: &str) -> bool {
    if reference.is_empty() {
        return false;
    }
    text.match_indices(reference).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + reference.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

fn imported_account_contras_tx(
    tx: &Connection,
    req: &JournalBankBatchRequest<'_>,
    entry: &JournalBankEntry,
    draft: &VoucherDraft,
    not_imported: &[AccountId],
) -> Result<Vec<(JournalBankVoucher, String)>, LedgerError> {
    let mut imported_accounts: BTreeMap<AccountId, String> = BTreeMap::new();
    let mut stmt = tx.prepare(
        "SELECT id, state, version, content_seq, document_id, slot_id,
                created_cs, created_idx, last_cs, origin_cs, producer
         FROM voucher_registry WHERE state != 'reversal' ORDER BY created_cs, created_idx, id",
    )?;
    let registries = stmt
        .query_map([], |r| {
            Ok(RegistryRow {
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
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for registry in registries {
        let content = read_content_opt(tx, registry.content_seq)?.ok_or_else(|| {
            LedgerError::Store(format!(
                "registry {} points at missing content {}",
                registry.id, registry.content_seq
            ))
        })?;
        let is_import = import_created_key(tx, &registry.id)?
            .is_some_and(|key| key.starts_with(req.event_key_prefix));
        if !is_import {
            continue;
        }
        let body = read_v2_body(&content)?;
        if let Some(account) = imported_bank_account(tx, req, &content, &body)? {
            imported_accounts.insert(account, registry.id);
        }
    }
    let mut seen = Vec::new();
    let mut conflicts = Vec::new();
    for posting in draft.postings() {
        let account = &posting.account;
        if account == &entry.bank_account
            || seen.contains(account)
            || not_imported.contains(account)
        {
            continue;
        }
        let Some(owner_id) = imported_accounts.get(account) else {
            continue;
        };
        seen.push(account.clone());
        if let Some(voucher) = read_voucher_bank(tx, owner_id)? {
            conflicts.push((
                voucher,
                format!(
                    "bank transaction {:?} posts its contra leg to account {account}, which is a \
                     bank account whose own statements are imported",
                    entry.event_key
                ),
            ));
        }
    }
    Ok(conflicts)
}

fn insert_fact(tx: &Connection, fact: &FactRow) -> Result<(), LedgerError> {
    tx.execute(
        "INSERT INTO bank_event(event_key, statement_identity, bank_ref, source_fingerprint,
            account, booking_date, value_date, signed_amount, currency, projection_hash,
            resolution, created_cs, created_idx)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            fact.event_key,
            fact.statement_identity,
            fact.bank_ref,
            fact.source_fingerprint,
            fact.account,
            fact.booking_date,
            fact.value_date,
            fact.signed_amount,
            fact.currency,
            fact.projection_hash,
            fact.resolution,
            fact.created_cs as i64,
            fact.created_idx as i64,
        ],
    )?;
    Ok(())
}

fn upsert_link(tx: &Connection, link: &BankLinkRow) -> Result<(), LedgerError> {
    tx.execute(
        "INSERT INTO bank_link(event_key, voucher_id, origin_cs) VALUES(?1, ?2, ?3)
         ON CONFLICT(event_key) DO UPDATE SET voucher_id = excluded.voucher_id,
                                              origin_cs = excluded.origin_cs",
        params![link.event_key, link.voucher_id, link.origin_cs as i64],
    )?;
    Ok(())
}

fn insert_observation(tx: &Connection, obs: &BankObservationRow) -> Result<(), LedgerError> {
    tx.execute(
        "INSERT INTO bank_observation(event_key, artifact_ref, origin, observed_at, cs)
         VALUES(?1, ?2, ?3, ?4, ?5)",
        params![
            obs.event_key,
            obs.artifact_ref,
            obs.origin,
            obs.observed_at,
            obs.cs as i64,
        ],
    )?;
    Ok(())
}

fn insert_alias(
    tx: &Connection,
    key: &str,
    id: &str,
    original_request_hash: &str,
) -> Result<(), LedgerError> {
    tx.execute(
        "INSERT INTO idempotency(natural_key, id, original_request_hash) VALUES(?1, ?2, ?3)",
        params![key, id, original_request_hash],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn record_ops_and_changeset(
    tx: &Connection,
    _store_path: &Path,
    meta: &VoucherChangeMeta,
    intent_digest: &str,
    cs_seq: u64,
    prev_cs_hash: &Hash,
    ops: &[PendingOp],
    crash_offset: u8,
) -> Result<Hash, LedgerError> {
    let mut digests = Vec::with_capacity(ops.len());
    for (idx, op) in ops.iter().enumerate() {
        let payload_bytes = canonical_json(&op.payload)?;
        let digest = op_digest(op.kind, op.id.as_deref(), &payload_bytes);
        insert_op_row(
            tx,
            cs_seq,
            idx as u64,
            op.kind,
            op.id.as_deref(),
            &payload_bytes,
        )?;
        digests.push(digest);
    }
    let time = Instant::now().to_string();
    let (rej_seq, rej_hash) = rejection_head(tx)?;
    let (period_seq, period_hash) = log_head(tx, "period_transition")?;
    let (year_seq, year_hash) = log_head(tx, "fiscal_year_transition")?;
    let (attr_seq, attr_hash) = log_head(tx, "adjustment_attribution")?;
    let header_value = json!({
        "format_version": FORMAT_VERSION,
        "kind": "voucher_change",
        "request_id": meta.request_id,
        "request_digest": intent_digest,
        "actor_kind": meta.actor.kind,
        "actor_id": meta.actor.id,
        "principal": meta.principal,
        "reason": meta.reason,
        "time": time,
        "software": crate::SOFTWARE_VERSION,
        "rejection_head": {"seq": rej_seq, "hash": rej_hash.to_hex()},
        "period_head": {"seq": period_seq, "hash": period_hash.to_hex()},
        "year_head": {"seq": year_seq, "hash": year_hash.to_hex()},
        "attribution_head": {"seq": attr_seq, "hash": attr_hash.to_hex()},
    });
    let header_bytes = canonical_json(&header_value)?;
    let cs_hash = changeset_hash(prev_cs_hash, cs_seq, &header_bytes, &digests);
    insert_changeset_row(
        tx,
        cs_seq,
        &meta.request_id,
        &header_bytes,
        prev_cs_hash,
        &cs_hash,
    )?;
    let _ = crash_offset;
    Ok(cs_hash)
}

fn refuse_bank_with_rejection(
    tx: Transaction<'_>,
    store_path: &Path,
    meta: &VoucherChangeMeta,
    intent_digest: &str,
    rejection: Reject,
) -> Result<(), LedgerError> {
    record_rejection_in_tx(&tx, meta, intent_digest, &rejection)?;
    crash_at(41)?;
    let pending = pending_checkpoint_from_conn(&tx)?;
    publish_checkpoint(&tx, store_path, &pending)?;
    crash_at(42)?;
    tx.commit()?;
    crash_at(43)?;
    promote_checkpoint(store_path)?;
    crash_at(44)?;
    Err(rejection.error)
}

fn bank_reject(error: LedgerError, target: String) -> Reject {
    Reject { error, target }
}

fn resolve_store_path(store: &SqliteFiscalStore) -> Result<PathBuf, LedgerError> {
    store.require_journal_path()
}

pub(crate) fn apply_bank_batch(
    store: &SqliteFiscalStore,
    req: &JournalBankBatchRequest<'_>,
) -> Result<JournalBankBatchOutcome, LedgerError> {
    let meta = req.change;
    validate_meta(meta)?;
    let mut seen_keys = BTreeSet::new();
    for entry in &req.entries {
        validate_natural_key(&entry.event_key)?;
        if !seen_keys.insert(entry.event_key.clone()) {
            return Err(LedgerError::InvalidChangeRequest(format!(
                "duplicate bank event key {:?} in one batch",
                entry.event_key
            )));
        }
        if entry.source_fingerprint.trim().is_empty() {
            return Err(LedgerError::InvalidChangeRequest(format!(
                "bank event {:?} has a blank source fingerprint",
                entry.event_key
            )));
        }
        if entry.bank_ref.trim().is_empty() {
            return Err(LedgerError::InvalidChangeRequest(format!(
                "bank event {:?} has a blank bank reference",
                entry.event_key
            )));
        }
        if let JournalBankBooking::New { draft, .. } = &entry.booking {
            if draft.attachment_ref() != Some(req.artifact_ref) {
                return Err(LedgerError::Model(
                    aggountant_model::ModelError::InvalidVoucherBody(format!(
                        "bank event {:?} must carry the batch statement {} as its attachment",
                        entry.event_key,
                        req.artifact_ref.to_hex()
                    )),
                ));
            }
        }
    }
    let intent_value = batch_intent_value(req)?;
    let intent_digest = sha256_hex(&canonical_json(&intent_value)?);
    let store_path = resolve_store_path(store)?;
    let _file_lock = JournalLock::acquire(&store_path)?;
    let mut guard = store.conn.lock().unwrap();
    recover_checkpoint(&guard, &store_path)?;
    let mut tx = guard.transaction_with_behavior(TransactionBehavior::Immediate)?;

    if let Some(existing) = read_changeset_by_request_id(&tx, &meta.request_id)? {
        let stored = header_request_digest(&existing.header)?;
        if stored == intent_digest {
            let outcome = replay_batch_changeset(&tx, &existing, req, true)?;
            tx.commit()?;
            return Ok(outcome);
        }
        let error = LedgerError::IdempotencyKeyReuse(format!(
            "request_id {:?} was already recorded for a different intent; use a fresh \
             request_id",
            meta.request_id
        ));
        if !req.write {
            tx.commit()?;
            return Err(error);
        }
        let rejection = Reject {
            error,
            target: format!("fiscal:changeset:{}", meta.request_id),
        };
        record_rejection_in_tx(&tx, meta, &intent_digest, &rejection)?;
        crash_at(41)?;
        let pending = pending_checkpoint_from_conn(&tx)?;
        publish_checkpoint(&tx, &store_path, &pending)?;
        crash_at(42)?;
        tx.commit()?;
        crash_at(43)?;
        promote_checkpoint(&store_path)?;
        crash_at(44)?;
        return Err(rejection.error);
    }

    let (prev_cs_seq, prev_cs_hash) = changeset_head(&tx)?;
    let cs_seq = prev_cs_seq + 1;
    let mut savepoint = tx.savepoint()?;
    let mut ops: Vec<PendingOp> = Vec::new();
    let mut resolutions: Vec<JournalBankResolution> = Vec::new();
    let mut request_hashes: Vec<String> = Vec::new();
    let mut any_conflict = false;
    let mut refusal: Option<Reject> = None;

    for entry in &req.entries {
        let entry_hash = entry_request_hash(entry)?;
        request_hashes.push(entry_hash);
        if refusal.is_some() {
            resolutions.push(JournalBankResolution::Conflict {
                code: BankEventConflictCode::SourceIdentityUnknown,
                voucher: None,
                message: "batch refused".into(),
            });
            continue;
        }
        let result =
            resolve_entry_in_batch(&savepoint, req, entry, cs_seq, &intent_digest, &mut ops);
        match result {
            Ok(EntryResolution::Committed(res)) => resolutions.push(res),
            Ok(EntryResolution::Conflict {
                code,
                voucher,
                message,
            }) => {
                any_conflict = true;
                resolutions.push(JournalBankResolution::Conflict {
                    code,
                    voucher,
                    message,
                });
            }
            Ok(EntryResolution::Conflicts(conflicts)) => {
                any_conflict = true;
                resolutions.push(JournalBankResolution::Conflicts(conflicts));
            }
            Err(BatchEntryError::Domain(reject)) => {
                refusal = Some(reject);
                resolutions.push(JournalBankResolution::Conflict {
                    code: BankEventConflictCode::SourceIdentityUnknown,
                    voucher: None,
                    message: "batch refused".into(),
                });
            }
            Err(BatchEntryError::Storage(error)) => {
                savepoint.rollback()?;
                return Err(error);
            }
        }
    }

    let mut unbooked_conflicts = Vec::new();
    for key in &req.unbooked {
        let fact = read_fact_opt(&savepoint, key)?;
        let link = read_link_opt(&savepoint, key)?;
        if fact.is_some() && link.as_ref().is_some_and(|l| l.voucher_id.is_none()) {
            continue;
        }
        let alias_id: Option<String> = savepoint
            .query_row(
                "SELECT id FROM idempotency WHERE natural_key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        if fact.is_none() && alias_id.is_none() {
            continue;
        }
        let voucher_id = link.and_then(|l| l.voucher_id).or(alias_id);
        let voucher = match voucher_id {
            Some(id) => read_voucher_bank(&savepoint, &id)?,
            None => None,
        };
        let request_hash = voucher
            .as_ref()
            .map(|v| v.content.request_hash.clone())
            .unwrap_or_else(|| intent_digest.clone());
        let message = match &voucher {
            Some(v) => format!(
                "the statement lists bank transaction {key:?} as not booked, but voucher {} \
                 booked it; the bank has changed its status",
                v.id
            ),
            None => format!(
                "the statement lists bank transaction {key:?} as not booked, but the books \
                 recorded it as booked; the bank has changed its status"
            ),
        };
        any_conflict = true;
        unbooked_conflicts.push(JournalBankUnbookedConflict {
            event_key: key.clone(),
            voucher,
            request_hash,
            message,
        });
    }

    if let Some(reject) = refusal {
        savepoint.rollback()?;
        drop(savepoint);
        if !req.write {
            return Err(reject.error);
        }
        match refuse_bank_with_rejection(tx, &store_path, meta, &intent_digest, reject) {
            Ok(()) => unreachable!("refuse_bank_with_rejection always returns Err"),
            Err(error) => return Err(error),
        }
    }

    let committed = req.write && !any_conflict;
    if replayed_or_preview_has_no_changes(&ops) || !committed {
        savepoint.rollback()?;
        drop(savepoint);
        let outcome = JournalBankBatchOutcome {
            entries: resolutions,
            unbooked_conflicts,
            committed: req.write && !any_conflict,
            replayed: false,
            backfilled: 0,
            request_hashes,
        };
        tx.commit()?;
        return Ok(outcome);
    }

    let cs_hash = record_ops_and_changeset(
        &savepoint,
        &store_path,
        meta,
        &intent_digest,
        cs_seq,
        &prev_cs_hash,
        &ops,
        1,
    )?;
    // Apply the bank state rows now that conflicts are ruled out.
    savepoint.commit()?;
    crash_at(31)?;
    let pending = pending_checkpoint_from_conn(&tx)?;
    publish_checkpoint(&tx, &store_path, &pending)?;
    crash_at(32)?;
    tx.commit()?;
    crash_at(33)?;
    promote_checkpoint(&store_path)?;
    crash_at(34)?;
    let _ = cs_hash;
    Ok(JournalBankBatchOutcome {
        entries: resolutions,
        unbooked_conflicts,
        committed: true,
        replayed: false,
        backfilled: 0,
        request_hashes,
    })
}

fn replayed_or_preview_has_no_changes(ops: &[PendingOp]) -> bool {
    ops.is_empty()
}

enum EntryResolution {
    Committed(JournalBankResolution),
    Conflict {
        code: BankEventConflictCode,
        voucher: Option<JournalBankVoucher>,
        message: String,
    },
    Conflicts(Vec<JournalBankConflictItem>),
}

enum BatchEntryError {
    Domain(Reject),
    Storage(LedgerError),
}

impl From<LedgerError> for BatchEntryError {
    fn from(error: LedgerError) -> Self {
        if is_storage_failure(&error) {
            BatchEntryError::Storage(error)
        } else {
            BatchEntryError::Domain(bank_reject(error, "fiscal:bank_batch".to_string()))
        }
    }
}

impl From<rusqlite::Error> for BatchEntryError {
    fn from(error: rusqlite::Error) -> Self {
        LedgerError::from(error).into()
    }
}

fn resolve_entry_in_batch(
    tx: &Connection,
    req: &JournalBankBatchRequest<'_>,
    entry: &JournalBankEntry,
    cs_seq: u64,
    intent_digest: &str,
    ops: &mut Vec<PendingOp>,
) -> Result<EntryResolution, BatchEntryError> {
    let key = &entry.event_key;
    let existing_fact = read_fact_opt(tx, key)?;
    let existing_link = read_link_opt(tx, key)?;
    let observation_exists = read_observation_opt(tx, key, &req.artifact_ref.to_hex())?.is_some();

    if let Some(fact) = &existing_fact {
        if fact.source_fingerprint != entry.source_fingerprint {
            let voucher = match existing_link.as_ref().and_then(|l| l.voucher_id.as_deref()) {
                Some(id) => read_voucher_bank(tx, id)?,
                None => None,
            };
            return Ok(EntryResolution::Conflict {
                code: BankEventConflictCode::SourceFactsChanged,
                voucher,
                message: format!(
                    "bank transaction {key:?} was recorded with different bank facts; the bank \
                     has changed the transaction"
                ),
            });
        }
        let link = existing_link.ok_or_else(|| {
            LedgerError::HashChainBroken(format!("bank event {key:?} has no bank_link row"))
        })?;
        if let Some(owner_id) = &link.voucher_id {
            let owner = read_voucher_bank(tx, owner_id)?.ok_or_else(|| {
                LedgerError::HashChainBroken(format!(
                    "bank_link {key:?} points at missing voucher {owner_id}"
                ))
            })?;
            if owner.registry.state != "live" {
                return Ok(EntryResolution::Conflict {
                    code: BankEventConflictCode::SourceIdentityUnknown,
                    voucher: Some(owner.clone()),
                    message: format!(
                        "bank event {key:?} points at {} voucher {owner_id}",
                        owner.registry.state
                    ),
                });
            }
            match &entry.booking {
                JournalBankBooking::Existing { snapshot } => {
                    if snapshot.id().as_str() != owner.id {
                        return Ok(EntryResolution::Conflict {
                            code: BankEventConflictCode::BankVoucherMismatch,
                            voucher: Some(owner.clone()),
                            message: format!(
                                "bank event {key:?} is already bound to voucher {}, not {}",
                                owner.id,
                                snapshot.id()
                            ),
                        });
                    }
                    if !observation_exists {
                        let obs = BankObservationRow {
                            event_key: key.clone(),
                            artifact_ref: req.artifact_ref.to_hex(),
                            origin: "import".into(),
                            observed_at: req.observed_at.clone(),
                            cs: cs_seq,
                        };
                        insert_observation(tx, &obs)?;
                        ops.push(record_op(
                            key,
                            cs_seq,
                            fact,
                            Some(fact.clone()),
                            Some(link.clone()),
                            Some(link.clone()),
                            Some(obs.clone()),
                            None,
                            "duplicate_observation",
                            Some(&owner),
                        )?);
                    }
                    return Ok(EntryResolution::Committed(
                        JournalBankResolution::Duplicate(owner),
                    ));
                }
                JournalBankBooking::New { draft, .. } => {
                    let projection = crate::bank_event::projection_hash(draft)?;
                    if projection != fact.projection_hash {
                        return Ok(EntryResolution::Conflict {
                            code: BankEventConflictCode::PostingProjectionChanged,
                            voucher: Some(owner.clone()),
                            message: format!(
                                "bank transaction {key:?} is already booked as voucher {} with a \
                                 different booking",
                                owner.id
                            ),
                        });
                    }
                    if !observation_exists {
                        let obs = BankObservationRow {
                            event_key: key.clone(),
                            artifact_ref: req.artifact_ref.to_hex(),
                            origin: "import".into(),
                            observed_at: req.observed_at.clone(),
                            cs: cs_seq,
                        };
                        insert_observation(tx, &obs)?;
                        ops.push(record_op(
                            key,
                            cs_seq,
                            fact,
                            Some(fact.clone()),
                            Some(link.clone()),
                            Some(link.clone()),
                            Some(obs.clone()),
                            None,
                            "duplicate_observation",
                            Some(&owner),
                        )?);
                    }
                    return Ok(EntryResolution::Committed(
                        JournalBankResolution::Duplicate(owner),
                    ));
                }
            }
        }
        // Dismissed event: never auto-rebind by import; report the dismissal.
        if !observation_exists {
            let obs = BankObservationRow {
                event_key: key.clone(),
                artifact_ref: req.artifact_ref.to_hex(),
                origin: "import".into(),
                observed_at: req.observed_at.clone(),
                cs: cs_seq,
            };
            insert_observation(tx, &obs)?;
            ops.push(record_op(
                key,
                cs_seq,
                fact,
                Some(fact.clone()),
                Some(link.clone()),
                Some(link.clone()),
                Some(obs.clone()),
                None,
                "dismissed",
                None,
            )?);
        }
        return Ok(EntryResolution::Committed(JournalBankResolution::Dismissed));
    }

    // No fact yet. A voucher already holds the natural key without a fact:
    // its source identity is unknown and it must never be booked again.
    let alias_id: Option<String> = tx
        .query_row(
            "SELECT id FROM idempotency WHERE natural_key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = alias_id {
        let voucher = read_voucher_bank(tx, &id)?;
        return Ok(EntryResolution::Conflict {
            code: BankEventConflictCode::SourceIdentityUnknown,
            voucher,
            message: format!(
                "voucher {id} holds bank event key {key:?} but has no recorded bank facts"
            ),
        });
    }

    match &entry.booking {
        JournalBankBooking::Existing { snapshot } => {
            let owner = validate_existing_snapshot(tx, snapshot)?;
            if owner.registry.state != "live" {
                return Err(BatchEntryError::Domain(bank_reject(
                    LedgerError::BankLinkConflict(format!(
                        "voucher {} is {}; only a live voucher can bind bank event {key:?}",
                        owner.id, owner.registry.state
                    )),
                    format!("fiscal:voucher:{}", owner.id),
                )));
            }
            if let Some(import_key) = import_created_key(tx, &owner.id)? {
                if import_key != *key {
                    return Ok(EntryResolution::Conflict {
                        code: BankEventConflictCode::BankVoucherMismatch,
                        voucher: Some(owner.clone()),
                        message: format!(
                            "voucher {} was sealed by the bank import for another transaction",
                            owner.id
                        ),
                    });
                }
            }
            let body = read_v2_body(&owner.content)?;
            if entry.leg_matches(&body) == 0 {
                return Ok(EntryResolution::Conflict {
                    code: BankEventConflictCode::BankVoucherMismatch,
                    voucher: Some(owner.clone()),
                    message: format!(
                        "voucher {} does not post a matching leg for bank event {key:?}",
                        owner.id
                    ),
                });
            }
            validate_new_owner_legs(tx, &owner.id, entry)?;
            if let Some((error, target)) = validate_link_gate(tx, entry, Some(body.posting_date()))?
            {
                return Err(BatchEntryError::Domain(bank_reject(error, target)));
            }
            let projection = crate::bank_event::projection_hash(&body.draft())?;
            let fact = entry.fact_for("existing_voucher", cs_seq, ops.len() as u64, &projection);
            insert_fact(tx, &fact)?;
            let link = BankLinkRow {
                event_key: key.clone(),
                voucher_id: Some(owner.id.clone()),
                origin_cs: cs_seq,
            };
            upsert_link(tx, &link)?;
            let obs = BankObservationRow {
                event_key: key.clone(),
                artifact_ref: req.artifact_ref.to_hex(),
                origin: "import".into(),
                observed_at: req.observed_at.clone(),
                cs: cs_seq,
            };
            insert_observation(tx, &obs)?;
            insert_alias(tx, key, &owner.id, intent_digest)?;
            ops.push(record_op(
                key,
                cs_seq,
                &fact,
                None,
                None,
                Some(link.clone()),
                Some(obs.clone()),
                Some((key.clone(), owner.id.clone(), intent_digest.to_string())),
                "existing_voucher",
                Some(&owner),
            )?);
            Ok(EntryResolution::Committed(JournalBankResolution::Bound(
                owner,
            )))
        }
        JournalBankBooking::New {
            draft,
            not_booked_snapshots,
            not_imported_accounts,
        } => {
            validate_negative_snapshots(tx, not_booked_snapshots)?;
            (req.validate)(draft, req.chart_version)?;
            let pending_draft = draft.clone();
            let body_check = entry_bank_leg_body(entry, &pending_draft)?;
            if entry.leg_matches(&body_check) == 0 {
                return Err(BatchEntryError::Domain(bank_reject(
                    LedgerError::InvalidChangeRequest(format!(
                        "new bank voucher for {key:?} has no matching bank leg"
                    )),
                    "fiscal:bank_batch".to_string(),
                )));
            }
            let gate = PeriodGate {
                posting_date: draft.posting_date(),
                authority: None,
                corrects_vat_period: draft.corrects_vat_period(),
            };
            if let Some((error, target)) = posting_gate_refusal(tx, &gate)? {
                return Err(BatchEntryError::Domain(bank_reject(error, target)));
            }
            if let Some((error, target)) =
                validate_link_gate(tx, entry, Some(draft.posting_date()))?
            {
                return Err(BatchEntryError::Domain(bank_reject(error, target)));
            }
            let mut entry_conflicts =
                check_import_candidates(tx, req, entry, not_booked_snapshots)?;
            for (voucher, message) in
                imported_account_contras_tx(tx, req, entry, draft, not_imported_accounts)?
            {
                entry_conflicts.push(JournalBankConflictItem {
                    code: BankEventConflictCode::ContraIsImportedBankAccount,
                    voucher: Some(voucher),
                    evidence: None,
                    message,
                });
            }
            if !entry_conflicts.is_empty() {
                return Ok(EntryResolution::Conflicts(entry_conflicts));
            }
            let policy = policy_set_from_id(req.policy_set);
            let validate_adapter =
                |draft: &VoucherDraft, _policy: &str, chart: &str| (req.validate)(draft, chart);
            let mut builder = OpBuilder::new(
                tx,
                cs_seq,
                intent_digest,
                &validate_adapter,
                &req.change.actor.id,
            );
            builder.ops = std::mem::take(ops);
            let spec = CreateSpec {
                change: req.change,
                draft,
                policy_set: &policy,
                chart_version: req.chart_version,
                producer: "bank-import",
                source_fingerprint: Some(&entry.source_fingerprint),
                new_slot: true,
                slot_id: None,
                document_id: None,
                logical_origin_cs: None,
                natural_keys: std::slice::from_ref(&entry.event_key),
                create_kind: "new",
                replaces: &[],
                closing_authority: None,
                evidence_from_entries: &[],
                extra_evidence: &[],
                retiring_ids: &BTreeSet::new(),
            };
            let created = builder.create_entry(&spec).map_err(|r| {
                if is_storage_failure(&r.error) {
                    BatchEntryError::Storage(r.error)
                } else {
                    BatchEntryError::Domain(r)
                }
            })?;
            builder
                .reserve_slot_number(
                    created.slot_id.as_str(),
                    created.entry_id.as_str(),
                    None,
                    "new_posting",
                )
                .map_err(|r| {
                    if is_storage_failure(&r.error) {
                        BatchEntryError::Storage(r.error)
                    } else {
                        BatchEntryError::Domain(r)
                    }
                })?;
            *ops = builder.ops;
            let owner_id = created.entry_id.as_str().to_string();
            let payload = ops
                .iter()
                .find(|op| {
                    op.kind == "voucher.create" && op.id.as_deref() == Some(owner_id.as_str())
                })
                .map(|op| op.payload.clone())
                .ok_or_else(|| LedgerError::Store("bank voucher.create op missing".into()))?;
            let after = payload
                .get("after")
                .ok_or_else(|| LedgerError::Store("bank voucher.create has no after".into()))?;
            let owner = voucher_from_after(tx, &owner_id, after)?;
            let fact = entry.fact_for(
                "new_voucher",
                cs_seq,
                ops.len() as u64,
                &entry.projection_hash,
            );
            insert_fact(tx, &fact)?;
            let link = BankLinkRow {
                event_key: key.clone(),
                voucher_id: Some(owner.id.clone()),
                origin_cs: cs_seq,
            };
            upsert_link(tx, &link)?;
            let obs = BankObservationRow {
                event_key: key.clone(),
                artifact_ref: req.artifact_ref.to_hex(),
                origin: "import".into(),
                observed_at: req.observed_at.clone(),
                cs: cs_seq,
            };
            insert_observation(tx, &obs)?;
            ops.push(record_op(
                key,
                cs_seq,
                &fact,
                None,
                None,
                Some(link.clone()),
                Some(obs.clone()),
                None,
                "new_voucher",
                Some(&owner),
            )?);
            Ok(EntryResolution::Committed(JournalBankResolution::New(
                owner,
            )))
        }
    }
}

fn policy_set_from_id(id: &str) -> PolicySet {
    let mut set = PolicySet::default();
    if set.id != id {
        set.id = id.to_string();
    }
    set
}

#[allow(clippy::too_many_arguments)]
fn record_op(
    key: &str,
    cs_seq: u64,
    fact: &FactRow,
    fact_before: Option<FactRow>,
    link_before: Option<BankLinkRow>,
    link_after: Option<BankLinkRow>,
    observation: Option<BankObservationRow>,
    idempotency_added: Option<(String, String, String)>,
    outcome: &str,
    owner: Option<&JournalBankVoucher>,
) -> Result<PendingOp, LedgerError> {
    let payload = json!({
        "format_version": FORMAT_VERSION,
        "id": key,
        "event_key": key,
        "fact_before": fact_before.as_ref().map(FactRow::to_value),
        "after_fact": fact.to_value(),
        "link_before": link_before.as_ref().map(BankLinkRow::to_value),
        "link_after": link_after.as_ref().map(BankLinkRow::to_value),
        "observation_added": observation.as_ref().map(BankObservationRow::to_value),
        "idempotency_added": idempotency_added.as_ref().map(|(k, id, hash)| json!({
            "natural_key": k,
            "id": id,
            "original_request_hash": hash,
        })),
        "entry_outcome": outcome,
        "owner": owner.map(|v| json!({
            "id": v.id,
            "version": v.version,
            "content_hash": v.content_hash.to_hex(),
            "prev_hash": v.prev_hash.to_hex(),
            "registry": v.registry.to_value(),
        })),
        "cs": cs_seq,
    });
    Ok(PendingOp {
        id: Some(key.to_string()),
        kind: "bank.record",
        payload,
    })
}

fn replay_batch_changeset(
    tx: &Connection,
    cs: &StoredChangeset,
    req: &JournalBankBatchRequest<'_>,
    replayed: bool,
) -> Result<JournalBankBatchOutcome, LedgerError> {
    let _ = replayed;
    let mut outcomes: BTreeMap<String, (String, Option<JournalBankVoucher>)> = BTreeMap::new();
    let mut voucher_by_event: BTreeMap<String, JournalBankVoucher> = BTreeMap::new();
    let mut stmt =
        tx.prepare("SELECT idx, kind, id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx")?;
    let rows = stmt
        .query_map(params![cs.seq as i64], |r| {
            Ok((
                r.get::<_, i64>(0)? as u64,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Vec<u8>>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (_idx, kind, _id, payload_bytes) in rows {
        let payload: Value = serde_json::from_slice(&payload_bytes)
            .map_err(|e| LedgerError::Store(format!("op payload is not JSON: {e}")))?;
        match kind.as_str() {
            "voucher.create" => {
                let id = payload
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| LedgerError::Store("voucher.create lacks id".into()))?;
                let key = payload
                    .get("natural_keys")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                    .ok_or_else(|| LedgerError::Store("voucher.create lacks natural key".into()))?;
                let after = payload
                    .get("after")
                    .ok_or_else(|| LedgerError::Store("voucher.create lacks after".into()))?;
                let voucher = voucher_from_after(tx, id, after)?;
                voucher_by_event.insert(key.to_string(), voucher.clone());
                outcomes.insert(key.to_string(), ("new_voucher".into(), Some(voucher)));
            }
            "bank.record" => {
                let key = payload
                    .get("event_key")
                    .and_then(Value::as_str)
                    .ok_or_else(|| LedgerError::Store("bank.record lacks event_key".into()))?;
                let outcome = payload
                    .get("entry_outcome")
                    .and_then(Value::as_str)
                    .unwrap_or("duplicate_observation")
                    .to_string();
                let owner = payload.get("owner").and_then(Value::as_object);
                let voucher = if outcome == "new_voucher" {
                    voucher_by_event.get(key).cloned()
                } else if let Some(owner) = owner {
                    let id = owner.get("id").and_then(Value::as_str).unwrap_or("");
                    let registry = owner.get("registry").ok_or_else(|| {
                        LedgerError::Store("bank.record owner lacks registry snapshot".into())
                    })?;
                    Some(voucher_from_after(tx, id, registry)?)
                } else {
                    None
                };
                outcomes.insert(key.to_string(), (outcome, voucher));
            }
            _ => {}
        }
    }
    let mut resolutions = Vec::new();
    for entry in &req.entries {
        if let Some((outcome, voucher)) = outcomes.get(&entry.event_key) {
            resolutions.push(match (outcome.as_str(), voucher.clone()) {
                ("new_voucher", Some(v)) => JournalBankResolution::New(v),
                ("existing_voucher", Some(v)) => JournalBankResolution::Bound(v),
                ("duplicate_observation", Some(v)) => JournalBankResolution::Duplicate(v),
                ("dismissed", _) => JournalBankResolution::Dismissed,
                _ => JournalBankResolution::Dismissed,
            });
        } else if let Some(link) = read_link_opt(tx, &entry.event_key)? {
            match link.voucher_id.as_deref() {
                Some(id) => {
                    if let Some(v) = read_voucher_bank(tx, id)? {
                        resolutions.push(JournalBankResolution::Duplicate(v));
                    } else {
                        resolutions.push(JournalBankResolution::Conflict {
                            code: BankEventConflictCode::SourceIdentityUnknown,
                            voucher: None,
                            message: format!("bank event {:?} owner vanished", entry.event_key),
                        });
                    }
                }
                None => resolutions.push(JournalBankResolution::Dismissed),
            }
        } else {
            resolutions.push(JournalBankResolution::Conflict {
                code: BankEventConflictCode::SourceIdentityUnknown,
                voucher: None,
                message: format!("bank event {:?} absent on replay", entry.event_key),
            });
        }
    }
    let request_hashes = req
        .entries
        .iter()
        .map(entry_request_hash)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(JournalBankBatchOutcome {
        entries: resolutions,
        unbooked_conflicts: Vec::new(),
        committed: true,
        replayed: true,
        backfilled: 0,
        request_hashes,
    })
}

// ---------------------------------------------------------------------------
// Human exceptions: dismiss and reinstate
// ---------------------------------------------------------------------------

fn exception_intent_value(
    action: &str,
    meta: &VoucherChangeMeta,
    event_key: &str,
    snapshot: &VoucherSnapshot,
) -> Value {
    json!({
        "format_version": FORMAT_VERSION,
        "kind": action,
        "actor_kind": meta.actor.kind,
        "actor_id": meta.actor.id,
        "principal": meta.principal,
        "reason": meta.reason,
        "event_key": event_key,
        "voucher": snapshot_json(snapshot),
    })
}

fn ensure_human(meta: &VoucherChangeMeta) -> Result<(), LedgerError> {
    if meta.actor.kind != "human" {
        return Err(LedgerError::BankHumanActionRequired(format!(
            "bank dismissal and reinstatement are human-only actions; actor kind {:?} is not \
             \"human\"",
            meta.actor.kind
        )));
    }
    Ok(())
}

fn parse_bank_link_value(v: &Value) -> Result<BankLinkRow, LedgerError> {
    Ok(BankLinkRow {
        event_key: v
            .get("event_key")
            .and_then(Value::as_str)
            .ok_or_else(|| LedgerError::Store("bank link value lacks event_key".into()))?
            .to_string(),
        voucher_id: match v.get("voucher_id") {
            Some(Value::Null) | None => None,
            Some(Value::String(s)) => Some(s.clone()),
            _ => return Err(LedgerError::Store("bank link voucher_id is invalid".into())),
        },
        origin_cs: v
            .get("origin_cs")
            .and_then(Value::as_u64)
            .ok_or_else(|| LedgerError::Store("bank link value lacks origin_cs".into()))?,
    })
}

fn number_changes_from_ops(ops: &[super::PendingOp]) -> Vec<NumberChange> {
    let mut out = Vec::new();
    for op in ops {
        let Some(reports) = op.payload.get("number_reports").and_then(Value::as_array) else {
            continue;
        };
        for report in reports {
            out.push(NumberChange {
                slot_id: report
                    .get("slot_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                entry_id: report
                    .get("entry_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                old_number: report.get("old_number").and_then(Value::as_u64),
                new_number: report.get("new_number").and_then(Value::as_u64),
                reason: report
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            });
        }
    }
    out
}

fn number_changes_from_changeset(
    _tx: &Connection,
    cs: &StoredChangeset,
) -> Result<Vec<NumberChange>, LedgerError> {
    let mut ops = Vec::new();
    for op in &cs.ops {
        let payload: Value = serde_json::from_slice(&op.payload)
            .map_err(|e| LedgerError::Store(format!("op payload is not JSON: {e}")))?;
        ops.push(super::PendingOp {
            id: op.id.clone(),
            kind: "op",
            payload,
        });
    }
    Ok(number_changes_from_ops(&ops))
}

fn replay_exception_outcome(
    tx: &Connection,
    existing: &StoredChangeset,
    req: &BankExceptionRequest,
) -> Result<JournalBankChangeResult, LedgerError> {
    let key = &req.event_key;
    let mut stmt = tx.prepare(
        "SELECT kind, payload FROM changeset_op WHERE cs = ?1 AND id = ?2
         AND kind IN ('bank.dismiss','bank.reinstate')",
    )?;
    let row = stmt
        .query_row(params![existing.seq as i64, key.as_str()], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        })
        .optional()?
        .ok_or_else(|| {
            LedgerError::Store(format!(
                "changeset {} has no bank exception op for {key:?}",
                existing.seq
            ))
        })?;
    let payload: Value = serde_json::from_slice(&row.1)
        .map_err(|e| LedgerError::Store(format!("bank exception payload is not JSON: {e}")))?;
    let link = parse_bank_link_value(
        payload
            .get("link_after")
            .ok_or_else(|| LedgerError::Store("bank exception lacks link_after".into()))?,
    )?;
    let voucher_id = match &link.voucher_id {
        Some(id) => id.clone(),
        None => payload
            .get("voucher_id")
            .and_then(Value::as_str)
            .ok_or_else(|| LedgerError::Store("bank exception payload lacks voucher_id".into()))?
            .to_string(),
    };
    let voucher_after = payload
        .get("voucher_after")
        .ok_or_else(|| LedgerError::Store("bank exception lacks voucher_after".into()))?;
    let voucher_view = bank_view_from_after(tx, &voucher_id, voucher_after)?;
    let fact = read_fact_opt(tx, key)?
        .ok_or_else(|| LedgerError::Store(format!("bank event {key:?} vanished on replay")))?;
    let observations = list_observations(tx, Some(key))?
        .into_iter()
        .filter(|o| o.cs <= existing.seq)
        .map(|o| JournalBankObservationView {
            artifact_ref: o.artifact_ref,
            origin: o.origin,
            observed_at: o.observed_at,
            changeset_seq: o.cs,
        })
        .collect();
    let (voucher_version, voucher_hash) = match &link.voucher_id {
        Some(_) => (
            Some(voucher_view.version),
            Some(voucher_view.content_hash.clone()),
        ),
        None => (None, None),
    };
    let event = JournalBankEventView {
        event_key: fact.event_key.clone(),
        statement_identity: fact.statement_identity,
        bank_ref: fact.bank_ref,
        source_fingerprint: fact.source_fingerprint,
        account: fact.account,
        booking_date: Date::parse(&fact.booking_date)?,
        value_date: fact.value_date.as_deref().map(Date::parse).transpose()?,
        signed_amount: fact.signed_amount,
        currency: fact.currency,
        projection_hash: fact.projection_hash,
        resolution: fact.resolution,
        created_changeset: fact.created_cs,
        voucher_id: link.voucher_id.clone(),
        voucher_version,
        voucher_content_hash: voucher_hash,
        link_origin_changeset: link.origin_cs,
        observations,
    };
    Ok(JournalBankChangeResult {
        changeset_seq: existing.seq,
        changeset_hash: existing.hash.to_hex(),
        request_id: existing.request_id.clone(),
        replayed: true,
        event,
        voucher: Some(voucher_view),
        number_changes: number_changes_from_changeset(tx, existing)?,
    })
}

fn apply_exception(
    store: &SqliteFiscalStore,
    action: &str,
    req: &BankExceptionRequest,
) -> Result<JournalBankChangeResult, LedgerError> {
    let meta = &req.change;
    validate_meta(meta)?;
    if req.event_key.trim().is_empty() {
        return Err(LedgerError::InvalidChangeRequest(
            "event_key must be non-blank".into(),
        ));
    }
    let intent_digest = sha256_hex(&canonical_json(&exception_intent_value(
        action,
        meta,
        &req.event_key,
        &req.voucher,
    ))?);
    let store_path = resolve_store_path(store)?;
    let _file_lock = JournalLock::acquire(&store_path)?;
    let mut guard = store.conn.lock().unwrap();
    recover_checkpoint(&guard, &store_path)?;
    let mut tx = guard.transaction_with_behavior(TransactionBehavior::Immediate)?;

    if let Some(existing) = read_changeset_by_request_id(&tx, &meta.request_id)? {
        let stored = header_request_digest(&existing.header)?;
        if stored == intent_digest {
            let result = replay_exception_outcome(&tx, &existing, req)?;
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
        let pending = pending_checkpoint_from_conn(&tx)?;
        publish_checkpoint(&tx, &store_path, &pending)?;
        tx.commit()?;
        promote_checkpoint(&store_path)?;
        return Err(rejection.error);
    }

    if let Err(error) = ensure_human(meta) {
        let reject = bank_reject(error, format!("fiscal:bank:{}", req.event_key));
        match refuse_bank_with_rejection(tx, &store_path, meta, &intent_digest, reject) {
            Ok(()) => unreachable!("refuse_bank_with_rejection always returns Err"),
            Err(error) => return Err(error),
        }
    }

    let (prev_cs_seq, prev_cs_hash) = changeset_head(&tx)?;
    let cs_seq = prev_cs_seq + 1;
    let mut savepoint = tx.savepoint()?;
    let mut ops: Vec<PendingOp> = Vec::new();
    let result = match action {
        "bank.dismiss" => build_dismiss_ops(&savepoint, req, cs_seq, &intent_digest, &mut ops),
        "bank.reinstate" => build_reinstate_ops(&savepoint, req, cs_seq, &intent_digest, &mut ops),
        _ => Err(bank_reject(
            LedgerError::InvalidChangeRequest(format!("unknown bank action {action}")),
            "fiscal:bank".into(),
        )),
    };
    if let Err(reject) = result {
        savepoint.rollback()?;
        drop(savepoint);
        if is_storage_failure(&reject.error) {
            return Err(reject.error);
        }
        refuse_bank_with_rejection(tx, &store_path, meta, &intent_digest, reject)?;
        unreachable!("refuse_bank_with_rejection always returns Err");
    }
    let number_changes = number_changes_from_ops(&ops);
    let cs_hash = record_ops_and_changeset(
        &savepoint,
        &store_path,
        meta,
        &intent_digest,
        cs_seq,
        &prev_cs_hash,
        &ops,
        21,
    )?;
    savepoint.commit()?;
    crash_at(31)?;
    let pending = pending_checkpoint_from_conn(&tx)?;
    publish_checkpoint(&tx, &store_path, &pending)?;
    crash_at(32)?;
    tx.commit()?;
    crash_at(33)?;
    promote_checkpoint(&store_path)?;
    crash_at(34)?;

    let event = event_view_from_conn(&guard, &req.event_key)?;
    let voucher = match &event.voucher_id {
        Some(id) => view_by_id_current(&guard, id)?,
        None => view_by_id_current(&guard, req.voucher.id().as_str())?,
    };
    Ok(JournalBankChangeResult {
        changeset_seq: cs_seq,
        changeset_hash: cs_hash.to_hex(),
        request_id: meta.request_id.clone(),
        replayed: false,
        event,
        voucher,
        number_changes,
    })
}

fn entry_from_fact(
    fact: &FactRow,
    snapshot: VoucherSnapshot,
) -> Result<JournalBankEntry, LedgerError> {
    let signed: rust_decimal::Decimal = fact.signed_amount.parse().map_err(|_| {
        LedgerError::Store(format!(
            "bank fact {:?} signed amount is invalid",
            fact.event_key
        ))
    })?;
    let bank_side = if signed.is_sign_negative() {
        Side::Credit
    } else {
        Side::Debit
    };
    let currency = aggountant_model::Currency::new(&fact.currency)?;
    Ok(JournalBankEntry {
        event_key: fact.event_key.clone(),
        bank_ref: fact.bank_ref.clone(),
        bank_account: AccountId::new(&fact.account)?,
        amount: Money::new(signed.abs(), currency),
        bank_side,
        booking_date: Date::parse(&fact.booking_date)?,
        value_date: fact.value_date.as_deref().map(Date::parse).transpose()?,
        source_fingerprint: fact.source_fingerprint.clone(),
        projection_hash: fact.projection_hash.clone(),
        booking: JournalBankBooking::Existing { snapshot },
    })
}

fn registry_number_preference(
    tx: &Connection,
    entry_id: &str,
) -> Result<Option<(u64, Option<NumberTenure>)>, LedgerError> {
    let raw: Option<Vec<u8>> = tx
        .query_row(
            "SELECT payload FROM changeset_op
             WHERE id = ?1 AND kind = 'voucher.retire'
             ORDER BY cs DESC, idx DESC LIMIT 1",
            params![entry_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(bytes) = raw else {
        return Ok(None);
    };
    let payload: Value = serde_json::from_slice(&bytes)
        .map_err(|e| LedgerError::Store(format!("retire payload is not JSON: {e}")))?;
    let slot_before = payload.get("slot_before").unwrap_or(&Value::Null);
    let number = slot_before.get("number").and_then(Value::as_u64);
    let tenure = match (
        slot_before.get("tenure_cs").and_then(Value::as_u64),
        slot_before.get("tenure_idx").and_then(Value::as_u64),
    ) {
        (Some(reserve_cs), Some(reserve_idx)) => Some(NumberTenure {
            reserve_cs,
            reserve_idx,
        }),
        _ => None,
    };
    Ok(number.map(|n| (n, tenure)))
}

fn build_dismiss_ops(
    tx: &Connection,
    req: &BankExceptionRequest,
    cs_seq: u64,
    intent_digest: &str,
    ops: &mut Vec<PendingOp>,
) -> Result<(), Reject> {
    let meta = &req.change;
    let key = &req.event_key;
    let fact = read_fact_opt(tx, key)
        .map_err(|e| bank_reject(e, format!("fiscal:bank:{key}")))?
        .ok_or_else(|| {
            bank_reject(
                LedgerError::VoucherNotFound(format!("no bank event exists with key {key:?}")),
                format!("fiscal:bank:{key}"),
            )
        })?;
    let link = read_link_opt(tx, key)
        .map_err(|e| bank_reject(e, format!("fiscal:bank:{key}")))?
        .ok_or_else(|| {
            bank_reject(
                LedgerError::HashChainBroken(format!("bank event {key:?} has no link")),
                format!("fiscal:bank:{key}"),
            )
        })?;
    let owner_id = link.voucher_id.clone().ok_or_else(|| {
        bank_reject(
            LedgerError::BankLinkConflict(format!("bank event {key:?} is already dismissed")),
            format!("fiscal:bank:{key}"),
        )
    })?;
    if owner_id != req.voucher.id().as_str() {
        return Err(bank_reject(
            LedgerError::StaleBankDecision(format!(
                "bank event {key:?} is owned by voucher {owner_id}, not {}",
                req.voucher.id()
            )),
            format!("fiscal:bank:{key}"),
        ));
    }
    let owner = read_voucher_bank(tx, &owner_id)
        .map_err(|e| bank_reject(e, format!("fiscal:voucher:{owner_id}")))?
        .ok_or_else(|| {
            bank_reject(
                LedgerError::StaleBankDecision(format!("voucher {owner_id} does not exist")),
                format!("fiscal:voucher:{owner_id}"),
            )
        })?;
    if owner.registry.version != req.voucher.version()
        || owner.content_hash != req.voucher.content_hash()
    {
        return Err(bank_reject(
            LedgerError::StaleBankDecision(format!("voucher {owner_id} snapshot is stale")),
            format!("fiscal:voucher:{owner_id}"),
        ));
    }
    let owners =
        active_links_by_voucher(tx).map_err(|e| bank_reject(e, format!("fiscal:bank:{key}")))?;
    let entangled = owners.get(&owner_id).map(|links| links.len()).unwrap_or(0);
    if entangled > 1 {
        return Err(bank_reject(
            LedgerError::BankLinkConflict(format!(
                "voucher {owner_id} is owner of {entangled} active bank events; dismiss them \
                 separately only after disentangling the owner"
            )),
            format!("fiscal:voucher:{owner_id}"),
        ));
    }
    if document_has_split_or_merge(tx, &owner.registry.document_id)
        .map_err(|e| bank_reject(e, format!("fiscal:voucher:{owner_id}")))?
    {
        return Err(bank_reject(
            LedgerError::BankLinkConflict(format!(
                "voucher {owner_id} belongs to a document that was split or merged; a human \
                 dismissal cannot reverse only one part; reconcile the document first"
            )),
            format!("fiscal:voucher:{owner_id}"),
        ));
    }
    let entry = entry_from_fact(&fact, req.voucher.clone())
        .map_err(|e| bank_reject(e, format!("fiscal:bank:{key}")))?;
    let owner_body = read_v2_body(&owner.content)
        .map_err(|e| bank_reject(e, format!("fiscal:voucher:{owner_id}")))?;
    if let Some((error, target)) = validate_link_gate(tx, &entry, Some(owner_body.posting_date()))
        .map_err(|e| bank_reject(e, format!("fiscal:bank:{key}")))?
    {
        return Err(bank_reject(error, target));
    }
    let owner_voucher_id = VoucherId::parse(&owner_id)
        .map_err(|e| bank_reject(e.into(), format!("fiscal:voucher:{owner_id}")))?;
    let reversal_id = VoucherId::generate_unused(|candidate| {
        registry_exists(tx, candidate.as_str()).unwrap_or(true)
    })
    .map_err(|e| bank_reject(e.into(), format!("fiscal:voucher:{owner_id}")))?;
    let noop_validate = |_d: &VoucherDraft, _p: &str, _c: &str| Ok(());
    let mut builder = OpBuilder::new(tx, cs_seq, intent_digest, &noop_validate, &meta.actor.id);
    builder.ops = std::mem::take(ops);
    let snapshot = VoucherSnapshot::new(
        owner_voucher_id.clone(),
        owner.registry.version,
        owner.content_hash,
    )
    .map_err(|e| bank_reject(e.into(), format!("fiscal:voucher:{owner_id}")))?;
    let retired = builder
        .retire_entry(&owner_voucher_id, &snapshot, &reversal_id, None, false)
        .map_err(|r| bank_reject(r.error, format!("fiscal:voucher:{owner_id}")))?;
    builder
        .reverse_entry(&retired, reversal_id)
        .map_err(|r| bank_reject(r.error, format!("fiscal:voucher:{owner_id}")))?;
    if let Some(slot) = &retired.slot_id {
        builder
            .release_slot(slot.as_str(), &owner_id, "bank_dismissal")
            .map_err(|r| bank_reject(r.error, format!("fiscal:voucher:{owner_id}")))?;
    }
    let (before, after) = builder
        .ops
        .iter()
        .find(|op| op.kind == "voucher.retire" && op.id.as_deref() == Some(owner_id.as_str()))
        .map(|op| {
            (
                op.payload.get("before").cloned().unwrap_or(Value::Null),
                op.payload.get("after").cloned().unwrap_or(Value::Null),
            )
        })
        .ok_or_else(|| {
            bank_reject(
                LedgerError::Store("retired owner op missing from dismissal set".into()),
                format!("fiscal:voucher:{owner_id}"),
            )
        })?;
    let new_link = BankLinkRow {
        event_key: key.clone(),
        voucher_id: None,
        origin_cs: cs_seq,
    };
    upsert_link(tx, &new_link).map_err(|e| bank_reject(e, format!("fiscal:bank:{key}")))?;
    let dismiss_payload = json!({
        "format_version": FORMAT_VERSION,
        "id": key,
        "event_key": key,
        "link_before": link.to_value(),
        "link_after": new_link.to_value(),
        "voucher_id": owner_id,
        "voucher_before": before,
        "voucher_after": after,
        "fact": fact.to_value(),
    });
    builder.push_op(Some(key.clone()), "bank.dismiss", dismiss_payload);
    *ops = builder.ops;
    Ok(())
}

fn build_reinstate_ops(
    tx: &Connection,
    req: &BankExceptionRequest,
    cs_seq: u64,
    intent_digest: &str,
    ops: &mut Vec<PendingOp>,
) -> Result<(), Reject> {
    let meta = &req.change;
    let key = &req.event_key;
    let fact = read_fact_opt(tx, key)
        .map_err(|e| bank_reject(e, format!("fiscal:bank:{key}")))?
        .ok_or_else(|| {
            bank_reject(
                LedgerError::VoucherNotFound(format!("no bank event exists with key {key:?}")),
                format!("fiscal:bank:{key}"),
            )
        })?;
    let link = read_link_opt(tx, key)
        .map_err(|e| bank_reject(e, format!("fiscal:bank:{key}")))?
        .ok_or_else(|| {
            bank_reject(
                LedgerError::HashChainBroken(format!("bank event {key:?} has no link")),
                format!("fiscal:bank:{key}"),
            )
        })?;
    if let Some(owner_id) = &link.voucher_id {
        return Err(bank_reject(
            LedgerError::BankLinkConflict(format!(
                "bank event {key:?} is already linked to voucher {owner_id}"
            )),
            format!("fiscal:bank:{key}"),
        ));
    }
    let owner = read_voucher_bank(tx, req.voucher.id().as_str())
        .map_err(|e| bank_reject(e, format!("fiscal:voucher:{}", req.voucher.id())))?
        .ok_or_else(|| {
            bank_reject(
                LedgerError::StaleBankDecision(format!(
                    "voucher {} named for reinstatement does not exist",
                    req.voucher.id()
                )),
                format!("fiscal:voucher:{}", req.voucher.id()),
            )
        })?;
    if owner.registry.version != req.voucher.version()
        || owner.content_hash != req.voucher.content_hash()
    {
        return Err(bank_reject(
            LedgerError::StaleBankDecision(format!(
                "reinstatement snapshot for voucher {} is stale",
                req.voucher.id()
            )),
            format!("fiscal:voucher:{}", req.voucher.id()),
        ));
    }
    let entry = entry_from_fact(&fact, req.voucher.clone())
        .map_err(|e| bank_reject(e, format!("fiscal:bank:{key}")))?;
    let body = read_v2_body(&owner.content)
        .map_err(|e| bank_reject(e, format!("fiscal:voucher:{}", req.voucher.id())))?;
    let legs = body
        .postings()
        .iter()
        .filter(|p| {
            p.account == entry.bank_account
                && p.side == entry.bank_side
                && p.amount.currency() == entry.amount.currency()
                && p.amount.amount() == entry.amount.amount()
        })
        .count();
    if legs == 0 {
        return Err(bank_reject(
            LedgerError::BankLinkConflict(format!(
                "voucher {} has no matching leg for bank event {key:?}",
                req.voucher.id()
            )),
            format!("fiscal:voucher:{}", req.voucher.id()),
        ));
    }

    if owner.registry.state == "live" {
        validate_new_owner_legs(tx, &owner.id, &entry)
            .map_err(|e| bank_reject(e, format!("fiscal:voucher:{}", owner.id)))?;
        if let Some((error, target)) = validate_link_gate(tx, &entry, Some(body.posting_date()))
            .map_err(|e| bank_reject(e, format!("fiscal:bank:{key}")))?
        {
            return Err(bank_reject(error, target));
        }
        let new_link = BankLinkRow {
            event_key: key.clone(),
            voucher_id: Some(owner.id.clone()),
            origin_cs: cs_seq,
        };
        let link_before = link;
        upsert_link(tx, &new_link).map_err(|e| bank_reject(e, format!("fiscal:bank:{key}")))?;
        let payload = json!({
            "format_version": FORMAT_VERSION,
            "id": key,
            "event_key": key,
            "link_before": link_before.to_value(),
            "link_after": new_link.to_value(),
            "voucher_id": owner.id,
            "voucher_before": owner.registry.to_value(),
            "voucher_after": owner.registry.to_value(),
            "voucher_snapshot": snapshot_json(&req.voucher),
            "fact": fact.to_value(),
        });
        ops.push(PendingOp {
            id: Some(key.clone()),
            kind: "bank.reinstate",
            payload,
        });
        return Ok(());
    }

    if owner.registry.state != "void" {
        return Err(bank_reject(
            LedgerError::BankLinkConflict(format!(
                "voucher {} is {} and cannot be reinstated",
                owner.id, owner.registry.state
            )),
            format!("fiscal:voucher:{}", owner.id),
        ));
    }
    let last: Option<(u64, String)> = tx
        .query_row(
            "SELECT cs, kind FROM changeset_op WHERE id = ?1 ORDER BY cs DESC, idx DESC LIMIT 1",
            params![owner.id],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|e| bank_reject(e.into(), format!("fiscal:voucher:{}", owner.id)))?;
    let Some((last_cs, last_kind)) = last else {
        return Err(bank_reject(
            LedgerError::BankLinkConflict(format!("voucher {} has no void to reinstate", owner.id)),
            format!("fiscal:voucher:{}", owner.id),
        ));
    };
    if last_kind != "voucher.retire" {
        return Err(bank_reject(
            LedgerError::BankLinkConflict(format!(
                "voucher {} latest operation is {last_kind}, not a dismissal void",
                owner.id
            )),
            format!("fiscal:voucher:{}", owner.id),
        ));
    }
    let dismissed_by_this_event: bool = tx
        .query_row(
            "SELECT 1 FROM changeset_op WHERE cs = ?1 AND kind = 'bank.dismiss' AND id = ?2 LIMIT 1",
            params![last_cs as i64, key],
            |_| Ok(()),
        )
        .optional()
        .map_err(|e| bank_reject(e.into(), format!("fiscal:bank:{key}")))?
        .is_some();
    if !dismissed_by_this_event {
        return Err(bank_reject(
            LedgerError::BankLinkConflict(format!(
                "voucher {} was voided by changeset {last_cs}, not by dismissal of bank event \
                 {key:?}",
                owner.id
            )),
            format!("fiscal:voucher:{}", owner.id),
        ));
    }
    validate_body_owner_legs(tx, &owner.id, &body, &entry)
        .map_err(|e| bank_reject(e, format!("fiscal:voucher:{}", owner.id)))?;
    if let Some((error, target)) = validate_link_gate(tx, &entry, Some(body.posting_date()))
        .map_err(|e| bank_reject(e, format!("fiscal:bank:{key}")))?
    {
        return Err(bank_reject(error, target));
    }
    let slot_id = owner.registry.slot_id.clone().ok_or_else(|| {
        bank_reject(
            LedgerError::BankLinkConflict(format!("voucher {} has no slot", owner.id)),
            format!("fiscal:voucher:{}", owner.id),
        )
    })?;
    let slot = read_slot_opt(tx, &slot_id)
        .map_err(|e| bank_reject(e, format!("fiscal:slot:{slot_id}")))?
        .ok_or_else(|| {
            bank_reject(
                LedgerError::Store(format!("slot {slot_id} does not exist")),
                format!("fiscal:slot:{slot_id}"),
            )
        })?;
    if slot.current_entry_id.is_some() {
        return Err(bank_reject(
            LedgerError::BankLinkConflict(format!(
                "slot {slot_id} already has a live representative; a dismissed owner cannot be \
                 recreated over it"
            )),
            format!("fiscal:voucher:{}", owner.id),
        ));
    }
    let preferred = registry_number_preference(tx, &owner.id)
        .map_err(|e| bank_reject(e, format!("fiscal:voucher:{}", owner.id)))?;
    let policy = policy_set_from_id(&owner.content.policy_set);
    let draft = body.draft();
    let noop_validate = |_d: &VoucherDraft, _p: &str, _c: &str| Ok(());
    let mut builder = OpBuilder::new(tx, cs_seq, intent_digest, &noop_validate, &meta.actor.id);
    builder.ops = std::mem::take(ops);
    let old_id = vec![owner.id.clone()];
    let spec = CreateSpec {
        change: meta,
        draft: &draft,
        policy_set: &policy,
        chart_version: &owner.content.chart_version,
        producer: &owner.registry.producer,
        source_fingerprint: owner.content.source_fingerprint.as_deref(),
        new_slot: false,
        slot_id: Some(
            SlotId::parse(&slot_id)
                .map_err(|e| bank_reject(e.into(), format!("fiscal:slot:{slot_id}")))?,
        ),
        document_id: Some(
            DocumentId::parse(&owner.registry.document_id)
                .map_err(|e| bank_reject(e.into(), format!("fiscal:voucher:{}", owner.id)))?,
        ),
        logical_origin_cs: Some(cs_seq),
        natural_keys: &[],
        create_kind: "bank_restore",
        replaces: &old_id,
        closing_authority: None,
        evidence_from_entries: &old_id,
        extra_evidence: &[],
        retiring_ids: &BTreeSet::new(),
    };
    let created = builder
        .create_entry(&spec)
        .map_err(|r| bank_reject(r.error, format!("fiscal:voucher:{}", owner.id)))?;
    let slot_after = read_slot_opt(tx, &slot_id)
        .map_err(|e| bank_reject(e, format!("fiscal:slot:{slot_id}")))?
        .ok_or_else(|| {
            bank_reject(
                LedgerError::Store(format!("slot {slot_id} vanished")),
                format!("fiscal:slot:{slot_id}"),
            )
        })?;
    if slot_after.number.is_none() {
        builder
            .reserve_slot_number(
                &slot_id,
                created.entry_id.as_str(),
                preferred,
                "bank_reinstate_restore",
            )
            .map_err(|r| bank_reject(r.error, format!("fiscal:voucher:{}", owner.id)))?;
    }
    let new_owner_id = created.entry_id.as_str().to_string();
    let new_link = BankLinkRow {
        event_key: key.clone(),
        voucher_id: Some(new_owner_id.clone()),
        origin_cs: cs_seq,
    };
    upsert_link(tx, &new_link).map_err(|e| bank_reject(e, format!("fiscal:bank:{key}")))?;
    let voucher_after = builder
        .ops
        .iter()
        .find(|op| op.kind == "voucher.create" && op.id.as_deref() == Some(new_owner_id.as_str()))
        .and_then(|op| op.payload.get("after").cloned())
        .ok_or_else(|| {
            bank_reject(
                LedgerError::Store("recreated owner op has no after state".into()),
                format!("fiscal:voucher:{new_owner_id}"),
            )
        })?;
    let payload = json!({
        "format_version": FORMAT_VERSION,
        "id": key,
        "event_key": key,
        "link_before": link.to_value(),
        "link_after": new_link.to_value(),
        "voucher_id": new_owner_id,
        "replaced_voucher_id": owner.id,
        "voucher_before": owner.registry.to_value(),
        "voucher_after": voucher_after,
        "voucher_snapshot": snapshot_json(&req.voucher),
        "fact": fact.to_value(),
    });
    builder.push_op(Some(key.clone()), "bank.reinstate", payload);
    *ops = builder.ops;
    Ok(())
}

fn bank_view_from_after(
    tx: &Connection,
    id: &str,
    after: &Value,
) -> Result<JournalVoucherView, LedgerError> {
    let registry = RegistryRow::from_value(after)?;
    let content = read_content_opt(tx, registry.content_seq)?.ok_or_else(|| {
        LedgerError::Store(format!(
            "bank result voucher {id} points at missing content {}",
            registry.content_seq
        ))
    })?;
    let body = read_entry_body(&content)?;
    let slot = match &registry.slot_id {
        Some(slot_id) => read_slot_opt(tx, slot_id)?,
        None => None,
    };
    super::view_from_rows(tx, &registry, &content, body, slot.as_ref(), None, None)
}

/// Explicitly transfer bank ownership within a replacement changeset. Every
/// active link on a retired entry must map uniquely to an output with a free
/// distinct matching leg; ambiguity or absence refuses the whole change.
pub(crate) fn transfer_links_in_change(
    tx: &Connection,
    cs_seq: u64,
    retired_ids: &[String],
    created: &[(String, VoucherBodyV2)],
    dismissed: &BTreeSet<String>,
    restore_origins: &BTreeMap<String, u64>,
    ops: &mut Vec<PendingOp>,
) -> Result<(), Reject> {
    if retired_ids.is_empty() {
        return Ok(());
    }
    let links = list_links(tx).map_err(Reject::from)?;
    let mut used_legs: BTreeMap<(String, String, String, String, String), usize> = BTreeMap::new();
    for link in &links {
        let Some(owner) = &link.voucher_id else {
            continue;
        };
        if !retired_ids.contains(owner) || dismissed.contains(&link.event_key) {
            continue;
        }
        let fact = read_fact_opt(tx, &link.event_key)
            .map_err(Reject::from)?
            .ok_or_else(|| {
                bank_reject(
                    LedgerError::HashChainBroken(format!(
                        "bank_link {:?} has no fact",
                        link.event_key
                    )),
                    format!("fiscal:bank:{}", link.event_key),
                )
            })?;
        let booking_date = Date::parse(&fact.booking_date).map_err(Reject::from)?;
        let gate = PeriodGate {
            posting_date: booking_date,
            authority: None,
            corrects_vat_period: None,
        };
        if let Some((refusal, target)) = posting_gate_refusal(tx, &gate).map_err(Reject::from)? {
            return Err(Reject {
                error: refusal,
                target,
            });
        }
        let sig = fact_leg_signature(&fact).map_err(Reject::from)?;
        let mut candidates = Vec::new();
        for (entry_id, body) in created {
            let matching = body
                .postings()
                .iter()
                .filter(|p| {
                    let pside = match p.side {
                        Side::Debit => "debit",
                        Side::Credit => "credit",
                    };
                    p.account.as_str() == sig.0
                        && pside == sig.1
                        && p.amount.currency().as_str() == sig.3
                        && p.amount.amount().normalize().to_string() == sig.2
                })
                .count();
            let key = (sig.clone(), entry_id.clone());
            let used_key = (key.0 .0, key.0 .1, key.0 .2, key.0 .3, key.1);
            let used = used_legs.get(&used_key).copied().unwrap_or(0);
            if matching > used {
                candidates.push((entry_id.clone(), used_key));
            }
        }
        if candidates.len() != 1 {
            return Err(bank_reject(
                LedgerError::BankLinkConflict(format!(
                    "bank event {:?} on retired voucher {owner} has {} candidate output(s) in                      this replacement; a bank link must transfer unambiguously or be dismissed \
                     by a person first",
                    link.event_key,
                    candidates.len()
                )),
                format!("fiscal:bank:{}", link.event_key),
            ));
        }
        let (to_entry, used_key) = candidates.into_iter().next().unwrap();
        *used_legs.entry(used_key).or_insert(0) += 1;
        let new_link = BankLinkRow {
            event_key: link.event_key.clone(),
            voucher_id: Some(to_entry.clone()),
            origin_cs: restore_origins
                .get(&link.event_key)
                .copied()
                .unwrap_or(cs_seq),
        };
        upsert_link(tx, &new_link).map_err(Reject::from)?;
        let payload = json!({
            "format_version": FORMAT_VERSION,
            "event_key": link.event_key,
            "from_entry": owner,
            "to_entry": to_entry,
            "link_before": link.to_value(),
            "link_after": new_link.to_value(),
            "fact": fact.to_value(),
        });
        ops.push(PendingOp {
            id: None,
            kind: "bank.transfer",
            payload,
        });
    }
    Ok(())
}

pub(crate) fn apply_bank_exception(
    store: &SqliteFiscalStore,
    action: &str,
    req: &BankExceptionRequest,
) -> Result<JournalBankChangeResult, LedgerError> {
    apply_exception(store, action, req)
}

pub(crate) fn vouchers_without_bank_event(
    _store: &SqliteFiscalStore,
    _prefix: &str,
) -> Result<Vec<crate::store::StoredVoucher>, LedgerError> {
    // Fresh journal homes have no vouchers sealed before bank-event identity;
    // legacy v9 rows are handled by the explicit R8 cutover.
    Ok(Vec::new())
}

#[cfg(test)]
mod bank_crash_tests {
    use super::*;
    use crate::{
        BankBatch, BankEntryFacts, BankEventBooking, BankEventEntry, BankExceptionRequest,
        EditableVouchersGate, Ledger,
    };
    use aggountant_model::{AccountId, Currency, Date, Money, Posting, Side, VoucherId};

    fn eur() -> Currency {
        Currency::new("EUR").unwrap()
    }
    fn draft(date: &str, amount: &str, statement: Hash) -> VoucherDraft {
        let d = Date::parse(date).unwrap();
        VoucherDraft::new(
            d,
            d,
            format!("Crash bank payment {amount}"),
            vec![
                Posting {
                    account: AccountId::new("7690").unwrap(),
                    amount: Money::parse(amount, eur()).unwrap(),
                    side: Side::Debit,
                    vat_code: None,
                },
                Posting {
                    account: AccountId::new("1910").unwrap(),
                    amount: Money::parse(amount, eur()).unwrap(),
                    side: Side::Credit,
                    vat_code: None,
                },
            ],
            Some(statement),
        )
        .unwrap()
    }
    fn meta(id: &str, kind: &str) -> VoucherChangeMeta {
        VoucherChangeMeta {
            request_id: id.into(),
            actor: VoucherChangeActor {
                kind: kind.into(),
                id: "tester".into(),
            },
            principal: "Esimerkki Oy".into(),
            reason: "bank crash test".into(),
        }
    }
    fn init(home: &std::path::Path) -> Ledger {
        Ledger::init_with_gate(home, EditableVouchersGate::Enabled).unwrap()
    }
    fn snapshot(ledger: &Ledger, id: &VoucherId) -> VoucherSnapshot {
        let view = ledger.journal_voucher(id).unwrap().unwrap();
        VoucherSnapshot::new(
            VoucherId::parse(&view.id).unwrap(),
            view.version,
            Hash::parse_hex(&view.content_hash).unwrap(),
        )
        .unwrap()
    }
    fn new_entry(bank_ref: &str, statement: Hash, cents: &str) -> BankEventEntry {
        BankEventEntry {
            event_key: format!("bank-import:crash:test:{bank_ref}"),
            source_fingerprint: format!("fp-{bank_ref}"),
            facts: BankEntryFacts {
                bank_ref: bank_ref.into(),
                bank_account: AccountId::new("1910").unwrap(),
                amount: Money::parse(cents, eur()).unwrap(),
                bank_side: Side::Credit,
                booking_date: Date::parse("2026-01-15").unwrap(),
                value_date: None,
            },
            booking: BankEventBooking::New {
                draft: draft("2026-01-15", cents, statement),
                not_booked_by: Vec::new(),
                not_booked_by_snapshots: Vec::new(),
                not_imported_bank_accounts: Vec::new(),
            },
        }
    }

    #[test]
    fn bank_batch_crash_at_every_accepted_boundary_is_all_or_nothing() {
        for point in 31..=34u8 {
            let home = tempfile::tempdir().unwrap();
            let ledger = init(home.path());
            let statement = ledger.attach_artifact(b"<crash statement/>").unwrap();
            let entries = [new_entry("CRASH-A", statement, "20.00")];
            let change = meta("bank-crash-batch", "agent");
            set_crash_point(point);
            let outcome = ledger.seal_bank_batch(&BankBatch {
                artifact: statement,
                entries: &entries,
                unbooked: &[],
                backfill: &[],
                actor: &change.actor.id,
                policy_set: "fi.core.2026-01@stub",
                event_key_prefix: "bank-import:crash:test:",
                change: Some(&change),
            });
            set_crash_point(0);
            let reopened =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            let verify = reopened.verify_journal().unwrap();
            assert!(verify.ok, "point {point}");
            if point <= 32 {
                assert!(outcome.is_err(), "point {point}");
                assert_eq!(verify.bank_event_count, 0, "point {point}");
                assert_eq!(reopened.list_journal_live().unwrap().len(), 0);
            } else {
                assert_eq!(verify.bank_event_count, 1, "point {point}");
                assert_eq!(reopened.list_journal_live().unwrap().len(), 1);
            }
        }
    }

    #[test]
    fn bank_exception_crash_at_every_accepted_boundary_is_all_or_nothing() {
        for point in 31..=34u8 {
            let home = tempfile::tempdir().unwrap();
            let ledger = init(home.path());
            let statement = ledger.attach_artifact(b"<crash dismiss/>").unwrap();
            let entries = [new_entry("CRASH-D", statement, "20.00")];
            let change = meta("bank-crash-import", "agent");
            let report = ledger
                .seal_bank_batch(&BankBatch {
                    artifact: statement,
                    entries: &entries,
                    unbooked: &[],
                    backfill: &[],
                    actor: &change.actor.id,
                    policy_set: "fi.core.2026-01@stub",
                    event_key_prefix: "bank-import:crash:test:",
                    change: Some(&change),
                })
                .unwrap();
            let owner = VoucherId::parse(
                report.results[0]
                    .voucher
                    .as_ref()
                    .unwrap()
                    .voucher_id
                    .as_deref()
                    .unwrap(),
            )
            .unwrap();
            let snapshot = snapshot(&ledger, &owner);
            let key = "bank-import:crash:test:CRASH-D";
            set_crash_point(point);
            let outcome = ledger.dismiss_bank_event(&BankExceptionRequest {
                change: meta("bank-crash-dismiss", "human"),
                event_key: key.into(),
                voucher: snapshot,
            });
            set_crash_point(0);
            let reopened =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            let verify = reopened.verify_journal().unwrap();
            assert!(verify.ok, "point {point}");
            let event = reopened.journal_bank_event(key).unwrap().unwrap();
            if point <= 32 {
                assert!(outcome.is_err(), "point {point}");
                assert!(event.voucher_id.is_some(), "point {point}");
                assert_eq!(
                    reopened.journal_voucher(&owner).unwrap().unwrap().state,
                    "live"
                );
            } else {
                assert_eq!(event.voucher_id, None, "point {point}");
                assert_eq!(
                    reopened.journal_voucher(&owner).unwrap().unwrap().state,
                    "void"
                );
            }
        }
    }

    #[test]
    fn bank_refusal_crash_changes_only_the_rejection_log() {
        for point in 41..=44u8 {
            let home = tempfile::tempdir().unwrap();
            let ledger = init(home.path());
            let statement = ledger.attach_artifact(b"<crash refusal/>").unwrap();
            let entries = [new_entry("CRASH-R", statement, "20.00")];
            let change = meta("bank-crash-import-r", "agent");
            let report = ledger
                .seal_bank_batch(&BankBatch {
                    artifact: statement,
                    entries: &entries,
                    unbooked: &[],
                    backfill: &[],
                    actor: &change.actor.id,
                    policy_set: "fi.core.2026-01@stub",
                    event_key_prefix: "bank-import:crash:test:",
                    change: Some(&change),
                })
                .unwrap();
            let owner = VoucherId::parse(
                report.results[0]
                    .voucher
                    .as_ref()
                    .unwrap()
                    .voucher_id
                    .as_deref()
                    .unwrap(),
            )
            .unwrap();
            let before = ledger.verify_journal().unwrap();
            set_crash_point(point);
            let err = ledger
                .dismiss_bank_event(&BankExceptionRequest {
                    change: meta("bank-crash-agent-dismiss", "agent"),
                    event_key: "bank-import:crash:test:CRASH-R".into(),
                    voucher: snapshot(&ledger, &owner),
                })
                .unwrap_err();
            set_crash_point(0);
            assert_eq!(err.error_code(), "STORE_ERROR", "point {point}");
            let reopened =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            let after = reopened.verify_journal().unwrap();
            assert!(after.ok, "point {point}");
            assert_eq!(after.changeset_seq, before.changeset_seq, "point {point}");
            assert_eq!(
                after.rejection_seq,
                if point <= 42 {
                    before.rejection_seq
                } else {
                    before.rejection_seq + 1
                },
                "point {point}"
            );
            assert_eq!(
                reopened.journal_voucher(&owner).unwrap().unwrap().state,
                "live"
            );
        }
    }
}
