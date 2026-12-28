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

use std::collections::{BTreeMap, BTreeSet};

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

/// What happens to an open obligation when a voucher is edited, split, merged
/// or voided. Following keeps the obligation open on the replacement entry;
/// settling releases it with a stated reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ObligationDisposition {
    Follow,
    Settle { reason: String },
}

/// What happens to an open matched receipt when a voucher is edited, split,
/// merged or voided. A matched receipt follows a replacement; only a void may
/// return it to the unmatched candidates or discard it, with a reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum MatchedReceiptDisposition {
    Follow,
    Unmatch { reason: String },
    Discard { reason: String },
}

/// Explicit statement of dependency handling for a journal change. The default
/// follows where a dependency does not change the debt and refuses where the
/// request must say what happens to an obligation or receipt.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DependencyDisposition {
    #[serde(default)]
    pub obligation: Option<ObligationDisposition>,
    #[serde(default)]
    pub matched_receipt: Option<MatchedReceiptDisposition>,
    /// For a split: the output index that carries the transferable dependencies.
    #[serde(default)]
    pub transfer_target_index: Option<usize>,
    /// For a split: per-dependency output index overrides, keyed by dep_id.
    #[serde(default)]
    pub target_indices: BTreeMap<String, usize>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalDependencyView {
    pub dep_id: String,
    pub entry_id: String,
    pub document_id: String,
    pub slot_id: String,
    pub snapshot_version: u64,
    pub snapshot_hash: String,
    pub kind: ProcessDependencyKind,
    pub reference: String,
    pub state: String,
    pub origin_cs: u64,
    pub last_cs: u64,
    pub released_cs: Option<u64>,
    pub release_action: Option<String>,
    pub release_reason: Option<String>,
}

impl DependencyRow {
    pub fn view(&self) -> JournalDependencyView {
        JournalDependencyView {
            dep_id: self.dep_id.clone(),
            entry_id: self.entry_id.clone(),
            document_id: self.document_id.clone(),
            slot_id: self.slot_id.clone(),
            snapshot_version: self.snapshot_version,
            snapshot_hash: self.snapshot_hash.to_hex(),
            kind: self.kind,
            reference: self.reference.clone(),
            state: self.state.clone(),
            origin_cs: self.origin_cs,
            last_cs: self.last_cs,
            released_cs: self.released_cs,
            release_action: self.release_action.clone(),
            release_reason: self.release_reason.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct JournalKeyLookup {
    pub key: String,
    pub original: JournalVoucherView,
    pub current_entries: Vec<JournalVoucherView>,
    pub retired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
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
    pub last_cs: u64,
    pub released_cs: Option<u64>,
    pub release_action: Option<String>,
    pub release_reason: Option<String>,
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
            "last_cs": self.last_cs,
            "released_cs": self.released_cs,
            "release_action": self.release_action,
            "release_reason": self.release_reason,
        })
    }
}

pub(crate) fn parse_dependency_row(v: &Value) -> Result<DependencyRow, LedgerError> {
    let kind_text = v
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| LedgerError::Store("dependency row lacks kind".into()))?;
    let kind = match kind_text {
        "Attribution" => ProcessDependencyKind::Attribution,
        "Obligation" => ProcessDependencyKind::Obligation,
        "MatchedReceipt" => ProcessDependencyKind::MatchedReceipt,
        "Proposal" => ProcessDependencyKind::Proposal,
        "Payroll" => ProcessDependencyKind::Payroll,
        "YearClose" => ProcessDependencyKind::YearClose,
        "Correction" => ProcessDependencyKind::Correction,
        other => {
            return Err(LedgerError::Store(format!(
                "dependency row has unknown kind {other}"
            )))
        }
    };
    let get_str = |key: &str| -> Result<String, LedgerError> {
        v.get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| LedgerError::Store(format!("dependency row lacks {key}")))
    };
    let get_opt_str = |key: &str| -> Result<Option<String>, LedgerError> {
        match v.get(key) {
            Some(Value::Null) | None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            _ => Err(LedgerError::Store(format!(
                "dependency row {key} is not a string or null"
            ))),
        }
    };
    let get_u64 = |key: &str| -> Result<u64, LedgerError> {
        v.get(key)
            .and_then(Value::as_u64)
            .ok_or_else(|| LedgerError::Store(format!("dependency row lacks {key}")))
    };
    let get_opt_u64 = |key: &str| -> Result<Option<u64>, LedgerError> {
        match v.get(key) {
            Some(Value::Null) | None => Ok(None),
            Some(Value::Number(n)) => n
                .as_u64()
                .map(Some)
                .ok_or_else(|| LedgerError::Store(format!("dependency row {key} is invalid"))),
            _ => Err(LedgerError::Store(format!(
                "dependency row {key} is not an integer or null"
            ))),
        }
    };
    let hash_hex = get_str("snapshot_hash")?;
    let snapshot_hash = Hash::parse_hex(&hash_hex)?;
    Ok(DependencyRow {
        dep_id: get_str("dep_id")?,
        entry_id: get_str("entry_id")?,
        document_id: get_str("document_id")?,
        slot_id: get_str("slot_id")?,
        snapshot_version: get_u64("snapshot_version")?,
        snapshot_hash,
        kind,
        reference: get_str("reference")?,
        state: get_str("state")?,
        origin_cs: get_u64("origin_cs")?,
        last_cs: get_u64("last_cs")?,
        released_cs: get_opt_u64("released_cs")?,
        release_action: get_opt_str("release_action")?,
        release_reason: get_opt_str("release_reason")?,
    })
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
            last_cs: cs_seq,
            released_cs: None,
            release_action: None,
            release_reason: None,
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
                last_cs: cs_seq,
                released_cs: None,
                release_action: None,
                release_reason: None,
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
            snapshot_version, snapshot_hash, kind, reference, state, origin_cs,
            last_cs, released_cs, release_action, release_reason)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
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
            row.last_cs as i64,
            row.released_cs.map(|v| v as i64),
            row.release_action,
            row.release_reason,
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
            last_cs: cs_seq,
            released_cs: None,
            release_action: None,
            release_reason: None,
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
            last_cs: cs_seq,
            released_cs: None,
            release_action: None,
            release_reason: None,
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
        u64,
        Option<i64>,
        Option<String>,
        Option<String>,
    )> = builder
        .tx
        .query_row(
            "SELECT dep_id, entry_id, document_id, slot_id, kind, snapshot_version,
                    snapshot_hash, reference, state, origin_cs, last_cs, released_cs,
                    release_action, release_reason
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
                    r.get::<_, i64>(10)? as u64,
                    r.get::<_, Option<i64>>(11)?,
                    r.get::<_, Option<String>>(12)?,
                    r.get::<_, Option<String>>(13)?,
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
        _last_cs,
        _released,
        _release_action,
        _release_reason,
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
    let action = "settled";
    let reason = "obligation resolved";
    builder
        .tx
        .execute(
            "UPDATE voucher_dependency SET state = 'released', released_cs = ?1,
                last_cs = ?1, release_action = ?2, release_reason = ?3
             WHERE dep_id = ?4 AND state = 'open'",
            params![cs_seq as i64, action, reason, dep_id],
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
            "last_cs": cs_seq,
            "released_cs": cs_seq,
            "release_action": action,
            "release_reason": reason,
        }
    });
    builder.push_op(None, "process.release", payload);
    Ok(())
}

fn blockers_for_entry(
    conn: &Connection,
    id: &str,
    allow_transferable: bool,
) -> Result<Vec<String>, LedgerError> {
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
        for (run_id, effect_key, resume, state, _kind, _producer) in rows {
            if state == "pending" {
                blockers.push(format!(
                    "voucher {id} is held by pending effect {effect_key} of run {run_id}; \
                     resume run {run_id} (resume key {resume}) to complete that effect before \
                     changing, removing, splitting or merging this voucher"
                ));
            }
            // A completed process effect is permanent provenance, not protection:
            // the run has finished and its voucher may be corrected like any other.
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
            if allow_transferable && matches!(kind.as_str(), "Obligation" | "MatchedReceipt") {
                continue;
            }
            let way = match kind.as_str() {
                "Obligation" => format!(
                    "voucher {id} is subject to open obligation {reference}; state what happens \
                     to the obligation (follow it or settle it) or resolve it before removing or \
                     moving this voucher"
                ),
                "Attribution" => format!(
                    "voucher {id} is attributed to {reference}; a statement-year attribution \
                     is permanent, so post a correcting voucher in an open period instead of \
                     changing or removing it"
                ),
                "MatchedReceipt" => format!(
                    "voucher {id} is the matched receipt for {reference}; a matched receipt \
                     follows a correction but is not removed or moved silently; void with an \
                     Unmatch or Discard disposition or post a correcting voucher"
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

/// Refuse any generic change to `id` while a pending process effect or a
/// permanent dependency protects it. Transferable dependencies are refused
/// unless the caller has planned their transfer or release in this change.
pub(crate) fn check_entry_change_allowed(
    conn: &Connection,
    id: &str,
    operation: &str,
) -> Result<(), LedgerError> {
    check_entry_change_allowed_with(conn, id, operation, false)
}

pub(crate) fn check_entry_change_allowed_with(
    conn: &Connection,
    id: &str,
    operation: &str,
    allow_transferable: bool,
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
    let blockers = blockers_for_entry(conn, id, allow_transferable)?;
    if blockers.is_empty() {
        return Ok(());
    }
    Err(LedgerError::DependencyProtected(format!(
        "{operation} of voucher {id} is refused: {}",
        blockers.join("; ")
    )))
}

/// All open dependencies attached to one entry, in deterministic order.
pub(crate) fn open_dependencies_for_entry(
    conn: &Connection,
    entry_id: &str,
) -> Result<Vec<DependencyRow>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT dep_id, entry_id, document_id, slot_id, snapshot_version, snapshot_hash,
                kind, reference, state, origin_cs, last_cs, released_cs, release_action,
                release_reason
         FROM voucher_dependency WHERE entry_id = ?1 AND state = 'open' ORDER BY dep_id",
    )?;
    let rows = stmt
        .query_map(params![entry_id], |r| {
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
    let mut out = Vec::new();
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
            origin_cs,
            last_cs,
            released_cs,
            release_action,
            release_reason,
        ) = row;
        out.push(DependencyRow {
            dep_id,
            entry_id,
            document_id,
            slot_id,
            snapshot_version: version,
            snapshot_hash: Hash::parse_hex(&hex::encode(hash))?,
            kind: parse_kind(&kind)?,
            reference,
            state,
            origin_cs,
            last_cs,
            released_cs: released_cs.map(|v| v as u64),
            release_action,
            release_reason,
        });
    }
    Ok(out)
}

fn parse_kind(kind: &str) -> Result<ProcessDependencyKind, LedgerError> {
    match kind {
        "Attribution" => Ok(ProcessDependencyKind::Attribution),
        "Obligation" => Ok(ProcessDependencyKind::Obligation),
        "MatchedReceipt" => Ok(ProcessDependencyKind::MatchedReceipt),
        "Proposal" => Ok(ProcessDependencyKind::Proposal),
        "Payroll" => Ok(ProcessDependencyKind::Payroll),
        "YearClose" => Ok(ProcessDependencyKind::YearClose),
        "Correction" => Ok(ProcessDependencyKind::Correction),
        other => Err(LedgerError::Store(format!(
            "unknown process dependency kind {other}"
        ))),
    }
}

type DependencySqlRow = (
    String,
    String,
    String,
    String,
    u64,
    Vec<u8>,
    String,
    String,
    String,
    u64,
    u64,
    Option<i64>,
    Option<String>,
    Option<String>,
);

/// Current dependency row by id (any state).
pub(crate) fn read_dependency_row(
    conn: &Connection,
    dep_id: &str,
) -> Result<Option<DependencyRow>, LedgerError> {
    let raw: Option<DependencySqlRow> = conn
        .query_row(
            "SELECT dep_id, entry_id, document_id, slot_id, snapshot_version, snapshot_hash,
                    kind, reference, state, origin_cs, last_cs, released_cs, release_action,
                    release_reason
             FROM voucher_dependency WHERE dep_id = ?1",
            params![dep_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get::<_, i64>(4)? as u64,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get::<_, i64>(9)? as u64,
                    r.get::<_, i64>(10)? as u64,
                    r.get::<_, Option<i64>>(11)?,
                    r.get(12)?,
                    r.get(13)?,
                ))
            },
        )
        .optional()?;
    let Some((
        dep_id,
        entry_id,
        document_id,
        slot_id,
        version,
        hash,
        kind,
        reference,
        state,
        origin_cs,
        last_cs,
        released_cs,
        release_action,
        release_reason,
    )) = raw
    else {
        return Ok(None);
    };
    Ok(Some(DependencyRow {
        dep_id,
        entry_id,
        document_id,
        slot_id,
        snapshot_version: version,
        snapshot_hash: Hash::parse_hex(&hex::encode(hash))?,
        kind: parse_kind(&kind)?,
        reference,
        state,
        origin_cs,
        last_cs,
        released_cs: released_cs.map(|v| v as u64),
        release_action,
        release_reason,
    }))
}

/// All dependency rows, sorted by dep_id (process reconciliation reads these).
pub(crate) fn list_dependency_rows(conn: &Connection) -> Result<Vec<DependencyRow>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT dep_id, entry_id, document_id, slot_id, snapshot_version, snapshot_hash,
                kind, reference, state, origin_cs, last_cs, released_cs, release_action,
                release_reason
         FROM voucher_dependency ORDER BY dep_id",
    )?;
    let rows: Vec<DependencySqlRow> = stmt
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
    let mut out = Vec::new();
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
            origin_cs,
            last_cs,
            released_cs,
            release_action,
            release_reason,
        ) = row;
        out.push(DependencyRow {
            dep_id,
            entry_id,
            document_id,
            slot_id,
            snapshot_version: version,
            snapshot_hash: Hash::parse_hex(&hex::encode(hash))?,
            kind: parse_kind(&kind)?,
            reference,
            state,
            origin_cs,
            last_cs,
            released_cs: released_cs.map(|v| v as u64),
            release_action,
            release_reason,
        });
    }
    Ok(out)
}

fn validate_release_reason(reason: &str, what: &str) -> Result<String, LedgerError> {
    if reason.trim().is_empty() || reason.len() > 1000 || reason.chars().any(char::is_control) {
        return Err(LedgerError::InvalidChangeRequest(format!(
            "{what} reason must be non-blank, at most 1000 bytes and contain no control characters"
        )));
    }
    Ok(reason.to_string())
}

fn draft_total_debit(draft: &VoucherDraft) -> rust_decimal::Decimal {
    let mut total = rust_decimal::Decimal::ZERO;
    for posting in draft.postings() {
        if posting.side == aggountant_model::Side::Debit {
            total += posting.amount.amount();
        }
    }
    total.normalize()
}

/// The payable (what the company owes the supplier or is owed): for a draft
/// with VAT expansions the sum of the source amounts, which is net for reverse
/// charge and gross for domestic input; without expansions the total debit is
/// the pre-expansion convention.
fn draft_payable(
    draft: &VoucherDraft,
) -> Option<(aggountant_model::Currency, rust_decimal::Decimal)> {
    let expansions = draft.vat_expansions();
    let first = expansions.first()?;
    let currency = first.source_amount().currency().clone();
    let mut total = rust_decimal::Decimal::ZERO;
    for expansion in expansions {
        if expansion.source_amount().currency() != &currency {
            return None;
        }
        total += expansion.source_amount().amount();
    }
    Some((currency, total.normalize()))
}

fn draft_amount_changed(old: &VoucherDraft, new: &VoucherDraft) -> bool {
    let old_currency = &old.postings()[0].amount.currency();
    let new_currency = &new.postings()[0].amount.currency();
    if old_currency != new_currency {
        return true;
    }
    match (draft_payable(old), draft_payable(new)) {
        (Some((old_currency, old_total)), Some((new_currency, new_total))) => {
            old_currency != new_currency || old_total != new_total
        }
        (None, None) => draft_total_debit(old) != draft_total_debit(new),
        // One side records VAT expansions and the other does not: the payable
        // cannot be compared soundly, so the debt change needs a statement.
        _ => true,
    }
}

fn draft_counterparty_changed(old: &VoucherDraft, new: &VoucherDraft) -> bool {
    old.buyer_vat_id() != new.buyer_vat_id()
}

fn posting_period_differs(old: aggountant_model::Date, new: aggountant_model::Date) -> bool {
    old.year() != new.year() || old.month() != new.month()
}

#[derive(Debug, Clone)]
pub(crate) enum DependencyPlanOutcome {
    Follow {
        target_index: usize,
    },
    Release {
        action: &'static str,
        reason: String,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct DependencyPlan {
    pub dep: DependencyRow,
    pub outcome: DependencyPlanOutcome,
}

fn permanent_blocker(id: &str, dep: &DependencyRow) -> LedgerError {
    let detail = match dep.kind {
        ProcessDependencyKind::Attribution => format!(
            "voucher {id} is attributed to {}; a statement-year attribution is permanent, so \
             post a correcting voucher in an open period instead of changing or removing it",
            dep.reference
        ),
        ProcessDependencyKind::Payroll => format!(
            "voucher {id} carries payroll proposal key {}; payroll vouchers are corrected \
             with a new voucher, not changed or removed",
            dep.reference
        ),
        ProcessDependencyKind::Correction => format!(
            "voucher {id} is a structured correction ({}) and is permanent; direct a further \
             correction at the mistake instead",
            dep.reference
        ),
        ProcessDependencyKind::YearClose => format!(
            "voucher {id} is year-close output ({}); post a further correction instead of \
             changing or removing it",
            dep.reference
        ),
        _ => format!(
            "voucher {id} is protected by open dependency {} ({}: {})",
            dep.dep_id,
            dep.kind.as_str(),
            dep.reference
        ),
    };
    LedgerError::DependencyProtected(format!("change of voucher {id} is refused: {detail}"))
}

/// Validate and plan what happens to the open dependencies of an edited entry.
pub(crate) fn plan_edit_dependencies(
    tx: &Connection,
    entry_id: &str,
    old: &VoucherDraft,
    new: &VoucherDraft,
    disposition: &DependencyDisposition,
) -> Result<Vec<DependencyPlan>, LedgerError> {
    let deps = open_dependencies_for_entry(tx, entry_id)?;
    let moved = posting_period_differs(old.posting_date(), new.posting_date());
    let amount_changed = draft_amount_changed(old, new);
    let counterparty_changed = draft_counterparty_changed(old, new);
    let mut plans = Vec::new();
    for dep in deps {
        match dep.kind {
            ProcessDependencyKind::Obligation => {
                if moved {
                    return Err(LedgerError::DependencyProtected(format!(
                        "edit of voucher {entry_id} is refused: open obligation {} cannot move to \
                         another period; settle or resolve the obligation first",
                        dep.reference
                    )));
                }
                match (
                    &disposition.obligation,
                    amount_changed || counterparty_changed,
                ) {
                    (Some(ObligationDisposition::Settle { reason }), _) => {
                        let reason = validate_release_reason(reason, "obligation settlement")?;
                        plans.push(DependencyPlan {
                            dep,
                            outcome: DependencyPlanOutcome::Release {
                                action: "settled",
                                reason,
                            },
                        });
                    }
                    (Some(ObligationDisposition::Follow), _) | (None, false) => {
                        plans.push(DependencyPlan {
                            dep,
                            outcome: DependencyPlanOutcome::Follow { target_index: 0 },
                        });
                    }
                    (None, true) => {
                        return Err(LedgerError::DependencyStatementRequired(format!(
                            "edit of voucher {entry_id} changes the amount or counterparty of \
                             open obligation {}; add \"obligation\": {{\"action\":\"follow\"}} to \
                             carry the debt with the new amount, or \"obligation\": \
                             {{\"action\":\"settle\",\"reason\":\"...\"}} to settle it",
                            dep.reference
                        )));
                    }
                }
            }
            ProcessDependencyKind::MatchedReceipt => {
                if moved {
                    return Err(LedgerError::DependencyProtected(format!(
                        "edit of voucher {entry_id} is refused: open matched receipt {} cannot \
                         move to another period",
                        dep.reference
                    )));
                }
                match &disposition.matched_receipt {
                    None | Some(MatchedReceiptDisposition::Follow) => {
                        plans.push(DependencyPlan {
                            dep,
                            outcome: DependencyPlanOutcome::Follow { target_index: 0 },
                        });
                    }
                    Some(MatchedReceiptDisposition::Unmatch { .. })
                    | Some(MatchedReceiptDisposition::Discard { .. }) => {
                        return Err(LedgerError::DependencyProtected(format!(
                            "edit of voucher {entry_id} is refused: matched receipt {} follows \
                             an edited voucher; only a void returns it to the unmatched \
                             candidates or discards it",
                            dep.reference
                        )));
                    }
                }
            }
            _ => return Err(permanent_blocker(entry_id, &dep)),
        }
    }
    Ok(plans)
}

/// Validate and plan what happens to the open dependencies of a split.
pub(crate) fn plan_split_dependencies(
    tx: &Connection,
    entry_id: &str,
    old: &VoucherDraft,
    drafts: &[VoucherDraft],
    disposition: &DependencyDisposition,
) -> Result<Vec<DependencyPlan>, LedgerError> {
    let deps = open_dependencies_for_entry(tx, entry_id)?;
    if deps.is_empty() {
        return Ok(Vec::new());
    }
    for draft in drafts {
        if posting_period_differs(old.posting_date(), draft.posting_date()) {
            return Err(LedgerError::DependencyProtected(format!(
                "split of voucher {entry_id} is refused: a part moves posting date to another \
                 period while dependencies remain open"
            )));
        }
    }
    let mut missing: Vec<String> = Vec::new();
    for dep in &deps {
        if disposition
            .target_indices
            .get(&dep.dep_id)
            .copied()
            .or(disposition.transfer_target_index)
            .is_none()
        {
            missing.push(format!("{} ({})", dep.dep_id, dep.reference));
        }
    }
    if !missing.is_empty() {
        return Err(LedgerError::DependencyStatementRequired(format!(
            "split of voucher {entry_id} has dependencies [{}] that must follow a named split \
             part; add \"transfer_target_index\": <part index> (or \"target_indices\": \
             {{\"<dependency id>\": index}}) naming the output part that carries them",
            missing.join(", ")
        )));
    }
    let mut plans = Vec::new();
    for dep in deps {
        let target = disposition
            .target_indices
            .get(&dep.dep_id)
            .copied()
            .or(disposition.transfer_target_index)
            .expect("validated target presence above");
        if target >= drafts.len() {
            return Err(LedgerError::InvalidChangeRequest(format!(
                "split dependency target {target} for {} is outside {} output drafts",
                dep.dep_id,
                drafts.len()
            )));
        }
        match dep.kind {
            ProcessDependencyKind::Obligation => {
                let selected = &drafts[target];
                let changed = draft_amount_changed(old, selected)
                    || draft_counterparty_changed(old, selected);
                match (&disposition.obligation, changed) {
                    (Some(ObligationDisposition::Settle { reason }), _) => {
                        let reason = validate_release_reason(reason, "obligation settlement")?;
                        plans.push(DependencyPlan {
                            dep,
                            outcome: DependencyPlanOutcome::Release {
                                action: "settled",
                                reason,
                            },
                        });
                    }
                    (Some(ObligationDisposition::Follow), _) | (None, false) => {
                        plans.push(DependencyPlan {
                            dep,
                            outcome: DependencyPlanOutcome::Follow {
                                target_index: target,
                            },
                        });
                    }
                    (None, true) => {
                        return Err(LedgerError::DependencyStatementRequired(format!(
                            "split of voucher {entry_id}: the named part {target} changes the \
                             amount or counterparty of open obligation {}; add \"obligation\": \
                             {{\"action\":\"follow\"}} to carry the obligation with the new \
                             amount, or \"obligation\": {{\"action\":\"settle\",\"reason\":\"...\"}} \
                             to settle it",
                            dep.reference
                        )));
                    }
                }
            }
            ProcessDependencyKind::MatchedReceipt => match &disposition.matched_receipt {
                None | Some(MatchedReceiptDisposition::Follow) => {
                    plans.push(DependencyPlan {
                        dep,
                        outcome: DependencyPlanOutcome::Follow {
                            target_index: target,
                        },
                    });
                }
                Some(MatchedReceiptDisposition::Unmatch { .. })
                | Some(MatchedReceiptDisposition::Discard { .. }) => {
                    return Err(LedgerError::DependencyProtected(format!(
                        "split of voucher {entry_id} is refused: matched receipt {} follows the \
                         named part; only a void releases it",
                        dep.reference
                    )));
                }
            },
            _ => return Err(permanent_blocker(entry_id, &dep)),
        }
    }
    Ok(plans)
}

/// Validate and plan what happens to the open dependencies of a merge.
pub(crate) fn plan_merge_dependencies(
    tx: &Connection,
    inputs: &[(String, VoucherDraft)],
    output: &VoucherDraft,
    disposition: &DependencyDisposition,
) -> Result<Vec<DependencyPlan>, LedgerError> {
    let mut collected: Vec<(String, VoucherDraft, DependencyRow)> = Vec::new();
    for (entry_id, draft) in inputs {
        for dep in open_dependencies_for_entry(tx, entry_id)? {
            collected.push((entry_id.clone(), draft.clone(), dep));
        }
    }
    let mut plans = Vec::new();
    for kind in ["Obligation", "MatchedReceipt"] {
        let group: Vec<&(String, VoucherDraft, DependencyRow)> = collected
            .iter()
            .filter(|(_, _, dep)| dep.kind.as_str() == kind)
            .collect();
        if group.len() > 1 {
            let names: Vec<String> = group
                .iter()
                .map(|(_, _, d)| format!("{} ({})", d.dep_id, d.reference))
                .collect();
            return Err(LedgerError::DependencyProtected(format!(
                "merge is refused: it would join two different {}s [{}] into one survivor, \
                 which would make the receipts or obligations untrue",
                kind.to_lowercase(),
                names.join(", ")
            )));
        }
        for (owner_id, owner_draft, dep) in group {
            if posting_period_differs(owner_draft.posting_date(), output.posting_date()) {
                return Err(LedgerError::DependencyProtected(format!(
                    "merge of voucher {owner_id} is refused: open {} {} cannot move to another \
                     period",
                    kind, dep.reference
                )));
            }
            match dep.kind {
                ProcessDependencyKind::Obligation => {
                    let changed = draft_amount_changed(owner_draft, output)
                        || draft_counterparty_changed(owner_draft, output);
                    match (&disposition.obligation, changed) {
                        (Some(ObligationDisposition::Settle { reason }), _) => {
                            let reason = validate_release_reason(reason, "obligation settlement")?;
                            plans.push(DependencyPlan {
                                dep: dep.clone(),
                                outcome: DependencyPlanOutcome::Release {
                                    action: "settled",
                                    reason,
                                },
                            });
                        }
                        (Some(ObligationDisposition::Follow), _) | (None, false) => {
                            plans.push(DependencyPlan {
                                dep: dep.clone(),
                                outcome: DependencyPlanOutcome::Follow { target_index: 0 },
                            });
                        }
                        (None, true) => {
                            return Err(LedgerError::DependencyStatementRequired(format!(
                                "merge changes the amount or counterparty of voucher {owner_id} \
                                 with open obligation {}; add \"obligation\": \
                                 {{\"action\":\"follow\"}} to carry the debt, or \"obligation\": \
                                 {{\"action\":\"settle\",\"reason\":\"...\"}} to settle it",
                                dep.reference
                            )));
                        }
                    }
                }
                ProcessDependencyKind::MatchedReceipt => match &disposition.matched_receipt {
                    None | Some(MatchedReceiptDisposition::Follow) => {
                        plans.push(DependencyPlan {
                            dep: dep.clone(),
                            outcome: DependencyPlanOutcome::Follow { target_index: 0 },
                        });
                    }
                    Some(MatchedReceiptDisposition::Unmatch { .. })
                    | Some(MatchedReceiptDisposition::Discard { .. }) => {
                        return Err(LedgerError::DependencyProtected(format!(
                            "merge is refused: matched receipt {} follows the survivor; only a \
                             void releases it",
                            dep.reference
                        )));
                    }
                },
                _ => return Err(permanent_blocker(owner_id, dep)),
            }
        }
    }
    // Permanent dependencies are refused by the retirement checks; report them here
    // too so a merge plan is complete before any retirement.
    for (owner_id, _, dep) in &collected {
        if !matches!(
            dep.kind,
            ProcessDependencyKind::Obligation | ProcessDependencyKind::MatchedReceipt
        ) {
            return Err(permanent_blocker(owner_id, dep));
        }
    }
    Ok(plans)
}

/// Validate and plan what happens to the open dependencies of a void.
pub(crate) fn plan_void_dependencies(
    tx: &Connection,
    entry_id: &str,
    disposition: &DependencyDisposition,
) -> Result<Vec<DependencyPlan>, LedgerError> {
    let deps = open_dependencies_for_entry(tx, entry_id)?;
    let mut plans = Vec::new();
    let mut problems: Vec<String> = Vec::new();
    let mut needs_statement: Vec<String> = Vec::new();
    for dep in deps {
        match dep.kind {
            ProcessDependencyKind::Obligation => match &disposition.obligation {
                Some(ObligationDisposition::Settle { reason }) => {
                    match validate_release_reason(reason, "obligation ending") {
                        Ok(reason) => plans.push(DependencyPlan {
                            dep,
                            outcome: DependencyPlanOutcome::Release {
                                action: "ended",
                                reason,
                            },
                        }),
                        Err(error) => problems.push(format!("{}: {error}", dep.reference)),
                    }
                }
                Some(ObligationDisposition::Follow) => problems.push(format!(
                    "open obligation {} cannot follow a removed voucher; use \"obligation\": \
                     {{\"action\":\"settle\",\"reason\":\"...\"}} to end it with the voucher",
                    dep.reference
                )),
                None => needs_statement.push(format!(
                    "add \"obligation\": {{\"action\":\"settle\",\"reason\":\"...\"}} to state \
                     that open obligation {} ends with the voucher",
                    dep.reference
                )),
            },
            ProcessDependencyKind::MatchedReceipt => match &disposition.matched_receipt {
                Some(MatchedReceiptDisposition::Unmatch { reason }) => {
                    match validate_release_reason(reason, "matched receipt release") {
                        Ok(reason) => plans.push(DependencyPlan {
                            dep,
                            outcome: DependencyPlanOutcome::Release {
                                action: "unmatched",
                                reason,
                            },
                        }),
                        Err(error) => problems.push(format!("{}: {error}", dep.reference)),
                    }
                }
                Some(MatchedReceiptDisposition::Discard { reason }) => {
                    match validate_release_reason(reason, "matched receipt discard") {
                        Ok(reason) => plans.push(DependencyPlan {
                            dep,
                            outcome: DependencyPlanOutcome::Release {
                                action: "discarded",
                                reason,
                            },
                        }),
                        Err(error) => problems.push(format!("{}: {error}", dep.reference)),
                    }
                }
                Some(MatchedReceiptDisposition::Follow) => problems.push(format!(
                    "matched receipt {} cannot follow a removed voucher; add \"matched_receipt\": \
                     {{\"action\":\"unmatch\",\"reason\":\"...\"}} or {{\"action\":\"discard\",\
                     \"reason\":\"...\"}}",
                    dep.reference
                )),
                None => needs_statement.push(format!(
                    "add \"matched_receipt\": {{\"action\":\"unmatch\",\"reason\":\"...\"}} to \
                     return matched receipt {} to the unmatched candidates, or \
                     {{\"action\":\"discard\",\"reason\":\"...\"}} to discard it",
                    dep.reference
                )),
            },
            _ => return Err(permanent_blocker(entry_id, &dep)),
        }
    }
    if !problems.is_empty() {
        return Err(LedgerError::DependencyProtected(format!(
            "void of voucher {entry_id} is refused: {}",
            problems.join("; ")
        )));
    }
    if !needs_statement.is_empty() {
        return Err(LedgerError::DependencyStatementRequired(format!(
            "void of voucher {entry_id} needs a statement before it can apply: {}",
            needs_statement.join("; ")
        )));
    }
    Ok(plans)
}

fn live_entry_snapshot_fields(
    tx: &Connection,
    entry_id: &str,
) -> Result<(String, String, u64, Hash), LedgerError> {
    let registry = read_registry_opt(tx, entry_id)?.ok_or_else(|| {
        LedgerError::Store(format!("dependency target entry {entry_id} does not exist"))
    })?;
    if registry.state != "live" {
        return Err(LedgerError::Store(format!(
            "dependency target entry {entry_id} is {}, not live",
            registry.state
        )));
    }
    let content = read_content_opt(tx, registry.content_seq)?
        .ok_or_else(|| LedgerError::Store(format!("entry {entry_id} content missing")))?;
    let slot_id = registry
        .slot_id
        .clone()
        .ok_or_else(|| LedgerError::Store(format!("entry {entry_id} has no slot")))?;
    Ok((
        registry.document_id,
        slot_id,
        registry.version,
        content.hash,
    ))
}

/// Move an open dependency to the replacement entry in the same document.
pub(crate) fn transfer_dependency(
    builder: &mut OpBuilder<'_>,
    dep: &DependencyRow,
    to_entry_id: &str,
) -> Result<(), Reject> {
    let target = format!("fiscal:dependency:{}", dep.dep_id);
    let (document_id, slot_id, version, hash) = live_entry_snapshot_fields(builder.tx, to_entry_id)
        .map_err(|e| builder.reject(e, target.clone()))?;
    if document_id != dep.document_id {
        return Err(builder.reject(
            LedgerError::VoucherStateConflict(format!(
                "dependency {} belongs to document {}, but entry {to_entry_id} is in document \
                 {document_id}; a dependency cannot transfer to another document",
                dep.dep_id, dep.document_id
            )),
            target,
        ));
    }
    if dep.state != "open" {
        return Err(builder.reject(
            LedgerError::VoucherStateConflict(format!(
                "dependency {} is {} and cannot transfer",
                dep.dep_id, dep.state
            )),
            target,
        ));
    }
    let to = DependencyRow {
        dep_id: dep.dep_id.clone(),
        entry_id: to_entry_id.to_string(),
        document_id: document_id.clone(),
        slot_id,
        snapshot_version: version,
        snapshot_hash: hash,
        kind: dep.kind,
        reference: dep.reference.clone(),
        state: "open".into(),
        origin_cs: dep.origin_cs,
        last_cs: builder.cs_seq,
        released_cs: None,
        release_action: None,
        release_reason: None,
    };
    let updated = builder
        .tx
        .execute(
            "UPDATE voucher_dependency SET entry_id = ?1, slot_id = ?2, snapshot_version = ?3,
                snapshot_hash = ?4, last_cs = ?5
             WHERE dep_id = ?6 AND entry_id = ?7 AND state = 'open' AND last_cs = ?8",
            params![
                to.entry_id,
                to.slot_id,
                to.snapshot_version as i64,
                to.snapshot_hash.as_bytes().as_slice(),
                to.last_cs as i64,
                dep.dep_id,
                dep.entry_id,
                dep.last_cs as i64,
            ],
        )
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    if updated != 1 {
        return Err(builder.reject(
            LedgerError::CasConflict(format!(
                "dependency {} moved under the writer lock while transferring",
                dep.dep_id
            )),
            target,
        ));
    }
    builder.push_op(
        None,
        "dependency.transfer",
        json!({
            "format_version": FORMAT_VERSION,
            "from": dep.to_value(),
            "to": to.to_value(),
        }),
    );
    Ok(())
}

/// Release an open dependency with an action and reason.
pub(crate) fn release_dependency_in_change(
    builder: &mut OpBuilder<'_>,
    dep: &DependencyRow,
    action: &str,
    reason: &str,
) -> Result<(), Reject> {
    let target = format!("fiscal:dependency:{}", dep.dep_id);
    let released = DependencyRow {
        dep_id: dep.dep_id.clone(),
        entry_id: dep.entry_id.clone(),
        document_id: dep.document_id.clone(),
        slot_id: dep.slot_id.clone(),
        snapshot_version: dep.snapshot_version,
        snapshot_hash: dep.snapshot_hash,
        kind: dep.kind,
        reference: dep.reference.clone(),
        state: "released".into(),
        origin_cs: dep.origin_cs,
        last_cs: builder.cs_seq,
        released_cs: Some(builder.cs_seq),
        release_action: Some(action.to_string()),
        release_reason: Some(reason.to_string()),
    };
    let updated = builder
        .tx
        .execute(
            "UPDATE voucher_dependency SET state = 'released', released_cs = ?1, last_cs = ?1,
                release_action = ?2, release_reason = ?3
             WHERE dep_id = ?4 AND entry_id = ?5 AND state = 'open' AND last_cs = ?6",
            params![
                builder.cs_seq as i64,
                action,
                reason,
                dep.dep_id,
                dep.entry_id,
                dep.last_cs as i64,
            ],
        )
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    if updated != 1 {
        return Err(builder.reject(
            LedgerError::CasConflict(format!(
                "dependency {} moved under the writer lock while releasing",
                dep.dep_id
            )),
            target,
        ));
    }
    builder.push_op(
        None,
        "dependency.release",
        json!({
            "format_version": FORMAT_VERSION,
            "from": dep.to_value(),
            "dependency": released.to_value(),
        }),
    );
    Ok(())
}

/// Restore a dependency to a recreated entry during an undo changeset.
pub(crate) fn restore_dependency_in_undo(
    builder: &mut OpBuilder<'_>,
    current: &DependencyRow,
    to_entry_id: &str,
    undo_of_cs: u64,
) -> Result<(), Reject> {
    let target = format!("fiscal:dependency:{}", current.dep_id);
    let (document_id, slot_id, version, hash) = live_entry_snapshot_fields(builder.tx, to_entry_id)
        .map_err(|e| builder.reject(e, target.clone()))?;
    if document_id != current.document_id {
        return Err(builder.reject(
            LedgerError::VoucherStateConflict(format!(
                "dependency {} belongs to document {}, but restored entry {to_entry_id} is in \
                 document {document_id}",
                current.dep_id, current.document_id
            )),
            target,
        ));
    }
    let restored = DependencyRow {
        dep_id: current.dep_id.clone(),
        entry_id: to_entry_id.to_string(),
        document_id,
        slot_id,
        snapshot_version: version,
        snapshot_hash: hash,
        kind: current.kind,
        reference: current.reference.clone(),
        state: "open".into(),
        origin_cs: current.origin_cs,
        last_cs: builder.cs_seq,
        released_cs: None,
        release_action: None,
        release_reason: None,
    };
    let updated = builder
        .tx
        .execute(
            "UPDATE voucher_dependency SET entry_id = ?1, slot_id = ?2, snapshot_version = ?3,
                snapshot_hash = ?4, state = 'open', last_cs = ?5, released_cs = NULL,
                release_action = NULL, release_reason = NULL
             WHERE dep_id = ?6 AND entry_id = ?7 AND state = ?8 AND last_cs = ?9",
            params![
                restored.entry_id,
                restored.slot_id,
                restored.snapshot_version as i64,
                restored.snapshot_hash.as_bytes().as_slice(),
                restored.last_cs as i64,
                current.dep_id,
                current.entry_id,
                current.state,
                current.last_cs as i64,
            ],
        )
        .map_err(|e| builder.reject(e.into(), target.clone()))?;
    if updated != 1 {
        return Err(builder.reject(
            LedgerError::CasConflict(format!(
                "dependency {} moved under the writer lock while restoring",
                current.dep_id
            )),
            target,
        ));
    }
    builder.push_op(
        None,
        "dependency.restore",
        json!({
            "format_version": FORMAT_VERSION,
            "from": current.to_value(),
            "to": restored.to_value(),
            "undo_of_cs": undo_of_cs,
        }),
    );
    Ok(())
}

/// Apply validated dependency plans after the replacement entries exist.
pub(crate) fn apply_dependency_plans(
    builder: &mut OpBuilder<'_>,
    plans: &[DependencyPlan],
    created_ids: &[String],
) -> Result<(), Reject> {
    for plan in plans {
        match &plan.outcome {
            DependencyPlanOutcome::Follow { target_index } => {
                let to_entry = created_ids.get(*target_index).ok_or_else(|| {
                    builder.reject(
                        LedgerError::Store(format!(
                            "dependency plan target index {target_index} has no created entry"
                        )),
                        format!("fiscal:dependency:{}", plan.dep.dep_id),
                    )
                })?;
                transfer_dependency(builder, &plan.dep, to_entry)?;
            }
            DependencyPlanOutcome::Release { action, reason } => {
                release_dependency_in_change(builder, &plan.dep, action, reason)?;
            }
        }
    }
    Ok(())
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
    fn dependency_transfer_and_release_crash_all_or_nothing_and_replay() {
        use crate::store::voucher_journal::{set_crash_point, VoucherChangeMeta};
        use crate::{
            DependencyDisposition, EditVoucherRequest, MatchedReceiptDisposition,
            ObligationDisposition, VoidVoucherRequest,
        };
        use aggountant_model::VoucherSnapshot;

        fn meta_for(id: &str) -> VoucherChangeMeta {
            VoucherChangeMeta {
                request_id: id.into(),
                actor: crate::store::voucher_journal::VoucherChangeActor {
                    kind: "agent".into(),
                    id: "agent".into(),
                },
                principal: "Esimerkki Oy".into(),
                reason: "crash test".into(),
            }
        }
        fn view_snapshot(ledger: &Ledger, id: &str) -> VoucherSnapshot {
            let view = ledger
                .journal_voucher(&aggountant_model::VoucherId::parse(id).unwrap())
                .unwrap()
                .unwrap();
            VoucherSnapshot::new(
                aggountant_model::VoucherId::parse(id).unwrap(),
                view.version,
                Hash::parse_hex(&view.content_hash).unwrap(),
            )
            .unwrap()
        }
        // Edit transfer.
        for point in [1u8, 2, 3, 4] {
            let home = tempfile::tempdir().unwrap();
            let ledger = init(home.path());
            let outcome = ledger
                .create_process_voucher(&request("p-edit-crash"))
                .unwrap();
            let old_id = outcome.current_entries[0].id.clone();
            ledger
                .complete_process_effect(
                    &meta_for("complete-edit-crash"),
                    "run-1",
                    "seal",
                    Some("process:key"),
                )
                .unwrap();
            let old_snap = view_snapshot(&ledger, &old_id);
            let req = EditVoucherRequest {
                change: meta_for("crash-edit"),
                snapshot: old_snap.clone(),
                draft: draft_amount("120.00", "2026-01-15"),
                policy_set: PolicySet::default(),
            };
            let disposition = DependencyDisposition {
                obligation: Some(ObligationDisposition::Follow),
                ..Default::default()
            };
            set_crash_point(point);
            let outcome = ledger.edit_voucher_with_dependencies(&req, &disposition);
            set_crash_point(0);
            let reopened =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            assert!(reopened.verify_journal().unwrap().ok, "edit point {point}");
            let committed = point >= 3;
            if committed {
                assert!(outcome.is_err(), "point {point}");
                let err = outcome.unwrap_err();
                assert_eq!(err.error_code(), "STORE_ERROR", "point {point}");
                let dep = reopened
                    .journal_dependency("obligation:obl-1")
                    .unwrap()
                    .unwrap();
                assert_eq!(dep.state, "open");
                assert_ne!(dep.entry_id, old_id);
                let seq = reopened.verify_journal().unwrap().changeset_seq;
                let replay = reopened
                    .edit_voucher_with_dependencies(&req, &disposition)
                    .unwrap();
                assert!(replay.replayed, "point {point}");
                assert_eq!(reopened.verify_journal().unwrap().changeset_seq, seq);
            } else {
                assert!(outcome.is_err(), "point {point}");
                let dep = reopened
                    .journal_dependency("obligation:obl-1")
                    .unwrap()
                    .unwrap();
                assert_eq!(dep.entry_id, old_id);
                let edited = reopened
                    .edit_voucher_with_dependencies(&req, &disposition)
                    .unwrap();
                assert!(!edited.replayed, "point {point}");
                assert_eq!(edited.created.len(), 1);
            }
            assert!(reopened.verify_journal().unwrap().ok, "edit point {point}");
        }
        // Void release with both dispositions.
        for point in [1u8, 2, 3, 4] {
            let home = tempfile::tempdir().unwrap();
            let ledger = init(home.path());
            let mut req0 = request("p-void-crash");
            req0.binding.dependencies.push(ProcessDependencySpec {
                id: "matched-receipt:intake-1".into(),
                kind: ProcessDependencyKind::MatchedReceipt,
                reference: "intake candidate intake-1 of run run-1".into(),
            });
            let outcome = ledger.create_process_voucher(&req0).unwrap();
            let old_id = outcome.current_entries[0].id.clone();
            ledger
                .complete_process_effect(
                    &meta_for("complete-void-crash"),
                    "run-1",
                    "seal",
                    Some("process:key"),
                )
                .unwrap();
            let void_req = VoidVoucherRequest {
                change: meta_for("crash-void"),
                snapshot: view_snapshot(&ledger, &old_id),
            };
            let disposition = DependencyDisposition {
                obligation: Some(ObligationDisposition::Settle {
                    reason: "duplicate invoice".into(),
                }),
                matched_receipt: Some(MatchedReceiptDisposition::Discard {
                    reason: "duplicate receipt".into(),
                }),
                ..Default::default()
            };
            set_crash_point(point);
            let outcome = ledger.void_voucher_with_dependencies(&void_req, &disposition);
            set_crash_point(0);
            let reopened =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            assert!(reopened.verify_journal().unwrap().ok, "void point {point}");
            let committed = point >= 3;
            if committed {
                assert!(outcome.is_err(), "point {point}");
                let obligation = reopened
                    .journal_dependency("obligation:obl-1")
                    .unwrap()
                    .unwrap();
                assert_eq!(obligation.state, "released");
                assert_eq!(obligation.release_action.as_deref(), Some("ended"));
                let receipt = reopened
                    .journal_dependency("matched-receipt:intake-1")
                    .unwrap()
                    .unwrap();
                assert_eq!(receipt.state, "released");
                assert_eq!(receipt.release_action.as_deref(), Some("discarded"));
                let seq = reopened.verify_journal().unwrap().changeset_seq;
                let replay = reopened
                    .void_voucher_with_dependencies(&void_req, &disposition)
                    .unwrap();
                assert!(replay.replayed, "point {point}");
                assert_eq!(reopened.verify_journal().unwrap().changeset_seq, seq);
            } else {
                assert!(outcome.is_err(), "point {point}");
                let obligation = reopened
                    .journal_dependency("obligation:obl-1")
                    .unwrap()
                    .unwrap();
                assert_eq!(obligation.state, "open");
                let receipt = reopened
                    .journal_dependency("matched-receipt:intake-1")
                    .unwrap()
                    .unwrap();
                assert_eq!(receipt.state, "open");
                let voided = reopened
                    .void_voucher_with_dependencies(&void_req, &disposition)
                    .unwrap();
                assert!(!voided.replayed, "point {point}");
                assert_eq!(voided.retired.len(), 1);
            }
            assert!(reopened.verify_journal().unwrap().ok, "void point {point}");
        }
        // Refusal boundaries leave only the rejection record.
        for point in [11u8, 12, 13, 14] {
            let home = tempfile::tempdir().unwrap();
            let ledger = init(home.path());
            let outcome = ledger
                .create_process_voucher(&request("p-refuse-crash"))
                .unwrap();
            let old_id = outcome.current_entries[0].id.clone();
            ledger
                .complete_process_effect(
                    &meta_for("complete-refuse-crash"),
                    "run-1",
                    "seal",
                    Some("process:key"),
                )
                .unwrap();
            let void_req = VoidVoucherRequest {
                change: meta_for("crash-refuse-void"),
                snapshot: view_snapshot(&ledger, &old_id),
            };
            set_crash_point(point);
            let err = ledger.void_voucher(&void_req).unwrap_err();
            set_crash_point(0);
            assert_eq!(err.error_code(), "STORE_ERROR", "point {point}");
            let reopened =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            assert!(
                reopened.verify_journal().unwrap().ok,
                "refuse point {point}"
            );
            assert_eq!(reopened.verify_journal().unwrap().live_count, 1);
            let obligation = reopened
                .journal_dependency("obligation:obl-1")
                .unwrap()
                .unwrap();
            assert_eq!(obligation.state, "open");
            if point >= 13 {
                assert!(reopened.rejection_count().unwrap() >= 1, "point {point}");
            } else {
                assert_eq!(reopened.rejection_count().unwrap(), 0, "point {point}");
            }
        }
    }

    fn draft_amount(amount: &str, date: &str) -> VoucherDraft {
        let d = aggountant_model::Date::parse(date).unwrap();
        let eur = aggountant_model::Currency::new("EUR").unwrap();
        VoucherDraft::new(
            d,
            d,
            "synthetic".into(),
            vec![
                aggountant_model::Posting {
                    account: aggountant_model::AccountId::new("7690").unwrap(),
                    amount: aggountant_model::Money::parse(amount, eur.clone()).unwrap(),
                    side: aggountant_model::Side::Debit,
                    vat_code: None,
                },
                aggountant_model::Posting {
                    account: aggountant_model::AccountId::new("1910").unwrap(),
                    amount: aggountant_model::Money::parse(amount, eur).unwrap(),
                    side: aggountant_model::Side::Credit,
                    vat_code: None,
                },
            ],
            None,
        )
        .unwrap()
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
