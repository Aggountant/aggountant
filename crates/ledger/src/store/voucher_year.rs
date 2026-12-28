//! Journal-home year definitions, ID-based attributions and year seal (R5).
//!
//! Legacy numeric attributions in `adjustment_attribution` are frozen with
//! their original hashes. New attributions are null-id `year.attribute` ops
//! naming the exact live entry snapshot; year transitions and definitions are
//! their own changesets with the same one-writer retry, rejection and
//! checkpoint protocol as vouchers and periods.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};

use aggountant_model::{Date, Hash, Instant, PeriodId, VoucherSnapshot};

use crate::error::LedgerError;
use crate::period::{AdjustmentAttributionView, FiscalYearState, PeriodState};
use crate::store::sqlite_fiscal::SqliteFiscalStore;
use crate::store::sqlite_fiscal::{
    first_sealed_year_in, fiscal_year_transition_hash, load_calendar, quarters_allowed_in,
    read_fiscal_year_row, read_fiscal_year_row_opt, read_period_row,
};
use crate::store::voucher_journal::{
    canonical_json, changeset_hash, changeset_head, crash_at, header_request_digest, log_head,
    op_digest, pending_checkpoint_from_conn, promote_checkpoint, publish_checkpoint,
    read_changeset, read_changeset_by_request_id, read_content_opt, read_registry_opt,
    read_v2_body, record_rejection_in_tx, recover_checkpoint, rejection_head, validate_meta,
    JournalLock, OpBuilder, PendingOp, Reject, VoucherChangeMeta,
};
use crate::store::voucher_process::{
    live_entry_by_number, require_live_snapshot, DependencyRow, ProcessDependencyKind,
};
use crate::store::FiscalYearRow;
use crate::store::{FiscalStore, FiscalYearDefinitionRequest, FiscalYearTransitionRequest};

const FORMAT_VERSION: u64 = 1;
const YEAR_HEADER_TAG: &str = "year_change";

#[derive(Debug, Clone)]
pub struct JournalAttributionRequest {
    pub change: VoucherChangeMeta,
    pub entry: VoucherSnapshot,
    pub effective_year: i32,
    pub run_id: String,
    pub actor: String,
}

#[derive(Debug, Clone)]
pub struct JournalAttributionOutcome {
    pub changeset_seq: u64,
    pub changeset_hash: String,
    pub request_id: String,
    pub replayed: bool,
    pub entry_id: String,
    pub document_id: String,
    pub slot_id: String,
    pub number: u64,
    pub effective_year: i32,
    pub run_id: String,
    pub actor: String,
    pub ts: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}

fn reject(error: LedgerError, target: impl Into<String>) -> Reject {
    Reject {
        error,
        target: target.into(),
    }
}

enum YearChange<'a> {
    Define {
        change: &'a VoucherChangeMeta,
        req: &'a FiscalYearDefinitionRequest,
    },
    AttributeSnapshot {
        change: &'a VoucherChangeMeta,
        entry: &'a VoucherSnapshot,
        effective_year: i32,
        run_id: &'a str,
        actor: &'a str,
    },
    AttributeNumber {
        change: &'a VoucherChangeMeta,
        voucher_number: u64,
        effective_year: i32,
        run_id: &'a str,
        actor: &'a str,
    },
    Transition {
        change: &'a VoucherChangeMeta,
        req: &'a FiscalYearTransitionRequest,
    },
}

impl YearChange<'_> {
    fn change(&self) -> &VoucherChangeMeta {
        match self {
            YearChange::Define { change, .. }
            | YearChange::AttributeSnapshot { change, .. }
            | YearChange::AttributeNumber { change, .. }
            | YearChange::Transition { change, .. } => change,
        }
    }

    fn intent_value(&self) -> Result<Value, LedgerError> {
        let change = self.change();
        let base = |kind: &str| {
            json!({
                "format_version": FORMAT_VERSION,
                "kind": kind,
                "actor_kind": change.actor.kind,
                "actor_id": change.actor.id,
                "principal": change.principal,
                "reason": change.reason,
            })
        };
        Ok(match self {
            YearChange::Define { req, .. } => {
                let mut v = base("year.define");
                let obj = v.as_object_mut().expect("object");
                obj.insert("start_date".into(), json!(req.year.start().to_string()));
                obj.insert("end_date".into(), json!(req.year.end().to_string()));
                obj.insert("definition_actor".into(), json!(req.actor));
                v
            }
            YearChange::AttributeSnapshot {
                entry,
                effective_year,
                run_id,
                actor,
                ..
            } => {
                let mut v = base("year.attribute");
                let obj = v.as_object_mut().expect("object");
                obj.insert(
                    "snapshot".into(),
                    json!({
                        "id": entry.id().as_str(),
                        "version": entry.version(),
                        "content_hash": entry.content_hash().to_hex(),
                    }),
                );
                obj.insert("effective_year".into(), json!(effective_year));
                obj.insert("run_id".into(), json!(run_id));
                obj.insert("attribution_actor".into(), json!(actor));
                v
            }
            YearChange::AttributeNumber {
                voucher_number,
                effective_year,
                run_id,
                actor,
                ..
            } => {
                let mut v = base("year.attribute");
                let obj = v.as_object_mut().expect("object");
                obj.insert("voucher_number".into(), json!(voucher_number));
                obj.insert("effective_year".into(), json!(effective_year));
                obj.insert("run_id".into(), json!(run_id));
                obj.insert("attribution_actor".into(), json!(actor));
                v
            }
            YearChange::Transition { req, .. } => {
                let mut v = base("year.transition");
                let obj = v.as_object_mut().expect("object");
                obj.insert("year".into(), json!(req.year));
                obj.insert("from".into(), json!(req.from.as_str()));
                obj.insert("to".into(), json!(req.to.as_str()));
                obj.insert(
                    "required_sealed_periods".into(),
                    json!(req.required_sealed_periods),
                );
                obj.insert("statements_hash".into(), json!(req.statements_hash));
                obj.insert("asset_register_json".into(), json!(req.asset_register_json));
                obj.insert("run_id".into(), json!(req.run_id));
                obj.insert("transition_actor".into(), json!(req.actor));
                v
            }
        })
    }

    fn intent_digest(&self) -> Result<String, LedgerError> {
        Ok(sha256_hex(&canonical_json(&self.intent_value()?)?))
    }
}

struct AppliedYear {
    changeset_seq: u64,
    changeset_hash: String,
    request_id: String,
    replayed: bool,
    skipped_replay: bool,
}

fn build_define(
    builder: &mut OpBuilder<'_>,
    req: &FiscalYearDefinitionRequest,
    cs_seq: u64,
) -> Result<Option<Value>, Reject> {
    let target = format!("fiscal:year-definition:{}", req.year.start());
    let old = load_calendar(builder.tx).map_err(|e| builder.reject(e, target.clone()))?;
    if old.defined().contains(&req.year) {
        return Ok(Some(Value::Null));
    }
    let new = old
        .with_definition(req.year)
        .map_err(|e| builder.reject(LedgerError::from(e), target.clone()))?;

    // A definition may not move any ordinary entry already accepted.
    let entries: Vec<(String, Vec<u8>)> = {
        let mut stmt = builder
            .tx
            .prepare(
                "SELECT r.id, c.canonical_bytes
                 FROM voucher_registry r
                 JOIN voucher_content c ON c.seq = r.content_seq
                 WHERE r.state <> 'reversal'
                 ORDER BY r.id",
            )
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
            })
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| builder.reject(e.into(), target.clone()))?);
        }
        out
    };
    for (id, canonical) in entries {
        let owner = aggountant_model::VoucherId::parse(&id)
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        let body = aggountant_wire::decode_voucher_entry(&canonical, &owner)
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        let date = match body {
            aggountant_model::VoucherEntryBody::Ordinary(body) => body.posting_date(),
            aggountant_model::VoucherEntryBody::Reversal(_) => continue,
        };
        let before = old.year_of(date).ok().map(|y| y.year());
        let after = new.year_of(date).ok().map(|y| y.year());
        if before != after {
            let label =
                |year: Option<i32>| year.map_or("no fiscal year".to_string(), |y| y.to_string());
            return Err(builder.reject(
                LedgerError::FiscalYearConflict(format!(
                    "fiscal year {}..{} would move voucher {id} (dated {date}) from fiscal \
                     year {} to {}; a definition may not change the year of anything already \
                     accepted",
                    req.year.start(),
                    req.year.end(),
                    label(before),
                    label(after)
                )),
                target.clone(),
            ));
        }
    }

    // Years with recorded state keep their exact dates.
    let mut labels: BTreeSet<i32> = BTreeSet::new();
    {
        let mut stmt = builder
            .tx
            .prepare(
                "SELECT year FROM fiscal_year
                 UNION SELECT effective_year FROM adjustment_attribution
                 UNION SELECT effective_year FROM journal_attribution
                 ORDER BY 1",
            )
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        let rows = stmt
            .query_map([], |r| r.get::<_, i32>(0))
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        for row in rows {
            labels.insert(row.map_err(|e| builder.reject(e.into(), target.clone()))?);
        }
    }
    for year in labels {
        if old.year(year).ok() != new.year(year).ok() {
            return Err(builder.reject(
                LedgerError::FiscalYearConflict(format!(
                    "fiscal year {}..{} would change or remove fiscal year {year}, which has \
                     recorded year state or attributed adjustments",
                    req.year.start(),
                    req.year.end()
                )),
                target.clone(),
            ));
        }
    }

    // Active quarters need their calendar year to remain one calendar year.
    let active_periods: Vec<String> = {
        let mut stmt = builder
            .tx
            .prepare(
                "SELECT period_id FROM period WHERE state <> 'Open' OR vat_filed = 1
                 ORDER BY period_id",
            )
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| builder.reject(e.into(), target.clone()))?);
        }
        out
    };
    for id in active_periods {
        let period = PeriodId::parse(&id).map_err(|e| {
            builder.reject(
                LedgerError::Store(format!("invalid period_id {id:?}: {e}")),
                target.clone(),
            )
        })?;
        if !period.is_month()
            && !quarters_allowed_in(&new, period.year())
                .map_err(|e| builder.reject(e, target.clone()))?
        {
            return Err(builder.reject(
                LedgerError::FiscalYearConflict(format!(
                    "fiscal year {}..{} would put active quarter {id} in a calendar year that \
                     is not one calendar fiscal year; a fiscal year that is not a calendar year \
                     is closed by month, and a calendar year cannot mix months and quarters",
                    req.year.start(),
                    req.year.end()
                )),
                target.clone(),
            ));
        }
    }

    let ts = Instant::now().to_string();
    builder
        .tx
        .execute(
            "INSERT INTO fiscal_year_definition(start_date, end_date, actor, recorded_at)
             VALUES(?1, ?2, ?3, ?4)",
            params![
                req.year.start().to_string(),
                req.year.end().to_string(),
                req.actor,
                ts
            ],
        )
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    builder.push_op(
        None,
        "year.define",
        json!({
            "format_version": FORMAT_VERSION,
            "start_date": req.year.start().to_string(),
            "end_date": req.year.end().to_string(),
            "actor": req.actor,
            "recorded_at": ts,
            "origin_cs": cs_seq,
        }),
    );
    Ok(None)
}

#[allow(clippy::type_complexity)]
fn existing_attribution(
    tx: &Connection,
    entry_id: &str,
    number: u64,
    effective_year: i32,
    run_id: &str,
) -> Result<Option<JournalAttributionOutcome>, Reject> {
    let journal_row: Option<(i64, i64, i32, String, String, String, String, String)> = tx
        .query_row(
            "SELECT seq, number, effective_year, run_id, actor, ts, entry_id, document_id
             FROM journal_attribution WHERE entry_id = ?1 OR number = ?2
             ORDER BY seq LIMIT 1",
            params![entry_id, number as i64],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )
        .optional()
        .map_err(Reject::from)?;
    if let Some((seq, _row_number, year, row_run, row_actor, ts, row_entry, document_id)) =
        journal_row
    {
        if year == effective_year {
            let change_cs: Option<i64> = tx
                .query_row(
                    "SELECT cs FROM changeset_op WHERE kind = 'year.attribute' AND id IS NULL
                     ORDER BY cs DESC LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .optional()
                .map_err(Reject::from)?;
            let _ = (
                seq,
                row_run,
                row_actor,
                ts,
                row_entry,
                document_id,
                change_cs,
                run_id,
            );
            return Ok(Some(replayed_journal_attribution(tx, entry_id, number)?));
        }
        return Err(Reject {
            error: LedgerError::IdempotencyKeyReuse(format!(
                "voucher {entry_id} (#{number}) is already attributed to statement year {year}, \
                 cannot re-attribute to {effective_year}"
            )),
            target: format!("fiscal:attribution:{entry_id}"),
        });
    }
    let legacy: Option<(i32, String, String, String)> = tx
        .query_row(
            "SELECT effective_year, owning_run_id, actor, ts FROM adjustment_attribution
             WHERE voucher_number = ?1",
            params![number as i64],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(Reject::from)?;
    if let Some((year, legacy_run, legacy_actor, legacy_ts)) = legacy {
        if year == effective_year {
            let (document_id, slot_id) = tx
                .query_row(
                    "SELECT r.document_id, r.slot_id FROM voucher_registry r
                     JOIN voucher_slot s ON s.slot_id = r.slot_id
                     WHERE s.number = ?1 AND r.state = 'live'
                     ORDER BY r.id LIMIT 1",
                    params![number as i64],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()
                .map_err(Reject::from)?
                .unwrap_or_default();
            return Ok(Some(JournalAttributionOutcome {
                changeset_seq: 0,
                changeset_hash: Hash::zero().to_hex(),
                request_id: String::new(),
                replayed: true,
                entry_id: entry_id.to_string(),
                document_id,
                slot_id,
                number,
                effective_year: year,
                run_id: legacy_run,
                actor: legacy_actor,
                ts: legacy_ts,
            }));
        }
        return Err(Reject {
            error: LedgerError::IdempotencyKeyReuse(format!(
                "voucher {entry_id} (#{number}) is already attributed to statement year {year} \
                 in the legacy attribution log, cannot re-attribute to {effective_year}"
            )),
            target: format!("fiscal:attribution:{entry_id}"),
        });
    }
    Ok(None)
}

#[allow(clippy::type_complexity)]
fn replayed_journal_attribution(
    tx: &Connection,
    entry_id: &str,
    number: u64,
) -> Result<JournalAttributionOutcome, Reject> {
    let (seq, year, run_id, actor, ts, entry, document, slot, version, hash, origin_cs): (
        i64,
        i32,
        String,
        String,
        String,
        String,
        String,
        String,
        i64,
        Vec<u8>,
        i64,
    ) = tx
        .query_row(
            "SELECT seq, effective_year, run_id, actor, ts, entry_id, document_id, slot_id,
                    snapshot_version, snapshot_hash, origin_cs
             FROM journal_attribution WHERE entry_id = ?1",
            params![entry_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                ))
            },
        )
        .optional()
        .map_err(Reject::from)?
        .ok_or_else(|| Reject {
            error: LedgerError::Store("journal attribution replay row missing".into()),
            target: format!("fiscal:attribution:{entry_id}"),
        })?;
    let (cs_request, cs_hash) = match read_changeset(tx, origin_cs as u64) {
        Ok(cs) => (cs.request_id, cs.hash.to_hex()),
        Err(_) => (String::new(), Hash::zero().to_hex()),
    };
    let _ = (seq, version, hash);
    Ok(JournalAttributionOutcome {
        changeset_seq: origin_cs as u64,
        changeset_hash: cs_hash,
        request_id: cs_request,
        replayed: true,
        entry_id: entry,
        document_id: document,
        slot_id: slot,
        number,
        effective_year: year,
        run_id,
        actor,
        ts,
    })
}

fn build_attribute(
    builder: &mut OpBuilder<'_>,
    snapshot: &VoucherSnapshot,
    effective_year: i32,
    run_id: &str,
    actor: &str,
    cs_seq: u64,
) -> Result<(), Reject> {
    let entry_id = snapshot.id().as_str();
    let target = format!("fiscal:attribution:{entry_id}");
    let (registry, content) = require_live_snapshot(builder.tx, snapshot)
        .map_err(|e| builder.reject(e, target.clone()))?;
    let body = read_v2_body(&content).map_err(|e| builder.reject(e, target.clone()))?;
    let slot_id = registry.slot_id.clone().ok_or_else(|| {
        builder.reject(
            LedgerError::VoucherStateConflict(format!("voucher {entry_id} has no slot")),
            target.clone(),
        )
    })?;
    let slot = crate::store::voucher_journal::read_slot_opt(builder.tx, &slot_id)
        .map_err(|e| builder.reject(e, target.clone()))?
        .ok_or_else(|| {
            builder.reject(
                LedgerError::Store(format!("slot {slot_id} missing")),
                target.clone(),
            )
        })?;
    let number = slot.number.ok_or_else(|| {
        builder.reject(
            LedgerError::VoucherStateConflict(format!("slot {slot_id} has no number")),
            target.clone(),
        )
    })?;
    let calendar = load_calendar(builder.tx).map_err(|e| builder.reject(e, target.clone()))?;
    let posting_year = calendar
        .year_of(body.posting_date())
        .map_err(|e| builder.reject(e.into(), target.clone()))?
        .year();
    if effective_year > posting_year {
        return Err(builder.reject(
            LedgerError::PeriodTransitionConflict(format!(
                "cannot attribute voucher {entry_id} (posted in {posting_year}) to a later \
                 statement year {effective_year}: an adjustment belongs to an earlier or the \
                 same year, never a future one"
            )),
            target.clone(),
        ));
    }
    if let Err(error) = calendar.year(effective_year) {
        return Err(builder.reject(LedgerError::from(error), target.clone()));
    }
    if let Some(sealed) = first_sealed_year_in(builder.tx, effective_year, i32::MAX)
        .map_err(|e| builder.reject(e, target.clone()))?
    {
        return Err(builder.reject(
            LedgerError::PeriodTransitionConflict(format!(
                "cannot attribute voucher {entry_id} to statement year {effective_year}: \
                 fiscal year {sealed} (at or after {effective_year}) is Sealed (its statements \
                 are bound)"
            )),
            target.clone(),
        ));
    }
    let seq: i64 = builder
        .tx
        .query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM journal_attribution",
            [],
            |r| r.get(0),
        )
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    let ts = Instant::now().to_string();
    let snap_hash = content.hash;
    builder
        .tx
        .execute(
            "INSERT INTO journal_attribution(seq, entry_id, document_id, slot_id, number,
                snapshot_version, snapshot_hash, effective_year, run_id, actor, ts, origin_cs)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                seq,
                entry_id,
                registry.document_id,
                slot_id,
                number as i64,
                registry.version as i64,
                snap_hash.as_bytes().as_slice(),
                effective_year,
                run_id,
                actor,
                ts,
                cs_seq as i64,
            ],
        )
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    let dep = DependencyRow {
        dep_id: format!("attribution:{entry_id}"),
        entry_id: entry_id.to_string(),
        document_id: registry.document_id.clone(),
        slot_id: slot_id.clone(),
        snapshot_version: registry.version,
        snapshot_hash: snap_hash,
        kind: ProcessDependencyKind::Attribution,
        reference: format!("statement year {effective_year} by run {run_id}"),
        state: "open".into(),
        origin_cs: cs_seq,
        last_cs: cs_seq,
        released_cs: None,
        release_action: None,
        release_reason: None,
    };
    let exists: Option<String> = builder
        .tx
        .query_row(
            "SELECT dep_id FROM voucher_dependency WHERE dep_id = ?1",
            params![dep.dep_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    if exists.is_some() {
        return Err(builder.reject(
            LedgerError::VoucherStateConflict(format!(
                "voucher {entry_id} already carries an attribution dependency"
            )),
            target.clone(),
        ));
    }
    builder
        .tx
        .execute(
            "INSERT INTO voucher_dependency(dep_id, entry_id, document_id, slot_id,
                snapshot_version, snapshot_hash, kind, reference, state, origin_cs,
                last_cs, released_cs, release_action, release_reason)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'open', ?9, ?10, NULL, NULL, NULL)",
            params![
                dep.dep_id,
                dep.entry_id,
                dep.document_id,
                dep.slot_id,
                dep.snapshot_version as i64,
                dep.snapshot_hash.as_bytes().as_slice(),
                dep.kind.as_str(),
                dep.reference,
                dep.origin_cs as i64,
                dep.last_cs as i64,
            ],
        )
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    let payload = json!({
        "format_version": FORMAT_VERSION,
        "seq": seq,
        "entry_id": entry_id,
        "document_id": registry.document_id,
        "slot_id": slot_id,
        "number": number,
        "snapshot": {
            "id": entry_id,
            "version": registry.version,
            "content_hash": snap_hash.to_hex(),
        },
        "effective_year": effective_year,
        "run_id": run_id,
        "actor": actor,
        "ts": ts,
        "origin_cs": cs_seq,
        "dependency": dep.to_value(),
    });
    builder.push_op(None, "year.attribute", payload);
    Ok(())
}

fn year_members(
    tx: &Connection,
    calendar: &aggountant_model::FiscalCalendar,
    year: i32,
) -> Result<(Vec<Value>, Vec<Value>), Reject> {
    let journal_attr: BTreeMap<String, i32> = {
        let mut stmt = tx
            .prepare("SELECT entry_id, effective_year FROM journal_attribution")
            .map_err(Reject::from)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i32>(1)?)))
            .map_err(Reject::from)?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (k, v) = row.map_err(Reject::from)?;
            out.insert(k, v);
        }
        out
    };
    let legacy_attr: BTreeMap<u64, i32> = {
        let mut stmt = tx
            .prepare("SELECT voucher_number, effective_year FROM adjustment_attribution")
            .map_err(Reject::from)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i32>(1)?))
            })
            .map_err(Reject::from)?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (k, v) = row.map_err(Reject::from)?;
            out.insert(k, v);
        }
        out
    };
    let rows: Vec<(String, String, String, u64, u64, u64)> = {
        let mut stmt = tx
            .prepare(
                "SELECT r.id, r.document_id, r.slot_id, s.number, r.version, r.content_seq
                 FROM voucher_registry r
                 JOIN voucher_slot s ON s.slot_id = r.slot_id
                 WHERE r.state = 'live'
                 ORDER BY s.number, r.id",
            )
            .map_err(Reject::from)?;
        let mapped = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)? as u64,
                    r.get::<_, i64>(4)? as u64,
                    r.get::<_, i64>(5)? as u64,
                ))
            })
            .map_err(Reject::from)?;
        let mut out = Vec::new();
        for row in mapped {
            out.push(row.map_err(Reject::from)?);
        }
        out
    };
    let mut source_members = Vec::new();
    let mut opening_members = Vec::new();
    for (id, document_id, slot_id, number, version, content_seq) in rows {
        let content = read_content_opt(tx, content_seq)
            .map_err(|e| reject(e, format!("fiscal:voucher:{id}")))?
            .ok_or_else(|| {
                reject(
                    LedgerError::HashChainBroken(format!("voucher {id} content missing")),
                    format!("fiscal:voucher:{id}"),
                )
            })?;
        let body = read_v2_body(&content).map_err(|e| reject(e, format!("fiscal:voucher:{id}")))?;
        let posting_date = body.posting_date();
        let posting_year = calendar
            .year_of(posting_date)
            .map_err(|e| reject(e.into(), format!("fiscal:voucher:{id}")))?
            .year();
        let effective_year = journal_attr
            .get(&id)
            .copied()
            .or_else(|| legacy_attr.get(&number).copied())
            .unwrap_or(posting_year);
        let member = json!({
            "slot_id": slot_id,
            "entry_id": id,
            "document_id": document_id,
            "number": number,
            "version": version,
            "content_hash": content.hash.to_hex(),
            "effective_year": effective_year,
            "posting_date": posting_date.to_string(),
        });
        if effective_year == year {
            source_members.push(member);
        } else if effective_year < year {
            opening_members.push(member);
        }
    }
    Ok((source_members, opening_members))
}

fn expected_close_periods(
    tx: &Connection,
    fiscal_year: &aggountant_model::FiscalYear,
) -> Result<Vec<String>, LedgerError> {
    let active: Vec<(String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT period_id, state FROM period
             WHERE state <> 'Open' OR vat_filed = 1 ORDER BY period_id",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    if !fiscal_year.is_calendar_year() {
        for (id, state) in &active {
            let period = PeriodId::parse(id)
                .map_err(|e| LedgerError::Store(format!("bad period {id}: {e}")))?;
            if !period.is_month() {
                let (first, last) = period.month_bounds();
                let overlaps = (first..=last).any(|month| {
                    Date::from_ymd(period.year(), month.into(), 1)
                        .is_ok_and(|day| fiscal_year.contains(day))
                });
                if overlaps {
                    return Err(LedgerError::PeriodTransitionConflict(format!(
                        "fiscal year {} is closed by month but quarter {id} inside it is {state}",
                        fiscal_year.year()
                    )));
                }
            }
        }
        return fiscal_year
            .month_periods()
            .map(|periods| periods.into_iter().map(|p| p.to_string()).collect())
            .map_err(LedgerError::from);
    }
    let year = fiscal_year.year();
    let uses_months = active.iter().any(|(id, _)| {
        PeriodId::parse(id).is_ok_and(|period| period.year() == year && period.is_month())
    });
    if uses_months {
        (1..=12)
            .map(|month| PeriodId::new_month(year, month).map(|p| p.to_string()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(LedgerError::from)
    } else {
        (1..=4)
            .map(|quarter| PeriodId::new(year, quarter).map(|p| p.to_string()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(LedgerError::from)
    }
}

fn build_transition(
    builder: &mut OpBuilder<'_>,
    req: &FiscalYearTransitionRequest,
    cs_seq: u64,
) -> Result<Value, Reject> {
    let target = format!("fiscal:year:{}", req.year);
    if !(req.from == FiscalYearState::Open && req.to == FiscalYearState::Sealed) {
        return Err(builder.reject(
            LedgerError::InvalidChangeRequest(
                "journal year transitions support only Open→Sealed".into(),
            ),
            target,
        ));
    }
    for pid in &req.required_sealed_periods {
        let prow =
            read_period_row(builder.tx, pid).map_err(|e| builder.reject(e, target.clone()))?;
        if prow.state != PeriodState::Sealed {
            return Err(builder.reject(
                LedgerError::PeriodNotSealed(format!(
                    "cannot seal year {}: subperiod {pid} is {} (all subperiods must be Sealed)",
                    req.year,
                    prow.state.as_str()
                )),
                target,
            ));
        }
    }
    let existing = read_fiscal_year_row_opt(builder.tx, req.year)
        .map_err(|e| builder.reject(e, target.clone()))?;
    let cur = existing.clone().unwrap_or_else(|| FiscalYearRow {
        year: req.year,
        state: FiscalYearState::Open,
        statements_hash: None,
        owning_run_id: None,
        head_seq: 0,
        head_hash: Hash::zero(),
    });
    if cur.state != req.from {
        return Err(builder.reject(
            LedgerError::PeriodTransitionConflict(format!(
                "fiscal year {} is {} (expected {}): Open→Sealed CAS matched no row (a year \
                 seal is irreversible)",
                req.year,
                cur.state.as_str(),
                req.from.as_str()
            )),
            target,
        ));
    }
    let calendar = load_calendar(builder.tx).map_err(|e| builder.reject(e, target.clone()))?;
    let fiscal_year = calendar
        .year(req.year)
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    let expected_periods = expected_close_periods(builder.tx, &fiscal_year)
        .map_err(|e| builder.reject(e, target.clone()))?;
    if req.required_sealed_periods != expected_periods {
        return Err(builder.reject(
            LedgerError::InvalidChangeRequest(format!(
                "year {} seal required periods {:?} are not the year's coverage {:?}",
                req.year, req.required_sealed_periods, expected_periods
            )),
            target.clone(),
        ));
    }
    let new_seq = cur.head_seq.checked_add(1).ok_or_else(|| {
        builder.reject(
            LedgerError::Store("fiscal-year transition sequence overflow".into()),
            target.clone(),
        )
    })?;
    let ts = Instant::now().to_string();
    let hash = fiscal_year_transition_hash(
        &cur.head_hash,
        req.year,
        new_seq,
        req.from.as_str(),
        req.to.as_str(),
        req.statements_hash.as_deref(),
        Some(req.run_id.as_str()),
        &req.actor,
        &ts,
    );
    let (prev_year_seq, _) = log_head(builder.tx, "fiscal_year_transition")
        .map_err(|e| builder.reject(e, target.clone()))?;
    let log_seq = prev_year_seq + 1;
    let (source_members, opening_members) = year_members(builder.tx, &calendar, req.year)?;
    let opening_input = match calendar.previous(&fiscal_year) {
        Ok(previous) => {
            let row = read_fiscal_year_row_opt(builder.tx, previous.year())
                .map_err(|e| builder.reject(e, target.clone()))?;
            match row {
                Some(row) => json!({
                    "prior_year": previous.year(),
                    "prior_state": row.state.as_str(),
                    "prior_head_seq": row.head_seq,
                    "prior_head_hash": row.head_hash.to_hex(),
                    "prior_statements_hash": row.statements_hash,
                }),
                None => json!({
                    "prior_year": previous.year(),
                    "prior_state": "Open",
                    "prior_head_seq": 0,
                    "prior_head_hash": Hash::zero().to_hex(),
                    "prior_statements_hash": Value::Null,
                }),
            }
        }
        Err(_) => json!({
            "prior_year": Value::Null,
            "prior_state": "None",
            "prior_head_seq": 0,
            "prior_head_hash": Hash::zero().to_hex(),
            "prior_statements_hash": Value::Null,
        }),
    };
    builder
        .tx
        .execute(
            "INSERT INTO fiscal_year_transition(year, year_seq, prev_hash, from_state,
                to_state, statements_hash, owning_run_id, actor, ts, hash)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                req.year,
                new_seq as i64,
                cur.head_hash.as_bytes().as_slice(),
                req.from.as_str(),
                req.to.as_str(),
                req.statements_hash,
                req.run_id,
                req.actor,
                ts,
                hash.as_bytes().as_slice(),
            ],
        )
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    if existing.is_some() {
        let updated = builder
            .tx
            .execute(
                "UPDATE fiscal_year SET state = ?1, statements_hash = ?2, owning_run_id = ?3,
                    head_seq = ?4, head_hash = ?5
                 WHERE year = ?6 AND state = ?7",
                params![
                    req.to.as_str(),
                    req.statements_hash,
                    req.run_id,
                    new_seq as i64,
                    hash.as_bytes().as_slice(),
                    req.year,
                    req.from.as_str(),
                ],
            )
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        if updated != 1 {
            return Err(builder.reject(
                LedgerError::CasConflict(format!(
                    "fiscal year {} moved under the writer lock during {}→{}",
                    req.year,
                    req.from.as_str(),
                    req.to.as_str()
                )),
                target.clone(),
            ));
        }
    } else {
        builder
            .tx
            .execute(
                "INSERT INTO fiscal_year(year, state, statements_hash, owning_run_id, head_seq, head_hash)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    req.year,
                    req.to.as_str(),
                    req.statements_hash,
                    req.run_id,
                    new_seq as i64,
                    hash.as_bytes().as_slice(),
                ],
            )
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
    }
    if let Some(register_json) = &req.asset_register_json {
        let exists: Option<i64> = builder
            .tx
            .query_row(
                "SELECT 1 FROM fiscal_year_asset_register WHERE year = ?1",
                params![req.year],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        if exists.is_some() {
            return Err(builder.reject(
                LedgerError::PeriodTransitionConflict(format!(
                    "fiscal year {} already has an asset register",
                    req.year
                )),
                target.clone(),
            ));
        }
        builder
            .tx
            .execute(
                "INSERT INTO fiscal_year_asset_register(year, register_json) VALUES(?1, ?2)",
                params![req.year, register_json],
            )
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
    }
    let transition_payload = json!({
        "format_version": FORMAT_VERSION,
        "year": req.year,
        "year_seq": new_seq,
        "prev_hash": cur.head_hash.to_hex(),
        "hash": hash.to_hex(),
        "log_seq": log_seq,
        "from": req.from.as_str(),
        "to": req.to.as_str(),
        "required_sealed_periods": req.required_sealed_periods,
        "statements_hash": req.statements_hash,
        "asset_register_json": req.asset_register_json,
        "run_id": req.run_id,
        "actor": req.actor,
        "ts": ts,
        "origin_cs": cs_seq,
        "source_members": source_members,
        "opening_members": opening_members,
        "opening_input": opening_input,
        "after_year": {
            "year": req.year,
            "state": req.to.as_str(),
            "statements_hash": req.statements_hash,
            "owning_run_id": req.run_id,
            "head_seq": new_seq,
            "head_hash": hash.to_hex(),
        },
    });
    builder.push_op(None, "year.transition", transition_payload);
    Ok(json!({
        "year": req.year,
        "year_seq": new_seq,
        "prev_hash": cur.head_hash.to_hex(),
        "hash": hash.to_hex(),
        "log_seq": log_seq,
        "from": req.from.as_str(),
        "to": req.to.as_str(),
        "statements_hash": req.statements_hash,
        "asset_register_json": req.asset_register_json,
        "run_id": req.run_id,
    }))
}

fn apply_year_change(
    store: &SqliteFiscalStore,
    change: YearChange<'_>,
    validate_before: bool,
) -> Result<AppliedYear, LedgerError> {
    let meta = change.change();
    validate_meta(meta)?;
    let intent_digest = change.intent_digest()?;
    let store_path = store.require_journal_path()?;
    let _file_lock = JournalLock::acquire(&store_path)?;
    let mut guard = store.conn.lock().unwrap();
    recover_checkpoint(&guard, &store_path)?;
    let mut tx = guard.transaction_with_behavior(TransactionBehavior::Immediate)?;

    if let Some(existing) = read_changeset_by_request_id(&tx, &meta.request_id)? {
        let stored_digest = header_request_digest(&existing.header)?;
        if stored_digest == intent_digest {
            tx.commit()?;
            return Ok(AppliedYear {
                changeset_seq: existing.seq,
                changeset_hash: existing.hash.to_hex(),
                request_id: meta.request_id.clone(),
                replayed: true,
                skipped_replay: false,
            });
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

    // Repeated year definition is a replay without a second changeset.
    if let YearChange::Define { req, .. } = &change {
        let calendar = load_calendar(&tx)?;
        if calendar.defined().contains(&req.year) {
            tx.commit()?;
            return Ok(AppliedYear {
                changeset_seq: 0,
                changeset_hash: Hash::zero().to_hex(),
                request_id: meta.request_id.clone(),
                replayed: true,
                skipped_replay: true,
            });
        }
    }
    // Repeated same-year attribution replays without a second changeset.
    if let YearChange::AttributeSnapshot {
        entry,
        effective_year,
        ..
    } = &change
    {
        let valid_snapshot = require_live_snapshot(&tx, entry).is_ok();
        let registry = if valid_snapshot {
            read_registry_opt(&tx, entry.id().as_str())?
        } else {
            None
        };
        if let Some(registry) = registry {
            if let Some(slot_id) = registry.slot_id.as_deref() {
                let number: Option<i64> = tx
                    .query_row(
                        "SELECT number FROM voucher_slot WHERE slot_id = ?1",
                        params![slot_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(number) = number {
                    match existing_attribution(
                        &tx,
                        entry.id().as_str(),
                        number as u64,
                        *effective_year,
                        "",
                    ) {
                        Ok(Some(_out)) => {
                            tx.commit()?;
                            return Ok(AppliedYear {
                                changeset_seq: 0,
                                changeset_hash: Hash::zero().to_hex(),
                                request_id: meta.request_id.clone(),
                                replayed: true,
                                skipped_replay: true,
                            });
                        }
                        Ok(None) => {}
                        Err(rejection) => {
                            let rollback =
                                crate::store::voucher_journal::is_storage_failure(&rejection.error);
                            if rollback {
                                return Err(rejection.error);
                            }
                            return refuse_year(tx, &store_path, meta, &intent_digest, rejection);
                        }
                    }
                }
            }
        }
    }
    if let YearChange::AttributeNumber {
        voucher_number,
        effective_year,
        ..
    } = &change
    {
        let Some((registry, _hash)) = live_entry_by_number(&tx, *voucher_number)? else {
            let error = LedgerError::VoucherNotFound(format!(
                "cannot attribute voucher {voucher_number}: no live sealed voucher"
            ));
            return refuse_year(
                tx,
                &store_path,
                meta,
                &intent_digest,
                Reject {
                    error,
                    target: format!("fiscal:attribution:{voucher_number}"),
                },
            );
        };
        match existing_attribution(&tx, &registry.id, *voucher_number, *effective_year, "") {
            Ok(Some(_out)) => {
                tx.commit()?;
                return Ok(AppliedYear {
                    changeset_seq: 0,
                    changeset_hash: Hash::zero().to_hex(),
                    request_id: meta.request_id.clone(),
                    replayed: true,
                    skipped_replay: true,
                });
            }
            Ok(None) => {}
            Err(rejection) => {
                let rollback = crate::store::voucher_journal::is_storage_failure(&rejection.error);
                if rollback {
                    return Err(rejection.error);
                }
                return refuse_year(tx, &store_path, meta, &intent_digest, rejection);
            }
        }
    }

    if validate_before {
        if let YearChange::Transition { req, .. } = &change {
            let _ = req;
            crate::store::journal_verifier::verify_journal(&tx, Some(&store_path))?;
        }
    }

    let (prev_cs_seq, prev_cs_hash) = changeset_head(&tx)?;
    let cs_seq = prev_cs_seq + 1;
    let pre_year_head = log_head(&tx, "fiscal_year_transition")?;
    let mut savepoint = tx.savepoint()?;
    let validate = |_draft: &aggountant_model::VoucherDraft,
                    _policy: &str,
                    _chart: &str|
     -> Result<(), LedgerError> { Ok(()) };
    let mut builder = OpBuilder::new(
        &savepoint,
        cs_seq,
        &intent_digest,
        &validate,
        &meta.actor.id,
    );
    let header_extra = match &change {
        YearChange::Define { req, .. } => match build_define(&mut builder, req, cs_seq) {
            Ok(Some(Value::Null)) => {
                savepoint.rollback()?;
                drop(savepoint);
                tx.commit()?;
                return Ok(AppliedYear {
                    changeset_seq: 0,
                    changeset_hash: Hash::zero().to_hex(),
                    request_id: meta.request_id.clone(),
                    replayed: true,
                    skipped_replay: true,
                });
            }
            Ok(_) => None,
            Err(rejection) => {
                let rollback = crate::store::voucher_journal::is_storage_failure(&rejection.error);
                savepoint.rollback()?;
                drop(savepoint);
                if rollback {
                    return Err(rejection.error);
                }
                return refuse_year(tx, &store_path, meta, &intent_digest, rejection);
            }
        },
        YearChange::AttributeSnapshot {
            entry,
            effective_year,
            run_id,
            actor,
            ..
        } => match build_attribute(&mut builder, entry, *effective_year, run_id, actor, cs_seq) {
            Ok(()) => None,
            Err(rejection) => {
                let rollback = crate::store::voucher_journal::is_storage_failure(&rejection.error);
                savepoint.rollback()?;
                drop(savepoint);
                if rollback {
                    return Err(rejection.error);
                }
                return refuse_year(tx, &store_path, meta, &intent_digest, rejection);
            }
        },
        YearChange::AttributeNumber {
            voucher_number,
            effective_year,
            run_id,
            actor,
            ..
        } => {
            let snapshot = match live_entry_by_number(&savepoint, *voucher_number) {
                Ok(Some((registry, hash))) => {
                    let parsed = match aggountant_model::VoucherId::parse(&registry.id) {
                        Ok(id) => id,
                        Err(e) => {
                            savepoint.rollback()?;
                            drop(savepoint);
                            return refuse_year(
                                tx,
                                &store_path,
                                meta,
                                &intent_digest,
                                Reject::from(LedgerError::from(e)),
                            );
                        }
                    };
                    match VoucherSnapshot::new(parsed, registry.version, hash) {
                        Ok(s) => s,
                        Err(e) => {
                            savepoint.rollback()?;
                            drop(savepoint);
                            return refuse_year(
                                tx,
                                &store_path,
                                meta,
                                &intent_digest,
                                Reject::from(LedgerError::from(e)),
                            );
                        }
                    }
                }
                Ok(None) => {
                    savepoint.rollback()?;
                    drop(savepoint);
                    let rejection = Reject {
                        error: LedgerError::VoucherNotFound(format!(
                            "cannot attribute voucher {voucher_number}: no live sealed voucher"
                        )),
                        target: format!("fiscal:attribution:{voucher_number}"),
                    };
                    return refuse_year(tx, &store_path, meta, &intent_digest, rejection);
                }
                Err(e) => {
                    savepoint.rollback()?;
                    drop(savepoint);
                    return Err(e);
                }
            };
            match build_attribute(
                &mut builder,
                &snapshot,
                *effective_year,
                run_id,
                actor,
                cs_seq,
            ) {
                Ok(()) => None,
                Err(rejection) => {
                    let rollback =
                        crate::store::voucher_journal::is_storage_failure(&rejection.error);
                    savepoint.rollback()?;
                    drop(savepoint);
                    if rollback {
                        return Err(rejection.error);
                    }
                    return refuse_year(tx, &store_path, meta, &intent_digest, rejection);
                }
            }
        }
        YearChange::Transition { req, .. } => match build_transition(&mut builder, req, cs_seq) {
            Ok(extra) => Some(json!({ "year_transition": extra })),
            Err(rejection) => {
                let rollback = crate::store::voucher_journal::is_storage_failure(&rejection.error);
                savepoint.rollback()?;
                drop(savepoint);
                if rollback {
                    return Err(rejection.error);
                }
                return refuse_year(tx, &store_path, meta, &intent_digest, rejection);
            }
        },
    };
    let ops: Vec<PendingOp> = std::mem::take(&mut builder.ops);
    let mut digests = Vec::with_capacity(ops.len());
    for (idx, op) in ops.iter().enumerate() {
        let payload_bytes = canonical_json(&op.payload)?;
        let digest = op_digest(op.kind, op.id.as_deref(), &payload_bytes);
        crate::store::voucher_journal::insert_op_row(
            &savepoint,
            cs_seq,
            idx as u64,
            op.kind,
            op.id.as_deref(),
            &payload_bytes,
        )?;
        digests.push(digest);
    }
    let time = Instant::now().to_string();
    let (rej_seq, rej_hash) = rejection_head(&savepoint)?;
    let (period_seq, period_hash) = log_head(&savepoint, "period_transition")?;
    // Header binds the pre-transition year head, like period_change.
    let (year_seq, year_hash) = pre_year_head;
    let (attr_seq, attr_hash) = log_head(&savepoint, "adjustment_attribution")?;
    let mut header_value = json!({
        "format_version": FORMAT_VERSION,
        "kind": YEAR_HEADER_TAG,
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
    if let Some(extra) = header_extra {
        if let (Some(dst), Some(src)) = (header_value.as_object_mut(), extra.as_object()) {
            for (k, v) in src {
                dst.insert(k.clone(), v.clone());
            }
        }
    }
    let header_bytes = canonical_json(&header_value)?;
    let cs_hash = changeset_hash(&prev_cs_hash, cs_seq, &header_bytes, &digests);
    crate::store::voucher_journal::insert_changeset_row(
        &savepoint,
        cs_seq,
        &meta.request_id,
        &header_bytes,
        &prev_cs_hash,
        &cs_hash,
    )?;
    savepoint.commit()?;
    crash_at(1)?;
    let pending = pending_checkpoint_from_conn(&tx)?;
    publish_checkpoint(&tx, &store_path, &pending)?;
    crash_at(2)?;
    tx.commit()?;
    crash_at(3)?;
    promote_checkpoint(&store_path)?;
    crash_at(4)?;
    let _ = &guard;
    Ok(AppliedYear {
        changeset_seq: cs_seq,
        changeset_hash: cs_hash.to_hex(),
        request_id: meta.request_id.clone(),
        replayed: false,
        skipped_replay: false,
    })
}

fn refuse_year(
    tx: rusqlite::Transaction<'_>,
    store_path: &std::path::Path,
    meta: &VoucherChangeMeta,
    intent_digest: &str,
    rejection: Reject,
) -> Result<AppliedYear, LedgerError> {
    record_rejection_in_tx(&tx, meta, intent_digest, &rejection)?;
    crash_at(11)?;
    let pending = pending_checkpoint_from_conn(&tx)?;
    publish_checkpoint(&tx, store_path, &pending)?;
    crash_at(12)?;
    tx.commit()?;
    crash_at(13)?;
    promote_checkpoint(store_path)?;
    crash_at(14)?;
    Err(rejection.error)
}

fn system_meta(request_id: String, actor: &str, reason: String) -> VoucherChangeMeta {
    VoucherChangeMeta {
        request_id,
        actor: crate::store::voucher_journal::VoucherChangeActor {
            kind: "system".into(),
            id: actor.to_string(),
        },
        principal: actor.to_string(),
        reason,
    }
}

pub(crate) fn apply_year_definition(
    store: &SqliteFiscalStore,
    req: &FiscalYearDefinitionRequest,
) -> Result<crate::store::DefinitionResult, LedgerError> {
    let old = store.fiscal_calendar()?;
    if old.defined().contains(&req.year) {
        return Ok(crate::store::DefinitionResult::Replayed(old));
    }
    let meta = system_meta(
        format!("year-define:{}:{}", req.year.start(), req.actor),
        &req.actor,
        format!(
            "define fiscal year {}..{}",
            req.year.start(),
            req.year.end()
        ),
    );
    apply_year_change(store, YearChange::Define { change: &meta, req }, false)?;
    Ok(crate::store::DefinitionResult::Recorded(
        store.fiscal_calendar()?,
    ))
}

pub(crate) fn apply_attribution_snapshot(
    store: &SqliteFiscalStore,
    req: &JournalAttributionRequest,
) -> Result<JournalAttributionOutcome, LedgerError> {
    let applied = apply_year_change(
        store,
        YearChange::AttributeSnapshot {
            change: &req.change,
            entry: &req.entry,
            effective_year: req.effective_year,
            run_id: &req.run_id,
            actor: &req.actor,
        },
        false,
    )?;
    let mut outcome = read_attribution_outcome(store, req.entry.id().as_str())?;
    outcome.replayed = applied.replayed || applied.skipped_replay;
    if applied.changeset_seq > 0 {
        outcome.changeset_seq = applied.changeset_seq;
        outcome.changeset_hash = applied.changeset_hash;
        outcome.request_id = applied.request_id;
    }
    Ok(outcome)
}

pub(crate) fn apply_attribution_number(
    store: &SqliteFiscalStore,
    voucher_number: u64,
    effective_year: i32,
    run_id: &str,
    actor: &str,
) -> Result<AdjustmentAttributionView, LedgerError> {
    let request_hash =
        sha256_hex(format!("attribution\0{voucher_number}\0{effective_year}\0{run_id}").as_bytes());
    let meta = system_meta(
        format!("year-attribute:{}:{}", voucher_number, &request_hash[..16]),
        actor,
        format!("attribute voucher #{voucher_number} to fiscal year {effective_year}"),
    );
    let applied = apply_year_change(
        store,
        YearChange::AttributeNumber {
            change: &meta,
            voucher_number,
            effective_year,
            run_id,
            actor,
        },
        false,
    )?;
    let mut outcome = read_attribution_by_number(store, voucher_number)?;
    outcome.replayed = applied.replayed || applied.skipped_replay;
    Ok(AdjustmentAttributionView {
        voucher_number,
        effective_year: outcome.effective_year,
        owning_run_id: outcome.run_id,
        actor: outcome.actor,
        recorded_at: outcome.ts,
        replayed: outcome.replayed,
    })
}

#[allow(clippy::type_complexity)]
fn read_attribution_outcome(
    store: &SqliteFiscalStore,
    entry_id: &str,
) -> Result<JournalAttributionOutcome, LedgerError> {
    let guard = store.conn.lock().unwrap();
    let exists: Option<i64> = guard
        .query_row(
            "SELECT 1 FROM journal_attribution WHERE entry_id = ?1",
            params![entry_id],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_none() {
        // Replay of a frozen legacy numeric attribution for this entry.
        let (number, year, run_id, actor, ts, document, slot): (
            i64,
            i32,
            String,
            String,
            String,
            String,
            String,
        ) = guard.query_row(
            "SELECT s.number, a.effective_year, a.owning_run_id, a.actor, a.ts,
                    r.document_id, r.slot_id
             FROM voucher_registry r
             JOIN voucher_slot s ON s.slot_id = r.slot_id
             JOIN adjustment_attribution a ON a.voucher_number = s.number
             WHERE r.id = ?1 AND r.state = 'live'",
            params![entry_id],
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
        )?;
        return Ok(JournalAttributionOutcome {
            changeset_seq: 0,
            changeset_hash: Hash::zero().to_hex(),
            request_id: String::new(),
            replayed: true,
            entry_id: entry_id.to_string(),
            document_id: document,
            slot_id: slot,
            number: number as u64,
            effective_year: year,
            run_id,
            actor,
            ts,
        });
    }
    let (seq, year, run_id, actor, ts, entry, document, slot, number, version, hash, origin): (
        i64,
        i32,
        String,
        String,
        String,
        String,
        String,
        String,
        i64,
        i64,
        Vec<u8>,
        i64,
    ) = guard.query_row(
        "SELECT seq, effective_year, run_id, actor, ts, entry_id, document_id, slot_id,
                number, snapshot_version, snapshot_hash, origin_cs
         FROM journal_attribution WHERE entry_id = ?1",
        params![entry_id],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
                r.get(11)?,
            ))
        },
    )?;
    let cs_seq = origin;
    let (request_id, cs_hash) = match read_changeset(&guard, cs_seq.max(1) as u64) {
        Ok(cs) => (cs.request_id, cs.hash.to_hex()),
        Err(_) => (String::new(), Hash::zero().to_hex()),
    };
    let _ = (seq, version, hash);
    Ok(JournalAttributionOutcome {
        changeset_seq: cs_seq.max(0) as u64,
        changeset_hash: cs_hash,
        request_id,
        replayed: false,
        entry_id: entry,
        document_id: document,
        slot_id: slot,
        number: number as u64,
        effective_year: year,
        run_id,
        actor,
        ts,
    })
}

fn read_attribution_by_number(
    store: &SqliteFiscalStore,
    voucher_number: u64,
) -> Result<JournalAttributionOutcome, LedgerError> {
    let guard = store.conn.lock().unwrap();
    let entry_id: Option<String> = guard
        .query_row(
            "SELECT entry_id FROM journal_attribution WHERE number = ?1",
            params![voucher_number as i64],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(entry) = entry_id {
        drop(guard);
        return read_attribution_outcome(store, &entry);
    }
    // Legacy frozen row replay.
    let (year, run_id, actor, ts): (i32, String, String, String) = guard.query_row(
        "SELECT effective_year, owning_run_id, actor, ts FROM adjustment_attribution
         WHERE voucher_number = ?1",
        params![voucher_number as i64],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    Ok(JournalAttributionOutcome {
        changeset_seq: 0,
        changeset_hash: Hash::zero().to_hex(),
        request_id: String::new(),
        replayed: true,
        entry_id: String::new(),
        document_id: String::new(),
        slot_id: String::new(),
        number: voucher_number,
        effective_year: year,
        run_id,
        actor,
        ts,
    })
}

pub(crate) fn apply_year_transition(
    store: &SqliteFiscalStore,
    req: &FiscalYearTransitionRequest,
) -> Result<FiscalYearRow, LedgerError> {
    let meta = system_meta(
        format!("year-seal:{}:{}", req.run_id, req.year),
        &req.actor,
        format!(
            "seal fiscal year {} with statements hash {}",
            req.year,
            req.statements_hash.as_deref().unwrap_or("none")
        ),
    );
    apply_year_change(store, YearChange::Transition { change: &meta, req }, true)?;
    let guard = store.conn.lock().unwrap();
    read_fiscal_year_row(&guard, req.year)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::sqlite_fiscal::attribution_hash;
    use crate::{CreateVoucherRequest, EditableVouchersGate, Ledger};
    use aggountant_domain::PolicySet;
    use aggountant_model::{
        AccountId, Currency, Date, Money, Posting, Side, VoucherDraft, VoucherId,
    };
    use rusqlite::Connection;

    fn init(home: &std::path::Path) -> Ledger {
        Ledger::init_with_gate(home, EditableVouchersGate::Enabled).unwrap()
    }
    fn meta(id: &str) -> VoucherChangeMeta {
        VoucherChangeMeta {
            request_id: id.into(),
            actor: crate::store::voucher_journal::VoucherChangeActor {
                kind: "agent".into(),
                id: "agent".into(),
            },
            principal: "Esimerkki Oy".into(),
            reason: "test".into(),
        }
    }
    fn draft() -> VoucherDraft {
        let d = Date::parse("2026-01-15").unwrap();
        let eur = Currency::new("EUR").unwrap();
        VoucherDraft::new(
            d,
            d,
            "synthetic".into(),
            vec![
                Posting {
                    account: AccountId::new("7690").unwrap(),
                    amount: Money::new(rust_decimal::Decimal::new(10000, 2), eur.clone()),
                    side: Side::Debit,
                    vat_code: None,
                },
                Posting {
                    account: AccountId::new("1910").unwrap(),
                    amount: Money::new(rust_decimal::Decimal::new(10000, 2), eur),
                    side: Side::Credit,
                    vat_code: None,
                },
            ],
            None,
        )
        .unwrap()
    }
    fn create(ledger: &Ledger) -> VoucherId {
        let result = ledger
            .create_voucher(&CreateVoucherRequest {
                change: meta("c1"),
                draft: draft(),
                natural_keys: vec!["synthetic:1".into()],
                producer: "voucher".into(),
                policy_set: PolicySet::default(),
                source_fingerprint: None,
            })
            .unwrap();
        VoucherId::parse(&result.created[0].id).unwrap()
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

    #[test]
    fn legacy_attribution_extension_after_changesets_is_refused() {
        let home = tempfile::tempdir().unwrap();
        let ledger = init(home.path());
        let id = create(&ledger);
        ledger
            .attribute_journal_voucher(&JournalAttributionRequest {
                change: meta("attr-1"),
                entry: snapshot(&ledger, &id),
                effective_year: 2026,
                run_id: "cy-1".into(),
                actor: "test".into(),
            })
            .unwrap();
        assert_eq!(ledger.verify_journal().unwrap().attribution_count, 1);
        drop(ledger);
        // Insert a valid frozen legacy numeric row after the changesets.
        let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
        let prev = Hash::zero();
        let ts = Instant::now().to_string();
        let hash = attribution_hash(&prev, 1, 1, 2026, "legacy-run", "test", &ts);
        conn.execute(
            "INSERT INTO adjustment_attribution(seq, voucher_number, effective_year, prev_hash,
                owning_run_id, actor, ts, hash)
             VALUES(1, 1, 2026, ?1, 'legacy-run', 'test', ?2, ?3)",
            rusqlite::params![prev.as_bytes().as_slice(), ts, hash.as_bytes().as_slice()],
        )
        .unwrap();
        drop(conn);
        let opened = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        let err = opened.verify_journal().unwrap_err();
        assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN");
        assert!(
            err.to_string().contains("frozen legacy attribution prefix"),
            "{err}"
        );
    }

    #[test]
    fn legacy_prefix_bound_before_changesets_folds_and_replays_with_journal_attributions() {
        let home = tempfile::tempdir().unwrap();
        let _ = init(home.path());
        // A migrated home's frozen legacy row exists before the first journal
        // changeset, which binds its exact head in the header.
        let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
        let prev = Hash::zero();
        let ts = Instant::now().to_string();
        let hash = attribution_hash(&prev, 1, 1, 2026, "legacy-run", "test", &ts);
        conn.execute(
            "INSERT INTO adjustment_attribution(seq, voucher_number, effective_year, prev_hash,
                owning_run_id, actor, ts, hash)
             VALUES(1, 1, 2026, ?1, 'legacy-run', 'test', ?2, ?3)",
            rusqlite::params![prev.as_bytes().as_slice(), ts, hash.as_bytes().as_slice()],
        )
        .unwrap();
        drop(conn);
        let ledger = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        let first = create(&ledger);
        // Repeating the legacy attribution to the same year replays from the
        // legacy table, including through the snapshot API.
        let replay = ledger
            .attribute_journal_voucher(&JournalAttributionRequest {
                change: meta("attr-replay-legacy"),
                entry: snapshot(&ledger, &first),
                effective_year: 2026,
                run_id: "legacy-run".into(),
                actor: "test".into(),
            })
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.run_id, "legacy-run");
        // A different year is refused for the same legacy-attributed voucher.
        let err = ledger
            .attribute_journal_voucher(&JournalAttributionRequest {
                change: meta("attr-replay-other-year"),
                entry: snapshot(&ledger, &first),
                effective_year: 2025,
                run_id: "other".into(),
                actor: "test".into(),
            })
            .unwrap_err();
        assert_eq!(err.error_code(), "IDEMPOTENCY_KEY_REUSE");

        // A new journal attribution on another voucher folds with the legacy one.
        let d = Date::parse("2027-01-10").unwrap();
        let eur = Currency::new("EUR").unwrap();
        let second = ledger
            .create_voucher(&CreateVoucherRequest {
                change: meta("c2"),
                draft: VoucherDraft::new(
                    d,
                    d,
                    "next year".into(),
                    vec![
                        Posting {
                            account: AccountId::new("7690").unwrap(),
                            amount: Money::new(rust_decimal::Decimal::new(50000, 2), eur.clone()),
                            side: Side::Debit,
                            vat_code: None,
                        },
                        Posting {
                            account: AccountId::new("1910").unwrap(),
                            amount: Money::new(rust_decimal::Decimal::new(50000, 2), eur),
                            side: Side::Credit,
                            vat_code: None,
                        },
                    ],
                    None,
                )
                .unwrap(),
                natural_keys: vec!["synthetic:2".into()],
                producer: "voucher".into(),
                policy_set: PolicySet::default(),
                source_fingerprint: None,
            })
            .unwrap();
        let second_id = VoucherId::parse(&second.created[0].id).unwrap();
        ledger
            .attribute_journal_voucher(&JournalAttributionRequest {
                change: meta("attr-journal"),
                entry: snapshot(&ledger, &second_id),
                effective_year: 2026,
                run_id: "cy-2".into(),
                actor: "test".into(),
            })
            .unwrap();
        let report = ledger.verify_journal().unwrap();
        assert!(report.ok);
        assert_eq!(report.attribution_count, 2);
        assert_eq!(
            ledger
                .adjustment_attribution(1)
                .unwrap()
                .unwrap()
                .effective_year,
            2026
        );
    }

    #[test]
    fn year_attribution_write_is_all_or_nothing_across_crash_boundaries() {
        for point in 1..=4u8 {
            let home = tempfile::tempdir().unwrap();
            let ledger = init(home.path());
            let id = create(&ledger);
            let before = ledger.verify_journal().unwrap();
            crate::store::voucher_journal::set_crash_point(point);
            let outcome = ledger.attribute_journal_voucher(&JournalAttributionRequest {
                change: meta("attr-crash"),
                entry: snapshot(&ledger, &id),
                effective_year: 2026,
                run_id: "cy-crash".into(),
                actor: "test".into(),
            });
            crate::store::voucher_journal::set_crash_point(0);
            let reopened =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            let after = reopened.verify_journal().unwrap();
            assert!(after.ok, "point {point}");
            if point <= 2 {
                assert!(outcome.is_err(), "point {point}");
                assert_eq!(after.changeset_seq, before.changeset_seq, "point {point}");
                assert_eq!(after.attribution_count, 0, "point {point}");
            } else {
                let _ = outcome;
                assert_eq!(after.attribution_count, 1, "point {point}");
            }
        }
    }
}
