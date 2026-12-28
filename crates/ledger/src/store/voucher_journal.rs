//! Editable-voucher journal store (schema v13, slices R4a/R5/R5a).
//!
//! Every accepted entry is kept. A change reverses its inputs and posts fresh
//! entries in one changeset; a logical slot gets the next number of the series
//! at posting and keeps it for ever. The independent verifier lives in `journal_verifier.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use aggountant_domain::PolicySet;
use aggountant_model::{
    DocumentId, Hash, Instant, Money, SlotId, VoucherBody, VoucherBodyV2, VoucherDraft,
    VoucherEntryBody, VoucherId, VoucherIdPrefix, VoucherReversal, VoucherSnapshot,
};

use crate::error::LedgerError;
use crate::period::{ClosingAuthority, FiscalYearState, PeriodState};
use crate::store::sqlite_fiscal::{
    hash_from_blob, insert_rejection, load_calendar, posting_gate_refusal, SqliteFiscalStore,
    StoreFlavor,
};
use crate::store::voucher_process::DependencyDisposition;
use crate::store::{
    FiscalSnapshot, FiscalYearRow, PeriodGate, PeriodRow, RejectionRecord, StoredAttribution,
    StoredFiscalYearTransition, StoredPeriodTransition, StoredProvenance, StoredRejection,
    StoredVoucher,
};

/// `PRAGMA user_version` of the gated editable-voucher store.
pub(crate) const SCHEMA_VERSION: i32 = 13;
const SERIES: &str = "main";
const FORMAT_VERSION: u64 = 1;
const OP_TAG: &str = "aggountant-journal-op-v1";
const CHANGESET_TAG: &str = "aggountant-journal-changeset-v1";

#[path = "voucher_journal_bank.rs"]
pub(crate) mod voucher_journal_bank;

#[cfg(test)]
thread_local! {
    static CRASH_POINT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn set_crash_point(point: u8) {
    CRASH_POINT.with(|cell| cell.set(point));
}

#[cfg(test)]
pub(crate) fn crash_at(point: u8) -> Result<(), LedgerError> {
    if CRASH_POINT.with(|cell| cell.get()) == point {
        return Err(LedgerError::Store(format!(
            "simulated crash at writer boundary {point}"
        )));
    }
    Ok(())
}

#[cfg(not(test))]
#[inline]
pub(crate) fn crash_at(_point: u8) -> Result<(), LedgerError> {
    Ok(())
}

pub(crate) fn checkpoint_path(path: &Path) -> PathBuf {
    let mut out = path.as_os_str().to_os_string();
    out.push(".journal-checkpoint");
    PathBuf::from(out)
}

fn pending_path(path: &Path) -> PathBuf {
    let mut out = path.as_os_str().to_os_string();
    out.push(".journal-checkpoint.pending");
    PathBuf::from(out)
}

fn checkpoint_tmp_path(path: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut out = path.as_os_str().to_os_string();
    out.push(format!(
        ".journal-checkpoint.tmp.{}",
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    PathBuf::from(out)
}

fn lock_path(path: &Path) -> PathBuf {
    let mut out = path.as_os_str().to_os_string();
    out.push(".journal-lock");
    PathBuf::from(out)
}

/// Cross-process sidecar lock serializing journal recovery, closing commit and
/// checkpoint promotion. SQLite's own write lock covers the transaction, not
/// the post-commit checkpoint publication, so the sidecar lock is held across
/// the whole operation and by readers that inspect the checkpoint.
pub(crate) struct JournalLock {
    file: File,
}

impl JournalLock {
    pub(crate) fn acquire(store_path: &Path) -> Result<Self, LedgerError> {
        let path = lock_path(store_path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                LedgerError::Store(format!(
                    "cannot create journal lock directory {}: {error}",
                    parent.display()
                ))
            })?;
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|error| {
                LedgerError::Store(format!(
                    "cannot open journal lock {}: {error}",
                    path.display()
                ))
            })?;
        file.lock().map_err(|error| {
            LedgerError::Store(format!(
                "cannot lock journal sidecar {}: {error}",
                path.display()
            ))
        })?;
        Ok(Self { file })
    }
}

impl Drop for JournalLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

// ---------------------------------------------------------------------------
// Schema v13: reversals, slots, immutable numbers, process/year references and
// transferable process dependencies
// ---------------------------------------------------------------------------

const JOURNAL_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS changeset(
    seq INTEGER PRIMARY KEY CHECK(seq >= 1),
    request_id TEXT NOT NULL UNIQUE,
    header BLOB NOT NULL,
    prev_hash BLOB NOT NULL,
    hash BLOB NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS changeset_op(
    cs INTEGER NOT NULL,
    idx INTEGER NOT NULL CHECK(idx >= 0),
    kind TEXT NOT NULL,
    id TEXT,
    payload BLOB NOT NULL,
    PRIMARY KEY(cs, idx),
    FOREIGN KEY(cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS changeset_op_by_id ON changeset_op(id);
CREATE UNIQUE INDEX IF NOT EXISTS changeset_op_one_state_per_id
    ON changeset_op(cs, id) WHERE id IS NOT NULL;

CREATE TABLE IF NOT EXISTS voucher_content(
    seq INTEGER PRIMARY KEY CHECK(seq >= 1),
    id TEXT NOT NULL,
    prev_hash BLOB NOT NULL,
    hash BLOB NOT NULL UNIQUE,
    canonical_bytes BLOB NOT NULL,
    chart_version TEXT NOT NULL,
    sealed_at TEXT NOT NULL,
    actor TEXT NOT NULL,
    natural_key TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    source_fingerprint TEXT,
    policy_set TEXT NOT NULL,
    software_version TEXT NOT NULL,
    sent_hash TEXT,
    cs INTEGER NOT NULL,
    UNIQUE(seq, id),
    FOREIGN KEY(cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS voucher_content_by_id ON voucher_content(id);

CREATE TABLE IF NOT EXISTS voucher_registry(
    id TEXT PRIMARY KEY,
    state TEXT NOT NULL CHECK(state IN ('live','void','reversal')),
    version INTEGER NOT NULL CHECK(version >= 1),
    content_seq INTEGER NOT NULL,
    document_id TEXT NOT NULL,
    slot_id TEXT,
    created_cs INTEGER NOT NULL,
    created_idx INTEGER NOT NULL CHECK(created_idx >= 0),
    last_cs INTEGER NOT NULL,
    origin_cs INTEGER NOT NULL,
    producer TEXT NOT NULL,
    UNIQUE(content_seq, id),
    FOREIGN KEY(content_seq, id) REFERENCES voucher_content(seq, id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(slot_id) REFERENCES voucher_slot(slot_id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(created_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(last_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(origin_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS voucher_registry_document ON voucher_registry(document_id);
CREATE INDEX IF NOT EXISTS voucher_registry_slot ON voucher_registry(slot_id);
CREATE INDEX IF NOT EXISTS voucher_registry_state ON voucher_registry(state);

CREATE TABLE IF NOT EXISTS voucher_slot(
    slot_id TEXT PRIMARY KEY,
    document_id TEXT NOT NULL,
    origin_cs INTEGER NOT NULL,
    current_entry_id TEXT UNIQUE,
    number INTEGER UNIQUE CHECK(number IS NULL OR number >= 1),
    FOREIGN KEY(slot_id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(current_entry_id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(origin_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS voucher_slot_document ON voucher_slot(document_id);
CREATE INDEX IF NOT EXISTS voucher_slot_current ON voucher_slot(current_entry_id);

CREATE TABLE IF NOT EXISTS reversal_of(
    reversal_id TEXT PRIMARY KEY,
    target_id TEXT NOT NULL UNIQUE,
    target_version INTEGER NOT NULL CHECK(target_version >= 1),
    target_hash BLOB NOT NULL,
    target_seq INTEGER NOT NULL CHECK(target_seq >= 1),
    origin_cs INTEGER NOT NULL,
    FOREIGN KEY(reversal_id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(target_id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(origin_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS reversal_of_by_target ON reversal_of(target_id);

CREATE TABLE IF NOT EXISTS voucher_evidence(
    entry_id TEXT NOT NULL,
    document_id TEXT NOT NULL,
    evidence_hash TEXT NOT NULL,
    reference TEXT NOT NULL,
    origin_cs INTEGER NOT NULL,
    PRIMARY KEY(entry_id, evidence_hash, reference),
    FOREIGN KEY(entry_id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(origin_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS voucher_evidence_by_document ON voucher_evidence(document_id);

CREATE TABLE IF NOT EXISTS voucher_link(
    correcting_id TEXT PRIMARY KEY,
    target_id TEXT NOT NULL,
    target_version INTEGER NOT NULL CHECK(target_version >= 1),
    target_hash BLOB NOT NULL,
    origin_cs INTEGER NOT NULL,
    FOREIGN KEY(correcting_id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(target_id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(origin_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS voucher_link_by_target ON voucher_link(target_id);

CREATE TABLE IF NOT EXISTS idempotency(
    natural_key TEXT PRIMARY KEY,
    id TEXT NOT NULL,
    original_request_hash TEXT NOT NULL,
    FOREIGN KEY(id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS idempotency_by_id ON idempotency(id);

CREATE TABLE IF NOT EXISTS chain_head(
    series TEXT PRIMARY KEY,
    head_hash BLOB NOT NULL,
    head_seq INTEGER NOT NULL CHECK(head_seq >= 0)
);

CREATE TABLE IF NOT EXISTS rejections(
    seq INTEGER PRIMARY KEY CHECK(seq >= 1),
    prev_reject_hash BLOB NOT NULL,
    reason_code TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    actor TEXT NOT NULL,
    target TEXT NOT NULL,
    note TEXT NOT NULL,
    ts TEXT NOT NULL,
    hash BLOB NOT NULL UNIQUE
);

CREATE TABLE IF NOT EXISTS period(
    period_id TEXT PRIMARY KEY,
    state TEXT NOT NULL CHECK(state IN ('Open','Closing','Sealed')),
    owning_run_id TEXT,
    vat_filed INTEGER NOT NULL DEFAULT 0 CHECK(vat_filed IN (0,1)),
    head_seq INTEGER NOT NULL DEFAULT 0 CHECK(head_seq >= 0),
    head_hash BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS period_transition(
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    period_id TEXT NOT NULL,
    period_seq INTEGER NOT NULL CHECK(period_seq >= 1),
    prev_hash BLOB NOT NULL,
    from_state TEXT NOT NULL,
    to_state TEXT NOT NULL,
    owning_run_id TEXT,
    sent_hash TEXT,
    receipt_unique_identifier TEXT,
    receipt_accepted_timestamp TEXT,
    manual_channel TEXT,
    manual_evidence_ref TEXT,
    remote_status_evidence_ref TEXT,
    actor TEXT NOT NULL,
    ts TEXT NOT NULL,
    hash BLOB NOT NULL UNIQUE,
    UNIQUE(period_id, period_seq)
);
CREATE TABLE IF NOT EXISTS fiscal_year(
    year INTEGER PRIMARY KEY,
    state TEXT NOT NULL CHECK(state IN ('Open','Sealed')),
    statements_hash TEXT,
    owning_run_id TEXT,
    head_seq INTEGER NOT NULL DEFAULT 0 CHECK(head_seq >= 0),
    head_hash BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS fiscal_year_transition(
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    year INTEGER NOT NULL,
    year_seq INTEGER NOT NULL CHECK(year_seq >= 1),
    prev_hash BLOB NOT NULL,
    from_state TEXT NOT NULL,
    to_state TEXT NOT NULL,
    statements_hash TEXT,
    owning_run_id TEXT,
    actor TEXT NOT NULL,
    ts TEXT NOT NULL,
    hash BLOB NOT NULL UNIQUE,
    UNIQUE(year, year_seq)
);
CREATE TABLE IF NOT EXISTS fiscal_year_definition(
    start_date TEXT PRIMARY KEY,
    end_date TEXT NOT NULL,
    actor TEXT NOT NULL,
    recorded_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS fiscal_year_asset_register(
    year INTEGER PRIMARY KEY REFERENCES fiscal_year(year),
    register_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS adjustment_attribution(
    seq INTEGER PRIMARY KEY CHECK(seq >= 1),
    voucher_number INTEGER NOT NULL UNIQUE,
    effective_year INTEGER NOT NULL,
    prev_hash BLOB NOT NULL,
    owning_run_id TEXT NOT NULL,
    actor TEXT NOT NULL,
    ts TEXT NOT NULL,
    hash BLOB NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS process_effect(
    run_id TEXT NOT NULL,
    effect_key TEXT NOT NULL,
    resume_key TEXT NOT NULL,
    producer TEXT NOT NULL,
    kind TEXT NOT NULL,
    entry_id TEXT NOT NULL,
    document_id TEXT NOT NULL,
    slot_id TEXT NOT NULL,
    snapshot_version INTEGER NOT NULL CHECK(snapshot_version >= 1),
    snapshot_hash BLOB NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('pending','completed')),
    origin_cs INTEGER NOT NULL,
    completed_cs INTEGER,
    PRIMARY KEY(run_id, effect_key, resume_key),
    FOREIGN KEY(entry_id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS process_effect_by_entry ON process_effect(entry_id);
CREATE INDEX IF NOT EXISTS process_effect_by_run ON process_effect(run_id, effect_key, state);
CREATE TABLE IF NOT EXISTS voucher_dependency(
    dep_id TEXT PRIMARY KEY,
    entry_id TEXT NOT NULL,
    document_id TEXT NOT NULL,
    slot_id TEXT NOT NULL,
    snapshot_version INTEGER NOT NULL CHECK(snapshot_version >= 1),
    snapshot_hash BLOB NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('Attribution','Obligation','MatchedReceipt','Proposal','Payroll','YearClose','Correction')),
    reference TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('open','released')),
    origin_cs INTEGER NOT NULL,
    last_cs INTEGER NOT NULL,
    released_cs INTEGER,
    release_action TEXT,
    release_reason TEXT,
    FOREIGN KEY(entry_id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS voucher_dependency_by_entry ON voucher_dependency(entry_id);
CREATE TABLE IF NOT EXISTS journal_attribution(
    seq INTEGER PRIMARY KEY CHECK(seq >= 1),
    entry_id TEXT NOT NULL UNIQUE,
    document_id TEXT NOT NULL,
    slot_id TEXT NOT NULL,
    number INTEGER NOT NULL CHECK(number >= 1),
    snapshot_version INTEGER NOT NULL CHECK(snapshot_version >= 1),
    snapshot_hash BLOB NOT NULL,
    effective_year INTEGER NOT NULL,
    run_id TEXT NOT NULL,
    actor TEXT NOT NULL,
    ts TEXT NOT NULL,
    origin_cs INTEGER NOT NULL,
    FOREIGN KEY(entry_id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS journal_attribution_by_number ON journal_attribution(number);

INSERT OR IGNORE INTO chain_head(series, head_hash, head_seq)
    VALUES('main', X'0000000000000000000000000000000000000000000000000000000000000000', 0);

CREATE TRIGGER IF NOT EXISTS changeset_no_update BEFORE UPDATE ON changeset
BEGIN SELECT RAISE(ABORT, 'changeset is append-only'); END;
CREATE TRIGGER IF NOT EXISTS changeset_no_delete BEFORE DELETE ON changeset
BEGIN SELECT RAISE(ABORT, 'changeset is append-only'); END;
CREATE TRIGGER IF NOT EXISTS changeset_contiguous BEFORE INSERT ON changeset
WHEN NEW.seq != (SELECT COALESCE(MAX(seq), 0) + 1 FROM changeset)
  OR NEW.prev_hash IS NOT (CASE WHEN NEW.seq = 1
        THEN X'0000000000000000000000000000000000000000000000000000000000000000'
        ELSE (SELECT hash FROM changeset WHERE seq = NEW.seq - 1) END)
BEGIN SELECT RAISE(ABORT, 'changeset sequence or prev_hash is not contiguous'); END;

CREATE TRIGGER IF NOT EXISTS changeset_op_no_update BEFORE UPDATE ON changeset_op
BEGIN SELECT RAISE(ABORT, 'changeset_op is append-only'); END;
CREATE TRIGGER IF NOT EXISTS changeset_op_no_delete BEFORE DELETE ON changeset_op
BEGIN SELECT RAISE(ABORT, 'changeset_op is append-only'); END;
CREATE TRIGGER IF NOT EXISTS changeset_op_contiguous BEFORE INSERT ON changeset_op
WHEN NEW.idx != (SELECT COALESCE(MAX(idx), -1) + 1 FROM changeset_op WHERE cs = NEW.cs)
BEGIN SELECT RAISE(ABORT, 'changeset_op index is not contiguous'); END;

CREATE TRIGGER IF NOT EXISTS voucher_content_no_update BEFORE UPDATE ON voucher_content
BEGIN SELECT RAISE(ABORT, 'voucher_content is append-only'); END;
CREATE TRIGGER IF NOT EXISTS voucher_content_no_delete BEFORE DELETE ON voucher_content
BEGIN SELECT RAISE(ABORT, 'voucher_content is append-only'); END;
CREATE TRIGGER IF NOT EXISTS voucher_content_contiguous BEFORE INSERT ON voucher_content
WHEN NEW.seq != (SELECT COALESCE(MAX(seq), 0) + 1 FROM voucher_content)
  OR NEW.prev_hash IS NOT (CASE WHEN NEW.seq = 1
        THEN X'0000000000000000000000000000000000000000000000000000000000000000'
        ELSE (SELECT hash FROM voucher_content WHERE seq = NEW.seq - 1) END)
BEGIN SELECT RAISE(ABORT, 'voucher_content sequence or prev_hash is not contiguous'); END;

CREATE TRIGGER IF NOT EXISTS voucher_registry_no_delete BEFORE DELETE ON voucher_registry
BEGIN SELECT RAISE(ABORT, 'voucher_registry identity cannot be deleted'); END;
CREATE TRIGGER IF NOT EXISTS voucher_registry_immutable BEFORE UPDATE ON voucher_registry
WHEN NEW.id IS NOT OLD.id
  OR NEW.content_seq IS NOT OLD.content_seq
  OR NEW.document_id IS NOT OLD.document_id
  OR NEW.slot_id IS NOT OLD.slot_id
  OR NEW.created_cs IS NOT OLD.created_cs
  OR NEW.created_idx IS NOT OLD.created_idx
  OR NEW.producer IS NOT OLD.producer
BEGIN SELECT RAISE(ABORT, 'voucher_registry immutable columns cannot change'); END;
CREATE TRIGGER IF NOT EXISTS voucher_registry_state BEFORE UPDATE ON voucher_registry
WHEN NOT (OLD.state = 'live' AND NEW.state = 'void' AND NEW.version = OLD.version + 1)
BEGIN SELECT RAISE(ABORT, 'voucher_registry state transition is not legal'); END;

CREATE TRIGGER IF NOT EXISTS voucher_slot_no_delete BEFORE DELETE ON voucher_slot
BEGIN SELECT RAISE(ABORT, 'voucher_slot identity cannot be deleted'); END;
CREATE TRIGGER IF NOT EXISTS voucher_slot_immutable BEFORE UPDATE ON voucher_slot
WHEN NEW.slot_id IS NOT OLD.slot_id
  OR NEW.document_id IS NOT OLD.document_id
  OR (OLD.number IS NOT NULL AND NEW.number IS NOT OLD.number)
BEGIN SELECT RAISE(ABORT, 'voucher_slot immutable columns cannot change'); END;

CREATE TRIGGER IF NOT EXISTS reversal_of_no_update BEFORE UPDATE ON reversal_of
BEGIN SELECT RAISE(ABORT, 'reversal_of is append-only'); END;
CREATE TRIGGER IF NOT EXISTS reversal_of_no_delete BEFORE DELETE ON reversal_of
BEGIN SELECT RAISE(ABORT, 'reversal_of is append-only'); END;

CREATE TRIGGER IF NOT EXISTS voucher_evidence_no_update BEFORE UPDATE ON voucher_evidence
BEGIN SELECT RAISE(ABORT, 'voucher_evidence is append-only'); END;
CREATE TRIGGER IF NOT EXISTS voucher_evidence_no_delete BEFORE DELETE ON voucher_evidence
BEGIN SELECT RAISE(ABORT, 'voucher_evidence is append-only'); END;

CREATE TRIGGER IF NOT EXISTS idempotency_no_update BEFORE UPDATE ON idempotency
BEGIN SELECT RAISE(ABORT, 'idempotency binding is immutable'); END;
CREATE TRIGGER IF NOT EXISTS idempotency_no_delete BEFORE DELETE ON idempotency
BEGIN SELECT RAISE(ABORT, 'idempotency binding is immutable'); END;

CREATE TRIGGER IF NOT EXISTS rejections_no_update BEFORE UPDATE ON rejections
BEGIN SELECT RAISE(ABORT, 'rejections are append-only'); END;
CREATE TRIGGER IF NOT EXISTS rejections_no_delete BEFORE DELETE ON rejections
BEGIN SELECT RAISE(ABORT, 'rejections are append-only'); END;

CREATE TRIGGER IF NOT EXISTS chain_head_no_delete BEFORE DELETE ON chain_head
BEGIN SELECT RAISE(ABORT, 'chain_head cannot be deleted'); END;
CREATE TRIGGER IF NOT EXISTS chain_head_contiguous BEFORE UPDATE ON chain_head
WHEN NEW.head_seq < OLD.head_seq
  OR NEW.head_seq > OLD.head_seq + 1
  OR (NEW.head_seq = 0 AND NEW.head_hash IS NOT X'0000000000000000000000000000000000000000000000000000000000000000')
  OR (NEW.head_seq > 0 AND NEW.head_hash IS NOT (SELECT hash FROM voucher_content WHERE seq = NEW.head_seq))
BEGIN SELECT RAISE(ABORT, 'chain_head must advance contiguously to a content hash'); END;

CREATE TRIGGER IF NOT EXISTS process_effect_no_delete BEFORE DELETE ON process_effect
BEGIN SELECT RAISE(ABORT, 'process effects cannot be deleted'); END;
CREATE TRIGGER IF NOT EXISTS process_effect_immutable BEFORE UPDATE ON process_effect
WHEN NEW.run_id IS NOT OLD.run_id
  OR NEW.effect_key IS NOT OLD.effect_key
  OR NEW.resume_key IS NOT OLD.resume_key
  OR NEW.producer IS NOT OLD.producer
  OR NEW.kind IS NOT OLD.kind
  OR NEW.entry_id IS NOT OLD.entry_id
  OR NEW.document_id IS NOT OLD.document_id
  OR NEW.slot_id IS NOT OLD.slot_id
  OR NEW.snapshot_version IS NOT OLD.snapshot_version
  OR NEW.snapshot_hash IS NOT OLD.snapshot_hash
  OR NEW.origin_cs IS NOT OLD.origin_cs
  OR NOT (OLD.state = 'pending' AND NEW.state = 'completed')
BEGIN SELECT RAISE(ABORT, 'process effect is immutable except pending to completed'); END;
CREATE TRIGGER IF NOT EXISTS voucher_dependency_no_delete BEFORE DELETE ON voucher_dependency
BEGIN SELECT RAISE(ABORT, 'voucher dependencies cannot be deleted'); END;
CREATE TRIGGER IF NOT EXISTS voucher_dependency_immutable BEFORE UPDATE ON voucher_dependency
WHEN NEW.dep_id IS NOT OLD.dep_id
  OR NEW.document_id IS NOT OLD.document_id
  OR NEW.kind IS NOT OLD.kind
  OR NEW.reference IS NOT OLD.reference
  OR NEW.origin_cs IS NOT OLD.origin_cs
  OR NEW.last_cs < OLD.last_cs
BEGIN SELECT RAISE(ABORT, 'voucher dependency identity is immutable'); END;
CREATE TRIGGER IF NOT EXISTS journal_attribution_no_update BEFORE UPDATE ON journal_attribution
BEGIN SELECT RAISE(ABORT, 'journal attribution is append-only'); END;
CREATE TRIGGER IF NOT EXISTS journal_attribution_no_delete BEFORE DELETE ON journal_attribution
BEGIN SELECT RAISE(ABORT, 'journal attribution is append-only'); END;
"#;

/// Public activation gate for the editable-voucher journal store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditableVouchersGate {
    Disabled,
    Enabled,
}

/// Who requested a journal change. The actor is declared by the caller, not
/// authenticated; the header records it as provenance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoucherChangeActor {
    pub kind: String,
    pub id: String,
}

/// Common envelope of every journal write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoucherChangeMeta {
    pub request_id: String,
    pub actor: VoucherChangeActor,
    pub principal: String,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct CreateVoucherRequest {
    pub change: VoucherChangeMeta,
    pub draft: VoucherDraft,
    pub natural_keys: Vec<String>,
    pub producer: String,
    pub policy_set: PolicySet,
    pub source_fingerprint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EditVoucherRequest {
    pub change: VoucherChangeMeta,
    pub snapshot: VoucherSnapshot,
    pub draft: VoucherDraft,
    pub policy_set: PolicySet,
}

#[derive(Debug, Clone)]
pub struct SplitVoucherRequest {
    pub change: VoucherChangeMeta,
    pub snapshot: VoucherSnapshot,
    pub drafts: Vec<VoucherDraft>,
    pub continuing_index: usize,
    pub policy_set: PolicySet,
}

#[derive(Debug, Clone)]
pub struct MergeVoucherRequest {
    pub change: VoucherChangeMeta,
    pub snapshots: Vec<VoucherSnapshot>,
    pub survivor_entry_id: VoucherId,
    pub draft: VoucherDraft,
    pub policy_set: PolicySet,
}

#[derive(Debug, Clone)]
pub struct VoidVoucherRequest {
    pub change: VoucherChangeMeta,
    pub snapshot: VoucherSnapshot,
}

#[derive(Debug, Clone)]
pub struct UndoChangesetRequest {
    pub change: VoucherChangeMeta,
    pub target_changeset_seq: u64,
    pub target_changeset_hash: String,
}

#[derive(Debug, Clone)]
pub struct RebookVoucherRequest {
    pub change: VoucherChangeMeta,
    pub retired: VoucherSnapshot,
    pub siblings: Vec<VoucherSnapshot>,
    pub draft: VoucherDraft,
    pub missing_amount: Money,
    pub policy_set: PolicySet,
}

#[derive(Debug, Clone)]
pub struct AttachEvidenceRequest {
    pub change: VoucherChangeMeta,
    pub document_id: DocumentId,
    pub entry: VoucherSnapshot,
    pub evidence_hash: Hash,
    pub reference: String,
}

/// The recorded result of one changeset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalChangeResult {
    pub changeset_seq: u64,
    pub changeset_hash: String,
    pub request_id: String,
    pub replayed: bool,
    pub entries: Vec<JournalVoucherView>,
    pub created: Vec<JournalVoucherView>,
    pub retired: Vec<JournalVoucherView>,
    pub reversals: Vec<JournalVoucherView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalCorrectionTarget {
    pub id: String,
    pub version: u64,
    pub content_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalReversalInfo {
    pub target_id: String,
    pub target_version: u64,
    pub target_content_hash: String,
    pub target_seq: u64,
    pub target_number: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalSlotView {
    pub slot_id: String,
    pub document_id: String,
    pub origin_changeset: u64,
    pub current_entry_id: Option<String>,
    pub number: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalVoucherView {
    pub id: String,
    pub document_id: String,
    pub slot_id: Option<String>,
    pub state: String,
    pub version: u64,
    pub number: Option<u64>,
    pub content_seq: u64,
    pub content_hash: String,
    pub producer: String,
    pub created_changeset: u64,
    pub created_index: u64,
    pub last_changeset: u64,
    pub origin_changeset: u64,
    pub body: VoucherEntryBodyView,
    pub corrects: Option<JournalCorrectionTarget>,
    pub reversal_of: Option<JournalReversalInfo>,
    pub retired_reason: Option<String>,
    pub retired_time: Option<String>,
    pub document_live_entries: Vec<String>,
    pub slot: Option<JournalSlotView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "body", rename_all = "snake_case")]
pub enum VoucherEntryBodyView {
    Ordinary(VoucherBodyV2),
    Reversal(VoucherReversal),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalDocumentView {
    pub document_id: String,
    pub live_entries: Vec<JournalVoucherView>,
    pub all_entries: Vec<JournalVoucherView>,
    pub evidence: Vec<JournalEvidenceView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalEvidenceView {
    pub entry_id: String,
    pub evidence_hash: String,
    pub reference: String,
    pub origin_changeset: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalVoucherEvent {
    pub changeset_seq: u64,
    pub changeset_hash: String,
    pub op_index: u64,
    pub kind: String,
    pub version: u64,
    pub state: String,
    pub content_seq: Option<u64>,
    pub content_hash: Option<String>,
    pub actor_kind: String,
    pub actor_id: String,
    pub principal: String,
    pub reason: String,
    pub time: String,
}

/// The journal's append-only state head, used to bind a preview approval to
/// the exact books state the user saw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalState {
    pub changeset_seq: u64,
    pub changeset_head: String,
}

/// One entry's exact state as recorded before or after a changeset operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalEntryState {
    pub id: String,
    pub state: String,
    pub version: u64,
    pub content_seq: u64,
    pub content_hash: String,
    pub number: Option<u64>,
    pub slot_id: Option<String>,
    pub document_id: String,
    pub body: VoucherEntryBodyView,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reversal_of_number: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalChangesetChange {
    pub before: Option<JournalEntryState>,
    pub after: Option<JournalEntryState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalChangesetOpView {
    pub index: u64,
    pub kind: String,
    pub id: Option<String>,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalChangesetSummary {
    pub seq: u64,
    pub hash: String,
    pub request_id: String,
    pub kind: String,
    pub actor_kind: String,
    pub actor_id: String,
    pub principal: String,
    pub reason: String,
    pub time: String,
    pub changes: Vec<JournalChangesetChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalChangesetView {
    pub seq: u64,
    pub hash: String,
    pub request_id: String,
    pub kind: String,
    pub actor_kind: String,
    pub actor_id: String,
    pub principal: String,
    pub reason: String,
    pub time: String,
    pub software: String,
    pub changes: Vec<JournalChangesetChange>,
    pub ops: Vec<JournalChangesetOpView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalHistoryEvent {
    pub changeset_seq: u64,
    pub changeset_hash: String,
    pub changeset_kind: String,
    pub op_index: u64,
    pub kind: String,
    pub actor_kind: String,
    pub actor_id: String,
    pub principal: String,
    pub reason: String,
    pub time: String,
    pub before: Option<JournalEntryState>,
    pub after: Option<JournalEntryState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalVoucherDetail {
    pub selector: String,
    pub entry: Option<JournalVoucherView>,
    /// The slot's latest representative (the current live entry, or its last
    /// retired entry when the slot has no live representative).
    pub last_entry: Option<JournalVoucherView>,
    pub slot: Option<JournalSlotView>,
    pub document: Option<JournalDocumentView>,
    pub history: Vec<JournalHistoryEvent>,
    pub reversal_of: Option<JournalVoucherView>,
    pub reversed_by: Option<JournalVoucherView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalVoucherHistoryView {
    pub selector: String,
    pub entry: Option<JournalVoucherView>,
    pub slot: Option<JournalSlotView>,
    pub document: Option<JournalDocumentView>,
    pub events: Vec<JournalHistoryEvent>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Checkpoint {
    pub(crate) format_version: u64,
    pub(crate) changeset_seq: u64,
    pub(crate) changeset_head: String,
    pub(crate) rejection_seq: u64,
    pub(crate) rejection_head: String,
}

impl Checkpoint {
    fn zero() -> Self {
        Checkpoint {
            format_version: FORMAT_VERSION,
            changeset_seq: 0,
            changeset_head: Hash::zero().to_hex(),
            rejection_seq: 0,
            rejection_head: Hash::zero().to_hex(),
        }
    }
}

/// Open or initialize a fresh gated v10 fiscal store.
pub(crate) fn open_or_init_journal(path: &Path) -> Result<SqliteFiscalStore, LedgerError> {
    let _lock = JournalLock::acquire(path)?;
    let cp_existing = checkpoint_path(path);
    let pending_existing = pending_path(path);
    if !path.exists() && (cp_existing.exists() || pending_existing.exists()) {
        return Err(LedgerError::HashChainBroken(
            "fiscal database is missing or empty while a journal checkpoint exists; refusing \
             to initialize an empty store over it (restore the verified backup instead)"
                .into(),
        ));
    }
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_millis(5000))?;
    let version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let tables: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
        [],
        |r| r.get(0),
    )?;
    if version == 0 && tables == 0 {
        if cp_existing.exists() || pending_existing.exists() {
            return Err(LedgerError::HashChainBroken(
                "fiscal database has no schema while a journal checkpoint exists; refusing to \
                 overwrite the trusted checkpoint with an empty store"
                    .into(),
            ));
        }
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(JOURNAL_SCHEMA_SQL)?;
        voucher_journal_bank::install_schema(&tx)?;
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
        conn.pragma_update(None, "foreign_keys", true)?;
        write_checkpoint_atomic(&cp_existing, &Checkpoint::zero())?;
    } else if version == SCHEMA_VERSION {
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        recover_checkpoint(&conn, path)?;
    } else if version == 0 {
        return Err(LedgerError::StoreMigrationRequired(
            "fiscal store predates the schema framework; the editable voucher journal \
             requires an explicit migration (nothing was changed)"
                .to_string(),
        ));
    } else if version < SCHEMA_VERSION {
        return Err(LedgerError::StoreMigrationRequired(format!(
            "fiscal store is v{version}; the editable voucher journal is v{SCHEMA_VERSION} \
             and real homes are migrated only by the explicit, backed-up cutover; \
             nothing was changed"
        )));
    } else {
        return Err(LedgerError::Store(format!(
            "fiscal store is v{version}, newer than this binary's journal v{SCHEMA_VERSION}; \
             it was not opened and nothing was changed"
        )));
    }
    Ok(SqliteFiscalStore {
        conn: std::sync::Mutex::new(conn),
        flavor: StoreFlavor::Journal,
        checkpoint_path: Some(checkpoint_path(path)),
    })
}

fn read_secret_checkpoint(path: &Path) -> Result<Option<Checkpoint>, LedgerError> {
    match fs::read(path) {
        Ok(bytes) => {
            let cp: Checkpoint = serde_json::from_slice(&bytes).map_err(|error| {
                LedgerError::Store(format!(
                    "journal checkpoint {} is unreadable: {error}",
                    path.display()
                ))
            })?;
            if cp.format_version != FORMAT_VERSION {
                return Err(LedgerError::Store(format!(
                    "journal checkpoint {} has unsupported format {}",
                    path.display(),
                    cp.format_version
                )));
            }
            Ok(Some(cp))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(LedgerError::Store(format!(
            "cannot read journal checkpoint {}: {error}",
            path.display()
        ))),
    }
}

fn write_checkpoint_atomic(path: &Path, cp: &Checkpoint) -> Result<(), LedgerError> {
    let bytes = serde_json::to_vec(cp)
        .map_err(|error| LedgerError::Store(format!("checkpoint encodes: {error}")))?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| {
        LedgerError::Store(format!("cannot create checkpoint directory: {error}"))
    })?;
    let tmp = checkpoint_tmp_path(path);
    {
        let mut file = File::create(&tmp).map_err(|error| {
            LedgerError::Store(format!("cannot create checkpoint temp: {error}"))
        })?;
        file.write_all(&bytes).map_err(|error| {
            LedgerError::Store(format!("cannot write checkpoint temp: {error}"))
        })?;
        file.sync_all()
            .map_err(|error| LedgerError::Store(format!("cannot sync checkpoint temp: {error}")))?;
    }
    fs::rename(&tmp, path).map_err(|error| {
        let _ = fs::remove_file(&tmp);
        LedgerError::Store(format!("cannot publish checkpoint: {error}"))
    })?;
    sync_dir(parent)
}

fn sync_dir(dir: &Path) -> Result<(), LedgerError> {
    let file = File::open(dir).map_err(|error| {
        LedgerError::Store(format!(
            "cannot open checkpoint directory {} for fsync: {error}",
            dir.display()
        ))
    })?;
    file.sync_all().map_err(|error| {
        LedgerError::Store(format!(
            "cannot fsync checkpoint directory {}: {error}",
            dir.display()
        ))
    })
}

fn db_heads(conn: &Connection) -> Result<Checkpoint, LedgerError> {
    let (cs_seq, cs_hash): (i64, Option<Vec<u8>>) = conn.query_row(
        "SELECT COALESCE(MAX(seq), 0),
                (SELECT hash FROM changeset ORDER BY seq DESC LIMIT 1)
         FROM changeset",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (rej_seq, rej_hash): (i64, Option<Vec<u8>>) = conn.query_row(
        "SELECT COALESCE(MAX(seq), 0),
                (SELECT hash FROM rejections ORDER BY seq DESC LIMIT 1)
         FROM rejections",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(Checkpoint {
        format_version: FORMAT_VERSION,
        changeset_seq: cs_seq as u64,
        changeset_head: match cs_hash {
            Some(b) => hash_from_blob(&b)?.to_hex(),
            None => Hash::zero().to_hex(),
        },
        rejection_seq: rej_seq as u64,
        rejection_head: match rej_hash {
            Some(b) => hash_from_blob(&b)?.to_hex(),
            None => Hash::zero().to_hex(),
        },
    })
}

fn checkpoints_equal(a: &Checkpoint, b: &Checkpoint) -> bool {
    a.format_version == b.format_version
        && a.changeset_seq == b.changeset_seq
        && a.changeset_head == b.changeset_head
        && a.rejection_seq == b.rejection_seq
        && a.rejection_head == b.rejection_head
}

/// Recover the checkpoint publication protocol after a crash.
pub(crate) fn recover_checkpoint(conn: &Connection, store_path: &Path) -> Result<(), LedgerError> {
    let cp_path = checkpoint_path(store_path);
    let pending_path = pending_path(store_path);
    let db = db_heads(conn)?;
    let mut checkpoint = read_secret_checkpoint(&cp_path)?.unwrap_or_else(Checkpoint::zero);
    let pending = read_secret_checkpoint(&pending_path)?;
    if let Some(pending) = pending {
        if checkpoints_equal(&pending, &db) {
            write_checkpoint_atomic(&cp_path, &pending)?;
            let _ = fs::remove_file(&pending_path);
            checkpoint = pending;
        } else if checkpoints_equal(&checkpoint, &db)
            && (pending.changeset_seq > db.changeset_seq
                || pending.rejection_seq > db.rejection_seq)
        {
            // The pending file was written for a transaction that rolled back.
            let _ = fs::remove_file(&pending_path);
        } else {
            return Err(LedgerError::HashChainBroken(format!(
                "journal checkpoint pending state disagrees with the store: db changeset {} \
                 rejection {}, pending changeset {} rejection {}, trusted checkpoint \
                 changeset {} rejection {}",
                db.changeset_seq,
                db.rejection_seq,
                pending.changeset_seq,
                pending.rejection_seq,
                checkpoint.changeset_seq,
                checkpoint.rejection_seq
            )));
        }
    } else if !checkpoints_equal(&checkpoint, &db) {
        if db.changeset_seq < checkpoint.changeset_seq
            || db.rejection_seq < checkpoint.rejection_seq
        {
            return Err(LedgerError::HashChainBroken(format!(
                "journal log is truncated: trusted checkpoint has changeset {} and rejection \
                 {}, store has changeset {} and rejection {}",
                checkpoint.changeset_seq,
                checkpoint.rejection_seq,
                db.changeset_seq,
                db.rejection_seq
            )));
        }
        return Err(LedgerError::HashChainBroken(format!(
            "journal heads disagree with the trusted checkpoint: store changeset {} rejection \
             {}, checkpoint changeset {} rejection {}",
            db.changeset_seq, db.rejection_seq, checkpoint.changeset_seq, checkpoint.rejection_seq
        )));
    }
    if !checkpoints_equal(&checkpoint, &db) {
        return Err(LedgerError::HashChainBroken(
            "journal checkpoint does not match the store after recovery".to_string(),
        ));
    }
    Ok(())
}

pub(crate) fn publish_checkpoint(
    _conn: &Connection,
    store_path: &Path,
    intended: &Checkpoint,
) -> Result<(), LedgerError> {
    let p = pending_path(store_path);
    write_checkpoint_atomic(&p, intended)?;
    // The pending file is durable before the transaction commits; publish after.
    Ok(())
}

pub(crate) fn promote_checkpoint(store_path: &Path) -> Result<(), LedgerError> {
    let cp_path = checkpoint_path(store_path);
    let p = pending_path(store_path);
    let cp = read_secret_checkpoint(&p)?.ok_or_else(|| {
        LedgerError::Store(format!(
            "pending journal checkpoint {} disappeared before promotion",
            p.display()
        ))
    })?;
    // Keep the pending file until the new trusted checkpoint has been
    // atomically written and its directory fsynced, so a crash or fsync
    // failure leaves the durable pending publication recoverable.
    write_checkpoint_atomic(&cp_path, &cp)?;
    let _ = fs::remove_file(&p);
    Ok(())
}

// ---------------------------------------------------------------------------
// Framing and canonical JSON
// ---------------------------------------------------------------------------

fn update_framed(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_be_bytes());
    hasher.update(bytes);
}

pub(crate) fn frame_hash(tag: &str, parts: &[&[u8]]) -> Hash {
    let mut hasher = Sha256::new();
    update_framed(&mut hasher, tag.as_bytes());
    for part in parts {
        update_framed(&mut hasher, part);
    }
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Hash::from_bytes(out)
}

pub(crate) fn canonical_json(value: &Value) -> Result<Vec<u8>, LedgerError> {
    Ok(aggountant_wire::canonical_bytes(value)?)
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub(crate) fn op_digest(kind: &str, id: Option<&str>, payload: &[u8]) -> Hash {
    let present = if id.is_some() {
        b"1".as_slice()
    } else {
        b"0".as_slice()
    };
    frame_hash(
        OP_TAG,
        &[
            kind.as_bytes(),
            present,
            id.unwrap_or("").as_bytes(),
            payload,
        ],
    )
}

pub(crate) fn changeset_hash(prev: &Hash, seq: u64, header: &[u8], op_digests: &[Hash]) -> Hash {
    let mut parts: Vec<Vec<u8>> = Vec::with_capacity(3 + op_digests.len());
    parts.push(prev.as_bytes().to_vec());
    parts.push(seq.to_be_bytes().to_vec());
    parts.push(header.to_vec());
    parts.push((op_digests.len() as u64).to_be_bytes().to_vec());
    for digest in op_digests {
        parts.push(digest.as_bytes().to_vec());
    }
    let refs: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
    frame_hash(CHANGESET_TAG, &refs)
}

// ---------------------------------------------------------------------------
// Internal request shapes and validation helpers
// ---------------------------------------------------------------------------

pub(crate) fn validate_meta(change: &VoucherChangeMeta) -> Result<(), LedgerError> {
    if change.request_id.trim().is_empty() || change.request_id.len() > 200 {
        return Err(LedgerError::InvalidChangeRequest(
            "request_id must be non-blank and at most 200 bytes".to_string(),
        ));
    }
    if change.actor.kind.trim().is_empty() || change.actor.id.trim().is_empty() {
        return Err(LedgerError::InvalidChangeRequest(
            "actor kind and id must be non-blank".to_string(),
        ));
    }
    if change.principal.trim().is_empty() {
        return Err(LedgerError::InvalidChangeRequest(
            "principal must be non-blank".to_string(),
        ));
    }
    if change.reason.trim().is_empty() {
        return Err(LedgerError::InvalidChangeRequest(
            "reason must be non-blank".to_string(),
        ));
    }
    if change.reason.len() > 4000 {
        return Err(LedgerError::InvalidChangeRequest(
            "reason must be at most 4000 bytes".to_string(),
        ));
    }
    Ok(())
}

fn validate_token(value: &str, what: &str) -> Result<(), LedgerError> {
    if value.trim().is_empty()
        || value.len() > 200
        || value.bytes().any(|byte| {
            !(byte.is_ascii_alphanumeric()
                || matches!(byte, b'-' | b'_' | b'.' | b':' | b'/' | b'@'))
        })
    {
        return Err(LedgerError::InvalidChangeRequest(format!(
            "{what} must be a non-blank ASCII token, got {value:?}"
        )));
    }
    Ok(())
}

fn validate_natural_key(value: &str) -> Result<(), LedgerError> {
    if value.trim().is_empty() || value.len() > 500 || value.chars().any(|c| c.is_control()) {
        return Err(LedgerError::InvalidChangeRequest(format!(
            "natural key must be non-blank, at most 500 bytes and contain no control characters, got {value:?}"
        )));
    }
    Ok(())
}
// ---------------------------------------------------------------------------
// Row readers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct RegistryRow {
    pub id: String,
    pub state: String,
    pub version: u64,
    pub content_seq: u64,
    pub document_id: String,
    pub slot_id: Option<String>,
    pub created_cs: u64,
    pub created_idx: u64,
    pub last_cs: u64,
    pub origin_cs: u64,
    pub producer: String,
}

impl RegistryRow {
    pub(crate) fn to_value(&self) -> Value {
        json!({
            "id": self.id,
            "state": self.state,
            "version": self.version,
            "content_seq": self.content_seq,
            "document_id": self.document_id,
            "slot_id": self.slot_id,
            "created_cs": self.created_cs,
            "created_idx": self.created_idx,
            "last_cs": self.last_cs,
            "origin_cs": self.origin_cs,
            "producer": self.producer,
        })
    }

    pub(crate) fn from_value(v: &Value) -> Result<Self, LedgerError> {
        Ok(RegistryRow {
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
pub(crate) struct SlotRow {
    pub slot_id: String,
    pub document_id: String,
    pub origin_cs: u64,
    pub current_entry_id: Option<String>,
    pub number: Option<u64>,
}

impl SlotRow {
    pub(crate) fn to_value(&self) -> Value {
        json!({
            "slot_id": self.slot_id,
            "document_id": self.document_id,
            "origin_cs": self.origin_cs,
            "current_entry_id": self.current_entry_id,
            "number": self.number,
        })
    }

    pub(crate) fn from_value(v: &Value) -> Result<Self, LedgerError> {
        Ok(SlotRow {
            slot_id: expect_str(v, "slot_id")?.to_string(),
            document_id: expect_str(v, "document_id")?.to_string(),
            origin_cs: expect_u64(v, "origin_cs")?,
            current_entry_id: expect_opt_str(v, "current_entry_id")?.map(str::to_string),
            number: v.get("number").and_then(Value::as_u64),
        })
    }

    pub(crate) fn view(&self) -> JournalSlotView {
        JournalSlotView {
            slot_id: self.slot_id.clone(),
            document_id: self.document_id.clone(),
            origin_changeset: self.origin_cs,
            current_entry_id: self.current_entry_id.clone(),
            number: self.number,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ContentRow {
    pub id: String,
    pub prev_hash: Hash,
    pub hash: Hash,
    pub canonical_bytes: Vec<u8>,
    pub chart_version: String,
    pub sealed_at: String,
    pub actor: String,
    pub natural_key: String,
    pub request_hash: String,
    pub source_fingerprint: Option<String>,
    pub policy_set: String,
    pub software_version: String,
    pub sent_hash: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ReversalOfRow {
    pub reversal_id: String,
    pub target_id: String,
    pub target_version: u64,
    pub target_hash: Hash,
    pub target_seq: u64,
    pub origin_cs: u64,
}

impl ReversalOfRow {
    pub(crate) fn to_value(&self) -> Value {
        json!({
            "reversal_id": self.reversal_id,
            "target_id": self.target_id,
            "target_version": self.target_version,
            "target_hash": self.target_hash.to_hex(),
            "target_seq": self.target_seq,
            "origin_cs": self.origin_cs,
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct LinkRow {
    pub correcting_id: String,
    pub target_id: String,
    pub target_version: u64,
    pub target_hash: Hash,
    pub origin_cs: u64,
}

impl LinkRow {
    pub(crate) fn to_value(&self) -> Value {
        json!({
            "correcting_id": self.correcting_id,
            "target_id": self.target_id,
            "target_version": self.target_version,
            "target_hash": self.target_hash.to_hex(),
            "origin_cs": self.origin_cs,
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct EvidenceRow {
    pub entry_id: String,
    pub document_id: String,
    pub evidence_hash: String,
    pub reference: String,
    pub origin_cs: u64,
}

impl EvidenceRow {
    pub(crate) fn to_value(&self) -> Value {
        json!({
            "entry_id": self.entry_id,
            "document_id": self.document_id,
            "evidence_hash": self.evidence_hash,
            "reference": self.reference,
            "origin_cs": self.origin_cs,
        })
    }
}

pub(crate) fn expect_u64(v: &Value, key: &str) -> Result<u64, LedgerError> {
    v.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| LedgerError::Store(format!("payload lacks integer {key}")))
}

pub(crate) fn expect_str<'a>(v: &'a Value, key: &str) -> Result<&'a str, LedgerError> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| LedgerError::Store(format!("payload lacks string {key}")))
}

pub(crate) fn expect_opt_str<'a>(v: &'a Value, key: &str) -> Result<Option<&'a str>, LedgerError> {
    match v.get(key) {
        Some(Value::Null) | None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        _ => Err(LedgerError::Store(format!(
            "payload {key} is not a string or null"
        ))),
    }
}

pub(crate) fn read_registry_opt(
    conn: &Connection,
    id: &str,
) -> Result<Option<RegistryRow>, LedgerError> {
    Ok(conn
        .query_row(
            "SELECT id, state, version, content_seq, document_id, slot_id,
                    created_cs, created_idx, last_cs, origin_cs, producer
             FROM voucher_registry WHERE id = ?1",
            params![id],
            |r| {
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
            },
        )
        .optional()?)
}

pub(crate) fn read_content_opt(
    conn: &Connection,
    seq: u64,
) -> Result<Option<ContentRow>, LedgerError> {
    let raw = conn
        .query_row(
            "SELECT id, prev_hash, hash, canonical_bytes, chart_version, sealed_at,
                    actor, natural_key, request_hash, source_fingerprint, policy_set,
                    software_version, sent_hash
             FROM voucher_content WHERE seq = ?1",
            params![seq],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Vec<u8>>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                    r.get::<_, Vec<u8>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, String>(11)?,
                    r.get::<_, Option<String>>(12)?,
                ))
            },
        )
        .optional()?;
    match raw {
        None => Ok(None),
        Some((
            id,
            prev,
            hash,
            canonical_bytes,
            chart_version,
            sealed_at,
            actor,
            natural_key,
            request_hash,
            source_fingerprint,
            policy_set,
            software_version,
            sent_hash,
        )) => Ok(Some(ContentRow {
            id,
            prev_hash: hash_from_blob(&prev)?,
            hash: hash_from_blob(&hash)?,
            canonical_bytes,
            chart_version,
            sealed_at,
            actor,
            natural_key,
            request_hash,
            source_fingerprint,
            policy_set,
            software_version,
            sent_hash,
        })),
    }
}

pub(crate) fn read_slot_opt(
    conn: &Connection,
    slot_id: &str,
) -> Result<Option<SlotRow>, LedgerError> {
    Ok(conn
        .query_row(
            "SELECT slot_id, document_id, origin_cs, current_entry_id, number
             FROM voucher_slot WHERE slot_id = ?1",
            params![slot_id],
            |r| {
                Ok(SlotRow {
                    slot_id: r.get(0)?,
                    document_id: r.get(1)?,
                    origin_cs: r.get::<_, i64>(2)? as u64,
                    current_entry_id: r.get(3)?,
                    number: r.get::<_, Option<i64>>(4)?.map(|v| v as u64),
                })
            },
        )
        .optional()?)
}

pub(crate) fn read_slots(conn: &Connection) -> Result<Vec<SlotRow>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT slot_id, document_id, origin_cs, current_entry_id, number
         FROM voucher_slot ORDER BY slot_id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(SlotRow {
                slot_id: r.get(0)?,
                document_id: r.get(1)?,
                origin_cs: r.get::<_, i64>(2)? as u64,
                current_entry_id: r.get(3)?,
                number: r.get::<_, Option<i64>>(4)?.map(|v| v as u64),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub(crate) fn read_reversal_of_opt(
    conn: &Connection,
    reversal_id: &str,
) -> Result<Option<ReversalOfRow>, LedgerError> {
    let raw = conn
        .query_row(
            "SELECT reversal_id, target_id, target_version, target_hash, target_seq, origin_cs
             FROM reversal_of WHERE reversal_id = ?1",
            params![reversal_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? as u64,
                    r.get::<_, Vec<u8>>(3)?,
                    r.get::<_, i64>(4)? as u64,
                    r.get::<_, i64>(5)? as u64,
                ))
            },
        )
        .optional()?;
    match raw {
        None => Ok(None),
        Some((reversal_id, target_id, target_version, hash, target_seq, origin_cs)) => {
            Ok(Some(ReversalOfRow {
                reversal_id,
                target_id,
                target_version,
                target_hash: hash_from_blob(&hash)?,
                target_seq,
                origin_cs,
            }))
        }
    }
}

pub(crate) fn read_reversal_of_by_target(
    conn: &Connection,
    target_id: &str,
) -> Result<Option<ReversalOfRow>, LedgerError> {
    let raw = conn
        .query_row(
            "SELECT reversal_id, target_id, target_version, target_hash, target_seq, origin_cs
             FROM reversal_of WHERE target_id = ?1",
            params![target_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? as u64,
                    r.get::<_, Vec<u8>>(3)?,
                    r.get::<_, i64>(4)? as u64,
                    r.get::<_, i64>(5)? as u64,
                ))
            },
        )
        .optional()?;
    match raw {
        None => Ok(None),
        Some((reversal_id, target_id, target_version, hash, target_seq, origin_cs)) => {
            Ok(Some(ReversalOfRow {
                reversal_id,
                target_id,
                target_version,
                target_hash: hash_from_blob(&hash)?,
                target_seq,
                origin_cs,
            }))
        }
    }
}

pub(crate) fn read_link_opt(
    conn: &Connection,
    correcting_id: &str,
) -> Result<Option<LinkRow>, LedgerError> {
    let raw = conn
        .query_row(
            "SELECT correcting_id, target_id, target_version, target_hash, origin_cs
             FROM voucher_link WHERE correcting_id = ?1",
            params![correcting_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? as u64,
                    r.get::<_, Vec<u8>>(3)?,
                    r.get::<_, i64>(4)? as u64,
                ))
            },
        )
        .optional()?;
    match raw {
        None => Ok(None),
        Some((correcting_id, target_id, target_version, hash, origin_cs)) => Ok(Some(LinkRow {
            correcting_id,
            target_id,
            target_version,
            target_hash: hash_from_blob(&hash)?,
            origin_cs,
        })),
    }
}

pub(crate) fn read_evidence_for_entry(
    conn: &Connection,
    entry_id: &str,
) -> Result<Vec<EvidenceRow>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT entry_id, document_id, evidence_hash, reference, origin_cs
         FROM voucher_evidence WHERE entry_id = ?1 ORDER BY evidence_hash, reference",
    )?;
    let rows = stmt
        .query_map(params![entry_id], |r| {
            Ok(EvidenceRow {
                entry_id: r.get(0)?,
                document_id: r.get(1)?,
                evidence_hash: r.get(2)?,
                reference: r.get(3)?,
                origin_cs: r.get::<_, i64>(4)? as u64,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub(crate) fn read_evidence_for_document(
    conn: &Connection,
    document_id: &str,
) -> Result<Vec<EvidenceRow>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT entry_id, document_id, evidence_hash, reference, origin_cs
         FROM voucher_evidence WHERE document_id = ?1
         ORDER BY origin_cs, entry_id, evidence_hash, reference",
    )?;
    let rows = stmt
        .query_map(params![document_id], |r| {
            Ok(EvidenceRow {
                entry_id: r.get(0)?,
                document_id: r.get(1)?,
                evidence_hash: r.get(2)?,
                reference: r.get(3)?,
                origin_cs: r.get::<_, i64>(4)? as u64,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub(crate) fn content_chain_head(conn: &Connection) -> Result<(u64, Hash), LedgerError> {
    let (hash, seq): (Vec<u8>, i64) = conn.query_row(
        "SELECT head_hash, head_seq FROM chain_head WHERE series = ?1",
        params![SERIES],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok((seq as u64, hash_from_blob(&hash)?))
}

pub(crate) fn changeset_head(conn: &Connection) -> Result<(u64, Hash), LedgerError> {
    let raw = conn
        .query_row(
            "SELECT seq, hash FROM changeset ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, Vec<u8>>(1)?)),
        )
        .optional()?;
    match raw {
        Some((seq, hash)) => Ok((seq, hash_from_blob(&hash)?)),
        None => Ok((0, Hash::zero())),
    }
}

pub(crate) fn rejection_head(conn: &Connection) -> Result<(u64, Hash), LedgerError> {
    let raw = conn
        .query_row(
            "SELECT seq, hash FROM rejections ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, Vec<u8>>(1)?)),
        )
        .optional()?;
    match raw {
        Some((seq, hash)) => Ok((seq, hash_from_blob(&hash)?)),
        None => Ok((0, Hash::zero())),
    }
}

pub(crate) fn log_head(conn: &Connection, table: &str) -> Result<(u64, Hash), LedgerError> {
    let sql = match table {
        "period_transition" => {
            "SELECT COUNT(*), (SELECT hash FROM period_transition ORDER BY seq DESC LIMIT 1) FROM period_transition"
        }
        "fiscal_year_transition" => {
            "SELECT COUNT(*), (SELECT hash FROM fiscal_year_transition ORDER BY seq DESC LIMIT 1) FROM fiscal_year_transition"
        }
        "adjustment_attribution" => {
            "SELECT COUNT(*), (SELECT hash FROM adjustment_attribution ORDER BY seq DESC LIMIT 1) FROM adjustment_attribution"
        }
        _ => return Err(LedgerError::Store(format!("unknown log table {table}"))),
    };
    let (seq, hash): (i64, Option<Vec<u8>>) =
        conn.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok((
        seq as u64,
        match hash {
            Some(bytes) => hash_from_blob(&bytes)?,
            None => Hash::zero(),
        },
    ))
}

pub(crate) fn registry_exists(conn: &Connection, id: &str) -> Result<bool, LedgerError> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM voucher_registry WHERE id = ?1",
            params![id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub(crate) fn document_exists(conn: &Connection, id: &str) -> Result<bool, LedgerError> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM voucher_registry WHERE document_id = ?1 LIMIT 1",
            params![id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub(crate) fn read_entry_body(content: &ContentRow) -> Result<VoucherEntryBody, LedgerError> {
    let owner = VoucherId::parse(&content.id)?;
    Ok(aggountant_wire::verify_voucher_entry(
        &content.canonical_bytes,
        &owner,
        &content.prev_hash,
        &content.hash,
    )?)
}

pub(crate) fn read_v2_body(content: &ContentRow) -> Result<VoucherBodyV2, LedgerError> {
    match read_entry_body(content)? {
        VoucherEntryBody::Ordinary(body) => Ok(body),
        VoucherEntryBody::Reversal(_) => Err(LedgerError::VoucherReadCorrupt(format!(
            "entry {} is a reversal, not an ordinary body",
            content.id
        ))),
    }
}

/// Describe the current live representative of the slot a stale snapshot names,
/// so a refusal tells the caller what is current instead of only that it is old.
fn current_snapshot_hint(
    conn: &Connection,
    expected: &VoucherSnapshot,
) -> Result<String, LedgerError> {
    let registry = read_registry_opt(conn, expected.id().as_str())?;
    let Some(registry) = registry else {
        return Ok(format!("voucher {} no longer exists", expected.id()));
    };
    let Some(slot_id) = registry.slot_id else {
        return Ok(format!(
            "voucher {} has no slot (a reversal has no current live entry)",
            expected.id()
        ));
    };
    let slot = read_slot_opt(conn, &slot_id)?;
    let number = slot.as_ref().and_then(|s| s.number);
    let current = slot.and_then(|s| s.current_entry_id);
    let Some(current) = current else {
        return Ok(format!(
            "the slot{} has no current live entry",
            number.map(|n| format!(" #{n}")).unwrap_or_default()
        ));
    };
    let current_registry = read_registry_opt(conn, &current)?.ok_or_else(|| {
        LedgerError::Store(format!("slot {slot_id} points at missing entry {current}"))
    })?;
    let content = read_content_opt(conn, current_registry.content_seq)?.ok_or_else(|| {
        LedgerError::Store(format!(
            "voucher {current} points at missing content {}",
            current_registry.content_seq
        ))
    })?;
    let label = number
        .map(|n| format!("#{n}"))
        .unwrap_or_else(|| "(retired number)".to_string());
    Ok(format!(
        "the current live snapshot is {label} {current} version {} content hash {}; run `voucher show {} --json` for the current snapshot before preparing the change",
        current_registry.version,
        content.hash.to_hex(),
        number.unwrap_or(0)
    ))
}

pub(crate) fn validate_snapshot_matches(
    conn: &Connection,
    snapshot: &VoucherSnapshot,
    expected_state: Option<&str>,
    what: &str,
) -> Result<(RegistryRow, ContentRow), LedgerError> {
    let registry = read_registry_opt(conn, snapshot.id().as_str())?.ok_or_else(|| {
        LedgerError::VoucherNotFound(format!(
            "{what}: no voucher exists with id {}",
            snapshot.id()
        ))
    })?;
    if let Some(state) = expected_state {
        if registry.state != state {
            return Err(LedgerError::VoucherStateConflict(format!(
                "{what}: voucher {} is {}, expected {state}",
                snapshot.id(),
                registry.state
            )));
        }
    }
    if registry.version != snapshot.version() {
        return Err(LedgerError::StaleBaseVersion(format!(
            "{what}: expected voucher {} version {}, but {}",
            snapshot.id(),
            snapshot.version(),
            current_snapshot_hint(conn, snapshot)?
        )));
    }
    let content = read_content_opt(conn, registry.content_seq)?.ok_or_else(|| {
        LedgerError::Store(format!(
            "registry {} points at missing content {}",
            registry.id, registry.content_seq
        ))
    })?;
    if content.hash != snapshot.content_hash() {
        return Err(LedgerError::StaleBaseVersion(format!(
            "{what}: expected voucher {} content hash {}, but {}",
            snapshot.id(),
            snapshot.content_hash(),
            current_snapshot_hint(conn, snapshot)?
        )));
    }
    Ok((registry, content))
}

// ---------------------------------------------------------------------------
// Changeset reader
// ---------------------------------------------------------------------------

pub(crate) struct StoredChangeset {
    pub(crate) seq: u64,
    pub(crate) request_id: String,
    pub(crate) header: Vec<u8>,
    pub(crate) hash: Hash,
    pub(crate) ops: Vec<StoredOp>,
}

pub(crate) struct StoredOp {
    pub(crate) id: Option<String>,
    pub(crate) kind: String,
    pub(crate) payload: Vec<u8>,
}

pub(crate) fn read_changeset_by_request_id(
    conn: &Connection,
    request_id: &str,
) -> Result<Option<StoredChangeset>, LedgerError> {
    let seq: Option<u64> = conn
        .query_row(
            "SELECT seq FROM changeset WHERE request_id = ?1",
            params![request_id],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .map(|v| v as u64);
    let Some(seq) = seq else {
        return Ok(None);
    };
    read_changeset(conn, seq).map(Some)
}

pub(crate) fn read_changeset(conn: &Connection, seq: u64) -> Result<StoredChangeset, LedgerError> {
    let (request_id, header, hash): (String, Vec<u8>, Vec<u8>) = conn.query_row(
        "SELECT request_id, header, hash FROM changeset WHERE seq = ?1",
        params![seq],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let ops = {
        let mut stmt =
            conn.prepare("SELECT id, kind, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx")?;
        let rows = stmt.query_map(params![seq], |r| {
            Ok(StoredOp {
                id: r.get(0)?,
                kind: r.get(1)?,
                payload: r.get(2)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    Ok(StoredChangeset {
        seq,
        request_id,
        header,
        hash: hash_from_blob(&hash)?,
        ops,
    })
}

pub(crate) fn header_request_digest(header: &[u8]) -> Result<String, LedgerError> {
    let value: Value = serde_json::from_slice(header)
        .map_err(|error| LedgerError::Store(format!("changeset header is not JSON: {error}")))?;
    value
        .get("request_digest")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| LedgerError::Store("changeset header lacks request_digest".into()))
}

pub(crate) fn header_value(header: &[u8]) -> Result<Value, LedgerError> {
    serde_json::from_slice(header)
        .map_err(|error| LedgerError::Store(format!("changeset header is not JSON: {error}")))
}
pub(crate) struct Reject {
    pub(crate) error: LedgerError,
    pub(crate) target: String,
}

impl From<LedgerError> for Reject {
    fn from(error: LedgerError) -> Self {
        Reject {
            error,
            target: "fiscal:journal".to_string(),
        }
    }
}

impl From<aggountant_model::ModelError> for Reject {
    fn from(error: aggountant_model::ModelError) -> Self {
        Reject::from(LedgerError::from(error))
    }
}

impl From<rusqlite::Error> for Reject {
    fn from(error: rusqlite::Error) -> Self {
        Reject::from(LedgerError::from(error))
    }
}

pub(crate) fn record_rejection_in_tx(
    tx: &Connection,
    meta: &VoucherChangeMeta,
    request_hash: &str,
    rejection: &Reject,
) -> Result<(), LedgerError> {
    insert_rejection(
        tx,
        &RejectionRecord {
            reason_code: rejection.error.error_code().to_string(),
            request_hash: request_hash.to_string(),
            actor: meta.actor.id.clone(),
            target: rejection.target.clone(),
            note: rejection.error.to_string(),
        },
    )
}

pub(crate) fn pending_checkpoint_from_conn(conn: &Connection) -> Result<Checkpoint, LedgerError> {
    db_heads(conn)
}

pub(crate) fn insert_changeset_row(
    tx: &Connection,
    seq: u64,
    request_id: &str,
    header: &[u8],
    prev_hash: &Hash,
    hash: &Hash,
) -> Result<(), LedgerError> {
    tx.execute(
        "INSERT INTO changeset(seq, request_id, header, prev_hash, hash)
         VALUES(?1, ?2, ?3, ?4, ?5)",
        params![
            seq as i64,
            request_id,
            header,
            prev_hash.as_bytes().as_slice(),
            hash.as_bytes().as_slice()
        ],
    )?;
    Ok(())
}

pub(crate) fn insert_op_row(
    tx: &Connection,
    cs: u64,
    idx: u64,
    kind: &str,
    id: Option<&str>,
    payload: &[u8],
) -> Result<(), LedgerError> {
    tx.execute(
        "INSERT INTO changeset_op(cs, idx, kind, id, payload) VALUES(?1, ?2, ?3, ?4, ?5)",
        params![cs as i64, idx as i64, kind, id, payload],
    )?;
    Ok(())
}

pub(crate) fn is_storage_failure(error: &LedgerError) -> bool {
    matches!(
        error,
        LedgerError::Store(_)
            | LedgerError::CasConflict(_)
            | LedgerError::HashChainBroken(_)
            | LedgerError::VoucherReadCorrupt(_)
            | LedgerError::AuditUnavailable(_)
            | LedgerError::StoreMigrationRequired(_)
            | LedgerError::BackupFailed(_)
            | LedgerError::BackupUnverified(_)
            | LedgerError::StoreMigrationFailed(_)
    )
}

// ---------------------------------------------------------------------------
// Writer primitives: operations are built into one changeset
// ---------------------------------------------------------------------------

pub(crate) struct PendingOp {
    pub(crate) id: Option<String>,
    pub(crate) kind: &'static str,
    pub(crate) payload: Value,
}

pub(crate) struct BuiltChange {
    pub(crate) ops: Vec<PendingOp>,
    pub(crate) header_kind: &'static str,
    pub(crate) header_extra: Option<Value>,
}

pub(crate) struct CreateOutcome {
    pub(crate) entry_id: VoucherId,
    pub(crate) slot_id: SlotId,
    pub(crate) body: VoucherBodyV2,
}

pub(crate) struct CreateSpec<'a> {
    pub(crate) change: &'a VoucherChangeMeta,
    pub(crate) draft: &'a VoucherDraft,
    pub(crate) policy_set: &'a PolicySet,
    pub(crate) chart_version: &'a str,
    pub(crate) producer: &'a str,
    pub(crate) source_fingerprint: Option<&'a str>,
    /// A new slot named by the fresh entry ID; `None` uses `slot_id`.
    pub(crate) new_slot: bool,
    pub(crate) slot_id: Option<SlotId>,
    pub(crate) document_id: Option<DocumentId>,
    pub(crate) logical_origin_cs: Option<u64>,
    pub(crate) natural_keys: &'a [String],
    pub(crate) create_kind: &'a str,
    pub(crate) replaces: &'a [String],
    pub(crate) closing_authority: Option<&'a ClosingAuthority>,
    pub(crate) evidence_from_entries: &'a [String],
    pub(crate) extra_evidence: &'a [EvidenceRow],
    pub(crate) retiring_ids: &'a BTreeSet<String>,
}

pub(crate) struct RetiredEntry {
    pub(crate) id: VoucherId,
    pub(crate) slot_id: Option<SlotId>,
    pub(crate) document_id: DocumentId,
    pub(crate) target_snapshot: VoucherSnapshot,
    pub(crate) target_seq: u64,
}

pub(crate) struct OpBuilder<'a> {
    pub(crate) tx: &'a Connection,
    pub(crate) cs_seq: u64,
    pub(crate) intent_digest: &'a str,
    pub(crate) validate: &'a dyn Fn(&VoucherDraft, &str, &str) -> Result<(), LedgerError>,
    pub(crate) ops: Vec<PendingOp>,
    pub(crate) meta_actor_id: &'a str,
}

impl<'a> OpBuilder<'a> {
    pub(crate) fn new(
        tx: &'a Connection,
        cs_seq: u64,
        intent_digest: &'a str,
        validate: &'a dyn Fn(&VoucherDraft, &str, &str) -> Result<(), LedgerError>,
        meta_actor_id: &'a str,
    ) -> Self {
        OpBuilder {
            tx,
            cs_seq,
            intent_digest,
            validate,
            ops: Vec::new(),
            meta_actor_id,
        }
    }

    pub(crate) fn next_idx(&self) -> u64 {
        self.ops.len() as u64
    }

    pub(crate) fn push_op(
        &mut self,
        id: Option<String>,
        kind: &'static str,
        payload: Value,
    ) -> u64 {
        let idx = self.ops.len() as u64;
        self.ops.push(PendingOp { id, kind, payload });
        idx
    }

    pub(crate) fn reject(&self, error: LedgerError, target: impl Into<String>) -> Reject {
        Reject {
            error,
            target: target.into(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn append_content(
        &mut self,
        id: &VoucherId,
        canonical: Vec<u8>,
        hash: Hash,
        seq: u64,
        prev_seq: u64,
        prev_hash: Hash,
        chart_version: &str,
        natural_key: &str,
        source_fingerprint: Option<&str>,
        policy_set: &str,
        actor: &str,
        sealed_at: &str,
    ) -> Result<(), Reject> {
        let target = format!("fiscal:voucher:{id}");
        self.tx
            .execute(
                "INSERT INTO voucher_content(seq, id, prev_hash, hash, canonical_bytes,
                    chart_version, sealed_at, actor, natural_key, request_hash,
                    source_fingerprint, policy_set, software_version, sent_hash, cs)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, NULL, ?14)",
                params![
                    seq as i64,
                    id.as_str(),
                    prev_hash.as_bytes().as_slice(),
                    hash.as_bytes().as_slice(),
                    canonical,
                    chart_version,
                    sealed_at,
                    actor,
                    natural_key,
                    self.intent_digest,
                    source_fingerprint,
                    policy_set,
                    crate::SOFTWARE_VERSION,
                    self.cs_seq as i64,
                ],
            )
            .map_err(|e| self.reject(e.into(), target.clone()))?;
        let updated = self
            .tx
            .execute(
                "UPDATE chain_head SET head_hash = ?1, head_seq = ?2
                 WHERE series = ?3 AND head_seq = ?4 AND head_hash = ?5",
                params![
                    hash.as_bytes().as_slice(),
                    seq as i64,
                    SERIES,
                    prev_seq as i64,
                    prev_hash.as_bytes().as_slice()
                ],
            )
            .map_err(|e| self.reject(e.into(), target.clone()))?;
        if updated != 1 {
            return Err(self.reject(
                LedgerError::CasConflict(format!(
                    "content chain head moved under the writer lock at seq {seq}"
                )),
                target,
            ));
        }
        Ok(())
    }

    pub(crate) fn validate_correction_link(
        &self,
        correcting_id: &VoucherId,
        snapshot: &VoucherSnapshot,
        retiring_ids: &BTreeSet<String>,
    ) -> Result<Option<LinkRow>, Reject> {
        if snapshot.id() == correcting_id {
            return Err(self.reject(
                LedgerError::StaleCorrectionTarget(format!(
                    "voucher {correcting_id} cannot correct itself"
                )),
                format!("fiscal:voucher:{correcting_id}"),
            ));
        }
        if retiring_ids.contains(snapshot.id().as_str()) {
            return Err(self.reject(
                LedgerError::StaleCorrectionTarget(format!(
                    "correction target {} is being retired in this change",
                    snapshot.id()
                )),
                format!("fiscal:voucher:{}", snapshot.id()),
            ));
        }
        let target = read_registry_opt(self.tx, snapshot.id().as_str())
            .map_err(|e| self.reject(e, format!("fiscal:voucher:{}", snapshot.id())))?
            .ok_or_else(|| {
                self.reject(
                    LedgerError::StaleCorrectionTarget(format!(
                        "correction target {} does not exist",
                        snapshot.id()
                    )),
                    format!("fiscal:voucher:{}", snapshot.id()),
                )
            })?;
        if target.state != "live" {
            return Err(self.reject(
                LedgerError::StaleCorrectionTarget(format!(
                    "correction target {} is {}; a structured correction requires a live target",
                    snapshot.id(),
                    target.state
                )),
                format!("fiscal:voucher:{}", snapshot.id()),
            ));
        }
        let content = read_content_opt(self.tx, target.content_seq)
            .map_err(|e| self.reject(e, format!("fiscal:voucher:{}", target.id)))?
            .ok_or_else(|| {
                self.reject(
                    LedgerError::Store(format!(
                        "registry {} points at missing content {}",
                        target.id, target.content_seq
                    )),
                    format!("fiscal:voucher:{}", target.id),
                )
            })?;
        if target.version != snapshot.version() || content.hash != snapshot.content_hash() {
            return Err(self.reject(
                LedgerError::StaleCorrectionTarget(format!(
                    "correction target {} snapshot is version {} {}, but the live voucher is \
                     version {} {}",
                    snapshot.id(),
                    snapshot.version(),
                    snapshot.content_hash(),
                    target.version,
                    content.hash
                )),
                format!("fiscal:voucher:{}", snapshot.id()),
            ));
        }
        Ok(Some(LinkRow {
            correcting_id: correcting_id.as_str().to_string(),
            target_id: target.id,
            target_version: target.version,
            target_hash: content.hash,
            origin_cs: self.cs_seq,
        }))
    }

    pub(crate) fn insert_evidence_copy(
        &mut self,
        output_id: &str,
        document_id: &str,
        source_entry_ids: &[String],
    ) -> Result<Vec<EvidenceRow>, Reject> {
        let mut seen = BTreeSet::new();
        let mut rows = Vec::new();
        for entry_id in source_entry_ids {
            let evidence = read_evidence_for_entry(self.tx, entry_id)
                .map_err(|e| self.reject(e, format!("fiscal:voucher:{entry_id}")))?;
            for row in evidence {
                if seen.insert((row.evidence_hash.clone(), row.reference.clone())) {
                    let new_row = EvidenceRow {
                        entry_id: output_id.to_string(),
                        document_id: document_id.to_string(),
                        evidence_hash: row.evidence_hash,
                        reference: row.reference,
                        origin_cs: self.cs_seq,
                    };
                    self.tx
                        .execute(
                            "INSERT OR IGNORE INTO voucher_evidence
                                (entry_id, document_id, evidence_hash, reference, origin_cs)
                             VALUES(?1, ?2, ?3, ?4, ?5)",
                            params![
                                new_row.entry_id,
                                new_row.document_id,
                                new_row.evidence_hash,
                                new_row.reference,
                                new_row.origin_cs as i64
                            ],
                        )
                        .map_err(|e| {
                            self.reject(e.into(), format!("fiscal:voucher:{output_id}"))
                        })?;
                    rows.push(new_row);
                }
            }
        }
        Ok(rows)
    }

    pub(crate) fn create_entry(&mut self, spec: &CreateSpec<'_>) -> Result<CreateOutcome, Reject> {
        let target = "fiscal:voucher:create".to_string();
        validate_token(spec.producer, "producer").map_err(|e| self.reject(e, target.clone()))?;
        (self.validate)(spec.draft, &spec.policy_set.id, spec.chart_version)
            .map_err(|e| self.reject(e, target.clone()))?;
        let gate = PeriodGate {
            posting_date: spec.draft.posting_date(),
            authority: spec.closing_authority,
            corrects_vat_period: spec.draft.corrects_vat_period(),
        };
        if let Some((refusal, t)) =
            posting_gate_refusal(self.tx, &gate).map_err(|e| self.reject(e, target.clone()))?
        {
            return Err(self.reject(refusal, t));
        }
        let entry_id = VoucherId::generate_unused(|candidate| {
            registry_exists(self.tx, candidate.as_str()).unwrap_or(true)
        })
        .map_err(|e| self.reject(e.into(), target.clone()))?;
        let target = format!("fiscal:voucher:{entry_id}");
        let document_id = match &spec.document_id {
            Some(id) => id.clone(),
            None => DocumentId::generate_unused(|candidate| {
                document_exists(self.tx, candidate.as_str()).unwrap_or(true)
            })
            .map_err(|e| self.reject(e.into(), target.clone()))?,
        };
        let logical_origin_cs = spec.logical_origin_cs.unwrap_or(self.cs_seq);
        let link = if let Some(snapshot) = spec.draft.corrects() {
            self.validate_correction_link(&entry_id, snapshot, spec.retiring_ids)?
        } else {
            None
        };
        let body =
            VoucherBodyV2::from_draft(spec.draft, entry_id.clone(), spec.chart_version.to_string())
                .map_err(|e| self.reject(e.into(), target.clone()))?;
        let (prev_seq, prev_hash) =
            content_chain_head(self.tx).map_err(|e| self.reject(e, target.clone()))?;
        let seq = prev_seq + 1;
        let (canonical, hash) = aggountant_wire::seal_voucher_body_v2(&prev_hash, &body)
            .map_err(|e| self.reject(e.into(), target.clone()))?;
        let time = Instant::now().to_string();
        let natural_key = format!("internal:entry:{entry_id}");
        self.append_content(
            &entry_id,
            canonical,
            hash,
            seq,
            prev_seq,
            prev_hash,
            spec.chart_version,
            &natural_key,
            spec.source_fingerprint,
            &spec.policy_set.id,
            &spec.change.actor.id,
            &time,
        )?;
        let slot_id = if spec.new_slot {
            SlotId::from_voucher_id(entry_id.clone())
        } else {
            spec.slot_id.clone().ok_or_else(|| {
                self.reject(
                    LedgerError::Store("existing slot not named".into()),
                    target.clone(),
                )
            })?
        };
        let op_idx = self.next_idx();
        let slot_before: Option<SlotRow> = if spec.new_slot {
            None
        } else {
            let current = read_slot_opt(self.tx, slot_id.as_str())
                .map_err(|e| self.reject(e, target.clone()))?
                .ok_or_else(|| {
                    self.reject(
                        LedgerError::Store(format!("slot {slot_id} does not exist")),
                        target.clone(),
                    )
                })?;
            if current.document_id != document_id.as_str() {
                return Err(self.reject(
                    LedgerError::VoucherStateConflict(format!(
                        "slot {slot_id} belongs to document {}, not {document_id}",
                        current.document_id
                    )),
                    target.clone(),
                ));
            }
            if current.current_entry_id.is_some() {
                return Err(self.reject(
                    LedgerError::VoucherStateConflict(format!(
                        "slot {slot_id} still has live entry {}",
                        current.current_entry_id.unwrap_or_default()
                    )),
                    target.clone(),
                ));
            }
            Some(current)
        };
        let slot_after = if spec.new_slot {
            let row = SlotRow {
                slot_id: slot_id.as_str().to_string(),
                document_id: document_id.as_str().to_string(),
                origin_cs: logical_origin_cs,
                current_entry_id: Some(entry_id.as_str().to_string()),
                number: None,
            };
            // Insert the registry row first so deferred FKs resolve at commit.
            self.tx
                .execute(
                    "INSERT INTO voucher_registry(id, state, version, content_seq, document_id,
                        slot_id, created_cs, created_idx, last_cs, origin_cs, producer)
                     VALUES(?1, 'live', 1, ?2, ?3, ?4, ?5, ?6, ?5, ?7, ?8)",
                    params![
                        entry_id.as_str(),
                        seq as i64,
                        document_id.as_str(),
                        slot_id.as_str(),
                        self.cs_seq as i64,
                        op_idx as i64,
                        logical_origin_cs as i64,
                        spec.producer
                    ],
                )
                .map_err(|e| self.reject(e.into(), target.clone()))?;
            self.tx
                .execute(
                    "INSERT INTO voucher_slot(slot_id, document_id, origin_cs, current_entry_id)
                     VALUES(?1, ?2, ?3, ?4)",
                    params![
                        slot_id.as_str(),
                        document_id.as_str(),
                        logical_origin_cs as i64,
                        entry_id.as_str()
                    ],
                )
                .map_err(|e| self.reject(e.into(), target.clone()))?;
            row
        } else {
            let mut row = slot_before.clone().expect("existing slot");
            self.tx
                .execute(
                    "INSERT INTO voucher_registry(id, state, version, content_seq, document_id,
                        slot_id, created_cs, created_idx, last_cs, origin_cs, producer)
                     VALUES(?1, 'live', 1, ?2, ?3, ?4, ?5, ?6, ?5, ?7, ?8)",
                    params![
                        entry_id.as_str(),
                        seq as i64,
                        document_id.as_str(),
                        slot_id.as_str(),
                        self.cs_seq as i64,
                        op_idx as i64,
                        logical_origin_cs as i64,
                        spec.producer
                    ],
                )
                .map_err(|e| self.reject(e.into(), target.clone()))?;
            self.tx
                .execute(
                    "UPDATE voucher_slot SET current_entry_id = ?1, origin_cs = ?2
                     WHERE slot_id = ?3 AND current_entry_id IS NULL",
                    params![
                        entry_id.as_str(),
                        logical_origin_cs as i64,
                        slot_id.as_str()
                    ],
                )
                .map_err(|e| self.reject(e.into(), target.clone()))?;
            row.current_entry_id = Some(entry_id.as_str().to_string());
            row.origin_cs = logical_origin_cs;
            row
        };
        let registry = RegistryRow {
            id: entry_id.as_str().to_string(),
            state: "live".to_string(),
            version: 1,
            content_seq: seq,
            document_id: document_id.as_str().to_string(),
            slot_id: Some(slot_id.as_str().to_string()),
            created_cs: self.cs_seq,
            created_idx: op_idx,
            last_cs: self.cs_seq,
            origin_cs: logical_origin_cs,
            producer: spec.producer.to_string(),
        };
        if let Some(link) = &link {
            insert_link(self.tx, link).map_err(|e| self.reject(e, target.clone()))?;
        }
        for key in spec.natural_keys {
            validate_natural_key(key).map_err(|e| self.reject(e, target.clone()))?;
            self.tx
                .execute(
                    "INSERT INTO idempotency(natural_key, id, original_request_hash)
                     VALUES(?1, ?2, ?3)",
                    params![key, entry_id.as_str(), self.intent_digest],
                )
                .map_err(|e| self.reject(e.into(), target.clone()))?;
        }
        let mut evidence_rows = self.insert_evidence_copy(
            entry_id.as_str(),
            document_id.as_str(),
            spec.evidence_from_entries,
        )?;
        for row in spec.extra_evidence {
            if evidence_rows
                .iter()
                .any(|r| r.evidence_hash == row.evidence_hash && r.reference == row.reference)
            {
                continue;
            }
            let new_row = EvidenceRow {
                entry_id: entry_id.as_str().to_string(),
                document_id: document_id.as_str().to_string(),
                evidence_hash: row.evidence_hash.clone(),
                reference: row.reference.clone(),
                origin_cs: self.cs_seq,
            };
            self.tx
                .execute(
                    "INSERT OR IGNORE INTO voucher_evidence
                        (entry_id, document_id, evidence_hash, reference, origin_cs)
                     VALUES(?1, ?2, ?3, ?4, ?5)",
                    params![
                        new_row.entry_id,
                        new_row.document_id,
                        new_row.evidence_hash,
                        new_row.reference,
                        new_row.origin_cs as i64
                    ],
                )
                .map_err(|e| self.reject(e.into(), target.clone()))?;
            evidence_rows.push(new_row);
        }
        let dependency_rows = crate::store::voucher_process::insert_create_dependencies(
            self.tx,
            entry_id.as_str(),
            document_id.as_str(),
            slot_id.as_str(),
            hash,
            spec.draft,
            spec.natural_keys,
            self.cs_seq,
        )
        .map_err(|e| self.reject(e, target.clone()))?;
        let payload = json!({
            "format_version": FORMAT_VERSION,
            "id": entry_id.as_str(),
            "document_id": document_id.as_str(),
            "slot_id": slot_id.as_str(),
            "producer": spec.producer,
            "natural_keys": spec.natural_keys,
            "content_seq": seq,
            "prev_hash": prev_hash.to_hex(),
            "hash": hash.to_hex(),
            "chart_version": spec.chart_version,
            "sealed_at": time,
            "actor": spec.change.actor.id,
            "natural_key": natural_key,
            "request_hash": self.intent_digest,
            "source_fingerprint": spec.source_fingerprint,
            "policy_set": spec.policy_set.id,
            "software_version": crate::SOFTWARE_VERSION,
            "sent_hash": Value::Null,
            "closing_authority": spec.closing_authority.map(|a| json!({
                "run_id": a.run_id(),
                "period": a.period().to_string(),
            })),
            "create_kind": spec.create_kind,
            "replaces": spec.replaces,
            "slot_before": slot_before.as_ref().map(SlotRow::to_value).unwrap_or(Value::Null),
            "slot_after": slot_after.to_value(),
            "before": Value::Null,
            "after": registry.to_value(),
            "link_before": Value::Null,
            "link_after": link.as_ref().map(LinkRow::to_value).unwrap_or(Value::Null),
            "evidence_attached": evidence_rows.iter().map(EvidenceRow::to_value).collect::<Vec<_>>(),
            "dependencies_added": dependency_rows.iter().map(|d| d.to_value()).collect::<Vec<_>>(),
        });
        self.push_op(
            Some(entry_id.as_str().to_string()),
            "voucher.create",
            payload,
        );
        Ok(CreateOutcome {
            entry_id,
            slot_id,
            body,
        })
    }

    pub(crate) fn retire_entry(
        &mut self,
        id: &VoucherId,
        expected: &VoucherSnapshot,
        reversal_id: &VoucherId,
        closing_authority: Option<&ClosingAuthority>,
        continuing_slot: bool,
        allow_transferable_dependencies: bool,
    ) -> Result<RetiredEntry, Reject> {
        let target = format!("fiscal:voucher:{id}");
        let registry = read_registry_opt(self.tx, id.as_str())
            .map_err(|e| self.reject(e, target.clone()))?
            .ok_or_else(|| {
                self.reject(
                    LedgerError::VoucherNotFound(format!("no voucher exists with id {id}")),
                    target.clone(),
                )
            })?;
        if registry.state != "live" {
            let hint = current_snapshot_hint(self.tx, expected)
                .map_err(|e| self.reject(e, target.clone()))?;
            return Err(self.reject(
                LedgerError::StaleBaseVersion(format!(
                    "voucher {id} is {} and cannot be retired as the current entry; {hint}",
                    registry.state
                )),
                target.clone(),
            ));
        }
        crate::store::voucher_process::check_entry_change_allowed_with(
            self.tx,
            id.as_str(),
            "retire",
            allow_transferable_dependencies,
        )
        .map_err(|e| self.reject(e, target.clone()))?;
        if registry.version != expected.version() || registry.id != expected.id().as_str() {
            let hint = current_snapshot_hint(self.tx, expected)
                .map_err(|e| self.reject(e, target.clone()))?;
            return Err(self.reject(
                LedgerError::StaleBaseVersion(format!(
                    "expected voucher {id} version {}, but {hint}",
                    expected.version()
                )),
                target.clone(),
            ));
        }
        let content = read_content_opt(self.tx, registry.content_seq)
            .map_err(|e| self.reject(e, target.clone()))?
            .ok_or_else(|| {
                self.reject(
                    LedgerError::Store(format!(
                        "registry {id} points at missing content {}",
                        registry.content_seq
                    )),
                    target.clone(),
                )
            })?;
        if content.hash != expected.content_hash() {
            let hint = current_snapshot_hint(self.tx, expected)
                .map_err(|e| self.reject(e, target.clone()))?;
            return Err(self.reject(
                LedgerError::StaleBaseVersion(format!(
                    "expected voucher {id} content hash {}, but {hint}",
                    expected.content_hash()
                )),
                target.clone(),
            ));
        }
        let body = match read_entry_body(&content).map_err(|e| self.reject(e, target.clone()))? {
            VoucherEntryBody::Ordinary(body) => body,
            VoucherEntryBody::Reversal(_) => {
                return Err(self.reject(
                    LedgerError::VoucherStateConflict("a reversal cannot be retired".into()),
                    target.clone(),
                ))
            }
        };
        if body.corrects_vat_period().is_some() {
            return Err(self.reject(
                LedgerError::VoucherStateConflict(format!(
                    "voucher {id} is a VAT correction; the creation-only correction exception \
                     does not permit retiring it"
                )),
                target.clone(),
            ));
        }
        if read_link_opt(self.tx, id.as_str())
            .map_err(|e| self.reject(e, target.clone()))?
            .is_some()
        {
            return Err(self.reject(
                LedgerError::CorrectionTargetProtected(format!(
                    "voucher {id} is a structured correction and is permanent; direct a further \
                     correction at the mistake instead"
                )),
                target.clone(),
            ));
        }
        ensure_not_protected_target(self.tx, id.as_str())
            .map_err(|e| self.reject(e, target.clone()))?;
        let gate = PeriodGate {
            posting_date: body.posting_date(),
            authority: closing_authority,
            corrects_vat_period: body.corrects_vat_period(),
        };
        if let Some((refusal, t)) =
            posting_gate_refusal(self.tx, &gate).map_err(|e| self.reject(e, target.clone()))?
        {
            return Err(self.reject(refusal, t));
        }
        let slot_id = registry.slot_id.clone().ok_or_else(|| {
            self.reject(
                LedgerError::VoucherStateConflict(format!(
                    "ordinary entry {id} has no slot ownership"
                )),
                target.clone(),
            )
        })?;
        let slot_before = read_slot_opt(self.tx, &slot_id)
            .map_err(|e| self.reject(e, target.clone()))?
            .ok_or_else(|| {
                self.reject(
                    LedgerError::Store(format!("slot {slot_id} does not exist")),
                    target.clone(),
                )
            })?;
        if slot_before.current_entry_id.as_deref() != Some(id.as_str()) {
            return Err(self.reject(
                LedgerError::VoucherStateConflict(format!(
                    "slot {slot_id} current entry is {:?}, not {id}",
                    slot_before.current_entry_id
                )),
                target.clone(),
            ));
        }
        let new_version = registry.version + 1;
        let after = RegistryRow {
            id: registry.id.clone(),
            state: "void".to_string(),
            version: new_version,
            content_seq: registry.content_seq,
            document_id: registry.document_id.clone(),
            slot_id: registry.slot_id.clone(),
            created_cs: registry.created_cs,
            created_idx: registry.created_idx,
            last_cs: self.cs_seq,
            origin_cs: registry.origin_cs,
            producer: registry.producer.clone(),
        };
        let updated = self
            .tx
            .execute(
                "UPDATE voucher_registry SET state = 'void', version = ?1, last_cs = ?2
                 WHERE id = ?3 AND version = ?4 AND state = 'live'",
                params![
                    new_version as i64,
                    self.cs_seq as i64,
                    id.as_str(),
                    registry.version as i64
                ],
            )
            .map_err(|e| self.reject(e.into(), target.clone()))?;
        if updated != 1 {
            return Err(self.reject(
                LedgerError::CasConflict(format!(
                    "voucher {id} registry row moved under the writer lock"
                )),
                target.clone(),
            ));
        }
        let mut slot_after = slot_before.clone();
        slot_after.current_entry_id = None;
        if !continuing_slot {
            slot_after.origin_cs = self.cs_seq;
        }
        self.tx
            .execute(
                "UPDATE voucher_slot SET current_entry_id = NULL, origin_cs = ?1
                 WHERE slot_id = ?2 AND current_entry_id = ?3",
                params![slot_after.origin_cs as i64, slot_id, id.as_str()],
            )
            .map_err(|e| self.reject(e.into(), target.clone()))?;
        let payload = json!({
            "format_version": FORMAT_VERSION,
            "id": id.as_str(),
            "reversal_id": reversal_id.as_str(),
            "target_snapshot": {
                "id": id.as_str(),
                "version": registry.version,
                "content_hash": content.hash.to_hex(),
            },
            "target_seq": registry.content_seq,
            "before": registry.to_value(),
            "after": after.to_value(),
            "slot_before": slot_before.to_value(),
            "slot_after": slot_after.to_value(),
            "closing_authority": closing_authority.map(|a| json!({
                "run_id": a.run_id(),
                "period": a.period().to_string(),
            })),
        });
        self.push_op(Some(id.as_str().to_string()), "voucher.retire", payload);
        Ok(RetiredEntry {
            id: id.clone(),
            slot_id: Some(SlotId::parse(&slot_id)?),
            document_id: DocumentId::parse(&registry.document_id)?,
            target_snapshot: VoucherSnapshot::new(id.clone(), registry.version, content.hash)?,
            target_seq: registry.content_seq,
        })
    }

    pub(crate) fn reverse_entry(
        &mut self,
        retired: &RetiredEntry,
        reversal_id: VoucherId,
    ) -> Result<Value, Reject> {
        let target = format!("fiscal:voucher:{}", retired.id);
        if read_reversal_of_by_target(self.tx, retired.id.as_str())
            .map_err(|e| self.reject(e, target.clone()))?
            .is_some()
        {
            return Err(self.reject(
                LedgerError::VoucherStateConflict(format!(
                    "voucher {} has already been reversed",
                    retired.id
                )),
                target,
            ));
        }
        let target = format!("fiscal:voucher:{reversal_id}");
        let body = VoucherReversal::from_target(
            reversal_id.clone(),
            retired.target_snapshot.clone(),
            retired.target_seq,
        )
        .map_err(|e| self.reject(e.into(), target.clone()))?;
        let (prev_seq, prev_hash) =
            content_chain_head(self.tx).map_err(|e| self.reject(e, target.clone()))?;
        let seq = prev_seq + 1;
        let (canonical, hash) = aggountant_wire::seal_voucher_reversal(&prev_hash, &body)
            .map_err(|e| self.reject(e.into(), target.clone()))?;
        let time = Instant::now().to_string();
        let natural_key = format!("internal:reversal:{reversal_id}");
        self.append_content(
            &reversal_id,
            canonical,
            hash,
            seq,
            prev_seq,
            prev_hash,
            "internal:reversal",
            &natural_key,
            None,
            "internal:reversal",
            &self.meta_actor_hint(&retired.id),
            &time,
        )
        .map_err(|mut r| {
            r.target = target.clone();
            r
        })?;
        let op_idx = self.next_idx();
        let registry = RegistryRow {
            id: reversal_id.as_str().to_string(),
            state: "reversal".to_string(),
            version: 1,
            content_seq: seq,
            document_id: retired.document_id.as_str().to_string(),
            slot_id: None,
            created_cs: self.cs_seq,
            created_idx: op_idx,
            last_cs: self.cs_seq,
            origin_cs: self.cs_seq,
            producer: "internal:reversal".to_string(),
        };
        self.tx
            .execute(
                "INSERT INTO voucher_registry(id, state, version, content_seq, document_id,
                    slot_id, created_cs, created_idx, last_cs, origin_cs, producer)
                 VALUES(?1, 'reversal', 1, ?2, ?3, NULL, ?4, ?5, ?4, ?4, 'internal:reversal')",
                params![
                    reversal_id.as_str(),
                    seq as i64,
                    retired.document_id.as_str(),
                    self.cs_seq as i64,
                    op_idx as i64
                ],
            )
            .map_err(|e| self.reject(e.into(), target.clone()))?;
        let reversal_of = ReversalOfRow {
            reversal_id: reversal_id.as_str().to_string(),
            target_id: retired.id.as_str().to_string(),
            target_version: retired.target_snapshot.version(),
            target_hash: retired.target_snapshot.content_hash(),
            target_seq: retired.target_seq,
            origin_cs: self.cs_seq,
        };
        self.tx
            .execute(
                "INSERT INTO reversal_of(reversal_id, target_id, target_version, target_hash,
                    target_seq, origin_cs)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    reversal_of.reversal_id,
                    reversal_of.target_id,
                    reversal_of.target_version as i64,
                    reversal_of.target_hash.as_bytes().as_slice(),
                    reversal_of.target_seq as i64,
                    reversal_of.origin_cs as i64
                ],
            )
            .map_err(|e| self.reject(e.into(), target.clone()))?;
        let payload = json!({
            "format_version": FORMAT_VERSION,
            "id": reversal_id.as_str(),
            "target_snapshot": {
                "id": retired.id.as_str(),
                "version": retired.target_snapshot.version(),
                "content_hash": retired.target_snapshot.content_hash().to_hex(),
            },
            "target_seq": retired.target_seq,
            "content_seq": seq,
            "prev_hash": prev_hash.to_hex(),
            "hash": hash.to_hex(),
            "chart_version": "internal:reversal",
            "sealed_at": time,
            "actor": self.meta_actor_id,
            "natural_key": natural_key,
            "request_hash": self.intent_digest,
            "source_fingerprint": Value::Null,
            "policy_set": "internal:reversal",
            "software_version": crate::SOFTWARE_VERSION,
            "sent_hash": Value::Null,
            "before": Value::Null,
            "after": registry.to_value(),
            "reversal_of": reversal_of.to_value(),
        });
        self.push_op(
            Some(reversal_id.as_str().to_string()),
            "voucher.reverse",
            payload,
        );
        Ok(json!({
            "reversal_id": reversal_id.as_str(),
            "entry_id": reversal_id.as_str(),
            "state": "reversal",
            "version": 1,
            "content_seq": seq,
            "content_hash": hash.to_hex(),
        }))
    }

    pub(crate) fn assign_slot_number(
        &mut self,
        slot_id: &str,
        entry_id: &str,
        reason: &str,
    ) -> Result<u64, Reject> {
        let target = format!("fiscal:slot:{slot_id}");
        let slot = read_slot_opt(self.tx, slot_id)
            .map_err(|e| self.reject(e, target.clone()))?
            .ok_or_else(|| {
                self.reject(
                    LedgerError::Store(format!("slot {slot_id} does not exist")),
                    target.clone(),
                )
            })?;
        if slot.number.is_some() {
            return Err(self.reject(
                LedgerError::VoucherStateConflict(format!(
                    "slot {slot_id} already holds number {}",
                    slot.number.unwrap_or_default()
                )),
                target.clone(),
            ));
        }
        let max: i64 = self
            .tx
            .query_row(
                "SELECT COALESCE(MAX(number), 0) FROM voucher_slot",
                [],
                |r| r.get(0),
            )
            .map_err(|e| self.reject(e.into(), target.clone()))?;
        let chosen = (max as u64).checked_add(1).ok_or_else(|| {
            self.reject(
                LedgerError::NumberAssignmentConflict("voucher number space exhausted".into()),
                target.clone(),
            )
        })?;
        if chosen > i64::MAX as u64 {
            return Err(self.reject(
                LedgerError::NumberAssignmentConflict("voucher number space exhausted".into()),
                target,
            ));
        }
        let updated = self
            .tx
            .execute(
                "UPDATE voucher_slot SET number = ?1 WHERE slot_id = ?2 AND number IS NULL",
                params![chosen as i64, slot_id],
            )
            .map_err(|e| self.reject(e.into(), format!("fiscal:slot:{slot_id}")))?;
        if updated != 1 {
            return Err(self.reject(
                LedgerError::CasConflict(format!(
                    "slot {slot_id} changed under the writer lock while assigning {chosen}"
                )),
                format!("fiscal:slot:{slot_id}"),
            ));
        }
        let payload = json!({
            "format_version": FORMAT_VERSION,
            "slot_id": slot_id,
            "document_id": slot.document_id,
            "entry_id": entry_id,
            "number": chosen,
            "reason": reason,
        });
        self.push_op(None, "number.assign", payload);
        Ok(chosen)
    }

    fn meta_actor_hint(&self, _target: &VoucherId) -> String {
        self.meta_actor_id.to_string()
    }
}

fn insert_link(tx: &Connection, link: &LinkRow) -> Result<(), LedgerError> {
    tx.execute(
        "INSERT INTO voucher_link(correcting_id, target_id, target_version, target_hash, origin_cs)
         VALUES(?1, ?2, ?3, ?4, ?5)",
        params![
            link.correcting_id,
            link.target_id,
            link.target_version as i64,
            link.target_hash.as_bytes().as_slice(),
            link.origin_cs as i64
        ],
    )?;
    Ok(())
}

fn protected_target_dependents(conn: &Connection, id: &str) -> Result<Vec<String>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT l.correcting_id FROM voucher_link l
         JOIN voucher_registry r ON r.id = l.correcting_id
         WHERE l.target_id = ?1 AND r.state = 'live' AND l.correcting_id <> ?1
         ORDER BY l.correcting_id",
    )?;
    let rows = stmt
        .query_map(params![id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn ensure_not_protected_target(conn: &Connection, id: &str) -> Result<(), LedgerError> {
    let dependents = protected_target_dependents(conn, id)?;
    if let Some(dependent) = dependents.first() {
        return Err(LedgerError::CorrectionTargetProtected(format!(
            "voucher {id} is named as the correction target by live voucher {dependent}; \
             change or void the correction first"
        )));
    }
    Ok(())
}
// ---------------------------------------------------------------------------
// Commands dispatched through the one writer
// ---------------------------------------------------------------------------

pub(crate) enum JournalInternalChange<'a> {
    Create {
        change: &'a VoucherChangeMeta,
        draft: &'a VoucherDraft,
        natural_keys: &'a [String],
        producer: &'a str,
        policy_set: &'a PolicySet,
        source_fingerprint: Option<&'a str>,
        chart_version: &'a str,
        closing_authority: Option<&'a ClosingAuthority>,
        process: Option<&'a crate::store::voucher_process::ProcessBinding>,
    },
    ProcessAdopt {
        change: &'a VoucherChangeMeta,
        binding: crate::store::voucher_process::ProcessBinding,
        producer: String,
        entry_id: String,
        missing_dependencies: Vec<crate::store::voucher_process::ProcessDependencySpec>,
    },
    CompleteProcess {
        change: &'a VoucherChangeMeta,
        run_id: &'a str,
        effect_key: &'a str,
        resume_key: Option<&'a str>,
    },
    ReleaseDependency {
        change: &'a VoucherChangeMeta,
        dependency_id: &'a str,
    },
    Edit {
        change: &'a VoucherChangeMeta,
        snapshot: &'a VoucherSnapshot,
        draft: &'a VoucherDraft,
        policy_set: &'a PolicySet,
        chart_version: &'a str,
        closing_authority: Option<&'a ClosingAuthority>,
        dependencies: &'a DependencyDisposition,
    },
    Split {
        change: &'a VoucherChangeMeta,
        snapshot: &'a VoucherSnapshot,
        drafts: &'a [VoucherDraft],
        continuing_index: usize,
        policy_set: &'a PolicySet,
        chart_version: &'a str,
        closing_authority: Option<&'a ClosingAuthority>,
        dependencies: &'a DependencyDisposition,
    },
    Merge {
        change: &'a VoucherChangeMeta,
        snapshots: &'a [VoucherSnapshot],
        survivor_entry_id: &'a VoucherId,
        draft: &'a VoucherDraft,
        policy_set: &'a PolicySet,
        chart_version: &'a str,
        closing_authority: Option<&'a ClosingAuthority>,
        dependencies: &'a DependencyDisposition,
    },
    Void {
        change: &'a VoucherChangeMeta,
        snapshot: &'a VoucherSnapshot,
        dependencies: &'a DependencyDisposition,
    },
    Undo {
        change: &'a VoucherChangeMeta,
        target_changeset_seq: u64,
        target_changeset_hash: &'a str,
    },
    Rebook {
        change: &'a VoucherChangeMeta,
        retired: &'a VoucherSnapshot,
        siblings: &'a [VoucherSnapshot],
        draft: &'a VoucherDraft,
        missing_amount: &'a Money,
        policy_set: &'a PolicySet,
        chart_version: &'a str,
    },
    AttachEvidence {
        change: &'a VoucherChangeMeta,
        document_id: &'a DocumentId,
        entry: &'a VoucherSnapshot,
        evidence_hash: &'a Hash,
        reference: &'a str,
    },
}

impl JournalInternalChange<'_> {
    fn change(&self) -> &VoucherChangeMeta {
        match self {
            JournalInternalChange::Create { change, .. }
            | JournalInternalChange::Edit { change, .. }
            | JournalInternalChange::Split { change, .. }
            | JournalInternalChange::Merge { change, .. }
            | JournalInternalChange::Void { change, .. }
            | JournalInternalChange::Undo { change, .. }
            | JournalInternalChange::Rebook { change, .. }
            | JournalInternalChange::AttachEvidence { change, .. }
            | JournalInternalChange::ProcessAdopt { change, .. }
            | JournalInternalChange::CompleteProcess { change, .. }
            | JournalInternalChange::ReleaseDependency { change, .. } => change,
        }
    }

    fn intent_value(&self) -> Result<Value, LedgerError> {
        let change = self.change();
        let base = |kind: &str| -> Value {
            json!({
                "format_version": FORMAT_VERSION,
                "kind": kind,
                "actor_kind": change.actor.kind,
                "actor_id": change.actor.id,
                "principal": change.principal,
                "reason": change.reason,
            })
        };
        let snap_json = |s: &VoucherSnapshot| {
            json!({
                "id": s.id().as_str(),
                "version": s.version(),
                "content_hash": s.content_hash().to_hex(),
            })
        };
        let authority = |a: Option<&ClosingAuthority>| match a {
            Some(a) => json!({"run_id": a.run_id(), "period": a.period().to_string()}),
            None => Value::Null,
        };
        let draft_value = |d: &VoucherDraft| -> Result<Value, LedgerError> {
            serde_json::to_value(d).map_err(|e| LedgerError::Store(e.to_string()))
        };
        Ok(match self {
            JournalInternalChange::Create {
                draft,
                natural_keys,
                producer,
                policy_set,
                source_fingerprint,
                closing_authority,
                process,
                ..
            } => {
                let mut v = base("voucher.create");
                let obj = v.as_object_mut().expect("object");
                obj.insert("natural_keys".to_string(), json!(natural_keys));
                obj.insert("producer".to_string(), json!(producer));
                obj.insert("policy_set".to_string(), json!(policy_set.id));
                obj.insert("source_fingerprint".to_string(), json!(source_fingerprint));
                obj.insert(
                    "closing_authority".to_string(),
                    authority(*closing_authority),
                );
                obj.insert("draft".to_string(), draft_value(draft)?);
                if let Some(binding) = process {
                    obj.insert(
                        "process".to_string(),
                        serde_json::to_value(binding)
                            .map_err(|e| LedgerError::Store(e.to_string()))?,
                    );
                }
                v
            }
            JournalInternalChange::Edit {
                snapshot,
                draft,
                policy_set,
                closing_authority,
                dependencies,
                ..
            } => {
                let mut v = base("voucher.edit");
                let obj = v.as_object_mut().expect("object");
                obj.insert("snapshot".to_string(), snap_json(snapshot));
                obj.insert("policy_set".to_string(), json!(policy_set.id));
                obj.insert(
                    "closing_authority".to_string(),
                    authority(*closing_authority),
                );
                obj.insert("draft".to_string(), draft_value(draft)?);
                obj.insert(
                    "dependencies".to_string(),
                    serde_json::to_value(dependencies)
                        .map_err(|e| LedgerError::Store(e.to_string()))?,
                );
                v
            }
            JournalInternalChange::Split {
                snapshot,
                drafts,
                continuing_index,
                policy_set,
                closing_authority,
                dependencies,
                ..
            } => {
                let mut v = base("voucher.split");
                let obj = v.as_object_mut().expect("object");
                obj.insert("snapshot".to_string(), snap_json(snapshot));
                obj.insert(
                    "drafts".to_string(),
                    serde_json::to_value(drafts).map_err(|e| LedgerError::Store(e.to_string()))?,
                );
                obj.insert("continuing_index".to_string(), json!(continuing_index));
                obj.insert("policy_set".to_string(), json!(policy_set.id));
                obj.insert(
                    "closing_authority".to_string(),
                    authority(*closing_authority),
                );
                obj.insert(
                    "dependencies".to_string(),
                    serde_json::to_value(dependencies)
                        .map_err(|e| LedgerError::Store(e.to_string()))?,
                );
                v
            }
            JournalInternalChange::Merge {
                snapshots,
                survivor_entry_id,
                draft,
                policy_set,
                closing_authority,
                dependencies,
                ..
            } => {
                let mut v = base("voucher.merge");
                let obj = v.as_object_mut().expect("object");
                obj.insert(
                    "snapshots".to_string(),
                    json!(snapshots.iter().map(snap_json).collect::<Vec<_>>()),
                );
                obj.insert(
                    "survivor_entry_id".to_string(),
                    json!(survivor_entry_id.as_str()),
                );
                obj.insert("policy_set".to_string(), json!(policy_set.id));
                obj.insert(
                    "closing_authority".to_string(),
                    authority(*closing_authority),
                );
                obj.insert("draft".to_string(), draft_value(draft)?);
                obj.insert(
                    "dependencies".to_string(),
                    serde_json::to_value(dependencies)
                        .map_err(|e| LedgerError::Store(e.to_string()))?,
                );
                v
            }
            JournalInternalChange::Void {
                snapshot: s,
                dependencies,
                ..
            } => {
                let mut v = base("voucher.void");
                let obj = v.as_object_mut().expect("object");
                obj.insert("snapshot".to_string(), snap_json(s));
                obj.insert(
                    "dependencies".to_string(),
                    serde_json::to_value(dependencies)
                        .map_err(|e| LedgerError::Store(e.to_string()))?,
                );
                v
            }
            JournalInternalChange::Undo {
                target_changeset_seq,
                target_changeset_hash,
                ..
            } => {
                let mut v = base("changeset.undo");
                let obj = v.as_object_mut().expect("object");
                obj.insert(
                    "target_changeset_seq".to_string(),
                    json!(target_changeset_seq),
                );
                obj.insert(
                    "target_changeset_hash".to_string(),
                    json!(target_changeset_hash),
                );
                v
            }
            JournalInternalChange::Rebook {
                retired,
                siblings,
                draft,
                missing_amount,
                policy_set,
                ..
            } => {
                let mut v = base("voucher.rebook");
                let obj = v.as_object_mut().expect("object");
                obj.insert("retired".to_string(), snap_json(retired));
                obj.insert(
                    "siblings".to_string(),
                    json!(siblings.iter().map(snap_json).collect::<Vec<_>>()),
                );
                obj.insert("draft".to_string(), draft_value(draft)?);
                obj.insert(
                    "missing_amount".to_string(),
                    serde_json::to_value(missing_amount)
                        .map_err(|e| LedgerError::Store(e.to_string()))?,
                );
                obj.insert("policy_set".to_string(), json!(policy_set.id));
                v
            }
            JournalInternalChange::AttachEvidence {
                document_id,
                entry,
                evidence_hash,
                reference,
                ..
            } => {
                let mut v = base("evidence.attached");
                let obj = v.as_object_mut().expect("object");
                obj.insert("document_id".to_string(), json!(document_id.as_str()));
                obj.insert("entry".to_string(), snap_json(entry));
                obj.insert("evidence_hash".to_string(), json!(evidence_hash.to_hex()));
                obj.insert("reference".to_string(), json!(reference));
                v
            }
            JournalInternalChange::ProcessAdopt {
                binding,
                producer,
                entry_id,
                missing_dependencies,
                ..
            } => {
                let mut v = base("process.adopt");
                let obj = v.as_object_mut().expect("object");
                obj.insert(
                    "binding".to_string(),
                    serde_json::to_value(binding).map_err(|e| LedgerError::Store(e.to_string()))?,
                );
                obj.insert("producer".to_string(), json!(producer));
                obj.insert("entry_id".to_string(), json!(entry_id));
                obj.insert(
                    "missing_dependencies".to_string(),
                    serde_json::to_value(missing_dependencies)
                        .map_err(|e| LedgerError::Store(e.to_string()))?,
                );
                v
            }
            JournalInternalChange::CompleteProcess {
                run_id,
                effect_key,
                resume_key,
                ..
            } => {
                let mut v = base("process.completed");
                let obj = v.as_object_mut().expect("object");
                obj.insert("run_id".to_string(), json!(run_id));
                obj.insert("effect_key".to_string(), json!(effect_key));
                obj.insert("resume_key".to_string(), json!(resume_key));
                v
            }
            JournalInternalChange::ReleaseDependency { dependency_id, .. } => {
                let mut v = base("process.release");
                let obj = v.as_object_mut().expect("object");
                obj.insert("dependency_id".to_string(), json!(dependency_id));
                v
            }
        })
    }

    fn intent_digest(&self) -> Result<String, LedgerError> {
        Ok(sha256_hex(&canonical_json(&self.intent_value()?)?))
    }
}

fn generate_reversal_id(conn: &Connection) -> Result<VoucherId, LedgerError> {
    VoucherId::generate_unused(|candidate| {
        registry_exists(conn, candidate.as_str()).unwrap_or(true)
    })
    .map_err(Into::into)
}

fn body_posting_net(body: &VoucherBodyV2) -> BTreeMap<(String, String), Decimal> {
    let mut out: BTreeMap<(String, String), Decimal> = BTreeMap::new();
    for posting in body.postings() {
        *out.entry((
            posting.account.as_str().to_string(),
            posting.amount.currency().as_str().to_string(),
        ))
        .or_insert(Decimal::ZERO) += posting.signed_amount();
    }
    out
}

fn check_net_conservation(
    inputs: &[VoucherBodyV2],
    outputs: &[VoucherBodyV2],
    builder: &OpBuilder<'_>,
    action: &str,
) -> Result<(), Reject> {
    let mut expected: BTreeMap<(String, String), Decimal> = BTreeMap::new();
    for body in inputs {
        for (key, value) in body_posting_net(body) {
            *expected.entry(key).or_insert(Decimal::ZERO) += value;
        }
    }
    let mut actual: BTreeMap<(String, String), Decimal> = BTreeMap::new();
    for body in outputs {
        for (key, value) in body_posting_net(body) {
            *actual.entry(key).or_insert(Decimal::ZERO) += value;
        }
    }
    let keys: BTreeSet<(String, String)> = expected.keys().chain(actual.keys()).cloned().collect();
    for key in keys {
        let left = expected
            .get(&key)
            .copied()
            .unwrap_or(Decimal::ZERO)
            .normalize();
        let right = actual
            .get(&key)
            .copied()
            .unwrap_or(Decimal::ZERO)
            .normalize();
        if left != right {
            return Err(builder.reject(
                LedgerError::VoucherStateConflict(format!(
                    "{action} must conserve every account/currency net: account {} {} has {left}, outputs have {right}",
                    key.0, key.1
                )),
                "fiscal:voucher".to_string(),
            ));
        }
    }
    Ok(())
}

fn read_body_of(
    conn: &Connection,
    id: &str,
) -> Result<(RegistryRow, ContentRow, VoucherBodyV2), LedgerError> {
    let registry = read_registry_opt(conn, id)?
        .ok_or_else(|| LedgerError::VoucherNotFound(format!("no voucher exists with id {id}")))?;
    let content = read_content_opt(conn, registry.content_seq)?.ok_or_else(|| {
        LedgerError::Store(format!(
            "registry {id} points at missing content {}",
            registry.content_seq
        ))
    })?;
    let body = read_v2_body(&content)?;
    Ok((registry, content, body))
}

fn active_bank_links_for_voucher(
    conn: &Connection,
    voucher_id: &str,
) -> Result<Vec<String>, LedgerError> {
    let mut stmt =
        conn.prepare("SELECT event_key FROM bank_link WHERE voucher_id = ?1 ORDER BY event_key")?;
    let rows = stmt
        .query_map(params![voucher_id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn build_command(
    builder: &mut OpBuilder<'_>,
    command: &JournalInternalChange<'_>,
    cs_seq: u64,
) -> Result<BuiltChange, Reject> {
    let change = command.change();
    let mut header_kind = "voucher_change";
    let mut header_extra: Option<Value> = None;
    match command {
        JournalInternalChange::Create {
            draft,
            natural_keys,
            producer,
            policy_set,
            source_fingerprint,
            chart_version,
            closing_authority,
            process,
            ..
        } => {
            if natural_keys.is_empty() {
                return Err(builder.reject(
                    LedgerError::InvalidChangeRequest(
                        "create requires at least one natural key".to_string(),
                    ),
                    "fiscal:voucher:create".to_string(),
                ));
            }
            let mut seen = BTreeSet::new();
            for key in *natural_keys {
                validate_natural_key(key)
                    .map_err(|e| builder.reject(e, "fiscal:voucher:create".to_string()))?;
                if !seen.insert(key.as_str()) {
                    return Err(builder.reject(
                        LedgerError::InvalidChangeRequest(format!(
                            "duplicate natural key {key:?} in one create"
                        )),
                        "fiscal:voucher:create".to_string(),
                    ));
                }
            }
            let empty_retiring = BTreeSet::new();
            let spec = CreateSpec {
                change,
                draft,
                policy_set,
                chart_version,
                producer,
                source_fingerprint: *source_fingerprint,
                new_slot: true,
                slot_id: None,
                document_id: None,
                logical_origin_cs: None,
                natural_keys,
                create_kind: "new",
                replaces: &[],
                closing_authority: *closing_authority,
                evidence_from_entries: &[],
                extra_evidence: &[],
                retiring_ids: &empty_retiring,
            };
            let created = builder.create_entry(&spec)?;
            builder.assign_slot_number(
                created.slot_id.as_str(),
                created.entry_id.as_str(),
                "new_posting",
            )?;
            if let Some(binding) = process {
                crate::store::voucher_process::validate_binding(binding, natural_keys)
                    .map_err(|e| builder.reject(e, "fiscal:voucher:create".to_string()))?;
                crate::store::voucher_process::append_process_effect(
                    builder,
                    binding,
                    created.entry_id.as_str(),
                    natural_keys,
                    producer,
                    cs_seq,
                )?;
            }
        }
        JournalInternalChange::ProcessAdopt {
            binding,
            producer,
            entry_id,
            missing_dependencies,
            ..
        } => {
            header_kind = "process_change";
            crate::store::voucher_process::append_adopt_process(
                builder,
                binding,
                producer,
                entry_id,
                missing_dependencies,
                cs_seq,
            )?;
        }
        JournalInternalChange::CompleteProcess {
            run_id,
            effect_key,
            resume_key,
            ..
        } => {
            header_kind = "process_change";
            crate::store::voucher_process::build_complete_process(
                builder,
                run_id,
                effect_key,
                *resume_key,
                cs_seq,
            )?;
        }
        JournalInternalChange::ReleaseDependency { dependency_id, .. } => {
            header_kind = "process_change";
            crate::store::voucher_process::build_release_dependency(
                builder,
                dependency_id,
                cs_seq,
            )?;
        }
        JournalInternalChange::Edit {
            snapshot,
            draft,
            policy_set,
            chart_version,
            closing_authority,
            dependencies,
            ..
        } => {
            let id = snapshot.id().clone();
            let (_, _, old_body) = read_body_of(builder.tx, id.as_str())
                .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
            if **draft == old_body.draft() {
                return Err(builder.reject(
                    LedgerError::VoucherStateConflict(format!(
                        "edit of {id} changes nothing; a byte-equivalent restoration is an undo"
                    )),
                    format!("fiscal:voucher:{id}"),
                ));
            }
            crate::store::voucher_process::check_entry_change_allowed_with(
                builder.tx,
                id.as_str(),
                "edit",
                true,
            )
            .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
            let old_draft = old_body.draft();
            let dependency_plans = crate::store::voucher_process::plan_edit_dependencies(
                builder.tx,
                id.as_str(),
                &old_draft,
                draft,
                dependencies,
            )
            .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
            let reversal_id = generate_reversal_id(builder.tx)
                .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
            let retired = builder.retire_entry(
                &id,
                snapshot,
                &reversal_id,
                *closing_authority,
                true,
                true,
            )?;
            builder.reverse_entry(&retired, reversal_id)?;
            let mut retiring = BTreeSet::new();
            retiring.insert(id.as_str().to_string());
            let replaces = vec![id.as_str().to_string()];
            let evidence_sources = replaces.clone();
            let document_id = retired.document_id.clone();
            let slot_id = retired.slot_id.clone().ok_or_else(|| {
                builder.reject(
                    LedgerError::Store("entry has no slot".into()),
                    format!("fiscal:voucher:{id}"),
                )
            })?;
            let spec = CreateSpec {
                change,
                draft,
                policy_set,
                chart_version,
                producer: "voucher",
                source_fingerprint: None,
                new_slot: false,
                slot_id: Some(slot_id),
                document_id: Some(document_id),
                logical_origin_cs: Some(cs_seq),
                natural_keys: &[],
                create_kind: "edit",
                replaces: &replaces,
                closing_authority: *closing_authority,
                evidence_from_entries: &evidence_sources,
                extra_evidence: &[],
                retiring_ids: &retiring,
            };
            let created = builder.create_entry(&spec)?;
            let created_ids = vec![created.entry_id.as_str().to_string()];
            crate::store::voucher_process::apply_dependency_plans(
                builder,
                &dependency_plans,
                &created_ids,
            )?;
            voucher_journal_bank::transfer_links_in_change(
                builder.tx,
                cs_seq,
                &[id.as_str().to_string()],
                std::slice::from_ref(&(
                    created.entry_id.as_str().to_string(),
                    created.body.clone(),
                )),
                &BTreeSet::new(),
                &BTreeMap::new(),
                &mut builder.ops,
            )?;
            let _ = created;
        }
        JournalInternalChange::Split {
            snapshot,
            drafts,
            continuing_index,
            policy_set,
            chart_version,
            closing_authority,
            dependencies,
            ..
        } => {
            if drafts.len() < 2 {
                return Err(builder.reject(
                    LedgerError::InvalidChangeRequest(
                        "split needs at least two output drafts".to_string(),
                    ),
                    "fiscal:voucher:split".to_string(),
                ));
            }
            if *continuing_index >= drafts.len() {
                return Err(builder.reject(
                    LedgerError::InvalidChangeRequest(
                        "split continuing_index is out of range".to_string(),
                    ),
                    "fiscal:voucher:split".to_string(),
                ));
            }
            let id = snapshot.id().clone();
            let reversal_id = generate_reversal_id(builder.tx)
                .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
            let old_body = read_body_of(builder.tx, id.as_str())
                .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?
                .2;
            crate::store::voucher_process::check_entry_change_allowed_with(
                builder.tx,
                id.as_str(),
                "split",
                true,
            )
            .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
            let old_draft = old_body.draft();
            let dependency_plans = crate::store::voucher_process::plan_split_dependencies(
                builder.tx,
                id.as_str(),
                &old_draft,
                drafts,
                dependencies,
            )
            .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
            let retired = builder.retire_entry(
                &id,
                snapshot,
                &reversal_id,
                *closing_authority,
                true,
                true,
            )?;
            builder.reverse_entry(&retired, reversal_id)?;
            let mut retiring = BTreeSet::new();
            retiring.insert(id.as_str().to_string());
            let replaces = vec![id.as_str().to_string()];
            let evidence_sources = replaces.clone();
            let mut created_ids = Vec::new();
            let mut output_bodies = Vec::new();
            for (index, draft) in drafts.iter().enumerate() {
                let is_continuing = index == *continuing_index;
                let spec = CreateSpec {
                    change,
                    draft,
                    policy_set,
                    chart_version,
                    producer: "voucher",
                    source_fingerprint: None,
                    new_slot: !is_continuing,
                    slot_id: if is_continuing {
                        retired.slot_id.clone()
                    } else {
                        None
                    },
                    document_id: Some(retired.document_id.clone()),
                    logical_origin_cs: Some(cs_seq),
                    natural_keys: &[],
                    create_kind: "split",
                    replaces: &replaces,
                    closing_authority: *closing_authority,
                    evidence_from_entries: &evidence_sources,
                    extra_evidence: &[],
                    retiring_ids: &retiring,
                };
                let created = builder.create_entry(&spec)?;
                if !is_continuing {
                    builder.assign_slot_number(
                        created.slot_id.as_str(),
                        created.entry_id.as_str(),
                        "new_split_part",
                    )?;
                }
                created_ids.push(created.entry_id.as_str().to_string());
                output_bodies.push(created.body);
            }
            check_net_conservation(&[old_body], &output_bodies, builder, "split")?;
            crate::store::voucher_process::apply_dependency_plans(
                builder,
                &dependency_plans,
                &created_ids,
            )?;
            voucher_journal_bank::transfer_links_in_change(
                builder.tx,
                cs_seq,
                &[id.as_str().to_string()],
                &created_ids
                    .iter()
                    .cloned()
                    .zip(output_bodies.iter().cloned())
                    .collect::<Vec<_>>(),
                &BTreeSet::new(),
                &BTreeMap::new(),
                &mut builder.ops,
            )?;
        }
        JournalInternalChange::Merge {
            snapshots,
            survivor_entry_id,
            draft,
            policy_set,
            chart_version,
            closing_authority,
            dependencies,
            ..
        } => {
            if snapshots.len() < 2 {
                return Err(builder.reject(
                    LedgerError::InvalidChangeRequest(
                        "merge needs at least two input snapshots".to_string(),
                    ),
                    "fiscal:voucher:merge".to_string(),
                ));
            }
            let mut seen = BTreeSet::new();
            for snap in snapshots.iter() {
                if !seen.insert(snap.id().as_str().to_string()) {
                    return Err(builder.reject(
                        LedgerError::InvalidChangeRequest(format!(
                            "duplicate merge input {}",
                            snap.id()
                        )),
                        format!("fiscal:voucher:{}", snap.id()),
                    ));
                }
            }
            if !seen.contains((*survivor_entry_id).as_str()) {
                return Err(builder.reject(
                    LedgerError::InvalidChangeRequest(
                        "merge survivor_entry_id must name one of the inputs".to_string(),
                    ),
                    "fiscal:voucher:merge".to_string(),
                ));
            }
            let mut document_id: Option<String> = None;
            let mut inputs = Vec::new();
            let mut retiring = BTreeSet::new();
            for snap in snapshots.iter() {
                retiring.insert(snap.id().as_str().to_string());
                let (registry, _content, body) = read_body_of(builder.tx, snap.id().as_str())
                    .map_err(|e| builder.reject(e, format!("fiscal:voucher:{}", snap.id())))?;
                if let Some(doc) = &document_id {
                    if doc != &registry.document_id {
                        return Err(builder.reject(
                            LedgerError::VoucherStateConflict(
                                "merge inputs must belong to the same document".to_string(),
                            ),
                            "fiscal:voucher:merge".to_string(),
                        ));
                    }
                } else {
                    document_id = Some(registry.document_id.clone());
                }
                inputs.push((snap.id().clone(), body));
            }
            for (id, _) in &inputs {
                crate::store::voucher_process::check_entry_change_allowed_with(
                    builder.tx,
                    id.as_str(),
                    "merge",
                    true,
                )
                .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
            }
            let merge_inputs: Vec<(String, VoucherDraft)> = inputs
                .iter()
                .map(|(id, body)| (id.as_str().to_string(), body.draft()))
                .collect();
            let dependency_plans = crate::store::voucher_process::plan_merge_dependencies(
                builder.tx,
                &merge_inputs,
                draft,
                dependencies,
            )
            .map_err(|e| builder.reject(e, "fiscal:voucher:merge".to_string()))?;
            let mut retired_entries = Vec::new();
            let mut retired_ids = Vec::new();
            let mut survivor_slot: Option<SlotId> = None;
            for (id, _body) in &inputs {
                let is_survivor = id == *survivor_entry_id;
                let snapshot = snapshots.iter().find(|s| s.id() == id).ok_or_else(|| {
                    builder.reject(
                        LedgerError::Store("merge input missing".into()),
                        "fiscal:voucher:merge".to_string(),
                    )
                })?;
                if is_survivor {
                    let registry = read_registry_opt(builder.tx, id.as_str())
                        .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?
                        .ok_or_else(|| {
                            builder.reject(
                                LedgerError::VoucherNotFound(format!("no voucher {id}")),
                                format!("fiscal:voucher:{id}"),
                            )
                        })?;
                    survivor_slot = Some(
                        SlotId::parse(registry.slot_id.as_deref().ok_or_else(|| {
                            builder.reject(
                                LedgerError::VoucherStateConflict(
                                    "merge survivor has no slot".into(),
                                ),
                                format!("fiscal:voucher:{id}"),
                            )
                        })?)
                        .map_err(|e| builder.reject(e.into(), format!("fiscal:voucher:{id}")))?,
                    );
                }
                let reversal_id = generate_reversal_id(builder.tx)
                    .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
                let retired = builder.retire_entry(
                    id,
                    snapshot,
                    &reversal_id,
                    *closing_authority,
                    is_survivor,
                    true,
                )?;
                builder.reverse_entry(&retired, reversal_id)?;
                retired_ids.push(id.as_str().to_string());
                retired_entries.push(retired);
            }
            let evidence_sources = retired_ids.clone();
            let spec = CreateSpec {
                change,
                draft,
                policy_set,
                chart_version,
                producer: "voucher",
                source_fingerprint: None,
                new_slot: false,
                slot_id: survivor_slot,
                document_id: document_id
                    .as_ref()
                    .map(|d| {
                        DocumentId::parse(d).map_err(|e| {
                            builder.reject(e.into(), "fiscal:voucher:merge".to_string())
                        })
                    })
                    .transpose()?,
                logical_origin_cs: Some(cs_seq),
                natural_keys: &[],
                create_kind: "merge",
                replaces: &retired_ids,
                closing_authority: *closing_authority,
                evidence_from_entries: &evidence_sources,
                extra_evidence: &[],
                retiring_ids: &retiring,
            };
            let created = builder.create_entry(&spec)?;
            let input_bodies: Vec<VoucherBodyV2> = inputs.iter().map(|(_, b)| b.clone()).collect();
            check_net_conservation(
                &input_bodies,
                std::slice::from_ref(&created.body),
                builder,
                "merge",
            )?;
            let created_ids = vec![created.entry_id.as_str().to_string()];
            crate::store::voucher_process::apply_dependency_plans(
                builder,
                &dependency_plans,
                &created_ids,
            )?;
            voucher_journal_bank::transfer_links_in_change(
                builder.tx,
                cs_seq,
                &retired_ids,
                std::slice::from_ref(&(
                    created.entry_id.as_str().to_string(),
                    created.body.clone(),
                )),
                &BTreeSet::new(),
                &BTreeMap::new(),
                &mut builder.ops,
            )?;
        }
        JournalInternalChange::Void {
            snapshot,
            dependencies,
            ..
        } => {
            let id = snapshot.id().clone();
            if !active_bank_links_for_voucher(builder.tx, id.as_str())
                .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?
                .is_empty()
            {
                return Err(builder.reject(
                    LedgerError::BankLinkConflict(format!(
                        "voucher {id} is the live owner of a bank event; a generic void cannot \
                         remove a bank-linked voucher in the trial yet — leave the link in place \
                         or correct it from a home where the bank exception path is available"
                    )),
                    format!("fiscal:voucher:{id}"),
                ));
            }
            crate::store::voucher_process::check_entry_change_allowed_with(
                builder.tx,
                id.as_str(),
                "void",
                true,
            )
            .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
            let dependency_plans = crate::store::voucher_process::plan_void_dependencies(
                builder.tx,
                id.as_str(),
                dependencies,
            )
            .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
            let reversal_id = generate_reversal_id(builder.tx)
                .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
            let retired = builder.retire_entry(&id, snapshot, &reversal_id, None, false, true)?;
            builder.reverse_entry(&retired, reversal_id)?;
            crate::store::voucher_process::apply_dependency_plans(builder, &dependency_plans, &[])?;
        }
        JournalInternalChange::Undo {
            target_changeset_seq,
            target_changeset_hash,
            ..
        } => {
            header_kind = "changeset_undo";
            if target_is_missing(builder.tx, *target_changeset_seq)
                .map_err(|e| builder.reject(e, "fiscal:changeset".to_string()))?
            {
                return Err(builder.reject(
                    LedgerError::VoucherNotFound(format!(
                        "changeset {target_changeset_seq} does not exist"
                    )),
                    "fiscal:changeset".to_string(),
                ));
            }
            let target = read_changeset(builder.tx, *target_changeset_seq).map_err(|e| {
                builder.reject(e, format!("fiscal:changeset:{target_changeset_seq}"))
            })?;
            if target.hash.to_hex() != *target_changeset_hash {
                return Err(builder.reject(
                    LedgerError::StaleBaseVersion(format!(
                        "changeset {target_changeset_seq} hash {} differs from expected \
                         {target_changeset_hash}",
                        target.hash.to_hex()
                    )),
                    format!("fiscal:changeset:{target_changeset_seq}"),
                ));
            }
            let header = header_value(&target.header)
                .map_err(|e| builder.reject(e, "fiscal:changeset".to_string()))?;
            let target_kind = header.get("kind").and_then(Value::as_str).unwrap_or("");
            if target_kind != "voucher_change" {
                return Err(builder.reject(
                    LedgerError::VoucherStateConflict(format!(
                        "changeset {target_changeset_seq} is {target_kind:?}, not an undoable \
                         voucher change"
                    )),
                    format!("fiscal:changeset:{target_changeset_seq}"),
                ));
            }
            if changeset_is_undone(builder.tx, *target_changeset_seq)? {
                return Err(builder.reject(
                    LedgerError::VoucherStateConflict(format!(
                        "changeset {target_changeset_seq} has already been undone"
                    )),
                    format!("fiscal:changeset:{target_changeset_seq}"),
                ));
            }
            for op in &target.ops {
                if (op.kind.starts_with("bank.") && op.kind != "bank.transfer")
                    || op.kind.starts_with("period.")
                    || op.kind.starts_with("process.")
                    || op.kind.starts_with("year.")
                    || op.kind == "evidence.attached"
                    || op.kind == "changeset.undo"
                {
                    return Err(builder.reject(
                        LedgerError::VoucherStateConflict(format!(
                            "changeset {target_changeset_seq} contains {}, which cannot be undone \
                             as a voucher change",
                            op.kind
                        )),
                        format!("fiscal:changeset:{target_changeset_seq}"),
                    ));
                }
            }
            let mut prior_payloads = Vec::new();
            let mut output_payloads = Vec::new();
            for op in &target.ops {
                let payload: Value = serde_json::from_slice(&op.payload).map_err(|e| {
                    builder.reject(
                        LedgerError::Store(format!("op payload is not JSON: {e}")),
                        "fiscal:changeset".to_string(),
                    )
                })?;
                match op.kind.as_str() {
                    "voucher.retire" => prior_payloads.push((op.id.clone(), payload)),
                    "voucher.create" => output_payloads.push((op.id.clone(), payload)),
                    _ => {}
                }
            }
            let prior_ids: Vec<String> = prior_payloads
                .iter()
                .filter_map(|(id, _)| id.clone())
                .collect();
            for prior_id in &prior_ids {
                if changeset_has_rebook_claim(builder.tx, prior_id)? {
                    return Err(builder.reject(
                        LedgerError::VoucherStateConflict(format!(
                            "voucher {prior_id} has been rebooked; undoing its void would duplicate \
                             the missing part"
                        )),
                        format!("fiscal:voucher:{prior_id}"),
                    ));
                }
            }
            type PriorInfo = (String, RegistryRow, ContentRow, VoucherBodyV2, String);
            let mut prior_slots = BTreeSet::new();
            let mut prior_info: Vec<PriorInfo> = Vec::new();
            for (id, _payload) in &prior_payloads {
                let id = id.clone().ok_or_else(|| {
                    builder.reject(
                        LedgerError::Store("retire op lacks id".into()),
                        "fiscal:changeset".to_string(),
                    )
                })?;
                let registry = read_registry_opt(builder.tx, &id)
                    .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?
                    .ok_or_else(|| {
                        builder.reject(
                            LedgerError::VoucherNotFound(format!("no voucher {id}")),
                            format!("fiscal:voucher:{id}"),
                        )
                    })?;
                let content = read_content_opt(builder.tx, registry.content_seq)
                    .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?
                    .ok_or_else(|| {
                        builder.reject(
                            LedgerError::Store(format!("missing content for {id}")),
                            format!("fiscal:voucher:{id}"),
                        )
                    })?;
                let body = read_v2_body(&content)
                    .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
                let slot_id = registry.slot_id.clone().ok_or_else(|| {
                    builder.reject(
                        LedgerError::VoucherStateConflict(format!("prior entry {id} has no slot")),
                        format!("fiscal:voucher:{id}"),
                    )
                })?;
                prior_slots.insert(slot_id.clone());
                prior_info.push((id, registry, content, body, slot_id));
            }
            // Touched slots are every slot named by the target's entry ops. Each
            // must still have the target as its logical origin; a later change or
            // an intervening undo that restored that origin is what nested undo
            // relies on. Current live representatives of those slots are the
            // outputs to reverse now, even when a nested undo replaced their IDs.
            let mut touched_slots = prior_slots.clone();
            for (_id, payload) in &output_payloads {
                if let Some(slot_id) = payload.get("slot_id").and_then(Value::as_str) {
                    touched_slots.insert(slot_id.to_string());
                }
                if let Some(slot_id) = payload
                    .get("after")
                    .and_then(|a| a.get("slot_id"))
                    .and_then(Value::as_str)
                {
                    touched_slots.insert(slot_id.to_string());
                }
            }
            let mut output_ids = Vec::new();
            let mut output_meta: Vec<(String, String, bool)> = Vec::new();
            for slot_id in &touched_slots {
                let slot = read_slot_opt(builder.tx, slot_id)
                    .map_err(|e| builder.reject(e, format!("fiscal:slot:{slot_id}")))?
                    .ok_or_else(|| {
                        builder.reject(
                            LedgerError::Store(format!("missing slot {slot_id}")),
                            format!("fiscal:slot:{slot_id}"),
                        )
                    })?;
                if slot.origin_cs != *target_changeset_seq {
                    return Err(builder.reject(
                        LedgerError::VoucherStateConflict(format!(
                            "slot {slot_id} no longer originates from changeset {target_changeset_seq}"
                        )),
                        format!("fiscal:slot:{slot_id}"),
                    ));
                }
                if let Some(entry_id) = slot.current_entry_id.clone() {
                    let registry = read_registry_opt(builder.tx, &entry_id)
                        .map_err(|e| builder.reject(e, format!("fiscal:voucher:{entry_id}")))?
                        .ok_or_else(|| {
                            builder.reject(
                                LedgerError::VoucherNotFound(format!("no voucher {entry_id}")),
                                format!("fiscal:voucher:{entry_id}"),
                            )
                        })?;
                    if registry.state != "live" || registry.origin_cs != *target_changeset_seq {
                        return Err(builder.reject(
                            LedgerError::VoucherStateConflict(format!(
                                "voucher {entry_id} no longer originates from changeset {target_changeset_seq}"
                            )),
                            format!("fiscal:voucher:{entry_id}"),
                        ));
                    }
                    let continuing = prior_slots.contains(slot_id);
                    output_ids.push(entry_id.clone());
                    output_meta.push((slot_id.clone(), entry_id, continuing));
                } else if !prior_slots.contains(slot_id) {
                    return Err(builder.reject(
                        LedgerError::VoucherStateConflict(format!(
                            "slot {slot_id} has no current representative for undo of {target_changeset_seq}"
                        )),
                        format!("fiscal:slot:{slot_id}"),
                    ));
                }
            }
            // Every bank link on a current output must have originated from the
            // target changeset; a later import or decision is stale for undo.
            for output_id in &output_ids {
                let mut stmt = builder
                    .tx
                    .prepare("SELECT event_key, origin_cs FROM bank_link WHERE voucher_id = ?1")
                    .map_err(|e| builder.reject(e.into(), format!("fiscal:voucher:{output_id}")))?;
                let rows = stmt
                    .query_map(params![output_id.as_str()], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))
                    })
                    .map_err(|e| builder.reject(e.into(), format!("fiscal:voucher:{output_id}")))?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| builder.reject(e.into(), format!("fiscal:voucher:{output_id}")))?;
                for (event_key, origin_cs) in rows {
                    if origin_cs != *target_changeset_seq {
                        return Err(builder.reject(
                            LedgerError::BankLinkConflict(format!(
                                "bank event {event_key:?} on output {output_id} was linked by \
                                 changeset {origin_cs}, not target {target_changeset_seq}; \
                                 reconcile the bank ownership before undoing"
                            )),
                            format!("fiscal:voucher:{output_id}"),
                        ));
                    }
                }
            }
            // Validate the target's dependency transfers and releases against the
            // current dependency projection before retiring any output. A later
            // release (payment), transfer or other change makes the undo stale.
            struct UndoDependency {
                current: crate::store::voucher_process::DependencyRow,
                prior_index: usize,
            }
            let mut undo_dependencies: Vec<UndoDependency> = Vec::new();
            let mut target_dep_ids: BTreeSet<String> = BTreeSet::new();
            for op in &target.ops {
                if op.kind != "dependency.transfer" && op.kind != "dependency.release" {
                    continue;
                }
                let payload: Value = serde_json::from_slice(&op.payload).map_err(|e| {
                    builder.reject(
                        LedgerError::Store(format!("dependency op payload is not JSON: {e}")),
                        "fiscal:changeset".to_string(),
                    )
                })?;
                let from = crate::store::voucher_process::parse_dependency_row(
                    payload.get("from").ok_or_else(|| {
                        builder.reject(
                            LedgerError::Store("dependency op lacks from".into()),
                            "fiscal:changeset".to_string(),
                        )
                    })?,
                )
                .map_err(|e| builder.reject(e, "fiscal:changeset".to_string()))?;
                let expected = if op.kind == "dependency.transfer" {
                    crate::store::voucher_process::parse_dependency_row(
                        payload.get("to").ok_or_else(|| {
                            builder.reject(
                                LedgerError::Store("dependency.transfer lacks to".into()),
                                "fiscal:changeset".to_string(),
                            )
                        })?,
                    )
                } else {
                    crate::store::voucher_process::parse_dependency_row(
                        payload.get("dependency").ok_or_else(|| {
                            builder.reject(
                                LedgerError::Store("dependency.release lacks dependency".into()),
                                "fiscal:changeset".to_string(),
                            )
                        })?,
                    )
                }
                .map_err(|e| builder.reject(e, "fiscal:changeset".to_string()))?;
                let current =
                    crate::store::voucher_process::read_dependency_row(builder.tx, &from.dep_id)
                        .map_err(|e| {
                            builder.reject(e, format!("fiscal:dependency:{}", from.dep_id))
                        })?
                        .ok_or_else(|| {
                            builder.reject(
                                LedgerError::HashChainBroken(format!(
                                    "target dependency {} vanished from the journal",
                                    from.dep_id
                                )),
                                format!("fiscal:dependency:{}", from.dep_id),
                            )
                        })?;
                let matches_target = if op.kind == "dependency.transfer" {
                    // A nested undo may restore the target output's slot to a
                    // fresh representative. Accept the current live
                    // representative there when the slot still originates from
                    // the target and the dependency is open; a later payment
                    // is not open and a later non-undone edit moved the slot.
                    if current.state == "open"
                        && current.dep_id == expected.dep_id
                        && current.document_id == expected.document_id
                        && current.kind == expected.kind
                        && current.reference == expected.reference
                        && current.origin_cs == expected.origin_cs
                        && current.slot_id == expected.slot_id
                        && current.released_cs.is_none()
                        && current.release_action.is_none()
                        && current.release_reason.is_none()
                    {
                        let slot = read_slot_opt(builder.tx, &current.slot_id).map_err(|e| {
                            builder.reject(e, format!("fiscal:dependency:{}", current.dep_id))
                        })?;
                        let entry_ok = match &slot {
                            Some(slot) => {
                                slot.origin_cs == *target_changeset_seq
                                    && slot.current_entry_id.as_deref()
                                        == Some(current.entry_id.as_str())
                            }
                            None => false,
                        };
                        if entry_ok {
                            match read_registry_opt(builder.tx, &current.entry_id) {
                                Ok(Some(reg)) if reg.state == "live" => {
                                    reg.version == current.snapshot_version
                                        && reg.document_id == current.document_id
                                        && reg.slot_id.as_deref() == Some(current.slot_id.as_str())
                                        && read_content_opt(builder.tx, reg.content_seq)
                                            .ok()
                                            .flatten()
                                            .is_some_and(|content| {
                                                content.hash == current.snapshot_hash
                                            })
                                }
                                _ => false,
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    current.last_cs == *target_changeset_seq && current == expected
                };
                if !matches_target {
                    return Err(builder.reject(
                        LedgerError::VoucherStateConflict(format!(
                            "dependency {} was changed after target changeset \
                             {target_changeset_seq} (last change {}); a payment or other \
                             dependency change recorded meanwhile refuses the undo",
                            current.dep_id, current.last_cs
                        )),
                        format!("fiscal:dependency:{}", current.dep_id),
                    ));
                }
                let prior_index = prior_info
                    .iter()
                    .position(|(id, _, _, _, _)| id == &from.entry_id)
                    .ok_or_else(|| {
                        builder.reject(
                            LedgerError::VoucherStateConflict(format!(
                                "dependency {} names prior entry {} which changeset {target_changeset_seq} \
                             did not retire",
                                from.dep_id, from.entry_id
                            )),
                            format!("fiscal:dependency:{}", from.dep_id),
                        )
                    })?;
                target_dep_ids.insert(current.dep_id.clone());
                undo_dependencies.push(UndoDependency {
                    current,
                    prior_index,
                });
            }
            // Any other open dependency attached to an output would be removed
            // without a restoration; refuse it by name (for example undo of the
            // creation of an obligated or matched voucher).
            let all_dependencies = crate::store::voucher_process::list_dependency_rows(builder.tx)
                .map_err(|e| builder.reject(e, "fiscal:changeset".to_string()))?;
            for dep in &all_dependencies {
                if dep.state == "open"
                    && output_ids.contains(&dep.entry_id)
                    && !target_dep_ids.contains(&dep.dep_id)
                {
                    return Err(builder.reject(
                        LedgerError::DependencyProtected(format!(
                            "undo of changeset {target_changeset_seq} is refused: output voucher                              {} still carries open dependency {} ({}: {}), which the target did                              not transfer or release to a prior entry",
                            dep.entry_id,
                            dep.dep_id,
                            dep.kind.as_str(),
                            dep.reference
                        )),
                        format!("fiscal:dependency:{}", dep.dep_id),
                    ));
                }
            }
            let undo_op_payload = json!({
                "format_version": FORMAT_VERSION,
                "target_changeset_seq": target_changeset_seq,
                "target_changeset_hash": target_changeset_hash,
            });
            builder.push_op(None, "changeset.undo", undo_op_payload);
            let mut prior_evidence_keys: BTreeSet<(String, String)> = BTreeSet::new();
            let mut prior_evidence_by_id: BTreeMap<String, Vec<EvidenceRow>> = BTreeMap::new();
            for (id, _, _, _, _) in &prior_info {
                let rows = read_evidence_for_entry(builder.tx, id)
                    .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
                for row in &rows {
                    prior_evidence_keys.insert((row.evidence_hash.clone(), row.reference.clone()));
                }
                prior_evidence_by_id.insert(id.clone(), rows);
            }
            let mut supplements_by_key: BTreeMap<(String, String), EvidenceRow> = BTreeMap::new();
            for output_id in &output_ids {
                let rows = read_evidence_for_entry(builder.tx, output_id)
                    .map_err(|e| builder.reject(e, format!("fiscal:voucher:{output_id}")))?;
                for row in rows {
                    let key = (row.evidence_hash.clone(), row.reference.clone());
                    if !prior_evidence_keys.contains(&key) {
                        supplements_by_key.entry(key).or_insert(row);
                    }
                }
            }
            let supplements: Vec<EvidenceRow> = supplements_by_key.into_values().collect();
            for (_out_slot, output_id, continuing) in &output_meta {
                let snapshot = match read_registry_opt(builder.tx, output_id)
                    .map_err(|e| builder.reject(e, format!("fiscal:voucher:{output_id}")))?
                {
                    Some(r) => VoucherSnapshot::new(
                        VoucherId::parse(output_id).map_err(|e| {
                            builder.reject(e.into(), format!("fiscal:voucher:{output_id}"))
                        })?,
                        r.version,
                        read_content_opt(builder.tx, r.content_seq)
                            .map_err(|e| builder.reject(e, format!("fiscal:voucher:{output_id}")))?
                            .ok_or_else(|| {
                                builder.reject(
                                    LedgerError::Store("missing content".into()),
                                    format!("fiscal:voucher:{output_id}"),
                                )
                            })?
                            .hash,
                    )
                    .map_err(|e| builder.reject(e.into(), format!("fiscal:voucher:{output_id}")))?,
                    None => {
                        return Err(builder.reject(
                            LedgerError::VoucherNotFound(format!("no voucher {output_id}")),
                            format!("fiscal:voucher:{output_id}"),
                        ))
                    }
                };
                let reversal_id = generate_reversal_id(builder.tx)
                    .map_err(|e| builder.reject(e, format!("fiscal:voucher:{output_id}")))?;
                let snap_id = snapshot.id().clone();
                let retired = builder.retire_entry(
                    &snap_id,
                    &snapshot,
                    &reversal_id,
                    None,
                    *continuing,
                    true,
                )?;
                builder.reverse_entry(&retired, reversal_id)?;
            }
            let mut recreated: Vec<(String, VoucherBodyV2)> = Vec::new();
            for (id, registry, content, body, slot_id) in &prior_info {
                let policy = PolicySet {
                    id: content.policy_set.clone(),
                };
                let draft = body.draft();
                let own_sources = vec![id.clone()];
                let _ = prior_evidence_by_id.get(id);
                let spec =
                    CreateSpec {
                        change,
                        draft: &draft,
                        policy_set: &policy,
                        chart_version: &content.chart_version,
                        producer: &registry.producer,
                        source_fingerprint: content.source_fingerprint.as_deref(),
                        new_slot: false,
                        slot_id: Some(SlotId::parse(slot_id).map_err(|e| {
                            builder.reject(e.into(), format!("fiscal:slot:{slot_id}"))
                        })?),
                        document_id: Some(DocumentId::parse(&registry.document_id).map_err(
                            |e| builder.reject(e.into(), format!("fiscal:voucher:{id}")),
                        )?),
                        logical_origin_cs: Some(registry.origin_cs),
                        natural_keys: &[],
                        create_kind: "undo",
                        replaces: &output_ids,
                        closing_authority: None,
                        evidence_from_entries: &own_sources,
                        extra_evidence: &supplements,
                        retiring_ids: &BTreeSet::new(),
                    };
                let created = builder.create_entry(&spec)?;
                recreated.push((created.entry_id.as_str().to_string(), created.body.clone()));
                let slot_after = read_slot_opt(builder.tx, slot_id)
                    .map_err(|e| builder.reject(e, format!("fiscal:slot:{slot_id}")))?
                    .ok_or_else(|| {
                        builder.reject(
                            LedgerError::Store("slot vanished".into()),
                            format!("fiscal:slot:{slot_id}"),
                        )
                    })?;
                if slot_after.number.is_none() {
                    return Err(builder.reject(
                        LedgerError::HashChainBroken(format!(
                            "restored slot {slot_id} has no assigned number"
                        )),
                        format!("fiscal:slot:{slot_id}"),
                    ));
                }
            }
            for undo_dep in &undo_dependencies {
                let to_entry = &recreated[undo_dep.prior_index].0;
                crate::store::voucher_process::restore_dependency_in_undo(
                    builder,
                    &undo_dep.current,
                    to_entry,
                    *target_changeset_seq,
                )?;
            }
            let mut restore_origins: BTreeMap<String, u64> = BTreeMap::new();
            for op in &target.ops {
                if op.kind != "bank.transfer" {
                    continue;
                }
                let payload: Value = serde_json::from_slice(&op.payload).map_err(|e| {
                    builder.reject(
                        LedgerError::Store(format!("bank.transfer payload is not JSON: {e}")),
                        "fiscal:changeset".to_string(),
                    )
                })?;
                let event_key = payload
                    .get("event_key")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let origin = payload
                    .get("link_before")
                    .and_then(|v| v.get("origin_cs"))
                    .and_then(Value::as_u64);
                if let Some(origin) = origin {
                    restore_origins.insert(event_key, origin);
                }
            }
            voucher_journal_bank::transfer_links_in_change(
                builder.tx,
                cs_seq,
                &output_ids,
                &recreated,
                &BTreeSet::new(),
                &restore_origins,
                &mut builder.ops,
            )?;
            header_extra = Some(json!({
                "undo_of": target_changeset_seq,
                "undo_of_hash": target_changeset_hash,
            }));
        }
        JournalInternalChange::Rebook {
            retired,
            siblings,
            draft,
            missing_amount,
            policy_set,
            chart_version,
            ..
        } => {
            let id = retired.id().clone();
            let (registry, content, old_body) = read_body_of(builder.tx, id.as_str())
                .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
            if registry.state != "void"
                || registry.version != retired.version()
                || content.hash != retired.content_hash()
            {
                return Err(builder.reject(
                    LedgerError::StaleBaseVersion(format!(
                        "rebook requires the exact effective void snapshot of {id}"
                    )),
                    format!("fiscal:voucher:{id}"),
                ));
            }
            crate::store::voucher_process::check_entry_change_allowed(
                builder.tx,
                id.as_str(),
                "rebook",
            )
            .map_err(|e| builder.reject(e, format!("fiscal:voucher:{id}")))?;
            let slot_id = registry.slot_id.clone().ok_or_else(|| {
                builder.reject(
                    LedgerError::VoucherStateConflict(format!("void entry {id} has no slot")),
                    format!("fiscal:voucher:{id}"),
                )
            })?;
            let slot = read_slot_opt(builder.tx, &slot_id)
                .map_err(|e| builder.reject(e, format!("fiscal:slot:{slot_id}")))?
                .ok_or_else(|| {
                    builder.reject(
                        LedgerError::Store("slot vanished".into()),
                        format!("fiscal:slot:{slot_id}"),
                    )
                })?;
            if slot.current_entry_id.is_some() {
                return Err(builder.reject(
                    LedgerError::VoucherStateConflict(format!(
                        "slot {slot_id} already has live entry {:?}; the void is not effective",
                        slot.current_entry_id
                    )),
                    format!("fiscal:voucher:{id}"),
                ));
            }
            let last: Option<(u64, String)> = builder
                .tx
                .query_row(
                    "SELECT cs, kind FROM changeset_op WHERE id = ?1 ORDER BY cs DESC, idx DESC LIMIT 1",
                    params![id.as_str()],
                    |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?)),
                )
                .optional()
                .map_err(|e| builder.reject(e.into(), format!("fiscal:voucher:{id}")))?;
            let Some((void_cs, last_kind)) = last else {
                return Err(builder.reject(
                    LedgerError::VoucherStateConflict(format!("voucher {id} has no void")),
                    format!("fiscal:voucher:{id}"),
                ));
            };
            if last_kind != "voucher.retire"
                || !is_standalone_void_changeset(builder.tx, void_cs, id.as_str())?
                || slot.origin_cs != void_cs
            {
                return Err(builder.reject(
                    LedgerError::VoucherStateConflict(format!(
                        "voucher {id} latest operation is {last_kind} in changeset {void_cs}, not a \
                         still-effective standalone void; absorbed merge parts and bank dismissals \
                         cannot be rebooked"
                    )),
                    format!("fiscal:voucher:{id}"),
                ));
            }
            if changeset_is_undone(builder.tx, void_cs)?
                || changeset_has_rebook_claim(builder.tx, id.as_str())?
            {
                return Err(builder.reject(
                    LedgerError::VoucherStateConflict(format!(
                        "the void of voucher {id} has already been undone or rebooked"
                    )),
                    format!("fiscal:voucher:{id}"),
                ));
            }
            // Current siblings must match the approved exact snapshots.
            let mut current_siblings = Vec::new();
            {
                let mut stmt = builder.tx.prepare(
                    "SELECT id, version, content_seq FROM voucher_registry
                     WHERE document_id = ?1 AND state = 'live' AND id <> ?2",
                )?;
                let rows = stmt
                    .query_map(params![registry.document_id, id.as_str()], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, i64>(1)? as u64,
                            r.get::<_, i64>(2)? as u64,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                for (sid, version, seq) in rows {
                    let hash = read_content_opt(builder.tx, seq)
                        .map_err(|e| builder.reject(e, format!("fiscal:voucher:{sid}")))?
                        .ok_or_else(|| {
                            builder.reject(
                                LedgerError::Store("missing content".into()),
                                format!("fiscal:voucher:{sid}"),
                            )
                        })?
                        .hash;
                    current_siblings.push((
                        sid.clone(),
                        version,
                        hash,
                        VoucherSnapshot::new(
                            VoucherId::parse(&sid).map_err(|e| {
                                builder.reject(e.into(), format!("fiscal:voucher:{sid}"))
                            })?,
                            version,
                            hash,
                        )
                        .map_err(|e| builder.reject(e.into(), format!("fiscal:voucher:{sid}")))?,
                    ));
                }
            }
            let mut approved = siblings.to_vec();
            approved.sort_by(|a, b| a.id().cmp(b.id()));
            let mut actual: Vec<VoucherSnapshot> = current_siblings
                .iter()
                .map(|(_, _, _, s)| s.clone())
                .collect();
            actual.sort_by(|a, b| a.id().cmp(b.id()));
            if approved != actual {
                return Err(builder.reject(
                    LedgerError::StaleBaseVersion(
                        "rebook siblings do not match the exact current live document entries"
                            .into(),
                    ),
                    format!("fiscal:voucher:{id}"),
                ));
            }
            // The approved missing amount is the retired debit total in its currency.
            let mut debit = Decimal::ZERO;
            let currency = old_body.postings()[0].amount.currency().clone();
            for posting in old_body.postings() {
                if posting.side == aggountant_model::Side::Debit {
                    debit += posting.amount.amount();
                }
            }
            if missing_amount.currency() != &currency
                || missing_amount.amount().normalize() != debit.normalize()
            {
                return Err(builder.reject(
                    LedgerError::VoucherStateConflict(format!(
                        "approved missing amount {} {} differs from the retired voucher debit total \
                         {debit} {}",
                        missing_amount.amount_str(),
                        missing_amount.currency(),
                        currency
                    )),
                    format!("fiscal:voucher:{id}"),
                ));
            }
            let old_draft = old_body.draft();
            if draft.document_date() != old_draft.document_date()
                || draft.description() != old_draft.description()
                || draft.postings() != old_draft.postings()
                || draft.attachment_ref() != old_draft.attachment_ref()
                || draft.buyer_vat_id() != old_draft.buyer_vat_id()
                || draft.vat_expansions() != old_draft.vat_expansions()
                || draft.corrects_vat_period() != old_draft.corrects_vat_period()
                || draft.corrects() != old_draft.corrects()
            {
                return Err(builder.reject(
                    LedgerError::VoucherStateConflict(
                        "rebook must carry the retired entry's unchanged fields and document; only \
                         its posting date may move into an eligible open period"
                            .into(),
                    ),
                    format!("fiscal:voucher:{id}"),
                ));
            }
            let inherited_keys: Vec<String> = {
                let mut stmt = builder.tx.prepare(
                    "SELECT natural_key FROM idempotency WHERE id = ?1 ORDER BY natural_key",
                )?;
                let rows = stmt
                    .query_map(params![id.as_str()], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                rows
            };
            let evidence_sources = vec![id.as_str().to_string()];
            let spec = CreateSpec {
                change,
                draft,
                policy_set,
                chart_version,
                producer: "voucher",
                source_fingerprint: content.source_fingerprint.as_deref(),
                new_slot: true,
                slot_id: None,
                document_id: Some(
                    DocumentId::parse(&registry.document_id)
                        .map_err(|e| builder.reject(e.into(), format!("fiscal:voucher:{id}")))?,
                ),
                logical_origin_cs: Some(cs_seq),
                natural_keys: &[],
                create_kind: "rebook",
                replaces: &[],
                closing_authority: None,
                evidence_from_entries: &evidence_sources,
                extra_evidence: &[],
                retiring_ids: &BTreeSet::new(),
            };
            let created = builder.create_entry(&spec)?;
            builder.assign_slot_number(
                created.slot_id.as_str(),
                created.entry_id.as_str(),
                "rebook",
            )?;
            let claim_payload = json!({
                "format_version": FORMAT_VERSION,
                "retired_entry_id": id.as_str(),
                "retired_snapshot": {
                    "id": id.as_str(),
                    "version": retired.version(),
                    "content_hash": retired.content_hash().to_hex(),
                },
                "void_changeset": void_cs,
                "output_entry_id": created.entry_id.as_str(),
                "output_slot_id": created.slot_id.as_str(),
                "document_id": registry.document_id,
                "siblings": siblings.iter().map(|s| json!({
                    "id": s.id().as_str(),
                    "version": s.version(),
                    "content_hash": s.content_hash().to_hex(),
                })).collect::<Vec<_>>(),
                "missing_amount": serde_json::to_value(missing_amount).map_err(|e| builder.reject(LedgerError::Store(e.to_string()), "fiscal:voucher:rebook".to_string()))?,
                "inherited_keys": inherited_keys,
            });
            builder.push_op(None, "rebook.claimed", claim_payload);
        }
        JournalInternalChange::AttachEvidence {
            document_id,
            entry,
            evidence_hash,
            reference,
            ..
        } => {
            header_kind = "evidence_attachment";
            let (registry, content) =
                validate_snapshot_matches(builder.tx, entry, None, "evidence attachment")
                    .map_err(|e| builder.reject(e, format!("fiscal:voucher:{}", entry.id())))?;
            if registry.document_id != document_id.as_str() {
                return Err(builder.reject(
                    LedgerError::VoucherStateConflict(format!(
                        "entry {} belongs to document {}, not {document_id}",
                        entry.id(),
                        registry.document_id
                    )),
                    format!("fiscal:voucher:{}", entry.id()),
                ));
            }
            if reference.trim().is_empty() || reference.len() > 500 {
                return Err(builder.reject(
                    LedgerError::InvalidChangeRequest(
                        "evidence reference must be non-blank and at most 500 bytes".to_string(),
                    ),
                    format!("fiscal:voucher:{}", entry.id()),
                ));
            }
            let exists: i64 = builder
                .tx
                .query_row(
                    "SELECT COUNT(*) FROM voucher_evidence
                     WHERE entry_id = ?1 AND evidence_hash = ?2 AND reference = ?3",
                    params![entry.id().as_str(), evidence_hash.to_hex(), reference],
                    |r| r.get(0),
                )
                .map_err(|e| builder.reject(e.into(), format!("fiscal:voucher:{}", entry.id())))?;
            if exists > 0 {
                return Err(builder.reject(
                    LedgerError::VoucherStateConflict(
                        "the same evidence revision is already attached to this entry".to_string(),
                    ),
                    format!("fiscal:voucher:{}", entry.id()),
                ));
            }
            let row = EvidenceRow {
                entry_id: entry.id().as_str().to_string(),
                document_id: document_id.as_str().to_string(),
                evidence_hash: evidence_hash.to_hex(),
                reference: reference.to_string(),
                origin_cs: cs_seq,
            };
            builder
                .tx
                .execute(
                    "INSERT INTO voucher_evidence(entry_id, document_id, evidence_hash, reference, origin_cs)
                     VALUES(?1, ?2, ?3, ?4, ?5)",
                    params![
                        row.entry_id,
                        row.document_id,
                        row.evidence_hash,
                        row.reference,
                        row.origin_cs as i64
                    ],
                )
                .map_err(|e| builder.reject(e.into(), format!("fiscal:voucher:{}", entry.id())))?;
            let payload = json!({
                "format_version": FORMAT_VERSION,
                "document_id": document_id.as_str(),
                "entry_snapshot": {
                    "id": entry.id().as_str(),
                    "version": entry.version(),
                    "content_hash": entry.content_hash().to_hex(),
                },
                "evidence_hash": evidence_hash.to_hex(),
                "reference": reference,
                "evidence": row.to_value(),
                "content_hash": content.hash.to_hex(),
            });
            builder.push_op(None, "evidence.attached", payload);
        }
    }
    Ok(BuiltChange {
        ops: std::mem::take(&mut builder.ops),
        header_kind,
        header_extra,
    })
}

fn target_is_missing(conn: &Connection, seq: u64) -> Result<bool, LedgerError> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT seq FROM changeset WHERE seq = ?1",
            params![seq as i64],
            |r| r.get(0),
        )
        .optional()?;
    Ok(found.is_none())
}

fn changeset_is_undone(conn: &Connection, target_seq: u64) -> Result<bool, LedgerError> {
    let mut stmt =
        conn.prepare("SELECT payload FROM changeset_op WHERE kind = 'changeset.undo'")?;
    let rows = stmt
        .query_map([], |r| r.get::<_, Vec<u8>>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for bytes in rows {
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|e| LedgerError::Store(format!("undo payload is not JSON: {e}")))?;
        if value.get("target_changeset_seq").and_then(Value::as_u64) == Some(target_seq) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn is_standalone_void_changeset(
    conn: &Connection,
    changeset_seq: u64,
    entry_id: &str,
) -> Result<bool, LedgerError> {
    let Ok(cs) = read_changeset(conn, changeset_seq) else {
        return Ok(false);
    };
    let header = header_value(&cs.header)?;
    if header.get("kind").and_then(Value::as_str) != Some("voucher_change") {
        return Ok(false);
    }
    let mut retire_ops = 0usize;
    let mut reverse_ops = 0usize;
    for op in &cs.ops {
        let payload: Value = serde_json::from_slice(&op.payload)
            .map_err(|e| LedgerError::Store(format!("op payload is not JSON: {e}")))?;
        match op.kind.as_str() {
            "voucher.retire" => {
                if op.id.as_deref() != Some(entry_id) {
                    return Ok(false);
                }
                retire_ops += 1;
            }
            "voucher.reverse" => {
                let target = payload
                    .get("target_snapshot")
                    .and_then(|s| s.get("id"))
                    .and_then(Value::as_str);
                if target != Some(entry_id) {
                    return Ok(false);
                }
                reverse_ops += 1;
            }
            _ => return Ok(false),
        }
    }
    Ok(retire_ops == 1 && reverse_ops == 1)
}

fn changeset_has_rebook_claim(conn: &Connection, retired_id: &str) -> Result<bool, LedgerError> {
    let mut stmt =
        conn.prepare("SELECT payload FROM changeset_op WHERE kind = 'rebook.claimed'")?;
    let rows = stmt
        .query_map([], |r| r.get::<_, Vec<u8>>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for bytes in rows {
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|e| LedgerError::Store(format!("rebook payload is not JSON: {e}")))?;
        if value.get("retired_entry_id").and_then(Value::as_str) == Some(retired_id) {
            return Ok(true);
        }
    }
    Ok(false)
}

// ---------------------------------------------------------------------------
// Writer entry point and result replay
// ---------------------------------------------------------------------------

pub(crate) fn apply_change(
    store: &SqliteFiscalStore,
    change: JournalInternalChange<'_>,
    validate: &dyn Fn(&VoucherDraft, &str, &str) -> Result<(), LedgerError>,
) -> Result<JournalChangeResult, LedgerError> {
    apply_change_guarded(store, change, validate, None)
}

pub(crate) fn apply_change_guarded(
    store: &SqliteFiscalStore,
    change: JournalInternalChange<'_>,
    validate: &dyn Fn(&VoucherDraft, &str, &str) -> Result<(), LedgerError>,
    expected_state: Option<&JournalState>,
) -> Result<JournalChangeResult, LedgerError> {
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
            let result = result_from_changeset(&tx, &existing, true)?;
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

    if let JournalInternalChange::CompleteProcess {
        run_id,
        effect_key,
        resume_key,
        ..
    } = &change
    {
        let matching: Vec<(String, Option<i64>)> = {
            let mut stmt = tx.prepare(
                "SELECT state, completed_cs FROM process_effect
                 WHERE run_id = ?1 AND effect_key = ?2
                   AND (?3 IS NULL OR resume_key = ?3)
                 ORDER BY resume_key",
            )?;
            let rows = stmt
                .query_map(params![run_id, effect_key, resume_key], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };
        if !matching.is_empty() && matching.iter().all(|(state, _)| state == "completed") {
            let cs_seq = matching.iter().filter_map(|(_, cs)| *cs).max().unwrap_or(0) as u64;
            let cs = read_changeset(&tx, cs_seq)?;
            let result = result_from_changeset(&tx, &cs, true)?;
            tx.commit()?;
            return Ok(result);
        }
    }
    if let JournalInternalChange::ReleaseDependency { dependency_id, .. } = &change {
        let row: Option<(String, Option<i64>)> = tx
            .query_row(
                "SELECT state, released_cs FROM voucher_dependency WHERE dep_id = ?1",
                params![dependency_id],
                |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?)),
            )
            .optional()?;
        if let Some((state, released_cs)) = row {
            if state == "released" {
                let cs_seq = released_cs.unwrap_or(0) as u64;
                let cs = read_changeset(&tx, cs_seq)?;
                let result = result_from_changeset(&tx, &cs, true)?;
                tx.commit()?;
                return Ok(result);
            }
        }
    }

    let mut pending_adopt: Option<(
        crate::store::voucher_process::ProcessBinding,
        String,
        String,
        Vec<crate::store::voucher_process::ProcessDependencySpec>,
    )> = None;
    if let JournalInternalChange::Create { natural_keys, .. } = &change {
        if natural_keys.is_empty() {
            return Err(LedgerError::InvalidChangeRequest(
                "create requires at least one natural key".to_string(),
            ));
        }
        let mut seen = BTreeSet::new();
        for key in *natural_keys {
            validate_natural_key(key)?;
            if !seen.insert(key.as_str()) {
                return Err(LedgerError::InvalidChangeRequest(format!(
                    "duplicate natural key {key:?} in one create"
                )));
            }
        }
        let mut existing_binding: Option<(String, String)> = None;
        for key in *natural_keys {
            let row: Option<(String, String)> = tx
                .query_row(
                    "SELECT id, original_request_hash FROM idempotency WHERE natural_key = ?1",
                    params![key],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((id, original_hash)) = row {
                if let Some((bound_id, bound_hash)) = &existing_binding {
                    if bound_id != &id || bound_hash != &original_hash {
                        return refuse_with_rejection(
                            tx,
                            &store_path,
                            meta,
                            &intent_digest,
                            Reject {
                                error: LedgerError::IdempotencyKeyReuse(format!(
                                    "natural key {key:?} is already bound to voucher {id}, \
                                     while another key of this request is bound to {bound_id}"
                                )),
                                target: format!("fiscal:voucher:{id}"),
                            },
                        );
                    }
                }
                existing_binding = Some((id, original_hash));
            }
        }
        if let Some((id, original_hash)) = existing_binding {
            let mut process_reuse: Option<crate::store::voucher_process::ProcessBinding> = None;
            let mut process_producer = String::new();
            if let JournalInternalChange::Create {
                draft,
                producer,
                policy_set,
                source_fingerprint,
                process: Some(binding),
                ..
            } = &change
            {
                crate::store::voucher_process::validate_binding(binding, natural_keys)?;
                process_producer = producer.to_string();
                let matches = crate::store::voucher_process::create_matches_existing(
                    &tx,
                    &id,
                    draft,
                    &policy_set.id,
                    producer,
                    *source_fingerprint,
                )?;
                if !matches {
                    return refuse_with_rejection(
                        tx,
                        &store_path,
                        meta,
                        &intent_digest,
                        Reject {
                            error: LedgerError::IdempotencyKeyReuse(format!(
                                "natural key(s) already bind voucher {id} with different content; \
                                 a repeated process run must use the original key and content"
                            )),
                            target: format!("fiscal:voucher:{id}"),
                        },
                    );
                }
                if !binding.dependencies.is_empty() {
                    let current_ids: Vec<String> = {
                        let mut stmt = tx.prepare(
                            "SELECT id FROM voucher_registry
                             WHERE document_id = (SELECT document_id FROM voucher_registry WHERE id = ?1)
                               AND state = 'live'
                             ORDER BY created_cs, created_idx, id",
                        )?;
                        let rows = stmt
                            .query_map(params![&id], |r| r.get::<_, String>(0))?
                            .collect::<Result<Vec<_>, _>>()?;
                        rows
                    };
                    let current_set: BTreeSet<String> = current_ids.iter().cloned().collect();
                    if current_ids.is_empty() {
                        return refuse_with_rejection(
                            tx,
                            &store_path,
                            meta,
                            &intent_digest,
                            Reject {
                                error: LedgerError::VoucherStateConflict(format!(
                                    "natural key already binds voucher {id}, which has no current \
                                     live entry; a process dependency cannot be recorded on a \
                                     retired voucher. Post a correcting voucher or inspect the \
                                     retirement history"
                                )),
                                target: format!("fiscal:voucher:{id}"),
                            },
                        );
                    }
                    let mut missing = Vec::new();
                    for spec in &binding.dependencies {
                        if !crate::store::voucher_process::dependency_covers_entry(
                            &tx,
                            &spec.id,
                            spec.kind.as_str(),
                            &current_set,
                        )? {
                            missing.push(spec.clone());
                        }
                    }
                    if !missing.is_empty() {
                        if current_ids.len() != 1 {
                            let hint = crate::store::voucher_process::resume_hint(
                                &tx,
                                &binding.resume_key,
                            )?;
                            return refuse_with_rejection(
                                tx,
                                &store_path,
                                meta,
                                &intent_digest,
                                Reject {
                                    error: LedgerError::VoucherStateConflict(format!(
                                        "natural key already binds voucher {id} whose document has \
                                         {} current live entries ({:?}) and lacks dependency {:?}; \
                                         the process cannot adopt a split document for a new \
                                         dependency. {hint}Post a correcting voucher or resume \
                                         the run that produced the voucher",
                                        current_ids.len(),
                                        current_ids,
                                        missing[0].id
                                    )),
                                    target: format!("fiscal:voucher:{id}"),
                                },
                            );
                        }
                        pending_adopt = Some((
                            (*binding).clone(),
                            producer.to_string(),
                            current_ids[0].clone(),
                            missing,
                        ));
                    }
                }
                process_reuse = Some((*binding).clone());
            }
            if process_reuse.is_none() && original_hash != intent_digest {
                return refuse_with_rejection(
                    tx,
                    &store_path,
                    meta,
                    &intent_digest,
                    Reject {
                        error: LedgerError::IdempotencyKeyReuse(format!(
                            "natural key(s) already bind voucher {id} with a different original \
                             request; use a fresh natural key or retry the exact request"
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                );
            }
            if let Some(binding) = process_reuse {
                if pending_adopt.is_none() {
                    let lookup =
                        crate::store::voucher_process::lookup_key(&tx, &binding.resume_key)?
                            .ok_or_else(|| {
                                LedgerError::Store(format!(
                                    "process reuse key {:?} vanished after binding {id}",
                                    binding.resume_key
                                ))
                            })?;
                    let (cs_seq, cs_hash): (u64, String) = tx
                        .query_row(
                            "SELECT created_cs FROM voucher_registry WHERE id = ?1",
                            params![&id],
                            |r| r.get::<_, i64>(0),
                        )
                        .optional()?
                        .map(|v| v as u64)
                        .map(|seq| -> Result<(u64, String), LedgerError> {
                            let cs = read_changeset(&tx, seq)?;
                            Ok((seq, cs.hash.to_hex()))
                        })
                        .transpose()?
                        .ok_or_else(|| {
                            LedgerError::Store(format!("idempotency binding to {id} vanished"))
                        })?;
                    tx.commit()?;
                    return Ok(JournalChangeResult {
                        changeset_seq: cs_seq,
                        changeset_hash: cs_hash,
                        request_id: meta.request_id.clone(),
                        replayed: true,
                        entries: lookup.current_entries.clone(),
                        created: lookup.current_entries,
                        retired: Vec::new(),
                        reversals: Vec::new(),
                    });
                }
                // pending_adopt is set: fall through to the process.adopt changeset.
            } else {
                let (cs_seq, cs_hash): (u64, String) = tx
                    .query_row(
                        "SELECT created_cs FROM voucher_registry WHERE id = ?1",
                        params![&id],
                        |r| r.get::<_, i64>(0),
                    )
                    .optional()?
                    .map(|v| v as u64)
                    .map(|seq| -> Result<(u64, String), LedgerError> {
                        let cs = read_changeset(&tx, seq)?;
                        Ok((seq, cs.hash.to_hex()))
                    })
                    .transpose()?
                    .ok_or_else(|| {
                        LedgerError::Store(format!("idempotency binding to {id} vanished"))
                    })?;
                let current = view_by_id_current(&tx, &id)?.ok_or_else(|| {
                    LedgerError::Store(format!("idempotency binding to {id} vanished"))
                })?;
                let mut result = result_from_changeset(&tx, &read_changeset(&tx, cs_seq)?, true)?;
                result.entries = vec![current.clone()];
                result.created = vec![current];
                result.retired.clear();
                result.reversals.clear();
                result.changeset_seq = cs_seq;
                result.changeset_hash = cs_hash;
                tx.commit()?;
                return Ok(result);
            }
            let _ = process_producer;
        }
    }

    let adopted_change;
    let command: &JournalInternalChange<'_> =
        if let Some((binding, producer, entry_id, missing)) = pending_adopt.take() {
            adopted_change = JournalInternalChange::ProcessAdopt {
                change: meta,
                binding,
                producer,
                entry_id,
                missing_dependencies: missing,
            };
            &adopted_change
        } else {
            &change
        };
    let (prev_cs_seq, prev_cs_hash) = changeset_head(&tx)?;
    let cs_seq = prev_cs_seq + 1;
    let mut savepoint = tx.savepoint()?;
    let mut builder = OpBuilder::new(&savepoint, cs_seq, &intent_digest, validate, &meta.actor.id);
    let built = match build_command(&mut builder, command, cs_seq) {
        Ok(built) => built,
        Err(rejection) => {
            let rollback = is_storage_failure(&rejection.error);
            savepoint.rollback()?;
            drop(savepoint);
            if rollback {
                return Err(rejection.error);
            }
            return refuse_with_rejection(tx, &store_path, meta, &intent_digest, rejection);
        }
    };
    if let Some(expected) = expected_state {
        if prev_cs_seq != expected.changeset_seq || prev_cs_hash.to_hex() != expected.changeset_head
        {
            savepoint.rollback()?;
            drop(savepoint);
            return refuse_with_rejection(
                tx,
                &store_path,
                meta,
                &intent_digest,
                Reject {
                    error: LedgerError::ChangePreparationChanged(format!(
                        "the journal moved from changeset {} ({}) to changeset {prev_cs_seq} ({}); run --dry-run again and approve the new change_hash",
                        expected.changeset_seq,
                        expected.changeset_head,
                        prev_cs_hash.to_hex()
                    )),
                    target: "fiscal:changeset".into(),
                },
            );
        }
    }
    let ops = built.ops;
    let mut digests = Vec::with_capacity(ops.len());
    for (idx, op) in ops.iter().enumerate() {
        let payload_bytes = canonical_json(&op.payload)?;
        let digest = op_digest(op.kind, op.id.as_deref(), &payload_bytes);
        insert_op_row(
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
    let (year_seq, year_hash) = log_head(&savepoint, "fiscal_year_transition")?;
    let (attr_seq, attr_hash) = log_head(&savepoint, "adjustment_attribution")?;
    let mut header_value = json!({
        "format_version": FORMAT_VERSION,
        "kind": built.header_kind,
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
    if let Some(extra) = built.header_extra {
        if let (Some(dst), Some(src)) = (header_value.as_object_mut(), extra.as_object()) {
            for (k, v) in src {
                dst.insert(k.clone(), v.clone());
            }
        }
    }
    let header_bytes = canonical_json(&header_value)?;
    let cs_hash = changeset_hash(&prev_cs_hash, cs_seq, &header_bytes, &digests);
    insert_changeset_row(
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

    let cs = read_changeset(&guard, cs_seq)?;
    result_from_changeset(&guard, &cs, false)
}

fn refuse_with_rejection(
    tx: Transaction<'_>,
    store_path: &Path,
    meta: &VoucherChangeMeta,
    intent_digest: &str,
    rejection: Reject,
) -> Result<JournalChangeResult, LedgerError> {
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
// ---------------------------------------------------------------------------
// Reads, lineage and result reconstruction
// ---------------------------------------------------------------------------

fn document_live_ids(conn: &Connection, document_id: &str) -> Result<Vec<String>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT id FROM voucher_registry
         WHERE document_id = ?1 AND state = 'live'
         ORDER BY created_cs, created_idx, id",
    )?;
    let rows = stmt
        .query_map(params![document_id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn retirement_reason_time(
    conn: &Connection,
    id: &str,
) -> Result<(Option<String>, Option<String>), LedgerError> {
    let raw = conn
        .query_row(
            "SELECT c.header FROM changeset_op o JOIN changeset c ON c.seq = o.cs
             WHERE o.id = ?1 AND o.kind = 'voucher.retire'
             ORDER BY o.cs DESC, o.idx DESC LIMIT 1",
            params![id],
            |r| r.get::<_, Vec<u8>>(0),
        )
        .optional()?;
    match raw {
        Some(header) => {
            let value = header_value(&header)?;
            Ok((
                value
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                value.get("time").and_then(Value::as_str).map(str::to_owned),
            ))
        }
        None => Ok((None, None)),
    }
}

fn view_from_rows(
    conn: &Connection,
    registry: &RegistryRow,
    content: &ContentRow,
    body: VoucherEntryBody,
    slot: Option<&SlotRow>,
    retired_reason: Option<String>,
    retired_time: Option<String>,
) -> Result<JournalVoucherView, LedgerError> {
    let (body_view, corrects, reversal_of) = match body {
        VoucherEntryBody::Ordinary(body) => {
            let corrects = body.corrects().map(|snapshot| JournalCorrectionTarget {
                id: snapshot.id().as_str().to_string(),
                version: snapshot.version(),
                content_hash: snapshot.content_hash().to_hex(),
            });
            (VoucherEntryBodyView::Ordinary(body), corrects, None)
        }
        VoucherEntryBody::Reversal(body) => {
            let info = read_reversal_of_opt(conn, registry.id.as_str())?
                .map(|row| -> Result<JournalReversalInfo, LedgerError> {
                    let target_number = entry_number(conn, &row.target_id)?;
                    Ok(JournalReversalInfo {
                        target_id: row.target_id,
                        target_version: row.target_version,
                        target_content_hash: row.target_hash.to_hex(),
                        target_seq: row.target_seq,
                        target_number,
                    })
                })
                .transpose()?;
            (VoucherEntryBodyView::Reversal(body), None, info)
        }
    };
    let slot_view = slot.map(SlotRow::view);
    let number = slot_view.as_ref().and_then(|s| s.number);
    let document_live_entries = document_live_ids(conn, &registry.document_id)?;
    Ok(JournalVoucherView {
        id: registry.id.clone(),
        document_id: registry.document_id.clone(),
        slot_id: registry.slot_id.clone(),
        state: registry.state.clone(),
        version: registry.version,
        number,
        content_seq: registry.content_seq,
        content_hash: content.hash.to_hex(),
        producer: registry.producer.clone(),
        created_changeset: registry.created_cs,
        created_index: registry.created_idx,
        last_changeset: registry.last_cs,
        origin_changeset: registry.origin_cs,
        body: body_view,
        corrects,
        reversal_of,
        retired_reason,
        retired_time,
        document_live_entries,
        slot: slot_view,
    })
}

pub(crate) fn view_by_id_current(
    conn: &Connection,
    id: &str,
) -> Result<Option<JournalVoucherView>, LedgerError> {
    let Some(registry) = read_registry_opt(conn, id)? else {
        return Ok(None);
    };
    let content = read_content_opt(conn, registry.content_seq)?.ok_or_else(|| {
        LedgerError::Store(format!(
            "registry {id} points at missing content {}",
            registry.content_seq
        ))
    })?;
    let body = read_entry_body(&content)?;
    let slot = match &registry.slot_id {
        Some(slot_id) => read_slot_opt(conn, slot_id)?,
        None => None,
    };
    let (reason, time) = retirement_reason_time(conn, id)?;
    Ok(Some(view_from_rows(
        conn,
        &registry,
        &content,
        body,
        slot.as_ref(),
        reason,
        time,
    )?))
}

fn parse_slot_value(value: &Value) -> Result<SlotRow, LedgerError> {
    SlotRow::from_value(value)
}

pub(crate) fn result_from_changeset(
    conn: &Connection,
    cs: &StoredChangeset,
    replayed: bool,
) -> Result<JournalChangeResult, LedgerError> {
    let header = header_value(&cs.header)?;
    let header_reason = header
        .get("reason")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let header_time = header
        .get("time")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let mut slot_states: BTreeMap<String, SlotRow> = BTreeMap::new();
    let mut touched: Vec<(String, String, Value)> = Vec::new();
    for op in &cs.ops {
        let payload: Value = serde_json::from_slice(&op.payload).map_err(|error| {
            LedgerError::Store(format!("changeset op payload is not JSON: {error}"))
        })?;
        match op.kind.as_str() {
            "voucher.create" => {
                if let Some(slot) = payload.get("slot_after").filter(|v| !v.is_null()) {
                    let row = parse_slot_value(slot)?;
                    slot_states.insert(row.slot_id.clone(), row);
                }
                let id = op.id.clone().unwrap_or_default();
                touched.push(("voucher.create".to_string(), id, payload));
            }
            "voucher.retire" => {
                if let Some(slot) = payload.get("slot_after").filter(|v| !v.is_null()) {
                    let row = parse_slot_value(slot)?;
                    slot_states.insert(row.slot_id.clone(), row);
                }
                let id = op.id.clone().unwrap_or_default();
                touched.push(("voucher.retire".to_string(), id, payload));
            }
            "voucher.reverse" => {
                let id = op.id.clone().unwrap_or_default();
                touched.push(("voucher.reverse".to_string(), id, payload));
            }
            "number.assign" => {
                let slot_id = payload.get("slot_id").and_then(Value::as_str).unwrap_or("");
                if let Some(row) = slot_states.get_mut(slot_id) {
                    row.number = payload.get("number").and_then(Value::as_u64);
                }
            }
            _ => {}
        }
    }
    let mut entries = Vec::new();
    let mut created = Vec::new();
    let mut retired = Vec::new();
    let mut reversals = Vec::new();
    for (kind, id, payload) in touched {
        let after = payload.get("after").ok_or_else(|| {
            LedgerError::Store(format!("changeset {} op lacks after state", cs.seq))
        })?;
        let registry = RegistryRow::from_value(after)?;
        let content_seq = registry.content_seq;
        let content = read_content_opt(conn, content_seq)?.ok_or_else(|| {
            LedgerError::Store(format!(
                "changeset result names missing content seq {content_seq}"
            ))
        })?;
        let body = read_entry_body(&content)?;
        let slot_id = registry.slot_id.clone();
        let slot = match &slot_id {
            Some(slot_id) => match slot_states.get(slot_id) {
                Some(row) => Some(row.clone()),
                None => read_slot_opt(conn, slot_id)?,
            },
            None => None,
        };
        let (reason, time) = if kind == "voucher.retire" {
            (header_reason.clone(), header_time.clone())
        } else {
            (None, None)
        };
        let view = view_from_rows(conn, &registry, &content, body, slot.as_ref(), reason, time)?;
        match kind.as_str() {
            "voucher.create" => created.push(view.clone()),
            "voucher.retire" => retired.push(view.clone()),
            "voucher.reverse" => reversals.push(view.clone()),
            _ => {}
        }
        let _ = id;
        entries.push(view);
    }
    Ok(JournalChangeResult {
        changeset_seq: cs.seq,
        changeset_hash: cs.hash.to_hex(),
        request_id: cs.request_id.clone(),
        replayed,
        entries,
        created,
        retired,
        reversals,
    })
}

fn entry_number(conn: &Connection, id: &str) -> Result<Option<u64>, LedgerError> {
    let Some(registry) = read_registry_opt(conn, id)? else {
        return Ok(None);
    };
    let Some(slot_id) = registry.slot_id else {
        return Ok(None);
    };
    Ok(read_slot_opt(conn, &slot_id)?.and_then(|slot| slot.number))
}

fn entry_body_view(body: VoucherEntryBody) -> VoucherEntryBodyView {
    match body {
        VoucherEntryBody::Ordinary(body) => VoucherEntryBodyView::Ordinary(body),
        VoucherEntryBody::Reversal(body) => VoucherEntryBodyView::Reversal(body),
    }
}

fn entry_state_from_registry_value(
    conn: &Connection,
    value: &Value,
    slot_after: Option<&Value>,
) -> Result<JournalEntryState, LedgerError> {
    let registry = RegistryRow::from_value(value)?;
    let content = read_content_opt(conn, registry.content_seq)?.ok_or_else(|| {
        LedgerError::Store(format!(
            "changeset state {} names missing content {}",
            registry.id, registry.content_seq
        ))
    })?;
    let body = read_entry_body(&content)?;
    let reversal_of_number = match &body {
        VoucherEntryBody::Reversal(reversal) => {
            entry_number(conn, reversal.target().id().as_str())?
        }
        VoucherEntryBody::Ordinary(_) => None,
    };
    let mut number = match &registry.slot_id {
        Some(slot_id) => read_slot_opt(conn, slot_id)?.and_then(|slot| slot.number),
        None => None,
    };
    if let Some(slot) = slot_after.filter(|v| !v.is_null()) {
        if let Some(n) = slot.get("number").and_then(Value::as_u64) {
            number = Some(n);
        }
    }
    Ok(JournalEntryState {
        id: registry.id,
        state: registry.state,
        version: registry.version,
        content_seq: registry.content_seq,
        content_hash: content.hash.to_hex(),
        number,
        slot_id: registry.slot_id,
        document_id: registry.document_id,
        body: entry_body_view(body),
        reversal_of_number,
    })
}

fn changeset_changes_and_ops(
    conn: &Connection,
    cs: &StoredChangeset,
) -> Result<(Vec<JournalChangesetChange>, Vec<JournalChangesetOpView>), LedgerError> {
    let mut slot_numbers: BTreeMap<String, u64> = BTreeMap::new();
    let mut parsed_ops = Vec::with_capacity(cs.ops.len());
    for (index, op) in cs.ops.iter().enumerate() {
        let payload: Value = serde_json::from_slice(&op.payload)
            .map_err(|e| LedgerError::Store(format!("changeset op payload is not JSON: {e}")))?;
        if let Some(slot) = payload.get("slot_after").filter(|v| !v.is_null()) {
            if let (Some(slot_id), Some(number)) = (
                slot.get("slot_id").and_then(Value::as_str),
                slot.get("number").and_then(Value::as_u64),
            ) {
                slot_numbers.insert(slot_id.to_string(), number);
            }
        }
        if op.kind == "number.assign" {
            if let (Some(slot_id), Some(number)) = (
                payload.get("slot_id").and_then(Value::as_str),
                payload.get("number").and_then(Value::as_u64),
            ) {
                slot_numbers.insert(slot_id.to_string(), number);
            }
        }
        parsed_ops.push((index as u64, op.kind.clone(), op.id.clone(), payload));
    }
    let mut changes = Vec::new();
    let mut ops = Vec::with_capacity(parsed_ops.len());
    for (index, kind, id, payload) in parsed_ops {
        if matches!(
            kind.as_str(),
            "voucher.create" | "voucher.retire" | "voucher.reverse"
        ) {
            let before = match payload.get("before").filter(|v| !v.is_null()) {
                Some(v) => Some(entry_state_from_registry_value(conn, v, None)?),
                None => None,
            };
            let after = match payload.get("after").filter(|v| !v.is_null()) {
                Some(v) => Some(entry_state_from_registry_value(
                    conn,
                    v,
                    payload.get("slot_after"),
                )?),
                None => None,
            };
            let mut before = before;
            let mut after = after;
            if let Some(number_slot) = payload
                .get("slot_after")
                .and_then(|s| s.get("slot_id"))
                .and_then(Value::as_str)
            {
                if let Some(n) = slot_numbers.get(number_slot).copied() {
                    if let Some(state) = after.as_mut() {
                        if state.slot_id.as_deref() == Some(number_slot) {
                            state.number = Some(n);
                        }
                    }
                }
            }
            if let Some(number_slot) = payload
                .get("slot_before")
                .and_then(|s| s.get("slot_id"))
                .and_then(Value::as_str)
            {
                if let Some(n) = slot_numbers.get(number_slot).copied() {
                    if let Some(state) = before.as_mut() {
                        if state.slot_id.as_deref() == Some(number_slot) {
                            state.number = Some(n);
                        }
                    }
                }
            }
            changes.push(JournalChangesetChange { before, after });
        }
        ops.push(JournalChangesetOpView {
            index,
            kind,
            id,
            payload,
        });
    }
    Ok((changes, ops))
}

fn changeset_summary_from(
    conn: &Connection,
    cs: &StoredChangeset,
    with_ops: bool,
) -> Result<JournalChangesetView, LedgerError> {
    let header = header_value(&cs.header)?;
    let text = |key: &str| {
        header
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let (changes, ops) = changeset_changes_and_ops(conn, cs)?;
    Ok(JournalChangesetView {
        seq: cs.seq,
        hash: cs.hash.to_hex(),
        request_id: cs.request_id.clone(),
        kind: text("kind"),
        actor_kind: text("actor_kind"),
        actor_id: text("actor_id"),
        principal: text("principal"),
        reason: text("reason"),
        time: text("time"),
        software: text("software"),
        changes,
        ops: if with_ops { ops } else { Vec::new() },
    })
}

pub(crate) fn journal_changesets(
    store: &SqliteFiscalStore,
    limit: Option<usize>,
) -> Result<Vec<JournalChangesetSummary>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    let seqs: Vec<u64> = {
        let mut stmt = guard.prepare("SELECT seq FROM changeset ORDER BY seq ASC")?;
        let rows = stmt
            .query_map([], |r| r.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(|v| v as u64).collect()
    };
    let start = limit.map_or(0, |limit| seqs.len().saturating_sub(limit));
    let mut out = Vec::new();
    for seq in seqs.into_iter().skip(start) {
        let cs = read_changeset(&guard, seq)?;
        let view = changeset_summary_from(&guard, &cs, false)?;
        out.push(JournalChangesetSummary {
            seq: view.seq,
            hash: view.hash,
            request_id: view.request_id,
            kind: view.kind,
            actor_kind: view.actor_kind,
            actor_id: view.actor_id,
            principal: view.principal,
            reason: view.reason,
            time: view.time,
            changes: view.changes,
        });
    }
    Ok(out)
}

pub(crate) fn journal_changeset(
    store: &SqliteFiscalStore,
    seq: u64,
) -> Result<JournalChangesetView, LedgerError> {
    let guard = store.conn.lock().unwrap();
    let exists: Option<i64> = guard
        .query_row(
            "SELECT seq FROM changeset WHERE seq = ?1",
            params![seq as i64],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Err(LedgerError::VoucherNotFound(format!(
            "changeset {seq} does not exist"
        )));
    }
    let cs = read_changeset(&guard, seq)?;
    changeset_summary_from(&guard, &cs, true)
}

struct ResolvedSelector {
    entry_id: Option<String>,
    slot_id: Option<String>,
    document_id: String,
}

fn parse_number_selector(selector: &str) -> Option<u64> {
    if selector.is_empty() || !selector.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    selector.parse::<u64>().ok()
}

fn resolve_selector(conn: &Connection, selector: &str) -> Result<ResolvedSelector, LedgerError> {
    if let Some(number) = parse_number_selector(selector) {
        if number == 0 {
            return Err(LedgerError::InvalidVoucherRead(
                "voucher number must be a positive integer, got 0".into(),
            ));
        }
        let row: Option<(String, String, Option<String>)> = conn
            .query_row(
                "SELECT slot_id, document_id, current_entry_id FROM voucher_slot WHERE number = ?1",
                params![number as i64],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((slot_id, document_id, entry_id)) = row else {
            return Err(LedgerError::VoucherNotFound(format!(
                "no voucher has number {number}"
            )));
        };
        return Ok(ResolvedSelector {
            entry_id,
            slot_id: Some(slot_id),
            document_id,
        });
    }
    if selector.starts_with("v-") || selector.starts_with("legacy-") {
        let id = match VoucherId::parse(selector) {
            Ok(id) => id,
            Err(_) => {
                let prefix = VoucherIdPrefix::parse(selector)
                    .map_err(|error| LedgerError::InvalidVoucherRead(error.to_string()))?;
                let mut stmt = conn.prepare(
                    "SELECT id FROM voucher_registry ORDER BY created_cs, created_idx, id",
                )?;
                let raw_ids = stmt
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                let ids: Vec<VoucherId> = raw_ids
                    .iter()
                    .map(|raw| VoucherId::parse(raw))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(LedgerError::from)?;
                prefix
                    .resolve(ids.iter())
                    .map_err(|error| LedgerError::InvalidVoucherRead(error.to_string()))?
            }
        };
        let registry = read_registry_opt(conn, id.as_str())?.ok_or_else(|| {
            LedgerError::VoucherNotFound(format!("no voucher exists with id {id}"))
        })?;
        return Ok(ResolvedSelector {
            entry_id: Some(registry.id.clone()),
            slot_id: registry.slot_id.clone(),
            document_id: registry.document_id,
        });
    }
    Err(LedgerError::InvalidVoucherRead(format!(
        "voucher selector {selector:?} must be a positive number, a full voucher ID, or a unique \
         v- prefix with at least eight hex digits"
    )))
}

fn slot_entry_ids(conn: &Connection, slot_id: &str) -> Result<Vec<String>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT id FROM voucher_registry WHERE slot_id = ?1
         ORDER BY created_cs, created_idx, id",
    )?;
    let rows = stmt
        .query_map(params![slot_id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn history_events_for_ids(
    conn: &Connection,
    ids: &BTreeSet<String>,
) -> Result<Vec<JournalHistoryEvent>, LedgerError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT o.cs, c.hash, o.idx, o.kind, o.id, o.payload, c.header
         FROM changeset_op o JOIN changeset c ON c.seq = o.cs
         ORDER BY o.cs ASC, o.idx ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)? as u64,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, i64>(2)? as u64,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Vec<u8>>(5)?,
                r.get::<_, Vec<u8>>(6)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for (cs, cs_hash, idx, kind, op_id, payload_bytes, header_bytes) in rows {
        let payload: Value = serde_json::from_slice(&payload_bytes)
            .map_err(|e| LedgerError::Store(format!("op payload is not JSON: {e}")))?;
        let relevant = op_id.as_ref().is_some_and(|id| ids.contains(id))
            || (kind == "evidence.attached"
                && payload
                    .get("entry_snapshot")
                    .and_then(|s| s.get("id"))
                    .and_then(Value::as_str)
                    .is_some_and(|id| ids.contains(id)));
        if !relevant {
            continue;
        }
        let head: Value = serde_json::from_slice(&header_bytes)
            .map_err(|e| LedgerError::Store(format!("header is not JSON: {e}")))?;
        let before = match payload.get("before").filter(|v| !v.is_null()) {
            Some(v) => Some(entry_state_from_registry_value(conn, v, None)?),
            None => None,
        };
        let after = match payload.get("after").filter(|v| !v.is_null()) {
            Some(v) => Some(entry_state_from_registry_value(
                conn,
                v,
                payload.get("slot_after"),
            )?),
            None => None,
        };
        out.push(JournalHistoryEvent {
            changeset_seq: cs,
            changeset_hash: hash_from_blob(&cs_hash)?.to_hex(),
            changeset_kind: head
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            op_index: idx,
            kind,
            actor_kind: head
                .get("actor_kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            actor_id: head
                .get("actor_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            principal: head
                .get("principal")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            reason: head
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            time: head
                .get("time")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            before,
            after,
        });
    }
    Ok(out)
}

type DetailParts = (
    Option<JournalVoucherView>,
    Option<JournalVoucherView>,
    Option<JournalSlotView>,
    Option<JournalDocumentView>,
    Vec<JournalHistoryEvent>,
    Option<JournalVoucherView>,
    Option<JournalVoucherView>,
);

fn detail_for_selector(conn: &Connection, selector: &str) -> Result<DetailParts, LedgerError> {
    let resolved = resolve_selector(conn, selector)?;
    let entry = match &resolved.entry_id {
        Some(id) => view_by_id_current(conn, id)?,
        None => None,
    };
    let slot = match &resolved.slot_id {
        Some(slot_id) => read_slot_opt(conn, slot_id)?.map(|row| row.view()),
        None => None,
    };
    let last_entry = match &resolved.slot_id {
        Some(slot_id) => {
            let current = slot.as_ref().and_then(|s| s.current_entry_id.clone());
            let latest_id = match current {
                Some(id) => Some(id),
                None => conn
                    .query_row(
                        "SELECT id FROM voucher_registry WHERE slot_id = ?1
                         ORDER BY created_cs DESC, created_idx DESC, id DESC LIMIT 1",
                        params![slot_id],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?,
            };
            match latest_id {
                Some(id) => view_by_id_current(conn, &id)?,
                None => None,
            }
        }
        None => entry.clone(),
    };
    let document = match DocumentId::parse(&resolved.document_id) {
        Ok(doc_id) => read_document_in_conn(conn, &doc_id)?,
        Err(_) => None,
    };
    let mut ids = BTreeSet::new();
    if let Some(slot_id) = &resolved.slot_id {
        for id in slot_entry_ids(conn, slot_id)? {
            ids.insert(id);
        }
    } else if let Some(id) = &resolved.entry_id {
        ids.insert(id.clone());
    }
    let history = history_events_for_ids(conn, &ids)?;
    let anchor = entry.as_ref().or(last_entry.as_ref());
    let reversal_of = match anchor {
        Some(view) => match &view.reversal_of {
            Some(info) => view_by_id_current(conn, &info.target_id)?,
            None => None,
        },
        None => None,
    };
    let reversed_by = match anchor {
        Some(view) => {
            let raw = conn
                .query_row(
                    "SELECT reversal_id FROM reversal_of WHERE target_id = ?1",
                    params![view.id.as_str()],
                    |r| r.get::<_, String>(0),
                )
                .optional()?;
            match raw {
                Some(id) => view_by_id_current(conn, &id)?,
                None => None,
            }
        }
        None => None,
    };
    Ok((
        entry,
        last_entry,
        slot,
        document,
        history,
        reversal_of,
        reversed_by,
    ))
}

pub(crate) fn read_voucher_detail(
    store: &SqliteFiscalStore,
    selector: &str,
) -> Result<JournalVoucherDetail, LedgerError> {
    let guard = store.conn.lock().unwrap();
    let (entry, last_entry, slot, document, history, reversal_of, reversed_by) =
        detail_for_selector(&guard, selector)?;
    Ok(JournalVoucherDetail {
        selector: selector.to_string(),
        entry,
        last_entry,
        slot,
        document,
        history,
        reversal_of,
        reversed_by,
    })
}

pub(crate) fn read_voucher_history_detail(
    store: &SqliteFiscalStore,
    selector: &str,
) -> Result<JournalVoucherHistoryView, LedgerError> {
    let guard = store.conn.lock().unwrap();
    let (entry, _last_entry, slot, document, history, _reversal_of, _reversed_by) =
        detail_for_selector(&guard, selector)?;
    Ok(JournalVoucherHistoryView {
        selector: selector.to_string(),
        entry,
        slot,
        document,
        events: history,
    })
}

pub(crate) fn read_journal_state(store: &SqliteFiscalStore) -> Result<JournalState, LedgerError> {
    let path = store.require_journal_path()?;
    let _file_lock = JournalLock::acquire(&path)?;
    let guard = store.conn.lock().unwrap();
    recover_checkpoint(&guard, &path)?;
    let (changeset_seq, hash) = changeset_head(&guard)?;
    Ok(JournalState {
        changeset_seq,
        changeset_head: hash.to_hex(),
    })
}

pub(crate) fn journal_request_exists(
    store: &SqliteFiscalStore,
    request_id: &str,
) -> Result<bool, LedgerError> {
    let path = store.require_journal_path()?;
    let _file_lock = JournalLock::acquire(&path)?;
    let guard = store.conn.lock().unwrap();
    recover_checkpoint(&guard, &path)?;
    Ok(read_changeset_by_request_id(&guard, request_id)?.is_some())
}

pub(crate) fn preview_change(
    store: &SqliteFiscalStore,
    change: JournalInternalChange<'_>,
    validate: &dyn Fn(&VoucherDraft, &str, &str) -> Result<(), LedgerError>,
) -> Result<JournalChangeResult, LedgerError> {
    let meta = change.change();
    validate_meta(meta)?;
    let intent_digest = change.intent_digest()?;
    let store_path = store.require_journal_path()?;
    let _file_lock = JournalLock::acquire(&store_path)?;
    let mut guard = store.conn.lock().unwrap();
    recover_checkpoint(&guard, &store_path)?;
    let mut tx = guard.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(existing) = read_changeset_by_request_id(&tx, &meta.request_id)? {
        let stored = header_request_digest(&existing.header)?;
        if stored == intent_digest {
            let result = result_from_changeset(&tx, &existing, true)?;
            tx.commit()?;
            return Ok(result);
        }
        return Err(LedgerError::IdempotencyKeyReuse(format!(
            "request_id {:?} was already recorded for a different intent; use a fresh request_id",
            meta.request_id
        )));
    }
    let (prev_seq, _prev_hash) = changeset_head(&tx)?;
    let cs_seq = prev_seq + 1;
    let mut savepoint = tx.savepoint()?;
    let mut builder = OpBuilder::new(&savepoint, cs_seq, &intent_digest, validate, &meta.actor.id);
    let built = match build_command(&mut builder, &change, cs_seq) {
        Ok(built) => built,
        Err(rejection) => {
            savepoint.rollback()?;
            drop(savepoint);
            tx.rollback()?;
            return Err(rejection.error);
        }
    };
    let result = result_from_built_ops(&savepoint, cs_seq, &meta.request_id, false, &built.ops);
    savepoint.rollback()?;
    drop(savepoint);
    tx.rollback()?;
    result
}

fn result_from_built_ops(
    conn: &Connection,
    seq: u64,
    request_id: &str,
    replayed: bool,
    ops: &[PendingOp],
) -> Result<JournalChangeResult, LedgerError> {
    let mut slot_states: BTreeMap<String, SlotRow> = BTreeMap::new();
    let mut touched: Vec<(String, String, Value)> = Vec::new();
    for op in ops {
        let payload = &op.payload;
        match op.kind {
            "voucher.create" | "voucher.retire" => {
                if let Some(slot) = payload.get("slot_after").filter(|v| !v.is_null()) {
                    let row = parse_slot_value(slot)?;
                    slot_states.insert(row.slot_id.clone(), row);
                }
                touched.push((
                    op.kind.to_string(),
                    op.id.clone().unwrap_or_default(),
                    payload.clone(),
                ));
            }
            "voucher.reverse" => {
                touched.push((
                    op.kind.to_string(),
                    op.id.clone().unwrap_or_default(),
                    payload.clone(),
                ));
            }
            "number.assign" => {
                let slot_id = payload.get("slot_id").and_then(Value::as_str).unwrap_or("");
                if let Some(row) = slot_states.get_mut(slot_id) {
                    row.number = payload.get("number").and_then(Value::as_u64);
                }
            }
            _ => {}
        }
    }
    let mut entries = Vec::new();
    let mut created = Vec::new();
    let mut retired = Vec::new();
    let mut reversals = Vec::new();
    for (kind, _id, payload) in touched {
        let after = payload.get("after").ok_or_else(|| {
            LedgerError::Store("preview changeset op lacks after state".to_string())
        })?;
        let registry = RegistryRow::from_value(after)?;
        let content_seq = registry.content_seq;
        let content = read_content_opt(conn, content_seq)?.ok_or_else(|| {
            LedgerError::Store(format!(
                "preview result names missing content seq {content_seq}"
            ))
        })?;
        let body = read_entry_body(&content)?;
        let slot_id = registry.slot_id.clone();
        let slot = match &slot_id {
            Some(slot_id) => match slot_states.get(slot_id) {
                Some(row) => Some(row.clone()),
                None => read_slot_opt(conn, slot_id)?,
            },
            None => None,
        };
        let view = view_from_rows(conn, &registry, &content, body, slot.as_ref(), None, None)?;
        match kind.as_str() {
            "voucher.create" => created.push(view.clone()),
            "voucher.retire" => retired.push(view.clone()),
            "voucher.reverse" => reversals.push(view.clone()),
            _ => {}
        }
        entries.push(view);
    }
    Ok(JournalChangeResult {
        changeset_seq: seq,
        changeset_hash: String::new(),
        request_id: request_id.to_string(),
        replayed,
        entries,
        created,
        retired,
        reversals,
    })
}

pub(crate) fn read_sealed_voucher(
    store: &SqliteFiscalStore,
    id: &str,
) -> Result<Option<crate::SealedVoucher>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    let Some(registry) = read_registry_opt(&guard, id)? else {
        return Ok(None);
    };
    let content = read_content_opt(&guard, registry.content_seq)?.ok_or_else(|| {
        LedgerError::Store(format!(
            "voucher {id} points at missing content {}",
            registry.content_seq
        ))
    })?;
    let number = match &registry.slot_id {
        Some(slot_id) => read_slot_opt(&guard, slot_id)?
            .and_then(|slot| slot.number)
            .unwrap_or(0),
        None => 0,
    };
    let document_id = registry.document_id.clone();
    let entry_state = registry.state.clone();
    let current_numbers: Vec<u64> = {
        let mut stmt = guard.prepare(
            "SELECT s.number FROM voucher_registry r
             JOIN voucher_slot s ON s.slot_id = r.slot_id
             WHERE r.document_id = ?1 AND r.state = 'live' AND s.number IS NOT NULL
             ORDER BY s.number",
        )?;
        let rows = stmt
            .query_map(params![document_id], |r| r.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(|n| n as u64).collect()
    };
    Ok(Some(crate::SealedVoucher {
        number,
        voucher_id: Some(registry.id.clone()),
        voucher_version: Some(registry.version),
        hash: content.hash.to_hex(),
        prev_hash: content.prev_hash.to_hex(),
        chart_version: content.chart_version,
        policy_set: content.policy_set,
        software_version: content.software_version,
        source_fingerprint: content.source_fingerprint,
        natural_key: content.natural_key,
        actor: content.actor,
        sealed_at: content.sealed_at,
        replayed: false,
        entry_state: Some(entry_state),
        current_numbers: Some(current_numbers),
    }))
}

/// One voucher by full ID, including void and reversal history. `None` when unknown.
pub(crate) fn read_voucher_by_id(
    store: &SqliteFiscalStore,
    id: &VoucherId,
) -> Result<Option<JournalVoucherView>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    view_by_id_current(&guard, id.as_str())
}

/// All live entries (or every entry including void and reversals), in creation order.
pub(crate) fn list_vouchers(
    store: &SqliteFiscalStore,
    live_only: bool,
) -> Result<Vec<JournalVoucherView>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    let sql = if live_only {
        "SELECT id, state, version, content_seq, document_id, slot_id,
                created_cs, created_idx, last_cs, origin_cs, producer
         FROM voucher_registry WHERE state = 'live' ORDER BY created_cs, created_idx, id"
    } else {
        "SELECT id, state, version, content_seq, document_id, slot_id,
                created_cs, created_idx, last_cs, origin_cs, producer
         FROM voucher_registry ORDER BY created_cs, created_idx, id"
    };
    let mut stmt = guard.prepare(sql)?;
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
    let mut out = Vec::with_capacity(registries.len());
    for registry in registries {
        let content = read_content_opt(&guard, registry.content_seq)?.ok_or_else(|| {
            LedgerError::Store(format!(
                "registry {} points at missing content {}",
                registry.id, registry.content_seq
            ))
        })?;
        let body = read_entry_body(&content)?;
        let slot = match &registry.slot_id {
            Some(slot_id) => read_slot_opt(&guard, slot_id)?,
            None => None,
        };
        let (reason, time) = retirement_reason_time(&guard, &registry.id)?;
        out.push(view_from_rows(
            &guard,
            &registry,
            &content,
            body,
            slot.as_ref(),
            reason,
            time,
        )?);
    }
    Ok(out)
}

/// Full history of one entry: state changes and appends in changeset order.
pub(crate) fn voucher_history(
    store: &SqliteFiscalStore,
    id: &VoucherId,
) -> Result<Vec<JournalVoucherEvent>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    if read_registry_opt(&guard, id.as_str())?.is_none() {
        return Err(LedgerError::VoucherNotFound(format!(
            "no voucher exists with id {id}"
        )));
    }
    let mut stmt = guard.prepare(
        "SELECT o.cs, c.hash, o.idx, o.kind, o.payload, c.header
         FROM changeset_op o JOIN changeset c ON c.seq = o.cs
         WHERE o.id = ?1 ORDER BY o.cs ASC, o.idx ASC",
    )?;
    let rows = stmt
        .query_map(params![id.as_str()], |r| {
            Ok((
                r.get::<_, i64>(0)? as u64,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, i64>(2)? as u64,
                r.get::<_, String>(3)?,
                r.get::<_, Vec<u8>>(4)?,
                r.get::<_, Vec<u8>>(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for (cs, cs_hash, idx, kind, payload, header) in rows {
        let value: Value = serde_json::from_slice(&payload)
            .map_err(|error| LedgerError::Store(format!("op payload is not JSON: {error}")))?;
        let head: Value = serde_json::from_slice(&header)
            .map_err(|error| LedgerError::Store(format!("header is not JSON: {error}")))?;
        let after = value.get("after").cloned().unwrap_or_else(|| json!({}));
        let content_hash = value
            .get("hash")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                after
                    .get("content_hash")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
        let content_seq = value
            .get("content_seq")
            .and_then(Value::as_u64)
            .or_else(|| after.get("content_seq").and_then(Value::as_u64));
        let content_hash = match content_hash {
            Some(hash) => Some(hash),
            None => match content_seq {
                Some(seq) => guard
                    .query_row(
                        "SELECT hash FROM voucher_content WHERE seq = ?1",
                        params![seq as i64],
                        |r| r.get::<_, Vec<u8>>(0),
                    )
                    .optional()?
                    .map(|blob| hash_from_blob(&blob).map(|h| h.to_hex()))
                    .transpose()?,
                None => None,
            },
        };
        out.push(JournalVoucherEvent {
            changeset_seq: cs,
            changeset_hash: hash_from_blob(&cs_hash)?.to_hex(),
            op_index: idx,
            kind,
            version: after.get("version").and_then(Value::as_u64).unwrap_or(0),
            state: after
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            content_seq,
            content_hash,
            actor_kind: head
                .get("actor_kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            actor_id: head
                .get("actor_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            principal: head
                .get("principal")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            reason: head
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            time: head
                .get("time")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        });
    }
    Ok(out)
}

pub(crate) fn read_document(
    store: &SqliteFiscalStore,
    document_id: &DocumentId,
) -> Result<Option<JournalDocumentView>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    read_document_in_conn(&guard, document_id)
}

fn read_document_in_conn(
    conn: &Connection,
    document_id: &DocumentId,
) -> Result<Option<JournalDocumentView>, LedgerError> {
    let exists: bool = conn
        .query_row(
            "SELECT 1 FROM voucher_registry WHERE document_id = ?1 LIMIT 1",
            params![document_id.as_str()],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if !exists {
        return Ok(None);
    }
    let mut stmt = conn.prepare(
        "SELECT id, state, version, content_seq, document_id, slot_id,
                created_cs, created_idx, last_cs, origin_cs, producer
         FROM voucher_registry WHERE document_id = ?1 ORDER BY created_cs, created_idx, id",
    )?;
    let registries = stmt
        .query_map(params![document_id.as_str()], |r| {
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
    let mut all_entries = Vec::new();
    let mut live_entries = Vec::new();
    for registry in registries {
        let content = read_content_opt(conn, registry.content_seq)?.ok_or_else(|| {
            LedgerError::Store(format!(
                "registry {} points at missing content {}",
                registry.id, registry.content_seq
            ))
        })?;
        let body = read_entry_body(&content)?;
        let slot = match &registry.slot_id {
            Some(slot_id) => read_slot_opt(conn, slot_id)?,
            None => None,
        };
        let (reason, time) = retirement_reason_time(conn, &registry.id)?;
        let view = view_from_rows(conn, &registry, &content, body, slot.as_ref(), reason, time)?;
        if view.state == "live" {
            live_entries.push(view.clone());
        }
        all_entries.push(view);
    }
    let evidence = read_evidence_for_document(conn, document_id.as_str())?
        .into_iter()
        .map(|row| JournalEvidenceView {
            entry_id: row.entry_id,
            evidence_hash: row.evidence_hash,
            reference: row.reference,
            origin_changeset: row.origin_cs,
        })
        .collect();
    Ok(Some(JournalDocumentView {
        document_id: document_id.as_str().to_string(),
        live_entries,
        all_entries,
        evidence,
    }))
}

pub(crate) fn read_slot_view(
    store: &SqliteFiscalStore,
    slot_id: &SlotId,
) -> Result<Option<JournalSlotView>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    Ok(read_slot_opt(&guard, slot_id.as_str())?.map(|row| row.view()))
}

/// Append a rejection through the journal store and keep the checkpoint in
/// step, so a refusal from a shared Ledger path cannot poison verification.
pub(crate) fn append_rejection_with_checkpoint(
    store: &SqliteFiscalStore,
    rej: &RejectionRecord,
) -> Result<(), LedgerError> {
    let store_path = store.require_journal_path()?;
    let _file_lock = JournalLock::acquire(&store_path)?;
    let mut guard = store.conn.lock().unwrap();
    recover_checkpoint(&guard, &store_path)?;
    let tx = guard.transaction_with_behavior(TransactionBehavior::Immediate)?;
    insert_rejection(&tx, rej)?;
    let pending = pending_checkpoint_from_conn(&tx)?;
    publish_checkpoint(&tx, &store_path, &pending)?;
    tx.commit()?;
    promote_checkpoint(&store_path)?;
    Ok(())
}

/// Load the live state in the legacy `FiscalSnapshot` shape for existing
/// reports. The ordinal in `StoredVoucher.number` is an ephemeral presentation
/// bridge only, never stored or returned as a final number.
pub(crate) fn load_mapped_snapshot(conn: &Connection) -> Result<FiscalSnapshot, LedgerError> {
    let mut vouchers = Vec::new();
    let external_keys_by_doc: BTreeMap<String, Vec<String>> = {
        let mut stmt = conn.prepare(
            "SELECT i.natural_key, r.document_id
             FROM idempotency i JOIN voucher_registry r ON r.id = i.id
             ORDER BY i.natural_key",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (key, document_id) in rows {
            out.entry(document_id).or_default().push(key);
        }
        out
    };
    {
        // A journal home's projected legacy voucher number is the live slot's
        // real assigned number, never a synthetic creation rank. The
        // legacy body adapter only feeds the existing pure domain calculations
        // until R6 moves consumer formats to IDs and snapshots.
        let mut stmt = conn.prepare(
            "SELECT r.id, r.state, r.version, r.content_seq, r.document_id, r.slot_id,
                    r.created_cs, r.created_idx, r.last_cs, r.origin_cs, r.producer,
                    s.number
             FROM voucher_registry r
             JOIN voucher_slot s ON s.slot_id = r.slot_id
             WHERE r.state = 'live'
             ORDER BY s.number, r.created_cs, r.created_idx, r.id",
        )?;
        let registries = stmt
            .query_map([], |r| {
                Ok((
                    RegistryRow {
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
                    },
                    r.get::<_, i64>(11)? as u64,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (registry, ordinal) in registries.into_iter() {
            let content = read_content_opt(conn, registry.content_seq)?.ok_or_else(|| {
                LedgerError::Store(format!(
                    "registry {} points at missing content {}",
                    registry.id, registry.content_seq
                ))
            })?;
            // A live registry entry is always an ordinary entry; reversals are terminal.
            let _ = read_v2_body(&content)?;
            let external_key = external_keys_by_doc
                .get(&registry.document_id)
                .and_then(|keys| keys.first())
                .cloned()
                .unwrap_or_else(|| content.natural_key.clone());
            let provenance = StoredProvenance {
                actor: content.actor.clone(),
                natural_key: external_key,
                request_hash: content.request_hash.clone(),
                source_fingerprint: content.source_fingerprint.clone(),
                policy_set: content.policy_set.clone(),
                software_version: content.software_version.clone(),
                chart_version: content.chart_version.clone(),
                sealed_at: content.sealed_at.clone(),
                sent_hash: content.sent_hash.clone(),
            };
            vouchers.push(StoredVoucher {
                number: ordinal,
                prev_hash: content.prev_hash,
                hash: content.hash,
                canonical: content.canonical_bytes.clone(),
                chart_version: content.chart_version.clone(),
                sealed_at: content.sealed_at.clone(),
                provenance,
            });
        }
    }
    let (content_seq, content_hash) = content_chain_head(conn)?;
    let (cs_seq, cs_hash) = changeset_head(conn)?;
    let rejections = read_rejections(conn)?;
    let periods = read_periods(conn)?;
    let period_transitions = read_period_transitions(conn)?;
    let fiscal_years = read_fiscal_years(conn)?;
    let fiscal_year_transitions = read_fiscal_year_transitions(conn)?;
    let attributions = read_attributions(conn)?;
    let calendar = load_calendar(conn)?;
    let _ = (cs_seq, cs_hash);
    Ok(FiscalSnapshot {
        vouchers,
        calendar,
        head_number: content_seq,
        head_hash: content_hash,
        rejections,
        periods,
        period_transitions,
        fiscal_years,
        fiscal_year_transitions,
        attributions,
    })
}

fn read_rejections(conn: &Connection) -> Result<Vec<StoredRejection>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT seq, prev_reject_hash, reason_code, request_hash, actor, target, note, ts, hash
         FROM rejections ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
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
        let (seq, prev, reason_code, request_hash, actor, target, note, ts, hash) = row?;
        out.push(StoredRejection {
            seq,
            prev_reject_hash: hash_from_blob(&prev)?,
            reason_code,
            request_hash,
            actor,
            target,
            note,
            ts,
            hash: hash_from_blob(&hash)?,
        });
    }
    Ok(out)
}

fn read_periods(conn: &Connection) -> Result<Vec<PeriodRow>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT period_id, state, owning_run_id, vat_filed, head_seq, head_hash
         FROM period ORDER BY period_id ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, Vec<u8>>(5)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (period_id, state, owner, filed, seq, head) = row?;
        let state = PeriodState::parse(&state)
            .ok_or_else(|| LedgerError::Store(format!("unknown period state {state:?}")))?;
        out.push(PeriodRow {
            period_id,
            state,
            owning_run_id: owner,
            vat_filed: filed != 0,
            head_seq: seq as u64,
            head_hash: hash_from_blob(&head)?,
        });
    }
    Ok(out)
}

fn read_period_transitions(conn: &Connection) -> Result<Vec<StoredPeriodTransition>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT period_id, period_seq, prev_hash, from_state, to_state,
                owning_run_id, sent_hash, receipt_unique_identifier,
                receipt_accepted_timestamp, manual_channel, manual_evidence_ref,
                remote_status_evidence_ref, actor, ts, hash
         FROM period_transition ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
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
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (
            period_id,
            period_seq,
            prev,
            from_state,
            to_state,
            owner,
            sent_hash,
            receipt_unique_identifier,
            receipt_accepted_timestamp,
            manual_channel,
            manual_evidence_ref,
            remote_status_evidence_ref,
            actor,
            ts,
            hash,
        ) = row?;
        out.push(StoredPeriodTransition {
            period_id,
            period_seq: period_seq as u64,
            prev_hash: hash_from_blob(&prev)?,
            from_state,
            to_state,
            owning_run_id: owner,
            sent_hash,
            receipt_unique_identifier,
            receipt_accepted_timestamp,
            manual_channel,
            manual_evidence_ref,
            remote_status_evidence_ref,
            actor,
            ts,
            hash: hash_from_blob(&hash)?,
        });
    }
    Ok(out)
}

fn read_fiscal_years(conn: &Connection) -> Result<Vec<FiscalYearRow>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT year, state, statements_hash, owning_run_id, head_seq, head_hash
         FROM fiscal_year ORDER BY year ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, Vec<u8>>(5)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (year, state, statements_hash, owner, seq, head) = row?;
        let state = FiscalYearState::parse(&state)
            .ok_or_else(|| LedgerError::Store(format!("unknown fiscal-year state {state:?}")))?;
        out.push(FiscalYearRow {
            year: year as i32,
            state,
            statements_hash,
            owning_run_id: owner,
            head_seq: seq as u64,
            head_hash: hash_from_blob(&head)?,
        });
    }
    Ok(out)
}

fn read_fiscal_year_transitions(
    conn: &Connection,
) -> Result<Vec<StoredFiscalYearTransition>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT year, year_seq, prev_hash, from_state, to_state, statements_hash,
                owning_run_id, actor, ts, hash
         FROM fiscal_year_transition ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, Vec<u8>>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, Option<String>>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, Vec<u8>>(9)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (year, year_seq, prev, from_state, to_state, sh, owner, actor, ts, hash) = row?;
        out.push(StoredFiscalYearTransition {
            year: year as i32,
            year_seq: year_seq as u64,
            prev_hash: hash_from_blob(&prev)?,
            from_state,
            to_state,
            statements_hash: sh,
            owning_run_id: owner,
            actor,
            ts,
            hash: hash_from_blob(&hash)?,
        });
    }
    Ok(out)
}

fn read_attributions(conn: &Connection) -> Result<Vec<StoredAttribution>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT seq, voucher_number, effective_year, prev_hash, owning_run_id, actor, ts, hash
         FROM adjustment_attribution ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, Vec<u8>>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, Vec<u8>>(7)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (seq, voucher_number, effective_year, prev, run_id, actor, ts, hash) = row?;
        out.push(StoredAttribution {
            seq,
            voucher_number: voucher_number as u64,
            effective_year: effective_year as i32,
            prev_hash: hash_from_blob(&prev)?,
            run_id,
            actor,
            ts,
            hash: hash_from_blob(&hash)?,
        });
    }
    let base_seq = out.iter().map(|a| a.seq).max().unwrap_or(0);
    let mut stmt = conn.prepare(
        "SELECT number, effective_year, run_id, actor, ts FROM journal_attribution ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)? as u64,
            r.get::<_, i64>(1)? as i32,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    for (index, row) in rows.enumerate() {
        let (voucher_number, effective_year, run_id, actor, ts) = row?;
        out.push(StoredAttribution {
            seq: base_seq + index as i64 + 1,
            voucher_number,
            effective_year,
            prev_hash: Hash::zero(),
            run_id,
            actor,
            ts,
            hash: Hash::zero(),
        });
    }
    Ok(out)
}

/// Project a live V2 body into the legacy in-memory `VoucherBody` shape used
/// by reports until R6 replaces the consumer projections.
pub(crate) fn project_live_bodies(
    snapshot: &FiscalSnapshot,
) -> Result<Vec<VoucherBody>, LedgerError> {
    let mut out = Vec::with_capacity(snapshot.vouchers.len());
    for stored in &snapshot.vouchers {
        let body = read_v2_body_from_stored(stored)?;
        let draft = body.draft();
        let stripped = if draft.corrects().is_some() {
            let mut value = serde_json::to_value(&draft)
                .map_err(|error| LedgerError::Store(error.to_string()))?;
            if let Some(obj) = value.as_object_mut() {
                obj.remove("corrects");
            }
            serde_json::from_value::<VoucherDraft>(value)
                .map_err(|error| LedgerError::Store(error.to_string()))?
        } else {
            draft
        };
        out.push(VoucherBody::from_draft(
            &stripped,
            stored.number,
            stored.chart_version.clone(),
        )?);
    }
    Ok(out)
}

fn read_v2_body_from_stored(stored: &StoredVoucher) -> Result<VoucherBodyV2, LedgerError> {
    let value: Value = serde_json::from_slice(&stored.canonical)
        .map_err(|error| LedgerError::Store(format!("V2 canonical bytes are not JSON: {error}")))?;
    let id = value
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| LedgerError::Store("V2 body lacks id".into()))?;
    let owner = VoucherId::parse(id)?;
    Ok(aggountant_wire::verify_voucher_body_v2(
        &stored.canonical,
        &owner,
        &stored.prev_hash,
        &stored.hash,
    )?)
}

impl SqliteFiscalStore {
    pub(crate) fn journal_store_path(&self) -> Option<PathBuf> {
        let cp = self.checkpoint_path.as_ref()?;
        let text = cp.to_string_lossy();
        text.strip_suffix(".journal-checkpoint").map(PathBuf::from)
    }

    pub(crate) fn require_journal_path(&self) -> Result<PathBuf, LedgerError> {
        self.journal_store_path().ok_or_else(|| {
            LedgerError::JournalNotEnabled(
                "this home uses the legacy fiscal store; the editable-voucher journal is gated off"
                    .into(),
            )
        })
    }
}

/// One verified read of the journal store: independent verifier and mapped live
/// snapshot from the same SQLite read transaction.
pub(crate) fn verified_mapped_snapshot(
    store: &SqliteFiscalStore,
) -> Result<
    (
        FiscalSnapshot,
        crate::store::journal_verifier::JournalVerifyReport,
    ),
    LedgerError,
> {
    let path = store.require_journal_path()?;
    let _file_lock = JournalLock::acquire(&path)?;
    let mut guard = store.conn.lock().unwrap();
    recover_checkpoint(&guard, &path)?;
    let tx = guard.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let report = crate::store::journal_verifier::verify_journal(&tx, Some(&path))?;
    let snapshot = load_mapped_snapshot(&tx)?;
    Ok((snapshot, report))
}

/// Verify the journal store on one read transaction (with checkpoint recovery).
pub(crate) fn verify_journal_store(
    store: &SqliteFiscalStore,
) -> Result<crate::store::journal_verifier::JournalVerifyReport, LedgerError> {
    let path = store.require_journal_path()?;
    let _file_lock = JournalLock::acquire(&path)?;
    let mut guard = store.conn.lock().unwrap();
    recover_checkpoint(&guard, &path)?;
    let tx = guard.transaction_with_behavior(TransactionBehavior::Deferred)?;
    crate::store::journal_verifier::verify_journal(&tx, Some(&path))
}

pub(crate) fn collect_signed_effects(
    store: &SqliteFiscalStore,
    role_table: &aggountant_domain::VatAccountRoleTable,
    live_only: bool,
) -> Result<aggountant_domain::SignedEffectStream, LedgerError> {
    let path = store.require_journal_path()?;
    let _file_lock = JournalLock::acquire(&path)?;
    let mut guard = store.conn.lock().unwrap();
    recover_checkpoint(&guard, &path)?;
    let tx = guard.transaction_with_behavior(TransactionBehavior::Deferred)?;
    // Read and verify the whole journal image in the same SQLite transaction so
    // the returned effects cannot be based on unverified registry state.
    crate::store::journal_verifier::verify_journal(&tx, Some(&path))?;
    let guard = tx;
    let sql = if live_only {
        "SELECT id, state, version, content_seq, document_id, slot_id,
                created_cs, created_idx, last_cs, origin_cs, producer
         FROM voucher_registry WHERE state = 'live' ORDER BY created_cs, created_idx, id"
    } else {
        "SELECT id, state, version, content_seq, document_id, slot_id,
                created_cs, created_idx, last_cs, origin_cs, producer
         FROM voucher_registry ORDER BY created_cs, created_idx, id"
    };
    let mut stmt = guard.prepare(sql)?;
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
    struct OwnedEntry {
        id: VoucherId,
        target_id: Option<VoucherId>,
        target_body: Option<VoucherBodyV2>,
        body: VoucherEntryBody,
    }
    let mut owned = Vec::new();
    for registry in registries {
        let content = read_content_opt(&guard, registry.content_seq)?.ok_or_else(|| {
            LedgerError::Store(format!(
                "registry {} points at missing content {}",
                registry.id, registry.content_seq
            ))
        })?;
        let body = read_entry_body(&content)?;
        let id = VoucherId::parse(&registry.id)?;
        match &body {
            VoucherEntryBody::Ordinary(_) => owned.push(OwnedEntry {
                id,
                target_id: None,
                target_body: None,
                body,
            }),
            VoucherEntryBody::Reversal(reversal) => {
                let target_id = reversal.target().id().clone();
                let target_registry =
                    read_registry_opt(&guard, target_id.as_str())?.ok_or_else(|| {
                        LedgerError::VoucherReadCorrupt(format!(
                            "reversal {id} names missing target {target_id}"
                        ))
                    })?;
                if target_registry.slot_id.is_none() {
                    return Err(LedgerError::VoucherReadCorrupt(format!(
                        "reversal {id} targets non-ordinary entry {target_id}"
                    )));
                }
                let target_content = read_content_opt(&guard, target_registry.content_seq)?
                    .ok_or_else(|| {
                        LedgerError::Store(format!(
                            "reversal target {target_id} points at missing content"
                        ))
                    })?;
                if target_content.hash != reversal.target().content_hash()
                    || reversal.target().version() > target_registry.version
                    || reversal.target_seq() != target_registry.content_seq
                {
                    return Err(LedgerError::VoucherReadCorrupt(format!(
                        "reversal {id} target snapshot does not match historical target {target_id}"
                    )));
                }
                let target_body = match read_entry_body(&target_content)? {
                    VoucherEntryBody::Ordinary(body) => body,
                    VoucherEntryBody::Reversal(_) => {
                        return Err(LedgerError::VoucherReadCorrupt(format!(
                            "reversal {id} targets another reversal {target_id}"
                        )))
                    }
                };
                owned.push(OwnedEntry {
                    id,
                    target_id: Some(target_id),
                    target_body: Some(target_body),
                    body,
                });
            }
        }
    }
    let mut inputs = Vec::new();
    for entry in &owned {
        match (&entry.body, &entry.target_id) {
            (VoucherEntryBody::Ordinary(body), None) => {
                inputs.push(aggountant_domain::SignedEntryInput::Ordinary {
                    id: &entry.id,
                    fields: body.fields(),
                });
            }
            (VoucherEntryBody::Reversal(_), Some(target_id)) => {
                let target_body = entry.target_body.as_ref().ok_or_else(|| {
                    LedgerError::VoucherReadCorrupt("reversal target body vanished".into())
                })?;
                inputs.push(aggountant_domain::SignedEntryInput::Reversal {
                    id: &entry.id,
                    target_id,
                    target_fields: target_body.fields(),
                });
            }
            _ => {}
        }
    }
    Ok(aggountant_domain::derive_signed_effects(
        &inputs, role_table,
    )?)
}

#[cfg(test)]
mod crash_and_checkpoint_tests {
    use super::*;
    use crate::{CreateVoucherRequest, EditVoucherRequest, EditableVouchersGate, Ledger};
    use aggountant_domain::PolicySet;
    use aggountant_model::{AccountId, Currency, Date, Money, PeriodId, Posting, Side};

    fn eur() -> Currency {
        Currency::new("EUR").unwrap()
    }
    fn draft(amount: &str) -> VoucherDraft {
        let d = Date::parse("2026-01-15").unwrap();
        VoucherDraft::new(
            d,
            d,
            "Synthetic".into(),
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
            None,
        )
        .unwrap()
    }
    fn meta(id: &str, reason: &str) -> VoucherChangeMeta {
        VoucherChangeMeta {
            request_id: id.into(),
            actor: VoucherChangeActor {
                kind: "agent".into(),
                id: "tester".into(),
            },
            principal: "Esimerkki Oy".into(),
            reason: reason.into(),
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
    fn create(ledger: &Ledger, rid: &str, key: &str, amount: &str) -> VoucherId {
        let result = ledger
            .create_voucher(&CreateVoucherRequest {
                change: meta(rid, "create"),
                draft: draft(amount),
                natural_keys: vec![key.into()],
                producer: "voucher".into(),
                policy_set: PolicySet::default(),
                source_fingerprint: None,
            })
            .unwrap();
        VoucherId::parse(&result.created[0].id).unwrap()
    }

    #[test]
    fn crash_at_every_accepted_write_boundary_is_all_or_nothing() {
        for point in 1..=4u8 {
            let home = tempfile::tempdir().unwrap();
            let ledger = init(home.path());
            let id = create(&ledger, "c1", "k1", "10.00");
            let before = ledger.verify_journal().unwrap();
            set_crash_point(point);
            let outcome = ledger.edit_voucher(&EditVoucherRequest {
                change: meta("c2", "edit"),
                snapshot: snapshot(&ledger, &id),
                draft: draft("20.00"),
                policy_set: PolicySet::default(),
            });
            set_crash_point(0);
            let reopened =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            let after = reopened.verify_journal().unwrap();
            assert!(after.ok, "point {point}");
            if point <= 2 {
                assert!(outcome.is_err(), "point {point} must fail before commit");
                assert_eq!(after.changeset_seq, before.changeset_seq, "point {point}");
                assert_eq!(
                    reopened.journal_voucher(&id).unwrap().unwrap().state,
                    "live"
                );
                assert_eq!(reopened.list_journal_history().unwrap().len(), 1);
            } else {
                // Committed before the injected crash; recovery promotes the
                // checkpoint and the whole edit (retire, reversal, replacement)
                // is present.
                assert!(after.changeset_seq > before.changeset_seq, "point {point}");
                assert_eq!(
                    reopened.journal_voucher(&id).unwrap().unwrap().state,
                    "void",
                    "point {point}"
                );
                assert_eq!(reopened.list_journal_live().unwrap().len(), 1);
                assert_eq!(
                    reopened
                        .list_journal_history()
                        .unwrap()
                        .iter()
                        .filter(|v| v.state == "reversal")
                        .count(),
                    1
                );
            }
        }
    }

    #[test]
    fn crash_at_every_refusal_boundary_changes_only_the_rejection_log() {
        for point in 11..=14u8 {
            let home = tempfile::tempdir().unwrap();
            let ledger = init(home.path());
            let _ = create(&ledger, "c1", "k1", "10.00");
            let before = ledger.verify_journal().unwrap();
            set_crash_point(point);
            let err = ledger
                .create_voucher(&CreateVoucherRequest {
                    change: meta("c1", "different intent"),
                    draft: draft("20.00"),
                    natural_keys: vec!["k2".into()],
                    producer: "voucher".into(),
                    policy_set: PolicySet::default(),
                    source_fingerprint: None,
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
                if point <= 12 {
                    before.rejection_seq
                } else {
                    before.rejection_seq + 1
                },
                "point {point}"
            );
            assert_eq!(reopened.list_journal_live().unwrap().len(), 1);
        }
    }

    #[test]
    fn close_crash_leaves_either_open_without_locks_or_closed_with_all_locks() {
        let period = PeriodId::parse("2026-01").unwrap();
        for point in 1..=4u8 {
            let home = tempfile::tempdir().unwrap();
            let ledger = init(home.path());
            let id = create(&ledger, "c1", "k1", "10.00");
            let auth = ledger.begin_close(&period, "run-1", "closer").unwrap();
            let approval = ledger.period_close_approval(&period).unwrap();
            set_crash_point(point);
            let outcome = ledger.seal_period_with_approval(
                &period,
                &auth,
                &approval,
                &meta("close-1", "close"),
            );
            set_crash_point(0);
            let reopened =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            assert!(reopened.verify_journal().unwrap().ok, "point {point}");
            let view = reopened.journal_voucher(&id).unwrap().unwrap();
            if point <= 2 {
                assert!(outcome.is_err(), "point {point}");
                assert_eq!(
                    reopened.period_view(&period).unwrap().state,
                    crate::PeriodState::Closing,
                    "point {point}"
                );
                assert_eq!(view.number, Some(1));
            } else {
                assert_eq!(
                    reopened.period_view(&period).unwrap().state,
                    crate::PeriodState::Sealed,
                    "point {point}"
                );
                assert_eq!(view.number, Some(1));
            }
        }
    }

    #[test]
    fn a_pending_checkpoint_ahead_of_an_uncommitted_store_is_discarded() {
        let home = tempfile::tempdir().unwrap();
        let ledger = init(home.path());
        let _ = create(&ledger, "c1", "k1", "10.00");
        let before = ledger.verify_journal().unwrap();
        let mut pending_os = checkpoint_path(&home.path().join("fiscal.sqlite")).into_os_string();
        pending_os.push(".pending");
        let pending = PathBuf::from(pending_os);
        let mut cp: Checkpoint = serde_json::from_slice(
            &fs::read(checkpoint_path(&home.path().join("fiscal.sqlite"))).unwrap(),
        )
        .unwrap();
        cp.changeset_seq += 1;
        cp.changeset_head = Hash::from_bytes([9; 32]).to_hex();
        write_checkpoint_atomic(&pending, &cp).unwrap();
        let reopened = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        let after = reopened.verify_journal().unwrap();
        assert!(after.ok);
        assert_eq!(after.changeset_seq, before.changeset_seq);
        assert!(!pending.exists());
    }

    #[test]
    fn truncated_changeset_log_is_refused_against_the_checkpoint() {
        let home = tempfile::tempdir().unwrap();
        let ledger = init(home.path());
        let _ = create(&ledger, "c1", "k1", "10.00");
        let _ = create(&ledger, "c2", "k2", "20.00");
        let db = home.path().join("fiscal.sqlite");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys=OFF;
             DROP TRIGGER changeset_no_delete;
             DROP TRIGGER changeset_op_no_delete;
             DELETE FROM changeset_op WHERE cs = 2;
             DELETE FROM changeset WHERE seq = 2;",
        )
        .unwrap();
        drop(conn);
        let opened = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled);
        match opened {
            Err(error) => assert_eq!(error.error_code(), "HASH_CHAIN_BROKEN"),
            Ok(ledger) => {
                let err = ledger.verify_journal().unwrap_err();
                assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN");
            }
        }
    }
}
