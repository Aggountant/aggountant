//! Process references, dependencies and natural-key resolution on the gated
//! editable-voucher journal (R5).
//!
//! A process effect that posts a voucher records its producer, run key, exact
//! entry snapshot and pending state in the same changeset as the voucher. The
//! pending state protects the voucher while the dependent process effect is
//! still missing; a completed effect stays as the permanent producer record.
//! Explicit dependencies (obligations, matched receipts, attributions, payroll
//! and correction markers) protect a voucher from generic change and name the
//! run or obligation in the refusal.

use std::collections::BTreeSet;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use aggountant_model::{Hash, VoucherDraft, VoucherSnapshot};

use crate::error::LedgerError;
use crate::store::voucher_journal::{
    read_content_opt, read_entry_body, read_registry_opt, read_v2_body, view_by_id_current,
    JournalVoucherView, OpBuilder, RegistryRow, Reject,
};

const FORMAT_VERSION: u64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessDependencyKind {
    Attribution,
    Obligation,
    MatchedReceipt,
    Proposal,
    Payroll,
    YearClose,
    Correction,
}

impl ProcessDependencyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Attribution => "Attribution",
            Self::Obligation => "Obligation",
            Self::MatchedReceipt => "MatchedReceipt",
            Self::Proposal => "Proposal",
            Self::Payroll => "Payroll",
            Self::YearClose => "YearClose",
            Self::Correction => "Correction",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessDependencySpec {
    pub id: String,
    pub kind: ProcessDependencyKind,
    pub reference: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessBinding {
    pub run_id: String,
    pub effect_key: String,
    pub resume_key: String,
    pub kind: String,
    #[serde(default)]
    pub dependencies: Vec<ProcessDependencySpec>,
}

#[derive(Debug, Clone)]
pub struct CreateProcessVoucherRequest {
    pub change: crate::store::voucher_journal::VoucherChangeMeta,
    pub draft: VoucherDraft,
    pub natural_keys: Vec<String>,
    pub producer: String,
    pub policy_set: aggountant_domain::PolicySet,
    pub source_fingerprint: Option<String>,
    pub binding: ProcessBinding,
}

#[derive(Debug, Clone)]
pub struct ProcessVoucherResult {
    pub changeset_seq: u64,
    pub changeset_hash: String,
    pub request_id: String,
    pub replayed: bool,
    pub posted: bool,
    pub original: JournalVoucherView,
    pub current_entries: Vec<JournalVoucherView>,
    pub retired: bool,
}

#[derive(Debug, Clone)]
pub struct JournalKeyLookup {
    pub key: String,
    pub original: JournalVoucherView,
    pub current_entries: Vec<JournalVoucherView>,
    pub retired: bool,
}

#[derive(Debug, Clone)]
pub struct DependencyRow {
    pub dep_id: String,
    pub entry_id: String,
    pub document_id: String,
    pub slot_id: String,
    pub snapshot_version: u64,
    pub snapshot_hash: Hash,
    pub kind: ProcessDependencyKind,
    pub reference: String,
    pub state: String,
    pub origin_cs: u64,
    pub released_cs: Option<u64>,
}

impl DependencyRow {
    pub fn to_value(&self) -> Value {
        json!({
            "dep_id": self.dep_id,
            "entry_id": self.entry_id,
            "document_id": self.document_id,
            "slot_id": self.slot_id,
            "snapshot_version": self.snapshot_version,
            "snapshot_hash": self.snapshot_hash.to_hex(),
            "kind": self.kind.as_str(),
            "reference": self.reference,
            "state": self.state,
            "origin_cs": self.origin_cs,
            "released_cs": self.released_cs,
        })
    }
}

fn validate_process_token(value: &str, what: &str, max: usize) -> Result<(), LedgerError> {
    if value.trim().is_empty() || value.len() > max || value.chars().any(char::is_control) {
        return Err(LedgerError::InvalidChangeRequest(format!(
            "{what} must be non-blank, at most {max} bytes and contain no control characters"
        )));
    }
    Ok(())
}

pub(crate) fn validate_binding(
    binding: &ProcessBinding,
    natural_keys: &[String],
) -> Result<(), LedgerError> {
    validate_process_token(&binding.run_id, "process run_id", 200)?;
    validate_process_token(&binding.effect_key, "process effect_key", 200)?;
    validate_process_token(&binding.resume_key, "process resume_key", 500)?;
    validate_process_token(&binding.kind, "process kind", 200)?;
    if !natural_keys.iter().any(|k| k == &binding.resume_key) {
        return Err(LedgerError::InvalidChangeRequest(format!(
            "process resume key {:?} is not one of the create's natural keys",
            binding.resume_key
        )));
    }
    let mut seen = std::collections::BTreeSet::new();
    for dep in &binding.dependencies {
        validate_process_token(&dep.id, "dependency id", 200)?;
        validate_process_token(&dep.reference, "dependency reference", 500)?;
        if !seen.insert(dep.id.as_str()) {
            return Err(LedgerError::InvalidChangeRequest(format!(
                "duplicate dependency id {:?} in one process effect",
                dep.id
            )));
        }
    }
    Ok(())
}

/// Dependencies implied by a create request itself: structured corrections are
/// permanent, and a payroll proposal key protects the voucher sealed from it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn insert_create_dependencies(
    tx: &Connection,
    entry_id: &str,
    document_id: &str,
    slot_id: &str,
    content_hash: Hash,
    draft: &VoucherDraft,
    natural_keys: &[String],
    cs_seq: u64,
) -> Result<Vec<DependencyRow>, LedgerError> {
    let mut rows = Vec::new();
    if let Some(target) = draft.corrects() {
        rows.push(DependencyRow {
            dep_id: format!("correction:{entry_id}"),
            entry_id: entry_id.to_string(),
            document_id: document_id.to_string(),
            slot_id: slot_id.to_string(),
            snapshot_version: 1,
            snapshot_hash: content_hash,
            kind: ProcessDependencyKind::Correction,
            reference: format!("structured correction of {}", target.id()),
            state: "open".into(),
            origin_cs: cs_seq,
            released_cs: None,
        });
    }
    for (index, key) in natural_keys.iter().enumerate() {
        if key.starts_with("hourly-pay:") {
            rows.push(DependencyRow {
                dep_id: format!("payroll:{entry_id}:{index}"),
                entry_id: entry_id.to_string(),
                document_id: document_id.to_string(),
                slot_id: slot_id.to_string(),
                snapshot_version: 1,
                snapshot_hash: content_hash,
                kind: ProcessDependencyKind::Payroll,
                reference: key.clone(),
                state: "open".into(),
                origin_cs: cs_seq,
                released_cs: None,
            });
        }
    }
    for row in &rows {
        insert_dependency(tx, row)?;
    }
    Ok(rows)
}

fn insert_dependency(tx: &Connection, row: &DependencyRow) -> Result<(), LedgerError> {
    let exists: Option<String> = tx
        .query_row(
            "SELECT dep_id FROM voucher_dependency WHERE dep_id = ?1",
            params![row.dep_id],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_some() {
        return Err(LedgerError::VoucherStateConflict(format!(
            "dependency {:?} is already recorded",
            row.dep_id
        )));
    }
    tx.execute(
        "INSERT INTO voucher_dependency(dep_id, entry_id, document_id, slot_id,
            snapshot_version, snapshot_hash, kind, reference, state, origin_cs, released_cs)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            row.dep_id,
            row.entry_id,
            row.document_id,
            row.slot_id,
            row.snapshot_version as i64,
            row.snapshot_hash.as_bytes().as_slice(),
            row.kind.as_str(),
            row.reference,
            row.state,
            row.origin_cs as i64,
            row.released_cs.map(|v| v as i64),
        ],
    )?;
    Ok(())
}

/// Append the process effect and its explicit dependencies to a create changeset.
/// The voucher was just created in the same savepoint.
pub(crate) fn append_process_effect(
    builder: &mut OpBuilder<'_>,
    binding: &ProcessBinding,
    created_entry: &str,
    natural_keys: &[String],
    producer: &str,
    cs_seq: u64,
) -> Result<(), Reject> {
    let target = format!("fiscal:voucher:{created_entry}");
    let registry = read_registry_opt(builder.tx, created_entry)
        .map_err(|e| builder.reject(e, target.clone()))?
        .ok_or_else(|| {
            builder.reject(
                LedgerError::Store(format!("process voucher {created_entry} vanished")),
                target.clone(),
            )
        })?;
    let content = read_content_opt(builder.tx, registry.content_seq)
        .map_err(|e| builder.reject(e, target.clone()))?
        .ok_or_else(|| {
            builder.reject(
                LedgerError::Store(format!("process voucher {created_entry} content missing")),
                target.clone(),
            )
        })?;
    let slot_id = registry.slot_id.clone().ok_or_else(|| {
        builder.reject(
            LedgerError::VoucherStateConflict("process voucher has no slot".into()),
            target.clone(),
        )
    })?;
    let snapshot_version = registry.version;
    let snapshot_hash = content.hash;
    let exists: Option<String> = builder
        .tx
        .query_row(
            "SELECT state FROM process_effect
             WHERE run_id = ?1 AND effect_key = ?2 AND resume_key = ?3",
            params![binding.run_id, binding.effect_key, binding.resume_key],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    if exists.is_some() {
        return Err(builder.reject(
            LedgerError::VoucherStateConflict(format!(
                "process effect {} of run {} for {:?} is already recorded",
                binding.effect_key, binding.run_id, binding.resume_key
            )),
            target.clone(),
        ));
    }
    builder
        .tx
        .execute(
            "INSERT INTO process_effect(run_id, effect_key, resume_key, producer, kind,
                entry_id, document_id, slot_id, snapshot_version, snapshot_hash, state,
                origin_cs, completed_cs)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'pending', ?11, NULL)",
            params![
                binding.run_id,
                binding.effect_key,
                binding.resume_key,
                producer,
                binding.kind,
                created_entry,
                registry.document_id,
                slot_id,
                snapshot_version as i64,
                snapshot_hash.as_bytes().as_slice(),
                cs_seq as i64,
            ],
        )
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    let mut dependency_values = Vec::new();
    for spec in &binding.dependencies {
        let row = DependencyRow {
            dep_id: spec.id.clone(),
            entry_id: created_entry.to_string(),
            document_id: registry.document_id.clone(),
            slot_id: slot_id.clone(),
            snapshot_version,
            snapshot_hash,
            kind: spec.kind,
            reference: spec.reference.clone(),
            state: "open".into(),
            origin_cs: cs_seq,
            released_cs: None,
        };
        insert_dependency(builder.tx, &row).map_err(|e| builder.reject(e, target.clone()))?;
        dependency_values.push(row.to_value());
    }
    let payload = json!({
        "format_version": FORMAT_VERSION,
        "run_id": binding.run_id,
        "effect_key": binding.effect_key,
        "resume_key": binding.resume_key,
        "producer": producer,
        "kind": binding.kind,
        "entry_id": created_entry,
        "document_id": registry.document_id,
        "slot_id": slot_id,
        "snapshot": {
            "id": created_entry,
            "version": snapshot_version,
            "content_hash": snapshot_hash.to_hex(),
        },
        "natural_keys": natural_keys,
        "state": "pending",
        "origin_cs": cs_seq,
        "dependencies": dependency_values,
    });
    builder.push_op(None, "process.effect", payload);
    Ok(())
}

/// Record a process effect and newly supplied dependencies against a voucher
/// already bound under the process key (a repeated run adopting the current
/// single live entry). Written in its own atomic changeset.
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_adopt_process(
    builder: &mut OpBuilder<'_>,
    binding: &ProcessBinding,
    producer: &str,
    entry_id: &str,
    missing_dependencies: &[ProcessDependencySpec],
    cs_seq: u64,
) -> Result<(), Reject> {
    let target = format!("fiscal:voucher:{entry_id}");
    validate_binding(binding, std::slice::from_ref(&binding.resume_key))
        .map_err(|e| builder.reject(e, target.clone()))?;
    let registry = read_registry_opt(builder.tx, entry_id)
        .map_err(|e| builder.reject(e, target.clone()))?
        .ok_or_else(|| {
            builder.reject(
                LedgerError::VoucherNotFound(format!("no voucher exists with id {entry_id}")),
                target.clone(),
            )
        })?;
    if registry.state != "live" {
        return Err(builder.reject(
            LedgerError::VoucherStateConflict(format!(
                "voucher {entry_id} is {}; a process effect cannot adopt a retired entry",
                registry.state
            )),
            target.clone(),
        ));
    }
    let content = read_content_opt(builder.tx, registry.content_seq)
        .map_err(|e| builder.reject(e, target.clone()))?
        .ok_or_else(|| {
            builder.reject(
                LedgerError::Store(format!("voucher {entry_id} content missing")),
                target.clone(),
            )
        })?;
    let slot_id = registry.slot_id.clone().ok_or_else(|| {
        builder.reject(
            LedgerError::VoucherStateConflict("process voucher has no slot".into()),
            target.clone(),
        )
    })?;
    let exists: Option<String> = builder
        .tx
        .query_row(
            "SELECT state FROM process_effect
             WHERE run_id = ?1 AND effect_key = ?2 AND resume_key = ?3",
            params![binding.run_id, binding.effect_key, binding.resume_key],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    if exists.is_some() {
        return Err(builder.reject(
            LedgerError::VoucherStateConflict(format!(
                "process effect {} of run {} for {:?} is already recorded",
                binding.effect_key, binding.run_id, binding.resume_key
            )),
            target.clone(),
        ));
    }
    let snapshot_version = registry.version;
    let snapshot_hash = content.hash;
    builder
        .tx
        .execute(
            "INSERT INTO process_effect(run_id, effect_key, resume_key, producer, kind,
                entry_id, document_id, slot_id, snapshot_version, snapshot_hash, state,
                origin_cs, completed_cs)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'pending', ?11, NULL)",
            params![
                binding.run_id,
                binding.effect_key,
                binding.resume_key,
                producer,
                binding.kind,
                entry_id,
                registry.document_id,
                slot_id,
                snapshot_version as i64,
                snapshot_hash.as_bytes().as_slice(),
                cs_seq as i64,
            ],
        )
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    let mut dependency_values = Vec::new();
    for spec in missing_dependencies {
        let row = DependencyRow {
            dep_id: spec.id.clone(),
            entry_id: entry_id.to_string(),
            document_id: registry.document_id.clone(),
            slot_id: slot_id.clone(),
            snapshot_version,
            snapshot_hash,
            kind: spec.kind,
            reference: spec.reference.clone(),
            state: "open".into(),
            origin_cs: cs_seq,
            released_cs: None,
        };
        insert_dependency(builder.tx, &row).map_err(|e| builder.reject(e, target.clone()))?;
        dependency_values.push(row.to_value());
    }
    let payload = json!({
        "format_version": FORMAT_VERSION,
        "run_id": binding.run_id,
        "effect_key": binding.effect_key,
        "resume_key": binding.resume_key,
        "producer": producer,
        "kind": binding.kind,
        "entry_id": entry_id,
        "document_id": registry.document_id,
        "slot_id": slot_id,
        "snapshot": {
            "id": entry_id,
            "version": snapshot_version,
            "content_hash": snapshot_hash.to_hex(),
        },
        "state": "pending",
        "origin_cs": cs_seq,
        "dependencies": dependency_values,
    });
    builder.push_op(None, "process.adopt", payload);
    Ok(())
}

/// A short hint naming any recorded process run whose effect used this resume key.
pub(crate) fn resume_hint(conn: &Connection, resume_key: &str) -> Result<String, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT run_id, effect_key, state FROM process_effect
         WHERE resume_key = ?1 ORDER BY origin_cs DESC",
    )?;
    let rows = stmt
        .query_map(params![resume_key], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if rows.is_empty() {
        return Ok(String::new());
    }
    let listed: Vec<String> = rows
        .iter()
        .map(|(run, effect, state)| format!("run {run} effect {effect} ({state})"))
        .collect();
    Ok(format!(
        "Recorded process effect(s) for this key: {}; resume or inspect that run. ",
        listed.join(", ")
    ))
}

/// Complete pending process effect rows for one run/effect (and optional resume key).
#[allow(clippy::type_complexity)]
pub(crate) fn build_complete_process(
    builder: &mut OpBuilder<'_>,
    run_id: &str,
    effect_key: &str,
    resume_key: Option<&str>,
    cs_seq: u64,
) -> Result<(), Reject> {
    let target = format!("fiscal:process:{run_id}:{effect_key}");
    let rows: Vec<(
        String,
        String,
        String,
        String,
        String,
        String,
        u64,
        Vec<u8>,
        String,
        String,
        String,
    )> = {
        let mut stmt = builder
            .tx
            .prepare(
                "SELECT run_id, effect_key, resume_key, entry_id, document_id, slot_id,
                        snapshot_version, snapshot_hash, state, kind, producer
                 FROM process_effect
                 WHERE run_id = ?1 AND effect_key = ?2
                   AND (?3 IS NULL OR resume_key = ?3)
                 ORDER BY resume_key",
            )
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        let mapped = stmt
            .query_map(params![run_id, effect_key, resume_key], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, i64>(6)? as u64,
                    r.get::<_, Vec<u8>>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, String>(10)?,
                ))
            })
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        let mut all = Vec::new();
        for row in mapped {
            let row = row.map_err(|e| builder.reject(e.into(), target.clone()))?;
            all.push(row);
        }
        all
    };
    if rows.is_empty() {
        return Err(builder.reject(
            LedgerError::VoucherNotFound(format!(
                "no process effect {effect_key} of run {run_id} exists"
            )),
            target,
        ));
    }
    let pending: Vec<_> = rows.iter().filter(|r| r.8 == "pending").collect();
    if pending.is_empty() {
        // Caller checked all-completed before; reaching here is a conflict.
        return Err(builder.reject(
            LedgerError::VoucherStateConflict(format!(
                "process effect {effect_key} of run {run_id} is already completed"
            )),
            target,
        ));
    }
    let mut entries = Vec::new();
    for row in pending {
        let (
            run_id,
            effect_key,
            resume_key,
            entry_id,
            document_id,
            slot_id,
            version,
            hash,
            _state,
            kind,
            producer,
        ) = row;
        builder
            .tx
            .execute(
                "UPDATE process_effect SET state = 'completed', completed_cs = ?1
                 WHERE run_id = ?2 AND effect_key = ?3 AND resume_key = ?4 AND state = 'pending'",
                params![cs_seq as i64, run_id, effect_key, resume_key],
            )
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        let hash = Hash::parse_hex(&hex::encode(hash))
            .map_err(|e| builder.reject(e.into(), target.clone()))?;
        entries.push(json!({
            "run_id": run_id,
            "effect_key": effect_key,
            "resume_key": resume_key,
            "entry_id": entry_id,
            "document_id": document_id,
            "slot_id": slot_id,
            "producer": producer,
            "kind": kind,
            "snapshot_version": version,
            "snapshot_hash": hash.to_hex(),
            "completed_cs": cs_seq,
        }));
    }
    let payload = json!({
        "format_version": FORMAT_VERSION,
        "run_id": run_id,
        "effect_key": effect_key,
        "resume_key": resume_key,
        "entries": entries,
    });
    builder.push_op(None, "process.completed", payload);
    Ok(())
}

/// Release one open dependency (e.g. an obligation that was resolved).
#[allow(clippy::type_complexity)]
pub(crate) fn build_release_dependency(
    builder: &mut OpBuilder<'_>,
    dep_id: &str,
    cs_seq: u64,
) -> Result<(), Reject> {
    let target = format!("fiscal:dependency:{dep_id}");
    let row: Option<(
        String,
        String,
        String,
        String,
        String,
        u64,
        Vec<u8>,
        String,
        String,
        u64,
        Option<i64>,
    )> = builder
        .tx
        .query_row(
            "SELECT dep_id, entry_id, document_id, slot_id, kind, snapshot_version,
                    snapshot_hash, reference, state, origin_cs, released_cs
             FROM voucher_dependency WHERE dep_id = ?1",
            params![dep_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get::<_, i64>(5)? as u64,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get::<_, i64>(9)? as u64,
                    r.get::<_, Option<i64>>(10)?,
                ))
            },
        )
        .optional()
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    let Some((
        _dep_id,
        entry_id,
        document_id,
        slot_id,
        kind,
        version,
        hash,
        reference,
        state,
        origin_cs,
        _released,
    )) = row
    else {
        return Err(builder.reject(
            LedgerError::VoucherNotFound(format!("no dependency {dep_id:?} exists")),
            target,
        ));
    };
    if state == "released" {
        return Err(builder.reject(
            LedgerError::VoucherStateConflict(format!("dependency {dep_id:?} is already released")),
            target,
        ));
    }
    if kind != "Obligation" {
        return Err(builder.reject(
            LedgerError::InvalidChangeRequest(format!(
                "dependency {dep_id:?} is {kind} and is permanent; only an obligation \
                 dependency can be released"
            )),
            target,
        ));
    }
    builder
        .tx
        .execute(
            "UPDATE voucher_dependency SET state = 'released', released_cs = ?1
             WHERE dep_id = ?2 AND state = 'open'",
            params![cs_seq as i64, dep_id],
        )
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    let hash_hex = hex::encode(hash);
    let payload = json!({
        "format_version": FORMAT_VERSION,
        "dependency": {
            "dep_id": dep_id,
            "entry_id": entry_id,
            "document_id": document_id,
            "slot_id": slot_id,
            "snapshot_version": version,
            "snapshot_hash": hash_hex,
            "kind": kind,
            "reference": reference,
            "state": "released",
            "origin_cs": origin_cs,
            "released_cs": cs_seq,
        }
    });
    builder.push_op(None, "process.release", payload);
    Ok(())
}

fn blockers_for_entry(conn: &Connection, id: &str) -> Result<Vec<String>, LedgerError> {
    let mut blockers = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT run_id, effect_key, resume_key, state, kind, producer
             FROM process_effect WHERE entry_id = ?1
             ORDER BY run_id, effect_key, resume_key",
        )?;
        let rows = stmt
            .query_map(params![id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (run_id, effect_key, _resume, state, _kind, _producer) in rows {
            if state == "pending" {
                blockers.push(format!(
                    "voucher {id} is held by pending effect {effect_key} of run {run_id}; \
                     resume run {run_id} to complete that effect before changing, removing, \
                     splitting or merging this voucher"
                ));
            } else {
                blockers.push(format!(
                    "voucher {id} was produced by run {run_id} effect {effect_key}; \
                     post a correcting voucher instead of changing, removing, splitting or \
                     merging it"
                ));
            }
        }
    }
    {
        let mut stmt = conn.prepare(
            "SELECT dep_id, kind, reference FROM voucher_dependency
             WHERE entry_id = ?1 AND state = 'open' ORDER BY dep_id",
        )?;
        let rows = stmt
            .query_map(params![id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (dep_id, kind, reference) in rows {
            let way = match kind.as_str() {
                "Obligation" => format!(
                    "voucher {id} is subject to open obligation {reference}; resolve that \
                     obligation before changing or moving this voucher to another period, or \
                     post a correcting voucher"
                ),
                "Attribution" => format!(
                    "voucher {id} is attributed to {reference}; a statement-year attribution \
                     is permanent, so post a correcting voucher in an open period instead of \
                     changing or removing it"
                ),
                "MatchedReceipt" => format!(
                    "voucher {id} is the matched receipt for {reference}; a matched receipt \
                     is not removed; post a correcting voucher instead"
                ),
                "Payroll" => format!(
                    "voucher {id} carries payroll proposal key {reference}; payroll vouchers \
                     are corrected with a new voucher, not changed or removed"
                ),
                "Correction" => format!(
                    "voucher {id} is a structured correction ({reference}) and is permanent; \
                     direct a further correction at the mistake instead"
                ),
                "YearClose" => format!(
                    "voucher {id} is year-close output ({reference}); post a further \
                     correction instead of changing or removing it"
                ),
                _ => format!(
                    "voucher {id} is protected by open dependency {dep_id} ({kind}: {reference}); \
                     resolve it first or post a correcting voucher"
                ),
            };
            blockers.push(way);
        }
    }
    // Legacy numeric attribution rows migrated onto a journal home protect the
    // slot whose number they name.
    if let Some(number) = conn
        .query_row(
            "SELECT s.number FROM voucher_registry r
             JOIN voucher_slot s ON s.slot_id = r.slot_id
             WHERE r.id = ?1",
            params![id],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten()
    {
        if let Some((effective_year, run_id)) = conn
            .query_row(
                "SELECT effective_year, owning_run_id FROM adjustment_attribution
                 WHERE voucher_number = ?1",
                params![number],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        {
            blockers.push(format!(
                "voucher {id} (#{number}) is attributed to statement year {effective_year} by \
                 run {run_id} in the frozen legacy attribution log; post a correcting voucher \
                 instead of changing or removing it"
            ));
        }
    }
    Ok(blockers)
}

/// Refuse any generic change to `id` while a process effect or dependency
/// protects it.
pub(crate) fn check_entry_change_allowed(
    conn: &Connection,
    id: &str,
    operation: &str,
) -> Result<(), LedgerError> {
    let is_correction: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM voucher_dependency
             WHERE entry_id = ?1 AND kind = 'Correction' AND state = 'open'
             UNION ALL
             SELECT 1 FROM voucher_link WHERE correcting_id = ?1
             LIMIT 1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    if is_correction.is_some() {
        return Err(LedgerError::CorrectionTargetProtected(format!(
            "voucher {id} is a structured correction and is permanent; direct a further \
             correction at the mistake instead"
        )));
    }
    let blockers = blockers_for_entry(conn, id)?;
    if blockers.is_empty() {
        return Ok(());
    }
    Err(LedgerError::DependencyProtected(format!(
        "{operation} of voucher {id} is refused: {}",
        blockers.join("; ")
    )))
}

pub(crate) fn dependency_covers_entry(
    conn: &Connection,
    dep_id: &str,
    kind: &str,
    current_ids: &BTreeSet<String>,
) -> Result<bool, LedgerError> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT entry_id, state FROM voucher_dependency WHERE dep_id = ?1 AND kind = ?2",
            params![dep_id, kind],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row.is_some_and(|(entry_id, state)| state == "open" && current_ids.contains(&entry_id)))
}

/// Resolve a natural key to the original entry and the document's current live
/// entries. `None` when the key was never bound.
pub(crate) fn lookup_key(
    conn: &Connection,
    key: &str,
) -> Result<Option<JournalKeyLookup>, LedgerError> {
    let original_id: Option<String> = conn
        .query_row(
            "SELECT id FROM idempotency WHERE natural_key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?;
    let Some(original_id) = original_id else {
        return Ok(None);
    };
    let Some(original) = view_by_id_current(conn, &original_id)? else {
        return Err(LedgerError::HashChainBroken(format!(
            "idempotency key {key:?} points at missing voucher {original_id}"
        )));
    };
    let document_id = original.document_id.clone();
    let mut stmt = conn.prepare(
        "SELECT id FROM voucher_registry
         WHERE document_id = ?1 AND state = 'live'
         ORDER BY created_cs, created_idx, id",
    )?;
    let ids = stmt
        .query_map(params![document_id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut current_entries = Vec::new();
    for id in ids {
        if let Some(view) = view_by_id_current(conn, &id)? {
            current_entries.push(view);
        }
    }
    let retired = !current_entries.iter().any(|v| v.id == original.id);
    Ok(Some(JournalKeyLookup {
        key: key.to_string(),
        original,
        current_entries,
        retired,
    }))
}

pub(crate) struct ProposalCurrentEntry {
    pub id: String,
    pub document_id: String,
    pub slot_id: String,
    pub number: u64,
    pub version: u64,
    pub content_hash: String,
}

pub(crate) struct ProposalKeyState {
    pub original_entry_id: String,
    pub document_id: String,
    pub current_entries: Vec<ProposalCurrentEntry>,
    pub original_draft: VoucherDraft,
    pub source_fingerprint: Option<String>,
    pub retired: bool,
}

pub(crate) fn proposal_key_state(
    conn: &Connection,
    key: &str,
) -> Result<Option<ProposalKeyState>, LedgerError> {
    let original_id: Option<String> = conn
        .query_row(
            "SELECT id FROM idempotency WHERE natural_key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?;
    let Some(original_id) = original_id else {
        return Ok(None);
    };
    let registry = read_registry_opt(conn, &original_id)?.ok_or_else(|| {
        LedgerError::HashChainBroken(format!(
            "idempotency key {key:?} points at missing voucher {original_id}"
        ))
    })?;
    let content = read_content_opt(conn, registry.content_seq)?.ok_or_else(|| {
        LedgerError::HashChainBroken(format!("voucher {original_id} content missing"))
    })?;
    let body = read_v2_body(&content)?;
    let original_draft = body.draft();
    let mut stmt = conn.prepare(
        "SELECT r.id, r.document_id, r.slot_id, s.number, r.version, r.content_seq
         FROM voucher_registry r
         JOIN voucher_slot s ON s.slot_id = r.slot_id
         WHERE r.document_id = ?1 AND r.state = 'live'
         ORDER BY s.number, r.created_cs, r.created_idx, r.id",
    )?;
    let rows = stmt
        .query_map(params![registry.document_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)? as u64,
                r.get::<_, i64>(4)? as u64,
                r.get::<_, i64>(5)? as u64,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut current_entries = Vec::new();
    for (id, document_id, slot_id, number, version, content_seq) in rows {
        let content = read_content_opt(conn, content_seq)?
            .ok_or_else(|| LedgerError::HashChainBroken(format!("voucher {id} content missing")))?;
        current_entries.push(ProposalCurrentEntry {
            id,
            document_id,
            slot_id,
            number,
            version,
            content_hash: content.hash.to_hex(),
        });
    }
    let retired = !current_entries.iter().any(|v| v.id == original_id);
    Ok(Some(ProposalKeyState {
        original_entry_id: original_id,
        document_id: registry.document_id,
        current_entries,
        original_draft,
        source_fingerprint: content.source_fingerprint,
        retired,
    }))
}

/// Entry read by slot number, with its exact live snapshot; used by the
/// number-based attribution entry point.
pub(crate) fn live_entry_by_number(
    conn: &Connection,
    number: u64,
) -> Result<Option<(RegistryRow, Hash)>, LedgerError> {
    let slot: Option<(Option<String>,)> = conn
        .query_row(
            "SELECT current_entry_id FROM voucher_slot WHERE number = ?1",
            params![number as i64],
            |r| Ok((r.get(0)?,)),
        )
        .optional()?;
    let Some((Some(id),)) = slot else {
        return Ok(None);
    };
    let registry = read_registry_opt(conn, &id)?.ok_or_else(|| {
        LedgerError::HashChainBroken(format!("slot {number} points at missing entry {id}"))
    })?;
    if registry.state != "live" {
        return Ok(None);
    }
    let content = read_content_opt(conn, registry.content_seq)?
        .ok_or_else(|| LedgerError::HashChainBroken(format!("voucher {id} content missing")))?;
    Ok(Some((registry, content.hash)))
}

/// Validate an exact live entry snapshot for attribution/write paths.
pub(crate) fn require_live_snapshot(
    conn: &Connection,
    snapshot: &VoucherSnapshot,
) -> Result<(RegistryRow, crate::store::voucher_journal::ContentRow), LedgerError> {
    let registry = read_registry_opt(conn, snapshot.id().as_str())?.ok_or_else(|| {
        LedgerError::VoucherNotFound(format!("no voucher exists with id {}", snapshot.id()))
    })?;
    if registry.state != "live" {
        return Err(LedgerError::VoucherStateConflict(format!(
            "voucher {} is {}; an attribution requires a live ordinary entry",
            snapshot.id(),
            registry.state
        )));
    }
    let content = read_content_opt(conn, registry.content_seq)?
        .ok_or_else(|| LedgerError::Store(format!("voucher {} content missing", snapshot.id())))?;
    if registry.version != snapshot.version() || content.hash != snapshot.content_hash() {
        return Err(LedgerError::StaleBaseVersion(format!(
            "voucher {} is version {} {}, not the attributed snapshot version {} {}",
            snapshot.id(),
            registry.version,
            content.hash,
            snapshot.version(),
            snapshot.content_hash()
        )));
    }
    if matches!(
        read_entry_body(&content)?,
        aggountant_model::VoucherEntryBody::Reversal(_)
    ) {
        return Err(LedgerError::VoucherStateConflict(
            "a reversal cannot be attributed to a statement year".into(),
        ));
    }
    Ok((registry, content))
}

/// Check that `content` matches the content intent of a process create request
/// that found its natural key already bound.
pub(crate) fn create_matches_existing(
    conn: &Connection,
    original_entry_id: &str,
    draft: &VoucherDraft,
    policy_set: &str,
    producer: &str,
    source_fingerprint: Option<&str>,
) -> Result<bool, LedgerError> {
    let registry = read_registry_opt(conn, original_entry_id)?.ok_or_else(|| {
        LedgerError::HashChainBroken(format!(
            "idempotency points at missing voucher {original_entry_id}"
        ))
    })?;
    let content = read_content_opt(conn, registry.content_seq)?.ok_or_else(|| {
        LedgerError::HashChainBroken(format!("voucher {original_entry_id} content missing"))
    })?;
    let body = read_v2_body(&content)?;
    let _ = producer;
    Ok(body.draft() == *draft
        && content.policy_set == policy_set
        && content.source_fingerprint.as_deref() == source_fingerprint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::voucher_journal::VoucherChangeMeta;
    use crate::{CreateVoucherRequest, EditableVouchersGate, Ledger};
    use aggountant_domain::PolicySet;
    use aggountant_model::{
        AccountId, Currency, Date, Money, Posting, Side, VoucherDraft, VoucherId,
    };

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
    fn request(id: &str) -> CreateProcessVoucherRequest {
        CreateProcessVoucherRequest {
            change: meta(id),
            draft: draft(),
            natural_keys: vec!["process:key".into()],
            producer: "process:test".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
            binding: ProcessBinding {
                run_id: "run-1".into(),
                effect_key: "seal".into(),
                resume_key: "process:key".into(),
                kind: "test".into(),
                dependencies: vec![ProcessDependencySpec {
                    id: "obligation:obl-1".into(),
                    kind: ProcessDependencyKind::Obligation,
                    reference: "obligation obl-1".into(),
                }],
            },
        }
    }

    #[test]
    fn process_create_crash_is_all_or_nothing() {
        for point in 1..=4u8 {
            let home = tempfile::tempdir().unwrap();
            let ledger = init(home.path());
            let before = ledger.verify_journal().unwrap();
            crate::store::voucher_journal::set_crash_point(point);
            let outcome = ledger.create_process_voucher(&request("p-crash"));
            crate::store::voucher_journal::set_crash_point(0);
            let reopened =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            let after = reopened.verify_journal().unwrap();
            assert!(after.ok, "point {point}");
            if point <= 2 {
                assert!(outcome.is_err(), "point {point}");
                assert_eq!(after.changeset_seq, before.changeset_seq, "point {point}");
                assert_eq!(after.live_count, 0, "point {point}");
            } else {
                let _ = outcome;
                assert_eq!(after.live_count, 1, "point {point}");
                let view = reopened.list_journal_history().unwrap();
                // Pending process effect protects against removal after recovery.
                let id = VoucherId::parse(&view[0].id).unwrap();
                let ledger2 = reopened;
                let snap_view = ledger2.journal_voucher(&id).unwrap().unwrap();
                let snap = VoucherSnapshot::new(
                    id.clone(),
                    snap_view.version,
                    Hash::parse_hex(&snap_view.content_hash).unwrap(),
                )
                .unwrap();
                let err = ledger2
                    .edit_voucher(&crate::EditVoucherRequest {
                        change: meta("edit-after-crash"),
                        snapshot: snap,
                        draft: draft(),
                        policy_set: PolicySet::default(),
                    })
                    .unwrap_err();
                assert_ne!(err.error_code(), "STORE_ERROR", "point {point}");
            }
        }
        // Silence unused import if this test is ever simplified.
        let _ = std::any::type_name::<CreateVoucherRequest>();
    }
}
