//! Editable-voucher journal store (slice R2).
//!
//! Lives beside `sqlite_fiscal.rs` and owns the gated v10 schema: content
//! versions, registry, changeset log, idempotency aliases and correction links,
//! plus the atomic writer and checkpoint publication. The independent verifier
//! lives in `journal_verifier.rs` and replays this schema with its own code.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use aggountant_domain::PolicySet;
use aggountant_model::{
    Hash, Instant, VoucherBody, VoucherBodyV2, VoucherDraft, VoucherId, VoucherSnapshot,
};

use crate::error::LedgerError;
use crate::period::{ClosingAuthority, FiscalYearState, PeriodState};
use crate::store::sqlite_fiscal::{
    hash_from_blob, insert_rejection, load_calendar, posting_gate_refusal, SqliteFiscalStore,
    StoreFlavor,
};
use crate::store::{
    FiscalSnapshot, FiscalYearRow, PeriodGate, PeriodRow, RejectionRecord, StoredAttribution,
    StoredFiscalYearTransition, StoredPeriodTransition, StoredProvenance, StoredRejection,
    StoredVoucher,
};

/// `PRAGMA user_version` of the gated editable-voucher store.
pub(crate) const SCHEMA_VERSION: i32 = 10;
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
    final_no INTEGER UNIQUE CHECK(final_no IS NULL OR final_no >= 1),
    state TEXT NOT NULL CHECK(state IN ('live','void')),
    version INTEGER NOT NULL CHECK(version >= 1),
    content_seq INTEGER NOT NULL,
    created_cs INTEGER NOT NULL,
    created_idx INTEGER NOT NULL,
    last_cs INTEGER NOT NULL,
    origin_cs INTEGER NOT NULL,
    producer TEXT NOT NULL,
    UNIQUE(content_seq, id),
    FOREIGN KEY(content_seq, id) REFERENCES voucher_content(seq, id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(created_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(last_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(origin_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX IF NOT EXISTS voucher_registry_max_final_no ON voucher_registry(final_no);
CREATE INDEX IF NOT EXISTS voucher_registry_state ON voucher_registry(state);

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
  OR NEW.created_cs IS NOT OLD.created_cs
  OR NEW.created_idx IS NOT OLD.created_idx
  OR NEW.producer IS NOT OLD.producer
  OR (OLD.final_no IS NOT NULL AND NEW.final_no IS NOT OLD.final_no)
BEGIN SELECT RAISE(ABORT, 'voucher_registry immutable columns cannot change'); END;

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
pub struct ReviseVoucherRequest {
    pub change: VoucherChangeMeta,
    pub id: VoucherId,
    pub base_version: u64,
    pub draft: VoucherDraft,
    pub policy_set: PolicySet,
}

#[derive(Debug, Clone)]
pub struct VoidVoucherRequest {
    pub change: VoucherChangeMeta,
    pub id: VoucherId,
    pub base_version: u64,
}

#[derive(Debug, Clone)]
pub struct RestoreVoucherRequest {
    pub change: VoucherChangeMeta,
    pub id: VoucherId,
    pub base_version: u64,
}

/// The recorded result of one changeset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalChangeResult {
    pub changeset_seq: u64,
    pub changeset_hash: String,
    pub request_id: String,
    pub replayed: bool,
    pub vouchers: Vec<JournalVoucherView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalCorrectionTarget {
    pub id: String,
    pub version: u64,
    pub content_hash: String,
}

/// Current view of one voucher, live or void. No provisional number is ever
/// exposed here; `final_number` is null until R3 assigns it at period close.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalVoucherView {
    pub id: String,
    pub version: u64,
    pub state: String,
    pub final_number: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<crate::store::voucher_numbering::VoucherNumberPreview>,
    pub content_seq: u64,
    pub content_hash: String,
    pub producer: String,
    pub created_changeset: u64,
    pub created_index: u64,
    pub last_changeset: u64,
    pub origin_changeset: u64,
    pub body: VoucherBodyV2,
    pub corrects: Option<JournalCorrectionTarget>,
}

/// One recorded journal operation affecting a voucher, in changeset order.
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
            "journal checkpoint does not match the store after recovery".into(),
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
    },
    Revise {
        change: &'a VoucherChangeMeta,
        id: &'a VoucherId,
        base_version: u64,
        draft: &'a VoucherDraft,
        policy_set: &'a PolicySet,
        chart_version: &'a str,
        closing_authority: Option<&'a ClosingAuthority>,
    },
    Void {
        change: &'a VoucherChangeMeta,
        id: &'a VoucherId,
        base_version: u64,
    },
    Restore {
        change: &'a VoucherChangeMeta,
        id: &'a VoucherId,
        base_version: u64,
    },
}

impl JournalInternalChange<'_> {
    fn change(&self) -> &VoucherChangeMeta {
        match self {
            JournalInternalChange::Create { change, .. }
            | JournalInternalChange::Revise { change, .. }
            | JournalInternalChange::Void { change, .. }
            | JournalInternalChange::Restore { change, .. } => change,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            JournalInternalChange::Create { .. } => "voucher.create",
            JournalInternalChange::Revise { .. } => "voucher.revise",
            JournalInternalChange::Void { .. } => "voucher.void",
            JournalInternalChange::Restore { .. } => "voucher.restore",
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
        Ok(match self {
            JournalInternalChange::Create {
                draft,
                natural_keys,
                producer,
                policy_set,
                source_fingerprint,
                closing_authority,
                ..
            } => {
                let mut value = base("voucher.create");
                let obj = value.as_object_mut().expect("object");
                obj.insert("natural_keys".into(), json!(natural_keys));
                obj.insert("producer".into(), json!(producer));
                obj.insert("policy_set".into(), json!(policy_set.id));
                obj.insert("source_fingerprint".into(), json!(source_fingerprint));
                obj.insert(
                    "closing_authority".into(),
                    match closing_authority {
                        Some(authority) => json!({
                            "run_id": authority.run_id(),
                            "period": authority.period().to_string(),
                        }),
                        None => Value::Null,
                    },
                );
                obj.insert(
                    "draft".into(),
                    serde_json::to_value(draft)
                        .map_err(|error| LedgerError::Store(error.to_string()))?,
                );
                value
            }
            JournalInternalChange::Revise {
                id,
                base_version,
                draft,
                policy_set,
                closing_authority,
                ..
            } => {
                let mut value = base("voucher.revise");
                let obj = value.as_object_mut().expect("object");
                obj.insert("id".into(), json!(id.as_str()));
                obj.insert("base_version".into(), json!(base_version));
                obj.insert("policy_set".into(), json!(policy_set.id));
                obj.insert(
                    "closing_authority".into(),
                    match closing_authority {
                        Some(authority) => json!({
                            "run_id": authority.run_id(),
                            "period": authority.period().to_string(),
                        }),
                        None => Value::Null,
                    },
                );
                obj.insert(
                    "draft".into(),
                    serde_json::to_value(draft)
                        .map_err(|error| LedgerError::Store(error.to_string()))?,
                );
                value
            }
            JournalInternalChange::Void {
                id, base_version, ..
            }
            | JournalInternalChange::Restore {
                id, base_version, ..
            } => {
                let mut value = base(self.kind());
                let obj = value.as_object_mut().expect("object");
                obj.insert("id".into(), json!(id.as_str()));
                obj.insert("base_version".into(), json!(base_version));
                value
            }
        })
    }

    fn intent_digest(&self) -> Result<String, LedgerError> {
        Ok(sha256_hex(&canonical_json(&self.intent_value()?)?))
    }
}

pub(crate) fn validate_meta(change: &VoucherChangeMeta) -> Result<(), LedgerError> {
    if change.request_id.trim().is_empty() || change.request_id.len() > 200 {
        return Err(LedgerError::InvalidChangeRequest(
            "request_id must be non-blank and at most 200 bytes".into(),
        ));
    }
    if change.actor.kind.trim().is_empty() || change.actor.id.trim().is_empty() {
        return Err(LedgerError::InvalidChangeRequest(
            "actor kind and id must be non-blank".into(),
        ));
    }
    if change.principal.trim().is_empty() {
        return Err(LedgerError::InvalidChangeRequest(
            "principal must be non-blank".into(),
        ));
    }
    if change.reason.trim().is_empty() {
        return Err(LedgerError::InvalidChangeRequest(
            "reason must be non-blank".into(),
        ));
    }
    if change.reason.len() > 4000 {
        return Err(LedgerError::InvalidChangeRequest(
            "reason must be at most 4000 bytes".into(),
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
struct RegistryRow {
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

impl RegistryRow {
    fn to_value(&self) -> Value {
        json!({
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

#[derive(Debug, Clone)]
struct ContentRow {
    id: String,
    prev_hash: Hash,
    hash: Hash,
    canonical_bytes: Vec<u8>,
    chart_version: String,
    sealed_at: String,
    actor: String,
    natural_key: String,
    request_hash: String,
    source_fingerprint: Option<String>,
    policy_set: String,
    software_version: String,
    sent_hash: Option<String>,
}

#[derive(Debug, Clone)]
struct LinkRow {
    correcting_id: String,
    target_id: String,
    target_version: u64,
    target_hash: Hash,
    origin_cs: u64,
}

impl LinkRow {
    fn to_value(&self) -> Value {
        json!({
            "correcting_id": self.correcting_id,
            "target_id": self.target_id,
            "target_version": self.target_version,
            "target_hash": self.target_hash.to_hex(),
            "origin_cs": self.origin_cs,
        })
    }
}

fn read_registry_opt(conn: &Connection, id: &str) -> Result<Option<RegistryRow>, LedgerError> {
    Ok(conn
        .query_row(
            "SELECT id, final_no, state, version, content_seq, created_cs, created_idx,
                    last_cs, origin_cs, producer
             FROM voucher_registry WHERE id = ?1",
            params![id],
            |r| {
                Ok(RegistryRow {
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
            },
        )
        .optional()?)
}

fn read_content_opt(conn: &Connection, seq: u64) -> Result<Option<ContentRow>, LedgerError> {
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

fn read_link_opt(conn: &Connection, correcting_id: &str) -> Result<Option<LinkRow>, LedgerError> {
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

fn content_chain_head(conn: &Connection) -> Result<(u64, Hash), LedgerError> {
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

fn registry_exists(conn: &Connection, id: &str) -> Result<bool, LedgerError> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM voucher_registry WHERE id = ?1",
            params![id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn read_v2_body(content: &ContentRow) -> Result<VoucherBodyV2, LedgerError> {
    let owner = VoucherId::parse(&content.id)?;
    let body = aggountant_wire::verify_voucher_body_v2(
        &content.canonical_bytes,
        &owner,
        &content.prev_hash,
        &content.hash,
    )?;
    Ok(body)
}

fn snapshot_of(body: &VoucherBodyV2) -> Option<VoucherSnapshot> {
    body.corrects().cloned()
}

fn validate_correction_target(
    conn: &Connection,
    correcting_id: &str,
    snapshot: &VoucherSnapshot,
    current_cs: u64,
) -> Result<Option<LinkRow>, LedgerError> {
    if snapshot.id().as_str() == correcting_id {
        return Err(LedgerError::StaleCorrectionTarget(format!(
            "voucher {correcting_id} cannot correct itself"
        )));
    }
    let Some(target) = read_registry_opt(conn, snapshot.id().as_str())? else {
        return Err(LedgerError::StaleCorrectionTarget(format!(
            "correction target {} does not exist",
            snapshot.id()
        )));
    };
    if target.state != "live" {
        return Err(LedgerError::StaleCorrectionTarget(format!(
            "correction target {} is {}; a structured correction requires a live target",
            snapshot.id(),
            target.state
        )));
    }
    let content = read_content_opt(conn, target.content_seq)?.ok_or_else(|| {
        LedgerError::Store(format!(
            "registry {} points at missing content {}",
            target.id, target.content_seq
        ))
    })?;
    if target.version != snapshot.version() || content.hash != snapshot.content_hash() {
        return Err(LedgerError::StaleCorrectionTarget(format!(
            "correction target {} snapshot is version {} {}, but the live voucher is version \
             {} {}",
            snapshot.id(),
            snapshot.version(),
            snapshot.content_hash(),
            target.version,
            content.hash
        )));
    }
    Ok(Some(LinkRow {
        correcting_id: correcting_id.to_string(),
        target_id: target.id,
        target_version: target.version,
        target_hash: content.hash,
        origin_cs: current_cs,
    }))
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

fn ensure_restore_is_standalone_void(conn: &Connection, id: &str) -> Result<(), LedgerError> {
    let last: Option<String> = conn
        .query_row(
            "SELECT kind FROM changeset_op WHERE id = ?1 ORDER BY cs DESC, idx DESC LIMIT 1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    match last.as_deref() {
        Some("voucher.void") => Ok(()),
        other => Err(LedgerError::VoucherStateConflict(format!(
            "voucher {id} cannot be restored: its latest operation is {:?}, not a standalone void",
            other.unwrap_or("<none>")
        ))),
    }
}

fn reconstruction_view(
    conn: &Connection,
    id: &str,
    after: &Value,
    content_seq_override: Option<u64>,
) -> Result<JournalVoucherView, LedgerError> {
    let content_seq = after
        .get("content_seq")
        .and_then(Value::as_u64)
        .or(content_seq_override)
        .ok_or_else(|| LedgerError::Store("changeset result has no content_seq".into()))?;
    let content = read_content_opt(conn, content_seq)?.ok_or_else(|| {
        LedgerError::Store(format!(
            "changeset result names missing content seq {content_seq}"
        ))
    })?;
    let body = read_v2_body(&content)?;
    let registry = read_registry_opt(conn, id)?.ok_or_else(|| {
        LedgerError::Store(format!("changeset result names missing registry {id}"))
    })?;
    let final_no = after
        .get("final_no")
        .and_then(Value::as_u64)
        .or(registry.final_no);
    Ok(JournalVoucherView {
        id: id.to_string(),
        version: after
            .get("version")
            .and_then(Value::as_u64)
            .ok_or_else(|| LedgerError::Store("changeset result has no version".into()))?,
        state: after
            .get("state")
            .and_then(Value::as_str)
            .ok_or_else(|| LedgerError::Store("changeset result has no state".into()))?
            .to_string(),
        final_number: final_no,
        preview: None,
        content_seq,
        content_hash: content.hash.to_hex(),
        producer: after
            .get("producer")
            .and_then(Value::as_str)
            .unwrap_or(&registry.producer)
            .to_string(),
        created_changeset: after
            .get("created_cs")
            .and_then(Value::as_u64)
            .unwrap_or(registry.created_cs),
        created_index: after
            .get("created_idx")
            .and_then(Value::as_u64)
            .unwrap_or(registry.created_idx),
        last_changeset: after
            .get("last_cs")
            .and_then(Value::as_u64)
            .unwrap_or(registry.last_cs),
        origin_changeset: after
            .get("origin_cs")
            .and_then(Value::as_u64)
            .unwrap_or(registry.origin_cs),
        body,
        corrects: snapshot_of(&read_v2_body(&content)?).map(|s| JournalCorrectionTarget {
            id: s.id().as_str().to_string(),
            version: s.version(),
            content_hash: s.content_hash().to_hex(),
        }),
    })
}

// ---------------------------------------------------------------------------
// Changeset reader for replay and history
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

fn read_changeset(conn: &Connection, seq: u64) -> Result<StoredChangeset, LedgerError> {
    let (request_id, header, hash): (String, Vec<u8>, Vec<u8>) = conn.query_row(
        "SELECT request_id, header, hash FROM changeset WHERE seq = ?1",
        params![seq],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let ops = {
        let mut stmt =
            conn.prepare("SELECT id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx")?;
        let rows = stmt.query_map(params![seq], |r| {
            Ok(StoredOp {
                id: r.get(0)?,
                payload: r.get(1)?,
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

fn replay_result_from_changeset(
    conn: &Connection,
    cs: &StoredChangeset,
    replayed: bool,
) -> Result<JournalChangeResult, LedgerError> {
    let mut vouchers = Vec::new();
    for op in &cs.ops {
        let payload: Value = serde_json::from_slice(&op.payload).map_err(|error| {
            LedgerError::Store(format!("changeset op payload is not JSON: {error}"))
        })?;
        if let Some(id) = op.id.as_deref() {
            let after = payload.get("after").ok_or_else(|| {
                LedgerError::Store(format!("changeset {} op lacks after state", cs.seq))
            })?;
            vouchers.push(reconstruction_view(conn, id, after, None)?);
        }
    }
    Ok(JournalChangeResult {
        changeset_seq: cs.seq,
        changeset_hash: cs.hash.to_hex(),
        request_id: cs.request_id.clone(),
        replayed,
        vouchers,
    })
}

// ---------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------

pub(crate) struct Reject {
    pub(crate) error: LedgerError,
    pub(crate) target: String,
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
            seq,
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
        params![cs, idx, kind, id, payload],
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

/// Apply one journal change atomically. `validate` runs inside the writer lock
/// and validates draft accounting content (accounts, VAT, attachments).
pub(crate) fn apply_change(
    store: &SqliteFiscalStore,
    change: JournalInternalChange<'_>,
    validate: &dyn Fn(&VoucherDraft, &str) -> Result<(), LedgerError>,
) -> Result<JournalChangeResult, LedgerError> {
    let meta = change.change();
    validate_meta(meta)?;
    let intent_digest = change.intent_digest()?;
    let cp_path = store.checkpoint_path.as_ref().ok_or_else(|| {
        LedgerError::JournalNotEnabled("journal store has no checkpoint path".into())
    })?;
    let cp_text = cp_path.to_string_lossy();
    let store_path =
        PathBuf::from(cp_text.strip_suffix(".journal-checkpoint").ok_or_else(|| {
            LedgerError::JournalNotEnabled("invalid journal checkpoint path".into())
        })?);
    let _file_lock = JournalLock::acquire(&store_path)?;
    let mut guard = store.conn.lock().unwrap();
    // Never overwrite an unpublished checkpoint from an earlier acknowledged
    // write: recover or reject it before this transaction can create a new
    // pending file. If recovery fails, this write fails closed and changes
    // nothing.
    recover_checkpoint(&guard, &store_path)?;
    let mut tx = guard.transaction_with_behavior(TransactionBehavior::Immediate)?;

    // Exact request-ID retry / reuse check.
    if let Some(existing) = read_changeset_by_request_id(&tx, &meta.request_id)? {
        let stored_digest = header_request_digest(&existing.header)?;
        if stored_digest == intent_digest {
            let result = replay_result_from_changeset(&tx, &existing, true)?;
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

    // Natural-key replay/conflict for create.
    if let JournalInternalChange::Create { natural_keys, .. } = &change {
        if natural_keys.is_empty() {
            return Err(LedgerError::InvalidChangeRequest(
                "create requires at least one natural key".into(),
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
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
            if original_hash != intent_digest {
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
            let seq: Option<u64> = tx
                .query_row(
                    "SELECT created_cs FROM voucher_registry WHERE id = ?1",
                    params![id],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
                .map(|v| v as u64);
            if let Some(seq) = seq {
                let cs = read_changeset(&tx, seq)?;
                let mut result = replay_result_from_changeset(&tx, &cs, true)?;
                let registry = read_registry_opt(&tx, &id)?.ok_or_else(|| {
                    LedgerError::Store(format!("idempotency binding to {id} vanished"))
                })?;
                let content = read_content_opt(&tx, registry.content_seq)?.ok_or_else(|| {
                    LedgerError::Store(format!(
                        "registry {id} points at missing content {}",
                        registry.content_seq
                    ))
                })?;
                let body = read_v2_body(&content)?;
                // Natural-key replay reports the voucher's current state (void
                // stays visible as void), while keeping the original changeset.
                result.vouchers = vec![view_from_rows(&registry, &content, body)?];
                tx.commit()?;
                return Ok(result);
            }
            return Err(LedgerError::Store(format!(
                "idempotency binding to voucher {id} has no create changeset"
            )));
        }
    }

    let (prev_cs_seq, prev_cs_hash) = changeset_head(&tx)?;
    let cs_seq = prev_cs_seq + 1;
    let mut savepoint = tx.savepoint()?;

    // Build the one operation and apply its effects inside the savepoint.
    let (op_id, payload_value, op_kind) = match build_and_apply_op(
        &savepoint,
        &store_path,
        &change,
        cs_seq,
        0,
        &intent_digest,
        validate,
    ) {
        Ok(v) => v,
        Err((rejection, rollback_needed)) => {
            savepoint.rollback()?;
            drop(savepoint);
            if rollback_needed || is_storage_failure(&rejection.error) {
                // Storage errors roll back completely; domain refusals log only.
                let typed = rejection;
                return Err(typed.error);
            }
            // Refusal path: nothing mutated remains after savepoint rollback.
            return refuse_with_rejection(tx, &store_path, meta, &intent_digest, rejection);
        }
    };

    if let Some(id) = &op_id {
        if let Err(error) =
            voucher_journal_bank::validate_ordinary_voucher_op(&savepoint, op_kind, id)
        {
            savepoint.rollback()?;
            drop(savepoint);
            if is_storage_failure(&error) {
                return Err(error);
            }
            return refuse_with_rejection(
                tx,
                &store_path,
                meta,
                &intent_digest,
                Reject {
                    error,
                    target: format!("fiscal:voucher:{id}"),
                },
            );
        }
    }

    let payload_bytes = canonical_json(&payload_value)?;
    let digest = op_digest(op_kind, op_id.as_deref(), &payload_bytes);
    insert_op_row(
        &savepoint,
        cs_seq,
        0,
        op_kind,
        op_id.as_deref(),
        &payload_bytes,
    )?;

    // Header binds the request, declared actor, reason, time, software and the
    // current heads of the other audit logs.
    let time = Instant::now().to_string();
    let (rej_seq, rej_hash) = rejection_head(&savepoint)?;
    let (period_seq, period_hash) = log_head(&savepoint, "period_transition")?;
    let (year_seq, year_hash) = log_head(&savepoint, "fiscal_year_transition")?;
    let (attr_seq, attr_hash) = log_head(&savepoint, "adjustment_attribution")?;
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
    let cs_hash = changeset_hash(&prev_cs_hash, cs_seq, &header_bytes, &[digest]);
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

    let view_id = payload_value
        .get("id")
        .and_then(Value::as_str)
        .or(op_id.as_deref())
        .ok_or_else(|| LedgerError::Store("changeset op has no target id".into()))?;
    let mut view = reconstruction_view(&guard, view_id, &payload_value["after"], None)?;
    crate::store::voucher_numbering::attach_vouchers_previews(
        &guard,
        std::slice::from_mut(&mut view),
    )?;
    Ok(JournalChangeResult {
        changeset_seq: cs_seq,
        changeset_hash: cs_hash.to_hex(),
        request_id: meta.request_id.clone(),
        replayed: false,
        vouchers: vec![view],
    })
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

type OpBuildResult = (Option<String>, Value, &'static str);

fn build_and_apply_op(
    tx: &Connection,
    store_path: &Path,
    change: &JournalInternalChange<'_>,
    cs_seq: u64,
    op_idx: u64,
    intent_digest: &str,
    validate: &dyn Fn(&VoucherDraft, &str) -> Result<(), LedgerError>,
) -> Result<OpBuildResult, (Reject, bool)> {
    let _ = store_path;
    match change {
        JournalInternalChange::Create {
            draft,
            natural_keys,
            producer,
            policy_set,
            source_fingerprint,
            chart_version,
            closing_authority,
            ..
        } => {
            validate_token(producer, "producer").map_err(|error| {
                (
                    Reject {
                        error,
                        target: "fiscal:voucher:create".into(),
                    },
                    false,
                )
            })?;
            validate(draft, chart_version).map_err(|error| {
                (
                    Reject {
                        error,
                        target: "fiscal:voucher:create".into(),
                    },
                    false,
                )
            })?;
            let id = VoucherId::generate_unused(|candidate| {
                registry_exists(tx, candidate.as_str()).unwrap_or(true)
            })
            .map_err(|error| {
                (
                    Reject {
                        error: error.into(),
                        target: "fiscal:voucher:create".into(),
                    },
                    true,
                )
            })?;
            let gate = PeriodGate {
                posting_date: draft.posting_date(),
                authority: *closing_authority,
                corrects_vat_period: draft.corrects_vat_period(),
            };
            if let Some((refusal, target)) = posting_gate_refusal(tx, &gate).map_err(|error| {
                (
                    Reject {
                        error,
                        target: "fiscal:voucher:create".into(),
                    },
                    true,
                )
            })? {
                return Err((
                    Reject {
                        error: refusal,
                        target,
                    },
                    false,
                ));
            }
            let link = if let Some(snapshot) = draft.corrects() {
                validate_correction_target(tx, id.as_str(), snapshot, cs_seq).map_err(|error| {
                    (
                        Reject {
                            error,
                            target: format!("fiscal:voucher:{}", snapshot.id()),
                        },
                        false,
                    )
                })?
            } else {
                None
            };
            let body = VoucherBodyV2::from_draft(draft, id.clone(), chart_version.to_string())
                .map_err(|error| {
                    (
                        Reject {
                            error: error.into(),
                            target: format!("fiscal:voucher:{}", id),
                        },
                        false,
                    )
                })?;
            let (prev_seq, prev_hash) = content_chain_head(tx).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{}", id),
                    },
                    true,
                )
            })?;
            let seq = prev_seq + 1;
            let (canonical, hash) = aggountant_wire::seal_voucher_body_v2(&prev_hash, &body)
                .map_err(|error| {
                    (
                        Reject {
                            error: error.into(),
                            target: format!("fiscal:voucher:{}", id),
                        },
                        false,
                    )
                })?;
            let time = Instant::now().to_string();
            let primary_key = natural_keys[0].clone();
            tx.execute(
                "INSERT INTO voucher_content(seq, id, prev_hash, hash, canonical_bytes,
                    chart_version, sealed_at, actor, natural_key, request_hash,
                    source_fingerprint, policy_set, software_version, sent_hash, cs)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, NULL, ?14)",
                params![
                    seq,
                    id.as_str(),
                    prev_hash.as_bytes().as_slice(),
                    hash.as_bytes().as_slice(),
                    canonical,
                    chart_version,
                    time,
                    change.change().actor.id,
                    primary_key,
                    intent_digest,
                    source_fingerprint,
                    policy_set.id,
                    crate::SOFTWARE_VERSION,
                    cs_seq,
                ],
            )
            .map_err(|error| {
                (
                    Reject {
                        error: error.into(),
                        target: format!("fiscal:voucher:{}", id),
                    },
                    true,
                )
            })?;
            let registry = RegistryRow {
                id: id.as_str().to_string(),
                final_no: None,
                state: "live".into(),
                version: 1,
                content_seq: seq,
                created_cs: cs_seq,
                created_idx: op_idx,
                last_cs: cs_seq,
                origin_cs: cs_seq,
                producer: producer.to_string(),
            };
            tx.execute(
                "INSERT INTO voucher_registry(id, final_no, state, version, content_seq,
                    created_cs, created_idx, last_cs, origin_cs, producer)
                 VALUES(?1, NULL, 'live', 1, ?2, ?3, ?4, ?3, ?3, ?5)",
                params![id.as_str(), seq, cs_seq, op_idx, producer],
            )
            .map_err(|error| {
                (
                    Reject {
                        error: error.into(),
                        target: format!("fiscal:voucher:{}", id),
                    },
                    true,
                )
            })?;
            for key in *natural_keys {
                tx.execute(
                    "INSERT INTO idempotency(natural_key, id, original_request_hash)
                     VALUES(?1, ?2, ?3)",
                    params![key, id.as_str(), intent_digest],
                )
                .map_err(|error| {
                    (
                        Reject {
                            error: error.into(),
                            target: format!("fiscal:voucher:{}", id),
                        },
                        true,
                    )
                })?;
            }
            if let Some(link) = &link {
                insert_link(tx, link).map_err(|error| {
                    (
                        Reject {
                            error,
                            target: format!("fiscal:voucher:{}", id),
                        },
                        true,
                    )
                })?;
            }
            let head_updated = tx
                .execute(
                    "UPDATE chain_head SET head_hash = ?1, head_seq = ?2
                     WHERE series = ?3 AND head_seq = ?4 AND head_hash = ?5",
                    params![
                        hash.as_bytes().as_slice(),
                        seq,
                        SERIES,
                        prev_seq,
                        prev_hash.as_bytes().as_slice()
                    ],
                )
                .map_err(|error| {
                    (
                        Reject {
                            error: error.into(),
                            target: format!("fiscal:voucher:{}", id),
                        },
                        true,
                    )
                })?;
            if head_updated != 1 {
                return Err((
                    Reject {
                        error: LedgerError::CasConflict(format!(
                            "content chain head moved under the writer lock at seq {seq}"
                        )),
                        target: format!("fiscal:voucher:{}", id),
                    },
                    true,
                ));
            }
            let payload = json!({
                "format_version": FORMAT_VERSION,
                "id": id.as_str(),
                "producer": producer,
                "natural_keys": natural_keys,
                "content_seq": seq,
                "prev_hash": prev_hash.to_hex(),
                "hash": hash.to_hex(),
                "chart_version": chart_version,
                "sealed_at": time,
                "actor": change.change().actor.id,
                "natural_key": primary_key,
                "request_hash": intent_digest,
                "source_fingerprint": source_fingerprint,
                "policy_set": policy_set.id,
                "software_version": crate::SOFTWARE_VERSION,
                "sent_hash": Value::Null,
                "closing_authority": closing_authority.map(|authority| authority.run_id()),
                "before": Value::Null,
                "after": registry.to_value(),
                "link_before": Value::Null,
                "link_after": link.as_ref().map(LinkRow::to_value).unwrap_or(Value::Null),
            });
            Ok((Some(id.as_str().to_string()), payload, "voucher.create"))
        }
        JournalInternalChange::Revise {
            id,
            base_version,
            draft,
            policy_set,
            chart_version,
            closing_authority,
            ..
        } => {
            validate(draft, chart_version).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                )
            })?;
            let registry = read_registry_opt(tx, id.as_str())
                .map_err(|error| {
                    (
                        Reject {
                            error,
                            target: format!("fiscal:voucher:{id}"),
                        },
                        false,
                    )
                })?
                .ok_or_else(|| {
                    (
                        Reject {
                            error: LedgerError::VoucherNotFound(format!(
                                "no voucher exists with id {id}"
                            )),
                            target: format!("fiscal:voucher:{id}"),
                        },
                        false,
                    )
                })?;
            if registry.state != "live" {
                return Err((
                    Reject {
                        error: LedgerError::VoucherStateConflict(format!(
                            "voucher {id} is {}; only a live voucher can be revised",
                            registry.state
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                ));
            }
            if registry.version != *base_version {
                return Err((
                    Reject {
                        error: LedgerError::StaleBaseVersion(format!(
                            "voucher {id} is version {}, not base version {}",
                            registry.version, base_version
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                ));
            }
            ensure_not_protected_target(tx, id.as_str()).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                )
            })?;
            let old_content = read_content_opt(tx, registry.content_seq)
                .map_err(|error| {
                    (
                        Reject {
                            error,
                            target: format!("fiscal:voucher:{id}"),
                        },
                        false,
                    )
                })?
                .ok_or_else(|| {
                    (
                        Reject {
                            error: LedgerError::Store(format!(
                                "registry {id} points at missing content {}",
                                registry.content_seq
                            )),
                            target: format!("fiscal:voucher:{id}"),
                        },
                        true,
                    )
                })?;
            let old_body = read_v2_body(&old_content).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                )
            })?;
            if let Some(period) = old_body.corrects_vat_period() {
                return Err((
                    Reject {
                        error: LedgerError::VoucherStateConflict(format!(
                            "voucher {id} is a VAT correction to filed period {period}; the \
                             creation-only correction exception does not permit revising it"
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                ));
            }
            if let Some(period) = draft.corrects_vat_period() {
                return Err((
                    Reject {
                        error: LedgerError::VoucherStateConflict(format!(
                            "corrects_vat_period {period} is allowed only when the voucher is \
                             created; revising {id} cannot add or change a VAT-period correction"
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                ));
            }
            let old_gate = PeriodGate {
                posting_date: old_body.posting_date(),
                authority: *closing_authority,
                corrects_vat_period: old_body.corrects_vat_period(),
            };
            if let Some((refusal, target)) =
                posting_gate_refusal(tx, &old_gate).map_err(|error| {
                    (
                        Reject {
                            error,
                            target: format!("fiscal:voucher:{id}"),
                        },
                        true,
                    )
                })?
            {
                return Err((
                    Reject {
                        error: refusal,
                        target,
                    },
                    false,
                ));
            }
            let new_gate = PeriodGate {
                posting_date: draft.posting_date(),
                authority: *closing_authority,
                corrects_vat_period: draft.corrects_vat_period(),
            };
            if let Some((refusal, target)) =
                posting_gate_refusal(tx, &new_gate).map_err(|error| {
                    (
                        Reject {
                            error,
                            target: format!("fiscal:voucher:{id}"),
                        },
                        true,
                    )
                })?
            {
                return Err((
                    Reject {
                        error: refusal,
                        target,
                    },
                    false,
                ));
            }
            let old_link = read_link_opt(tx, id.as_str()).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                )
            })?;
            let new_link = if let Some(snapshot) = draft.corrects() {
                validate_correction_target(tx, id.as_str(), snapshot, cs_seq).map_err(|error| {
                    (
                        Reject {
                            error,
                            target: format!("fiscal:voucher:{id}"),
                        },
                        false,
                    )
                })?
            } else {
                None
            };
            let body_id = VoucherId::parse(id.as_str()).map_err(|error| {
                (
                    Reject {
                        error: error.into(),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                )
            })?;
            let body = VoucherBodyV2::from_draft(draft, body_id, chart_version.to_string())
                .map_err(|error| {
                    (
                        Reject {
                            error: error.into(),
                            target: format!("fiscal:voucher:{id}"),
                        },
                        false,
                    )
                })?;
            let (prev_seq, prev_hash) = content_chain_head(tx).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                )
            })?;
            let seq = prev_seq + 1;
            let (canonical, hash) = aggountant_wire::seal_voucher_body_v2(&prev_hash, &body)
                .map_err(|error| {
                    (
                        Reject {
                            error: error.into(),
                            target: format!("fiscal:voucher:{id}"),
                        },
                        false,
                    )
                })?;
            let time = Instant::now().to_string();
            tx.execute(
                "INSERT INTO voucher_content(seq, id, prev_hash, hash, canonical_bytes,
                    chart_version, sealed_at, actor, natural_key, request_hash,
                    source_fingerprint, policy_set, software_version, sent_hash, cs)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL, ?11, ?12, NULL, ?13)",
                params![
                    seq,
                    id.as_str(),
                    prev_hash.as_bytes().as_slice(),
                    hash.as_bytes().as_slice(),
                    canonical,
                    chart_version,
                    time,
                    change.change().actor.id,
                    old_content.natural_key,
                    intent_digest,
                    policy_set.id,
                    crate::SOFTWARE_VERSION,
                    cs_seq,
                ],
            )
            .map_err(|error| {
                (
                    Reject {
                        error: error.into(),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                )
            })?;
            let new_version = registry.version + 1;
            let after = RegistryRow {
                id: registry.id.clone(),
                final_no: registry.final_no,
                state: "live".into(),
                version: new_version,
                content_seq: seq,
                created_cs: registry.created_cs,
                created_idx: registry.created_idx,
                last_cs: cs_seq,
                origin_cs: cs_seq,
                producer: registry.producer.clone(),
            };
            let updated = tx
                .execute(
                    "UPDATE voucher_registry
                     SET version = ?1, content_seq = ?2, last_cs = ?3, origin_cs = ?3
                     WHERE id = ?4 AND version = ?5 AND state = 'live' AND content_seq = ?6",
                    params![
                        new_version,
                        seq,
                        cs_seq,
                        id.as_str(),
                        base_version,
                        registry.content_seq
                    ],
                )
                .map_err(|error| {
                    (
                        Reject {
                            error: error.into(),
                            target: format!("fiscal:voucher:{id}"),
                        },
                        true,
                    )
                })?;
            if updated != 1 {
                return Err((
                    Reject {
                        error: LedgerError::CasConflict(format!(
                            "voucher {id} registry row moved under the writer lock"
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                ));
            }
            replace_link(tx, id.as_str(), new_link.as_ref()).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                )
            })?;
            let head_updated = tx
                .execute(
                    "UPDATE chain_head SET head_hash = ?1, head_seq = ?2
                     WHERE series = ?3 AND head_seq = ?4 AND head_hash = ?5",
                    params![
                        hash.as_bytes().as_slice(),
                        seq,
                        SERIES,
                        prev_seq,
                        prev_hash.as_bytes().as_slice()
                    ],
                )
                .map_err(|error| {
                    (
                        Reject {
                            error: error.into(),
                            target: format!("fiscal:voucher:{id}"),
                        },
                        true,
                    )
                })?;
            if head_updated != 1 {
                return Err((
                    Reject {
                        error: LedgerError::CasConflict(format!(
                            "content chain head moved under the writer lock at seq {seq}"
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                ));
            }
            let payload = json!({
                "format_version": FORMAT_VERSION,
                "id": id.as_str(),
                "content_seq": seq,
                "prev_hash": prev_hash.to_hex(),
                "hash": hash.to_hex(),
                "chart_version": chart_version,
                "sealed_at": time,
                "actor": change.change().actor.id,
                "natural_key": old_content.natural_key,
                "request_hash": intent_digest,
                "source_fingerprint": Value::Null,
                "policy_set": policy_set.id,
                "software_version": crate::SOFTWARE_VERSION,
                "sent_hash": Value::Null,
                "closing_authority": closing_authority.map(|authority| authority.run_id()),
                "before": registry.to_value(),
                "after": after.to_value(),
                "link_before": old_link.as_ref().map(LinkRow::to_value).unwrap_or(Value::Null),
                "link_after": new_link.as_ref().map(LinkRow::to_value).unwrap_or(Value::Null),
            });
            Ok((Some(id.as_str().to_string()), payload, "voucher.revise"))
        }
        JournalInternalChange::Void {
            id, base_version, ..
        } => {
            let registry = read_registry_opt(tx, id.as_str())
                .map_err(|error| {
                    (
                        Reject {
                            error,
                            target: format!("fiscal:voucher:{id}"),
                        },
                        false,
                    )
                })?
                .ok_or_else(|| {
                    (
                        Reject {
                            error: LedgerError::VoucherNotFound(format!(
                                "no voucher exists with id {id}"
                            )),
                            target: format!("fiscal:voucher:{id}"),
                        },
                        false,
                    )
                })?;
            if registry.state != "live" {
                return Err((
                    Reject {
                        error: LedgerError::VoucherStateConflict(format!(
                            "voucher {id} is {}; only a live voucher can be voided",
                            registry.state
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                ));
            }
            if registry.version != *base_version {
                return Err((
                    Reject {
                        error: LedgerError::StaleBaseVersion(format!(
                            "voucher {id} is version {}, not base version {}",
                            registry.version, base_version
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                ));
            }
            ensure_not_protected_target(tx, id.as_str()).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                )
            })?;
            let content = read_content_opt(tx, registry.content_seq)
                .map_err(|error| {
                    (
                        Reject {
                            error,
                            target: format!("fiscal:voucher:{id}"),
                        },
                        true,
                    )
                })?
                .ok_or_else(|| {
                    (
                        Reject {
                            error: LedgerError::Store(format!(
                                "registry {id} points at missing content {}",
                                registry.content_seq
                            )),
                            target: format!("fiscal:voucher:{id}"),
                        },
                        true,
                    )
                })?;
            let body = read_v2_body(&content).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                )
            })?;
            if let Some(period) = body.corrects_vat_period() {
                return Err((
                    Reject {
                        error: LedgerError::VoucherStateConflict(format!(
                            "voucher {id} is a VAT correction to filed period {period}; the \
                             creation-only correction exception does not permit voiding it"
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                ));
            }
            let gate = PeriodGate {
                posting_date: body.posting_date(),
                authority: None,
                corrects_vat_period: body.corrects_vat_period(),
            };
            if let Some((refusal, target)) = posting_gate_refusal(tx, &gate).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                )
            })? {
                return Err((
                    Reject {
                        error: refusal,
                        target,
                    },
                    false,
                ));
            }
            let link = read_link_opt(tx, id.as_str()).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                )
            })?;
            let new_version = registry.version + 1;
            let after = RegistryRow {
                id: registry.id.clone(),
                final_no: registry.final_no,
                state: "void".into(),
                version: new_version,
                content_seq: registry.content_seq,
                created_cs: registry.created_cs,
                created_idx: registry.created_idx,
                last_cs: cs_seq,
                origin_cs: cs_seq,
                producer: registry.producer.clone(),
            };
            let updated = tx
                .execute(
                    "UPDATE voucher_registry
                     SET state = 'void', version = ?1, last_cs = ?2, origin_cs = ?2
                     WHERE id = ?3 AND version = ?4 AND state = 'live' AND content_seq = ?5",
                    params![
                        new_version,
                        cs_seq,
                        id.as_str(),
                        base_version,
                        registry.content_seq
                    ],
                )
                .map_err(|error| {
                    (
                        Reject {
                            error: error.into(),
                            target: format!("fiscal:voucher:{id}"),
                        },
                        true,
                    )
                })?;
            if updated != 1 {
                return Err((
                    Reject {
                        error: LedgerError::CasConflict(format!(
                            "voucher {id} registry row moved under the writer lock"
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                ));
            }
            let payload = json!({
                "format_version": FORMAT_VERSION,
                "id": id.as_str(),
                "before": registry.to_value(),
                "after": after.to_value(),
                "link_before": link.as_ref().map(LinkRow::to_value).unwrap_or(Value::Null),
                "link_after": link.as_ref().map(LinkRow::to_value).unwrap_or(Value::Null),
            });
            Ok((Some(id.as_str().to_string()), payload, "voucher.void"))
        }
        JournalInternalChange::Restore {
            id, base_version, ..
        } => {
            let registry = read_registry_opt(tx, id.as_str())
                .map_err(|error| {
                    (
                        Reject {
                            error,
                            target: format!("fiscal:voucher:{id}"),
                        },
                        false,
                    )
                })?
                .ok_or_else(|| {
                    (
                        Reject {
                            error: LedgerError::VoucherNotFound(format!(
                                "no voucher exists with id {id}"
                            )),
                            target: format!("fiscal:voucher:{id}"),
                        },
                        false,
                    )
                })?;
            if registry.state != "void" {
                return Err((
                    Reject {
                        error: LedgerError::VoucherStateConflict(format!(
                            "voucher {id} is {}, not void; only a voided voucher can be restored",
                            registry.state
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                ));
            }
            if registry.version != *base_version {
                return Err((
                    Reject {
                        error: LedgerError::StaleBaseVersion(format!(
                            "voucher {id} is version {}, not base version {}",
                            registry.version, base_version
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                ));
            }
            ensure_restore_is_standalone_void(tx, id.as_str()).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                )
            })?;
            ensure_not_protected_target(tx, id.as_str()).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                )
            })?;
            let content = read_content_opt(tx, registry.content_seq)
                .map_err(|error| {
                    (
                        Reject {
                            error,
                            target: format!("fiscal:voucher:{id}"),
                        },
                        true,
                    )
                })?
                .ok_or_else(|| {
                    (
                        Reject {
                            error: LedgerError::Store(format!(
                                "registry {id} points at missing content {}",
                                registry.content_seq
                            )),
                            target: format!("fiscal:voucher:{id}"),
                        },
                        true,
                    )
                })?;
            let body = read_v2_body(&content).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                )
            })?;
            if let Some(period) = body.corrects_vat_period() {
                return Err((
                    Reject {
                        error: LedgerError::VoucherStateConflict(format!(
                            "voucher {id} is a VAT correction to filed period {period}; the \
                             creation-only correction exception does not permit restoring it"
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    false,
                ));
            }
            let gate = PeriodGate {
                posting_date: body.posting_date(),
                authority: None,
                corrects_vat_period: body.corrects_vat_period(),
            };
            if let Some((refusal, target)) = posting_gate_refusal(tx, &gate).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                )
            })? {
                return Err((
                    Reject {
                        error: refusal,
                        target,
                    },
                    false,
                ));
            }
            let old_link = read_link_opt(tx, id.as_str()).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                )
            })?;
            let new_link = if let Some(snapshot) = body.corrects() {
                validate_correction_target(tx, id.as_str(), snapshot, cs_seq).map_err(|error| {
                    (
                        Reject {
                            error,
                            target: format!("fiscal:voucher:{id}"),
                        },
                        false,
                    )
                })?
            } else {
                None
            };
            replace_link(tx, id.as_str(), new_link.as_ref()).map_err(|error| {
                (
                    Reject {
                        error,
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                )
            })?;
            let new_version = registry.version + 1;
            let after = RegistryRow {
                id: registry.id.clone(),
                final_no: registry.final_no,
                state: "live".into(),
                version: new_version,
                content_seq: registry.content_seq,
                created_cs: registry.created_cs,
                created_idx: registry.created_idx,
                last_cs: cs_seq,
                origin_cs: cs_seq,
                producer: registry.producer.clone(),
            };
            let updated = tx
                .execute(
                    "UPDATE voucher_registry
                     SET state = 'live', version = ?1, last_cs = ?2, origin_cs = ?2
                     WHERE id = ?3 AND version = ?4 AND state = 'void' AND content_seq = ?5",
                    params![
                        new_version,
                        cs_seq,
                        id.as_str(),
                        base_version,
                        registry.content_seq
                    ],
                )
                .map_err(|error| {
                    (
                        Reject {
                            error: error.into(),
                            target: format!("fiscal:voucher:{id}"),
                        },
                        true,
                    )
                })?;
            if updated != 1 {
                return Err((
                    Reject {
                        error: LedgerError::CasConflict(format!(
                            "voucher {id} registry row moved under the writer lock"
                        )),
                        target: format!("fiscal:voucher:{id}"),
                    },
                    true,
                ));
            }
            let payload = json!({
                "format_version": FORMAT_VERSION,
                "id": id.as_str(),
                "before": registry.to_value(),
                "after": after.to_value(),
                "link_before": old_link.as_ref().map(LinkRow::to_value).unwrap_or(Value::Null),
                "link_after": new_link.as_ref().map(LinkRow::to_value).unwrap_or(Value::Null),
            });
            Ok((Some(id.as_str().to_string()), payload, "voucher.restore"))
        }
    }
}

fn insert_link(tx: &Connection, link: &LinkRow) -> Result<(), LedgerError> {
    tx.execute(
        "INSERT INTO voucher_link(correcting_id, target_id, target_version, target_hash, origin_cs)
         VALUES(?1, ?2, ?3, ?4, ?5)",
        params![
            link.correcting_id,
            link.target_id,
            link.target_version,
            link.target_hash.as_bytes().as_slice(),
            link.origin_cs
        ],
    )?;
    Ok(())
}

fn replace_link(
    tx: &Connection,
    correcting_id: &str,
    link: Option<&LinkRow>,
) -> Result<(), LedgerError> {
    tx.execute(
        "DELETE FROM voucher_link WHERE correcting_id = ?1",
        params![correcting_id],
    )?;
    if let Some(link) = link {
        insert_link(tx, link)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Reads and mapped legacy snapshot
// ---------------------------------------------------------------------------

fn view_from_rows(
    registry: &RegistryRow,
    content: &ContentRow,
    body: VoucherBodyV2,
) -> Result<JournalVoucherView, LedgerError> {
    let corrects = body.corrects().map(|snapshot| JournalCorrectionTarget {
        id: snapshot.id().as_str().to_string(),
        version: snapshot.version(),
        content_hash: snapshot.content_hash().to_hex(),
    });
    Ok(JournalVoucherView {
        id: registry.id.clone(),
        version: registry.version,
        state: registry.state.clone(),
        final_number: registry.final_no,
        preview: None,
        content_seq: registry.content_seq,
        content_hash: content.hash.to_hex(),
        producer: registry.producer.clone(),
        created_changeset: registry.created_cs,
        created_index: registry.created_idx,
        last_changeset: registry.last_cs,
        origin_changeset: registry.origin_cs,
        body,
        corrects,
    })
}

/// One voucher by full ID, including void history. `None` when unknown.
pub(crate) fn read_voucher_by_id(
    store: &SqliteFiscalStore,
    id: &VoucherId,
) -> Result<Option<JournalVoucherView>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    let Some(registry) = read_registry_opt(&guard, id.as_str())? else {
        return Ok(None);
    };
    let content = read_content_opt(&guard, registry.content_seq)?.ok_or_else(|| {
        LedgerError::Store(format!(
            "registry {} points at missing content {}",
            registry.id, registry.content_seq
        ))
    })?;
    let body = read_v2_body(&content)?;
    let mut view = view_from_rows(&registry, &content, body)?;
    crate::store::voucher_numbering::attach_vouchers_previews(
        &guard,
        std::slice::from_mut(&mut view),
    )?;
    Ok(Some(view))
}

/// All vouchers (live and void) in creation order.
pub(crate) fn list_vouchers(
    store: &SqliteFiscalStore,
    live_only: bool,
) -> Result<Vec<JournalVoucherView>, LedgerError> {
    let guard = store.conn.lock().unwrap();
    let sql = if live_only {
        "SELECT id, final_no, state, version, content_seq, created_cs, created_idx,
                last_cs, origin_cs, producer
         FROM voucher_registry WHERE state = 'live' ORDER BY created_cs, created_idx, id"
    } else {
        "SELECT id, final_no, state, version, content_seq, created_cs, created_idx,
                last_cs, origin_cs, producer
         FROM voucher_registry ORDER BY created_cs, created_idx, id"
    };
    let mut stmt = guard.prepare(sql)?;
    let registries = stmt
        .query_map([], |r| {
            Ok(RegistryRow {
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
        let body = read_v2_body(&content)?;
        out.push(view_from_rows(&registry, &content, body)?);
    }
    crate::store::voucher_numbering::attach_vouchers_previews(&guard, &mut out)?;
    Ok(out)
}

/// Full history of one voucher: state changes and content appends in changeset order.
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
/// bridge only (see plan.md), never stored or returned as a final number.
pub(crate) fn load_mapped_snapshot(conn: &Connection) -> Result<FiscalSnapshot, LedgerError> {
    let mut vouchers = Vec::new();
    {
        // The compatibility ordinal is the voucher's permanent creation rank
        // among every voucher ever created (including void tombstones), so
        // voiding or restoring another voucher never moves a reference. It is
        // only a bridge until R6 moves consumers to voucher IDs.
        let mut stmt = conn.prepare(
            "WITH ranked AS (
                 SELECT id, final_no, state, version, content_seq, created_cs, created_idx,
                        last_cs, origin_cs, producer,
                        ROW_NUMBER() OVER (ORDER BY created_cs, created_idx, id) AS creation_rank
                 FROM voucher_registry
             )
             SELECT id, final_no, state, version, content_seq, created_cs, created_idx,
                    last_cs, origin_cs, producer, creation_rank
             FROM ranked WHERE state = 'live' ORDER BY creation_rank",
        )?;
        let registries = stmt
            .query_map([], |r| {
                Ok((
                    RegistryRow {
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
                    },
                    r.get::<_, i64>(10)? as u64,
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
            let body = read_v2_body(&content)?;
            let provenance = StoredProvenance {
                actor: content.actor.clone(),
                natural_key: content.natural_key.clone(),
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
            let _ = body;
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
    // Keep the mapped snapshot's chain head in the legacy shape: content count
    // and content head, while the changeset head remains available in verify_journal.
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
    Ok(out)
}

/// Project a V2 live body into the legacy in-memory `VoucherBody` shape used
/// by reports until R6 replaces the consumer projections. The ordinal is the
/// same ephemeral presentation ordinal as `load_mapped_snapshot`.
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
    // The content id is inside the canonical V2 body; decode strictly by
    // reading it from the body itself after checking against the registry in
    // load_mapped_snapshot. For projection we re-query via the canonical bytes'
    // embedded id using the strict decoder's owner check against that value.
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

#[cfg(test)]
mod journal_crash_tests {
    use super::*;
    use crate::{CreateVoucherRequest, EditableVouchersGate, Ledger, VoidVoucherRequest};
    use aggountant_domain::PolicySet;
    use aggountant_model::{AccountId, AccountKind, Currency, Date, Money, Posting, Side};

    fn eur() -> Currency {
        Currency::new("EUR").unwrap()
    }

    fn draft(amount: &str) -> VoucherDraft {
        let date = Date::parse("2026-01-15").unwrap();
        let posting = |account: &str, side: Side| Posting {
            account: AccountId::new(account).unwrap(),
            amount: Money::parse(amount, eur()).unwrap(),
            side,
            vat_code: None,
        };
        VoucherDraft::new(
            date,
            date,
            "Synthetic crash test".into(),
            vec![posting("7690", Side::Debit), posting("1910", Side::Credit)],
            None,
        )
        .unwrap()
    }

    fn meta(id: &str) -> VoucherChangeMeta {
        VoucherChangeMeta {
            request_id: id.into(),
            actor: VoucherChangeActor {
                kind: "agent".into(),
                id: "test".into(),
            },
            principal: "Esimerkki Oy".into(),
            reason: "crash boundary test".into(),
        }
    }

    fn create_req(id: &str, key: &str, amount: &str) -> CreateVoucherRequest {
        CreateVoucherRequest {
            change: meta(id),
            draft: draft(amount),
            natural_keys: vec![key.into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        }
    }

    #[test]
    fn crash_at_every_accepted_write_boundary_is_all_or_nothing() {
        for point in [1u8, 2, 3, 4] {
            let home = tempfile::tempdir().unwrap();
            let ledger =
                Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            let req = create_req("req-create", "synthetic:1", "100.00");
            set_crash_point(point);
            let result = ledger.create_voucher(&req);
            set_crash_point(0);
            assert!(
                matches!(result, Err(LedgerError::Store(ref msg)) if msg.contains("simulated crash")),
                "point {point}: {result:?}"
            );
            drop(ledger);
            let pending = home.path().join("fiscal.sqlite.journal-checkpoint.pending");
            if point == 2 {
                assert!(
                    pending.exists(),
                    "point {point}: pending should remain before recovery"
                );
            }
            let ledger =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            assert!(
                !pending.exists(),
                "point {point}: pending should be resolved on open"
            );
            let live = ledger.list_journal_live().unwrap();
            if point <= 2 {
                assert!(
                    live.is_empty(),
                    "point {point}: rolled-back create must leave nothing"
                );
            } else {
                assert_eq!(
                    live.len(),
                    1,
                    "point {point}: committed create must be whole"
                );
            }
            assert!(ledger.verify_journal().unwrap().ok, "point {point}");
            // Retrying the same request ID returns the recorded result for a
            // committed change and creates once for a rolled-back one.
            let retry = ledger.create_voucher(&req).unwrap();
            assert_eq!(retry.replayed, point > 2, "point {point}");
            assert_eq!(
                ledger.list_journal_live().unwrap().len(),
                1,
                "point {point}"
            );
            assert!(ledger.verify_journal().unwrap().ok, "point {point}");
        }
    }

    #[test]
    fn crash_at_every_refusal_boundary_changes_only_the_rejection_log() {
        for point in [11u8, 12, 13, 14] {
            let home = tempfile::tempdir().unwrap();
            let ledger =
                Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            let created = ledger
                .create_voucher(&create_req("req-create", "synthetic:1", "100.00"))
                .unwrap();
            let id = VoucherId::parse(&created.vouchers[0].id).unwrap();
            // A stale base version is a domain refusal.
            let stale = VoidVoucherRequest {
                change: meta("req-stale"),
                id: id.clone(),
                base_version: 99,
            };
            set_crash_point(point);
            let result = ledger.void_voucher(&stale);
            set_crash_point(0);
            assert!(result.is_err(), "point {point}");
            drop(ledger);
            let ledger =
                Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
            let rejections = ledger.rejection_count().unwrap();
            if point <= 12 {
                assert_eq!(
                    rejections, 0,
                    "point {point}: uncommitted rejection must vanish"
                );
            } else {
                assert_eq!(rejections, 1, "point {point}: committed rejection is kept");
            }
            assert_eq!(
                ledger.list_journal_live().unwrap().len(),
                1,
                "point {point}"
            );
            assert!(ledger.verify_journal().unwrap().ok, "point {point}");
            // The voucher is still live and voidable with the right base.
            let voided = ledger
                .void_voucher(&VoidVoucherRequest {
                    change: meta("req-void"),
                    id,
                    base_version: 1,
                })
                .unwrap();
            assert_eq!(voided.vouchers[0].state, "void", "point {point}");
            assert!(ledger.verify_journal().unwrap().ok, "point {point}");
        }
    }

    #[test]
    fn pending_checkpoint_ahead_of_uncommitted_store_is_discarded() {
        let home = tempfile::tempdir().unwrap();
        let ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        let req = create_req("req-create", "synthetic:1", "100.00");
        set_crash_point(2);
        let _ = ledger.create_voucher(&req);
        set_crash_point(0);
        drop(ledger);
        let pending = home.path().join("fiscal.sqlite.journal-checkpoint.pending");
        assert!(pending.exists());
        let ledger = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        assert!(!pending.exists());
        assert!(ledger.list_journal_live().unwrap().is_empty());
        // Avoid unused AccountKind warning if imported
        let _ = AccountKind::Expense;
    }
}

#[cfg(test)]
mod review_fix_tests {
    use super::*;
    use crate::{
        CreateVoucherRequest, EditableVouchersGate, Ledger, ReviseVoucherRequest,
        VoidVoucherRequest,
    };
    use aggountant_domain::PolicySet;
    use aggountant_model::{AccountId, Currency, Date, Money, PeriodId, Posting, Side};

    fn posting(account: &str, amount: &str, side: Side) -> Posting {
        Posting {
            account: AccountId::new(account).unwrap(),
            amount: Money::parse(amount, Currency::new("EUR").unwrap()).unwrap(),
            side,
            vat_code: None,
        }
    }

    fn draft(amount: &str) -> VoucherDraft {
        let date = Date::parse("2026-01-15").unwrap();
        VoucherDraft::new(
            date,
            date,
            "Synthetic review fix test".into(),
            vec![
                posting("7690", amount, Side::Debit),
                posting("1910", amount, Side::Credit),
            ],
            None,
        )
        .unwrap()
    }

    fn meta(id: &str) -> VoucherChangeMeta {
        VoucherChangeMeta {
            request_id: id.into(),
            actor: VoucherChangeActor {
                kind: "agent".into(),
                id: "test".into(),
            },
            principal: "Esimerkki Oy".into(),
            reason: "review regression test".into(),
        }
    }

    fn create_req(id: &str, key: &str, amount: &str) -> CreateVoucherRequest {
        CreateVoucherRequest {
            change: meta(id),
            draft: draft(amount),
            natural_keys: vec![key.into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        }
    }

    #[test]
    fn a_second_write_recovers_a_failed_checkpoint_publication_first() {
        let home = tempfile::tempdir().unwrap();
        let ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        // First write commits but its promotion does not run (crash after commit).
        set_crash_point(3);
        let first = ledger.create_voucher(&create_req("req-1", "synthetic:1", "100.00"));
        set_crash_point(0);
        assert!(first.is_err());
        // A second write on the same handle must recover/promote the first
        // pending checkpoint before publishing its own, then roll back itself.
        set_crash_point(2);
        let second = ledger.create_voucher(&create_req("req-2", "synthetic:2", "200.00"));
        set_crash_point(0);
        assert!(second.is_err());
        drop(ledger);
        let ledger = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        let live = ledger.list_journal_live().unwrap();
        assert_eq!(live.len(), 1, "the first acknowledged write must survive");
        assert_eq!(live[0].body.description(), "Synthetic review fix test");
        assert!(ledger.verify_journal().unwrap().ok);
        // The first write retries as recorded; the second can now be created.
        let first_retry = ledger
            .create_voucher(&create_req("req-1", "synthetic:1", "100.00"))
            .unwrap();
        assert!(first_retry.replayed);
        assert_eq!(ledger.list_journal_live().unwrap().len(), 1);
        ledger
            .create_voucher(&create_req("req-2", "synthetic:2", "200.00"))
            .unwrap();
        assert_eq!(ledger.list_journal_live().unwrap().len(), 2);
        assert!(ledger.verify_journal().unwrap().ok);
    }

    #[test]
    fn blank_header_fields_are_refused_before_writing() {
        let home = tempfile::tempdir().unwrap();
        let ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        for (field, value) in [("request_id", ""), ("principal", ""), ("reason", "")] {
            let mut request = create_req("req-ok", "synthetic:ok", "100.00");
            match field {
                "request_id" => request.change.request_id = value.into(),
                "principal" => request.change.principal = value.into(),
                "reason" => request.change.reason = value.into(),
                _ => unreachable!(),
            }
            let err = ledger.create_voucher(&request).unwrap_err();
            assert_eq!(err.error_code(), "INVALID_CHANGE_REQUEST", "{field}: {err}");
        }
        let mut actor = create_req("req-actor", "synthetic:actor", "100.00");
        actor.change.actor.id = " ".into();
        assert_eq!(
            ledger.create_voucher(&actor).unwrap_err().error_code(),
            "INVALID_CHANGE_REQUEST"
        );
        assert_eq!(ledger.rejection_count().unwrap(), 0);
        assert!(ledger.list_journal_live().unwrap().is_empty());
        assert!(ledger.verify_journal().unwrap().ok);
    }

    #[test]
    fn missing_database_with_a_checkpoint_fails_closed_without_overwriting_it() {
        let home = tempfile::tempdir().unwrap();
        let ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        ledger
            .create_voucher(&create_req("req-1", "synthetic:1", "100.00"))
            .unwrap();
        drop(ledger);
        let cp = home.path().join("fiscal.sqlite.journal-checkpoint");
        let before = fs::read(&cp).unwrap();
        for suffix in ["", "-wal", "-shm"] {
            let path = home.path().join(format!("fiscal.sqlite{suffix}"));
            if path.exists() {
                fs::remove_file(path).unwrap();
            }
        }
        let err = match Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled) {
            Ok(_) => panic!("missing database with a checkpoint must fail closed"),
            Err(error) => error,
        };
        assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN");
        assert_eq!(fs::read(&cp).unwrap(), before);
        assert!(!home.path().join("fiscal.sqlite").exists());
    }

    #[test]
    fn promotion_requires_the_pending_file_and_the_sidecar_lock_serializes() {
        let home = tempfile::tempdir().unwrap();
        let ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        let base = home.path().join("fiscal.sqlite");
        drop(ledger);
        assert!(promote_checkpoint(&base).is_err());

        let lock = JournalLock::acquire(&base).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let path = home.path().to_path_buf();
        let handle = std::thread::spawn(move || {
            let result = Ledger::open_with_gate(&path, EditableVouchersGate::Enabled);
            let _ = tx.send(result.is_ok());
        });
        assert!(
            rx.recv_timeout(std::time::Duration::from_millis(150))
                .is_err(),
            "open must wait for the journal sidecar lock"
        );
        drop(lock);
        assert!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap());
        handle.join().unwrap();
    }

    #[test]
    fn storage_failure_during_target_validation_rolls_back_without_rejection() {
        let home = tempfile::tempdir().unwrap();
        let ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        let target = ledger
            .create_voucher(&create_req("req-target", "synthetic:target", "100.00"))
            .unwrap();
        let id = VoucherId::parse(&target.vouchers[0].id).unwrap();
        let view = ledger.journal_voucher(&id).unwrap().unwrap();
        let snapshot = VoucherSnapshot::new(
            id.clone(),
            view.version,
            Hash::parse_hex(&view.content_hash).unwrap(),
        )
        .unwrap();
        drop(ledger);
        {
            let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
            conn.execute_batch(
                "PRAGMA foreign_keys=OFF;
                 DROP TRIGGER voucher_content_no_delete;
                 DROP TRIGGER voucher_content_no_update;
                 DROP TRIGGER voucher_content_contiguous;
                 DROP TRIGGER chain_head_no_delete;
                 DROP TRIGGER chain_head_contiguous;
                 DELETE FROM voucher_content;",
            )
            .unwrap();
        }
        let ledger = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        let err = ledger
            .create_voucher(&CreateVoucherRequest {
                change: meta("req-correction"),
                draft: draft("10.00").with_corrects(snapshot).unwrap(),
                natural_keys: vec!["synthetic:correction".into()],
                producer: "voucher".into(),
                policy_set: PolicySet::default(),
                source_fingerprint: None,
            })
            .unwrap_err();
        assert_eq!(err.error_code(), "STORE_ERROR");
        assert_eq!(ledger.rejection_count().unwrap(), 0);
    }

    #[test]
    fn intent_digest_does_not_depend_on_resolved_chart_version() {
        let draft = draft("100.00");
        let keys = vec!["synthetic:1".to_string()];
        let change = meta("req-1");
        let policy = PolicySet::default();
        let one = JournalInternalChange::Create {
            change: &change,
            draft: &draft,
            natural_keys: &keys,
            producer: "voucher",
            policy_set: &policy,
            source_fingerprint: None,
            chart_version: "chart@v1",
            closing_authority: None,
        };
        let two = JournalInternalChange::Create {
            change: &change,
            draft: &draft,
            natural_keys: &keys,
            producer: "voucher",
            policy_set: &policy,
            source_fingerprint: None,
            chart_version: "chart@v2",
            closing_authority: None,
        };
        assert_eq!(one.intent_digest().unwrap(), two.intent_digest().unwrap());
    }

    fn seed_filed_period(ledger: &Ledger) {
        let period = PeriodId::parse("2026-01").unwrap();
        let auth = ledger.begin_close(&period, "close-run", "test").unwrap();
        let approval = ledger.period_close_approval(&period).unwrap();
        let change = VoucherChangeMeta {
            request_id: "seed-close".into(),
            actor: VoucherChangeActor {
                kind: "system".into(),
                id: "test".into(),
            },
            principal: "Esimerkki Oy".into(),
            reason: "seed filed period".into(),
        };
        ledger
            .seal_period_with_approval(&period, &auth, &approval, &change)
            .unwrap();
        let filing = ledger
            .acquire_filing_authority(&period, "file-run")
            .unwrap();
        ledger
            .file_vat(&period, &filing, "sent-hash", "test")
            .unwrap();
    }

    #[test]
    fn vat_corrections_are_creation_only_and_period_state_is_verified() {
        let home = tempfile::tempdir().unwrap();
        let ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        seed_filed_period(&ledger);
        assert!(ledger.verify_journal().unwrap().ok);

        let period = PeriodId::parse("2026-01").unwrap();
        let date = Date::parse("2026-02-15").unwrap();
        let correction_draft = VoucherDraft::new(
            date,
            date,
            "Synthetic VAT correction".into(),
            vec![
                posting("7690", "10.00", Side::Debit),
                posting("1910", "10.00", Side::Credit),
            ],
            None,
        )
        .unwrap()
        .with_corrects_vat_period(period)
        .unwrap();
        let correction = ledger
            .create_voucher(&CreateVoucherRequest {
                change: meta("req-correction"),
                draft: correction_draft.clone(),
                natural_keys: vec!["synthetic:vat-correction".into()],
                producer: "voucher".into(),
                policy_set: PolicySet::default(),
                source_fingerprint: None,
            })
            .unwrap();
        let id = VoucherId::parse(&correction.vouchers[0].id).unwrap();

        let revise = ledger
            .revise_voucher(&ReviseVoucherRequest {
                change: meta("req-revise-vat"),
                id: id.clone(),
                base_version: 1,
                draft: draft("20.00"),
                policy_set: PolicySet::default(),
            })
            .unwrap_err();
        assert_eq!(revise.error_code(), "VOUCHER_STATE_CONFLICT");
        let void = ledger
            .void_voucher(&VoidVoucherRequest {
                change: meta("req-void-vat"),
                id: id.clone(),
                base_version: 1,
            })
            .unwrap_err();
        assert_eq!(void.error_code(), "VOUCHER_STATE_CONFLICT");
        let ordinary_date = Date::parse("2026-03-15").unwrap();
        let ordinary_draft = VoucherDraft::new(
            ordinary_date,
            ordinary_date,
            "Synthetic ordinary voucher".into(),
            vec![
                posting("7690", "50.00", Side::Debit),
                posting("1910", "50.00", Side::Credit),
            ],
            None,
        )
        .unwrap();
        ledger
            .create_voucher(&CreateVoucherRequest {
                change: meta("req-ordinary"),
                draft: ordinary_draft,
                natural_keys: vec!["synthetic:ordinary".into()],
                producer: "voucher".into(),
                policy_set: PolicySet::default(),
                source_fingerprint: None,
            })
            .unwrap();
        assert!(ledger.verify_journal().unwrap().ok);

        // Tampering a materialized period row without its transition log must
        // fail journal verification, not pass as a valid open period.
        drop(ledger);
        let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
        conn.execute(
            "UPDATE period SET state = 'Open' WHERE period_id = '2026-01'",
            [],
        )
        .unwrap();
        drop(conn);
        let ledger = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
        let err = ledger.verify_journal().unwrap_err();
        assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN");
    }
}
