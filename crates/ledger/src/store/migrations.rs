//! `PRAGMA user_version` schema-migration framework for the ledger's SQLite
//! stores (the `fiscal` DB and the `pii` masterdata DB), plus the company-home
//! backup that the explicit fiscal migration verifies before it starts.
//!
//! **Why this exists.** Both stores previously created their schema with a batch
//! of `CREATE TABLE IF NOT EXISTS` on every open. That is fine for a *fresh*
//! home, but `IF NOT EXISTS` is a no-op against an already-existing table: it can
//! never add a *column* to a DB created by an older slice. This framework
//! replaces the ambient `IF NOT EXISTS` schema with an ordered, versioned list
//! of migrations stamped into the database header via `PRAGMA user_version`.
//!
//! **The model.** Each store owns a `&[Migration]` list. `version` is the
//! `user_version` the database is left at *after* the migration's `sql` runs; the
//! list is contiguous, starting at 1. All pending migrations run inside **one**
//! `BEGIN IMMEDIATE` transaction with foreign keys switched off before the
//! transaction starts. After their SQL, the framework runs
//! `PRAGMA foreign_key_check` and the store's verification hook, and only then
//! stamps `PRAGMA user_version` to the latest version and commits. A failure or
//! crash before commit leaves the database at its old version, never
//! half-migrated; a re-run can migrate again. Two concurrent openers cannot both
//! apply the same migration: the second blocks on the writer lock, re-reads the
//! version and skips what already advanced.
//!
//! **Explicit migration.** A normal store open never migrates an old store. It
//! checks the version before any write and refuses an older schema with
//! [`crate::LedgerError::StoreMigrationRequired`], which names the explicit
//! `aggountant home migrate` command. A fresh DB (`user_version == 0`, no
//! tables) is initialized by `init` without a separate step.
//!
//! **Adding a migration.** Never edit a landed migration's `sql` (existing DBs
//! have already run it and will not re-run it). Append a new entry with the next
//! version and an `ALTER TABLE`/`CREATE TABLE`/`CREATE INDEX` batch. A step that
//! needs SQLite's table-rebuild procedure sets `rebuilds_tables`; the framework
//! already runs every migration with foreign keys off and checks them before
//! commit. v1 is the baseline that a fresh home initializes to; from v2 onward,
//! migrations describe *changes*.
//!
//! **Baseline + legacy homes.** v1 captures the schema *as it stands today*
//! including columns that landed inline in earlier slices. A `user_version == 0`
//! database that already contains application tables predates this framework
//! and is refused with an actionable error; the refusal never suggests resetting
//! the home. A truly fresh DB (`user_version == 0`, no tables) initializes to v1.
//!
//! Connection-level PRAGMAs (`journal_mode`, `synchronous`, `foreign_keys`,
//! `busy_timeout`) are **not** migrations — they are per-connection settings the
//! store applies on every open around [`apply`].

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use aggountant_model::Hash;
use rusqlite::backup::Backup;
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use serde::Serialize;

use crate::error::LedgerError;

/// One forward-only schema migration. `version` is the `PRAGMA user_version` the
/// database is stamped with after `sql` runs; `sql` is a batch of DDL statements
/// (no connection-level PRAGMAs, no transaction-control statements — `apply`
/// wraps the batch in a transaction and relies on that framing).
#[derive(Clone, Copy)]
pub(crate) struct Migration {
    pub version: i32,
    pub description: &'static str,
    /// True for a step that rebuilds a table with SQLite's twelve-step
    /// procedure. Every migration runs with foreign keys off and is checked
    /// before commit; the flag also tells the migration plan what the step does.
    pub rebuilds_tables: bool,
    pub sql: &'static str,
}

/// One pending schema step, as the migration plan reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoreMigrationStep {
    pub version: i32,
    /// `"additive"` or `"rebuild"`.
    pub kind: &'static str,
    pub description: &'static str,
}

/// What an old fiscal store needs before this binary can open it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoreMigrationPlan {
    pub from_version: i32,
    pub to_version: i32,
    pub steps: Vec<StoreMigrationStep>,
}

/// The result of an explicit fiscal store migration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoreMigrationApplied {
    pub from_version: i32,
    pub to_version: i32,
    pub steps: Vec<StoreMigrationStep>,
}

/// The schema version a store is at after every migration in `migrations` has
/// run: what this binary writes and the newest it opens.
pub(crate) const fn latest_version(migrations: &[Migration]) -> i32 {
    match migrations.last() {
        Some(m) => m.version,
        None => 0,
    }
}

fn validate_contiguous(label: &str, migrations: &[Migration]) -> Result<(), LedgerError> {
    // The list must be contiguous starting at 1: a duplicate or gap would make the
    // "apply everything above current" fold ambiguous. This guards the constant at
    // the callsite against a future editing mistake, in release too.
    for (i, m) in migrations.iter().enumerate() {
        let expected = i as i32 + 1;
        if m.version != expected {
            return Err(LedgerError::Store(format!(
                "{label} migration list must be contiguous starting at 1: \
                 position {i} expected v{expected}, found v{}",
                m.version
            )));
        }
    }
    Ok(())
}

pub(crate) fn pre_framework_error(label: &str) -> LedgerError {
    LedgerError::Store(format!(
        "{label} database predates the schema-migration framework \
         (user_version 0 with existing tables) and may be missing columns \
         this binary reads, so it was not opened and nothing was changed. \
         {KEEP_THE_HOME} wrote it."
    ))
}

/// The pending steps from `current` to the latest migration, refusing a negative,
/// newer or pre-framework store. `has_application_tables` distinguishes a fresh
/// empty database (`user_version == 0`, no tables) from a pre-framework home.
pub(crate) fn plan(
    label: &str,
    migrations: &[Migration],
    current: i32,
    has_application_tables: bool,
) -> Result<StoreMigrationPlan, LedgerError> {
    validate_contiguous(label, migrations)?;
    let latest = latest_version(migrations);
    check_version_range(label, current, latest)?;
    if current == 0 && has_application_tables {
        return Err(pre_framework_error(label));
    }
    let steps = migrations
        .iter()
        .filter(|m| m.version > current)
        .map(|m| StoreMigrationStep {
            version: m.version,
            kind: if m.rebuilds_tables {
                "rebuild"
            } else {
                "additive"
            },
            description: m.description,
        })
        .collect();
    Ok(StoreMigrationPlan {
        from_version: current,
        to_version: latest,
        steps,
    })
}

/// Bring `conn`'s schema up to the latest `migrations` version. `label` names the
/// store in error messages (`"fiscal"` / `"pii"`).
///
/// Refuses: (a) a migration list that is not contiguous starting at 1 — a
/// programming error; (b) a database whose `user_version` is *newer* than this
/// binary's latest migration (a downgrade); (c) a corrupt/foreign negative
/// `user_version`; and (d) a `user_version == 0` database that already holds
/// application tables — a home that predates this framework, which is refused
/// rather than silently stamped to v1 (see the module docs).
///
/// All pending migrations run in a single `IMMEDIATE` transaction with foreign
/// keys off. Their SQL is followed by `PRAGMA foreign_key_check` and the
/// caller's verification hook before the version is stamped and the
/// transaction commits. An already-current database takes the lock-free fast
/// path and performs no writes.
pub(crate) fn apply(
    conn: &mut Connection,
    label: &str,
    migrations: &[Migration],
) -> Result<(), LedgerError> {
    apply_with_verifier(conn, label, migrations, &|_| Ok(()))
}

/// As [`apply`], plus a store-specific verification run inside the migration
/// transaction after the SQL and before the version stamp. For the fiscal store
/// this is the full voucher-chain verification, so a migration can never commit
/// a chain its own logic broke.
pub(crate) fn apply_with_verifier(
    conn: &mut Connection,
    label: &str,
    migrations: &[Migration],
    verify: &dyn Fn(&Connection) -> Result<(), LedgerError>,
) -> Result<(), LedgerError> {
    validate_contiguous(label, migrations)?;
    let latest = latest_version(migrations);

    // Fast path: a cheap unlocked read. If the DB is already current (the common
    // steady-state open), do nothing and take no write lock. Downgrade/corruption
    // is caught here too, before we would otherwise mutate the file.
    let current: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    check_version_range(label, current, latest)?;
    if current == latest {
        return Ok(());
    }

    // Foreign keys must be OFF before the transaction begins: the pragma is a
    // no-op inside a transaction, and a table-rebuild step cannot drop a parent
    // table safely while enforcement is on.
    conn.pragma_update(None, "foreign_keys", false)?;
    let fk_enabled: bool = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
    if fk_enabled {
        return Err(LedgerError::Store(format!(
            "{label} migration refused: foreign_keys could not be switched off before the transaction"
        )));
    }

    // Work to do → take the writer lock up front (IMMEDIATE), then re-read the
    // version under the lock. A concurrent opener that raced us to here will have
    // committed its migrations before we acquire the lock, so our re-read sees the
    // advanced version and we skip whatever it already applied — no double-apply of
    // a non-idempotent `ALTER TABLE`.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current: i32 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    check_version_range(label, current, latest)?;
    if current == latest {
        return Ok(());
    }
    if current == 0 {
        // A user_version of 0 with application tables already present is a home
        // created before this framework existed. v1's `IF NOT EXISTS` would no-op
        // over such tables and stamp it "current" while columns added inline in
        // later slices stay missing. Refuse loudly instead and leave the file
        // untouched (see module docs).
        let table_count: i64 = tx.query_row(
            "SELECT count(*) FROM sqlite_master \
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            [],
            |r| r.get(0),
        )?;
        if table_count > 0 {
            return Err(pre_framework_error(label));
        }
    }

    for m in migrations.iter().filter(|m| m.version > current) {
        tx.execute_batch(m.sql).map_err(|e| {
            LedgerError::Store(format!("{label} migration v{} failed: {e}", m.version))
        })?;
    }

    // Foreign-key and store-specific verification happen before the version is
    // stamped, so a failed check rolls back the SQL and leaves the old version
    // current and the old store usable.
    verify_foreign_keys(&tx, label)?;
    verify(&tx)?;

    if let Some(last) = migrations.last() {
        // `user_version` lives in the DB header and is transactional with the DDL
        // above, so the schema and the version it names commit together. It is
        // stamped only after every check passed. It cannot be a bound parameter;
        // `pragma_update` formats the i32 itself.
        tx.pragma_update(None, "user_version", last.version)
            .map_err(|e| {
                LedgerError::Store(format!(
                    "{label} migration v{} version-stamp failed: {e}",
                    last.version
                ))
            })?;
    }
    tx.commit()
        .map_err(|e| LedgerError::Store(format!("{label} migration commit failed: {e}")))?;
    Ok(())
}

fn verify_foreign_keys(conn: &Connection, label: &str) -> Result<(), LedgerError> {
    let mut stmt = conn.prepare("PRAGMA foreign_key_check")?;
    let mut rows = stmt.query([])?;
    if let Some(row) = rows.next()? {
        let table: String = row.get(0)?;
        let parent: String = row.get(2)?;
        return Err(LedgerError::Store(format!(
            "{label} migration left a foreign-key violation in table {table} referencing {parent}"
        )));
    }
    Ok(())
}

/// The safe course every store refusal names. A store may hold a company's live
/// books (sealed vouchers, filed returns, employee and claimant records), and the
/// error JSON is what an agent reads and may act on, so a refusal never suggests
/// resetting, deleting or editing the home.
const KEEP_THE_HOME: &str = "Do not modify, delete or reset this home: it may hold the \
     company's live books. Open it with the aggountant version that";

/// Reject a `user_version` outside the accepted range `[0, latest]`: a negative
/// value (corrupt or foreign metadata) or one newer than this binary knows (a
/// downgrade we will not silently run an old code path against).
pub(crate) fn check_version_range(
    label: &str,
    current: i32,
    latest: i32,
) -> Result<(), LedgerError> {
    if current < 0 {
        return Err(LedgerError::Store(format!(
            "{label} database has a negative user_version ({current}) — corrupt or \
             not an aggountant database; refusing to open, nothing was changed"
        )));
    }
    if current > latest {
        return Err(LedgerError::Store(format!(
            "{label} database schema is v{current} but this binary only knows up to \
             v{latest} — the database was written by a newer aggountant, so it was not \
             opened and nothing was changed. {KEEP_THE_HOME} wrote it, or a newer one."
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Company-home backup for the explicit store migration
// ---------------------------------------------------------------------------

/// The SQLite stores a company home may hold, relative to the home root. Each
/// is backed up through SQLite's online backup API so committed WAL content is
/// part of the copy and no sidecar file needs to be kept consistent.
const HOME_SQLITE_STORES: &[(&str, &str)] = &[
    ("fiscal.sqlite", "fiscal"),
    ("masterdata/pii.sqlite", "pii"),
    ("integration/outbox/outbox.db", "outbox"),
];

fn is_store_file(rel: &str) -> bool {
    HOME_SQLITE_STORES.iter().any(|(store, _)| {
        rel == *store
            || rel.strip_prefix(store).is_some_and(|rest| {
                rest.starts_with("-wal") || rest.starts_with("-shm") || rest.starts_with("-journal")
            })
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TreeKind {
    Dir,
    File(u64),
    Symlink(PathBuf),
}

fn relative_key(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn collect_tree(
    root: &Path,
    rel: &Path,
    entries: &mut BTreeMap<String, TreeKind>,
) -> Result<(), LedgerError> {
    let dir = if rel.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    let mut names = fs::read_dir(&dir)
        .map_err(|e| LedgerError::BackupFailed(format!("could not read {}: {e}", dir.display())))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| LedgerError::BackupFailed(format!("could not list {}: {e}", dir.display())))?;
    names.sort_by_key(|entry| entry.file_name());
    for entry in names {
        let child_rel = rel.join(entry.file_name());
        let key = relative_key(&child_rel);
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).map_err(|e| {
            LedgerError::BackupFailed(format!("could not inspect {}: {e}", path.display()))
        })?;
        let file_type = metadata.file_type();
        if file_type.is_file() && is_store_file(&key) {
            continue;
        }
        if file_type.is_dir() {
            entries.insert(key, TreeKind::Dir);
            collect_tree(root, &child_rel, entries)?;
        } else if file_type.is_file() {
            entries.insert(key, TreeKind::File(metadata.len()));
        } else if file_type.is_symlink() {
            let target = fs::read_link(&path).map_err(|e| {
                LedgerError::BackupFailed(format!("could not read symlink {}: {e}", path.display()))
            })?;
            entries.insert(key, TreeKind::Symlink(target));
        } else {
            return Err(LedgerError::BackupFailed(format!(
                "cannot back up {}: only directories, files and symlinks are supported",
                path.display()
            )));
        }
    }
    Ok(())
}

fn partial_path(final_path: &Path) -> PathBuf {
    let mut name = final_path.as_os_str().to_os_string();
    name.push(".partial");
    name.into()
}

/// Choose a free backup directory path for `home`. The path is outside the
/// home; without `backup_dir` it is a sibling named after the home.
pub(crate) fn backup_destination(
    home: &Path,
    backup_dir: Option<&Path>,
    from_version: i32,
    to_version: i32,
) -> Result<PathBuf, LedgerError> {
    let home = fs::canonicalize(home).map_err(|e| {
        LedgerError::BackupFailed(format!(
            "could not resolve home {} for backup: {e}",
            home.display()
        ))
    })?;
    let parent = match backup_dir {
        Some(dir) => {
            let meta = fs::metadata(dir).map_err(|e| {
                LedgerError::BackupFailed(format!(
                    "backup directory {} is not usable: {e}",
                    dir.display()
                ))
            })?;
            if !meta.is_dir() {
                return Err(LedgerError::BackupFailed(format!(
                    "backup path {} is not a directory",
                    dir.display()
                )));
            }
            fs::canonicalize(dir).map_err(|e| {
                LedgerError::BackupFailed(format!(
                    "could not resolve backup directory {}: {e}",
                    dir.display()
                ))
            })?
        }
        None => home
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| {
                LedgerError::BackupFailed(format!(
                    "home {} has no parent directory for its backup",
                    home.display()
                ))
            })?
            .to_path_buf(),
    };
    let home_name = home
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .unwrap_or("aggountant-home");
    let base = format!("{home_name}-backup-v{from_version}-to-v{to_version}");
    for suffix in 1..=10_000u32 {
        let name = if suffix == 1 {
            base.clone()
        } else {
            format!("{base}-{suffix}")
        };
        let candidate = parent.join(name);
        if candidate.starts_with(&home) || home.starts_with(&candidate) {
            return Err(LedgerError::BackupFailed(format!(
                "backup destination {} must be outside the company home {}",
                candidate.display(),
                home.display()
            )));
        }
        if fs::symlink_metadata(&candidate).is_err()
            && fs::symlink_metadata(partial_path(&candidate)).is_err()
        {
            return Ok(candidate);
        }
    }
    Err(LedgerError::BackupFailed(format!(
        "no free backup directory name under {}",
        parent.display()
    )))
}

fn table_counts(conn: &Connection) -> Result<Vec<(String, i64)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT name FROM sqlite_master \
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .map_err(|e| e.to_string())?;
    let names = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for name in names {
        let quoted = name.replace('"', "\"\"");
        let count: i64 = conn
            .query_row(&format!("SELECT count(*) FROM \"{quoted}\""), [], |r| {
                r.get(0)
            })
            .map_err(|e| e.to_string())?;
        out.push((name, count));
    }
    Ok(out)
}

fn hash_blob(blob: &[u8]) -> Result<Hash, String> {
    let bytes: [u8; 32] = blob
        .try_into()
        .map_err(|_| format!("hash blob is {} bytes, expected 32", blob.len()))?;
    Ok(Hash::from_bytes(bytes))
}

/// Verify a fiscal backup's voucher chain using only the columns present in
/// every schema version, so an old store's backup can be checked before a
/// migration without requiring the current schema's columns.
fn verify_fiscal_backup_chain(conn: &Connection) -> Result<usize, String> {
    let mut stmt = conn
        .prepare(
            "SELECT number, prev_hash, hash, canonical_bytes, chart_version
             FROM vouchers ORDER BY number ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, u64>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, Vec<u8>>(2)?,
                r.get::<_, Vec<u8>>(3)?,
                r.get::<_, String>(4)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut prev = Hash::zero();
    let mut count = 0u64;
    let offset = super::sqlite_fiscal::test_number_offset();
    let mut first_number: Option<u64> = None;
    for row in rows {
        let (number, prev_blob, stored_hash, canonical, chart_version) =
            row.map_err(|e| e.to_string())?;
        let expected_number = match first_number {
            None => {
                if number != 1 && number != 1 + offset {
                    return Err(format!(
                        "gap or out-of-order: expected first voucher 1, found {number}"
                    ));
                }
                first_number = Some(number);
                number
            }
            Some(first) => first + count,
        };
        if number != expected_number {
            return Err(format!(
                "gap or out-of-order: expected voucher {expected_number}, found {number}"
            ));
        }
        let prev_hash = hash_blob(&prev_blob)?;
        if prev_hash != prev {
            return Err(format!(
                "voucher {number} prev_hash does not chain onto voucher {}",
                number.saturating_sub(1)
            ));
        }
        let hash = hash_blob(&stored_hash)?;
        let body = aggountant_wire::verify_voucher(&canonical, &prev, &hash)
            .map_err(|e| format!("voucher {number} does not verify: {e}"))?;
        if body.number() != number {
            return Err(format!(
                "voucher row {number} holds a canonical body numbered {}",
                body.number()
            ));
        }
        if body.chart_version() != chart_version {
            return Err(format!(
                "voucher {number} chart_version column disagrees with the hashed body"
            ));
        }
        prev = hash;
        count += 1;
    }
    let (head_blob, head_num): (Vec<u8>, u64) = conn
        .query_row(
            "SELECT head_hash, head_num FROM chain_head WHERE series = 'main'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| e.to_string())?;
    let head_hash = hash_blob(&head_blob)?;
    let expected_head = match first_number {
        Some(first) => first + count - 1,
        None if head_num == 0 || head_num == offset => head_num,
        None => {
            return Err(format!(
                "chain head ({head_num}, {}) does not match an empty chain",
                head_hash.to_hex()
            ))
        }
    };
    if head_num != expected_head || head_hash != prev {
        return Err(format!(
            "chain head ({head_num}, {}) does not match the walked chain ({expected_head}, {})",
            head_hash.to_hex(),
            prev.to_hex()
        ));
    }
    usize::try_from(count).map_err(|_| "voucher count does not fit".to_string())
}

fn verify_sqlite_backup(
    dest: &Path,
    label: &str,
    expected_version: i32,
    expected_counts: &[(String, i64)],
    verify_fiscal_chain: bool,
) -> Result<(), String> {
    let conn = Connection::open_with_flags(dest, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("could not open backup of {label}: {e}"))?;
    let version: i32 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|e| format!("could not read backup schema version: {e}"))?;
    if version != expected_version {
        return Err(format!(
            "backup schema version {version} differs from source version {expected_version}"
        ));
    }
    let mut stmt = conn
        .prepare("PRAGMA integrity_check")
        .map_err(|e| e.to_string())?;
    let checks = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    if checks != ["ok"] {
        return Err(format!(
            "backup integrity check failed: {}",
            checks.join("; ")
        ));
    }
    drop(stmt);
    let mut fk = conn
        .prepare("PRAGMA foreign_key_check")
        .map_err(|e| e.to_string())?;
    let mut rows = fk.query([]).map_err(|e| e.to_string())?;
    if let Some(row) = rows.next().map_err(|e| e.to_string())? {
        let table: String = row.get(0).map_err(|e| e.to_string())?;
        return Err(format!("backup has a foreign-key violation in {table}"));
    }
    drop(rows);
    drop(fk);
    let counts = table_counts(&conn)?;
    if counts != expected_counts {
        return Err("backup table row counts differ from the source".to_string());
    }
    if verify_fiscal_chain {
        verify_fiscal_backup_chain(&conn)
            .map_err(|e| format!("backup voucher chain does not verify: {e}"))?;
    }
    Ok(())
}

fn backup_sqlite_store(
    src: &Path,
    dest: &Path,
    label: &str,
    verify_fiscal_chain: bool,
) -> Result<(), LedgerError> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            LedgerError::BackupFailed(format!(
                "could not create backup directory {}: {e}",
                parent.display()
            ))
        })?;
    }
    let source = Connection::open(src).map_err(|e| {
        LedgerError::BackupFailed(format!("could not open {} for backup: {e}", src.display()))
    })?;
    source
        .busy_timeout(Duration::from_millis(5000))
        .map_err(|e| LedgerError::BackupFailed(format!("could not set busy timeout: {e}")))?;
    let expected_version: i32 = source
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|e| {
            LedgerError::BackupFailed(format!(
                "could not read schema version of {}: {e}",
                src.display()
            ))
        })?;
    let expected_counts = table_counts(&source).map_err(|e| {
        LedgerError::BackupFailed(format!(
            "could not read tables of {} for backup verification: {e}",
            src.display()
        ))
    })?;
    let mut destination = Connection::open(dest).map_err(|e| {
        LedgerError::BackupFailed(format!("could not create backup {}: {e}", dest.display()))
    })?;
    {
        let backup = Backup::new(&source, &mut destination).map_err(|e| {
            LedgerError::BackupFailed(format!("could not start backup of {label}: {e}"))
        })?;
        backup
            .run_to_completion(1024, Duration::from_millis(10), None)
            .map_err(|e| LedgerError::BackupFailed(format!("backup of {label} failed: {e}")))?;
    }
    // A backup is a self-contained file; fold any WAL flag out of its header so
    // it opens without sidecars in the backup directory.
    let _: String = destination
        .query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))
        .map_err(|e| {
            LedgerError::BackupFailed(format!("could not finalize backup of {label}: {e}"))
        })?;
    drop(destination);
    drop(source);
    verify_sqlite_backup(
        dest,
        label,
        expected_version,
        &expected_counts,
        verify_fiscal_chain,
    )
    .map_err(|e| {
        LedgerError::BackupUnverified(format!(
            "backup of {label} at {} was not verified: {e}",
            dest.display()
        ))
    })
}

fn verify_tree(
    staging: &Path,
    source_manifest: &mut BTreeMap<String, TreeKind>,
    store_rels: &[String],
) -> Result<(), String> {
    fn walk(
        root: &Path,
        rel: &Path,
        manifest: &mut BTreeMap<String, TreeKind>,
    ) -> Result<(), String> {
        let dir = if rel.as_os_str().is_empty() {
            root.to_path_buf()
        } else {
            root.join(rel)
        };
        let mut entries = fs::read_dir(&dir)
            .map_err(|e| format!("could not read backup directory {}: {e}", dir.display()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let child_rel = rel.join(entry.file_name());
            let key = relative_key(&child_rel);
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if metadata.file_type().is_file() && is_store_file(&key) {
                continue;
            }
            let actual = if metadata.file_type().is_dir() {
                TreeKind::Dir
            } else if metadata.file_type().is_file() {
                TreeKind::File(metadata.len())
            } else if metadata.file_type().is_symlink() {
                TreeKind::Symlink(fs::read_link(&path).map_err(|e| e.to_string())?)
            } else {
                return Err(format!(
                    "unexpected file type in backup: {}",
                    path.display()
                ));
            };
            match manifest.remove(&key) {
                Some(expected) if expected == actual => {}
                Some(expected) => {
                    return Err(format!(
                        "backup entry {key} differs from its source ({expected:?} vs {actual:?})"
                    ))
                }
                None => return Err(format!("unexpected file in backup: {key}")),
            }
            if metadata.file_type().is_dir() {
                walk(root, &child_rel, manifest)?;
            }
        }
        Ok(())
    }
    walk(staging, Path::new(""), source_manifest)?;
    if !source_manifest.is_empty() {
        let missing = source_manifest.keys().cloned().collect::<Vec<_>>();
        return Err(format!(
            "backup is missing source entries: {}",
            missing.join(", ")
        ));
    }
    for rel in store_rels {
        let path = staging.join(rel);
        if !path
            .symlink_metadata()
            .is_ok_and(|meta| meta.file_type().is_file())
        {
            return Err(format!("backup is missing SQLite store {rel}"));
        }
    }
    Ok(())
}

fn create_symlink(target: &Path, dest: &Path) -> Result<(), LedgerError> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, dest).map_err(|e| {
            LedgerError::BackupFailed(format!(
                "could not create backup symlink {}: {e}",
                dest.display()
            ))
        })
    }
    #[cfg(not(unix))]
    {
        let _ = (target, dest);
        Err(LedgerError::BackupFailed(
            "backups with symlinks are not supported on this platform".into(),
        ))
    }
}

/// Back up the whole company home to a new directory and verify it before
/// returning its path. The backup is staged as `<destination>.partial` and only
/// renamed into place after verification; a caught failure removes the staging
/// directory and leaves the home unchanged.
pub(crate) fn backup_home_for_migration(
    home: &Path,
    backup_dir: Option<&Path>,
    from_version: i32,
    to_version: i32,
) -> Result<PathBuf, LedgerError> {
    let final_path = backup_destination(home, backup_dir, from_version, to_version)?;
    let staging = partial_path(&final_path);
    fs::create_dir(&staging).map_err(|e| {
        LedgerError::BackupFailed(format!(
            "could not create backup staging directory {}: {e}",
            staging.display()
        ))
    })?;
    let result = (|| {
        // The fiscal store is required; PII and outbox stores exist only when
        // the home has used those features.
        let mut present_stores = Vec::new();
        for (rel, label) in HOME_SQLITE_STORES {
            let src = home.join(rel);
            match fs::symlink_metadata(&src) {
                Ok(meta) if meta.file_type().is_file() => {
                    present_stores.push((rel.to_string(), *label));
                }
                Ok(_) => {
                    return Err(LedgerError::BackupFailed(format!(
                        "{} is not a regular file and cannot be backed up as a store",
                        src.display()
                    )))
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(LedgerError::BackupFailed(format!(
                        "could not inspect {}: {e}",
                        src.display()
                    )))
                }
            }
        }
        if !present_stores.iter().any(|(_, label)| *label == "fiscal") {
            return Err(LedgerError::BackupFailed(format!(
                "fiscal store is missing from {}",
                home.display()
            )));
        }

        let mut manifest = BTreeMap::new();
        collect_tree(home, Path::new(""), &mut manifest)?;
        for (rel, kind) in &manifest {
            let src = home.join(rel);
            let dest = staging.join(rel);
            match kind {
                TreeKind::Dir => {
                    fs::create_dir_all(&dest).map_err(|e| {
                        LedgerError::BackupFailed(format!(
                            "could not create backup directory {}: {e}",
                            dest.display()
                        ))
                    })?;
                }
                TreeKind::File(_) => {
                    if let Some(parent) = dest.parent() {
                        fs::create_dir_all(parent).map_err(|e| {
                            LedgerError::BackupFailed(format!(
                                "could not create backup directory {}: {e}",
                                parent.display()
                            ))
                        })?;
                    }
                    fs::copy(&src, &dest).map_err(|e| {
                        LedgerError::BackupFailed(format!(
                            "could not copy {} into backup: {e}",
                            src.display()
                        ))
                    })?;
                }
                TreeKind::Symlink(target) => {
                    if let Some(parent) = dest.parent() {
                        fs::create_dir_all(parent).map_err(|e| {
                            LedgerError::BackupFailed(format!(
                                "could not create backup directory {}: {e}",
                                parent.display()
                            ))
                        })?;
                    }
                    create_symlink(target, &dest)?;
                }
            }
        }
        let store_rels: Vec<String> = present_stores.iter().map(|(rel, _)| rel.clone()).collect();
        for (rel, label) in &present_stores {
            backup_sqlite_store(
                &home.join(rel),
                &staging.join(rel),
                label,
                *label == "fiscal",
            )?;
        }
        verify_tree(&staging, &mut manifest, &store_rels).map_err(|e| {
            LedgerError::BackupUnverified(format!(
                "backup at {} was not verified: {e}",
                staging.display()
            ))
        })?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    fs::rename(&staging, &final_path).map_err(|e| {
        let _ = fs::remove_dir_all(&staging);
        LedgerError::BackupFailed(format!(
            "could not move verified backup {} into place at {}: {e}",
            staging.display(),
            final_path.display()
        ))
    })?;
    Ok(final_path)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn user_version(conn: &Connection) -> i32 {
        conn.query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap()
    }

    fn column_names(conn: &Connection, table: &str) -> Vec<String> {
        let mut stmt = conn
            .prepare(&format!("PRAGMA table_info({table})"))
            .unwrap();
        stmt.query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    /// A store refusal must not advise resetting, deleting or recreating the home:
    /// the store may hold live books and an agent acts on the message. The only
    /// mention of a reset allowed is the prohibition [`KEEP_THE_HOME`] states.
    pub(crate) fn assert_refusal_gives_no_reset_advice(message: &str) {
        let rest = message
            .replace("Do not modify, delete or reset this home", "")
            .to_lowercase();
        for advice in [
            "reset",
            "resettable",
            "delete",
            "remove",
            "recreate",
            "re-run init",
            "start over",
        ] {
            assert!(
                !rest.contains(advice),
                "store refusal advises `{advice}`: {message}"
            );
        }
    }

    const V1: Migration = Migration {
        version: 1,
        description: "baseline test table",
        rebuilds_tables: false,
        sql: "CREATE TABLE IF NOT EXISTS t(a TEXT NOT NULL);",
    };
    const V2: Migration = Migration {
        version: 2,
        description: "add a column",
        rebuilds_tables: false,
        sql: "ALTER TABLE t ADD COLUMN b TEXT;",
    };

    #[test]
    fn fresh_database_reaches_the_latest_version() {
        let mut conn = Connection::open_in_memory().unwrap();
        assert_eq!(user_version(&conn), 0);
        apply(&mut conn, "test", &[V1, V2]).unwrap();
        assert_eq!(user_version(&conn), 2);
        assert_eq!(column_names(&conn, "t"), vec!["a", "b"]);
    }

    #[test]
    fn reapplying_an_up_to_date_database_is_a_noop() {
        let mut conn = Connection::open_in_memory().unwrap();
        apply(&mut conn, "test", &[V1, V2]).unwrap();
        conn.execute("INSERT INTO t(a, b) VALUES('x', 'y')", [])
            .unwrap();
        // Second open must not error and must not disturb data.
        apply(&mut conn, "test", &[V1, V2]).unwrap();
        assert_eq!(user_version(&conn), 2);
        let row: (String, String) = conn
            .query_row("SELECT a, b FROM t", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(row, ("x".into(), "y".into()));
    }

    /// The core scenario from the issue: a DB created by an older slice (only v1
    /// applied) gains a *column* when opened by code that knows v2 — the thing
    /// `CREATE TABLE IF NOT EXISTS` could never do.
    #[test]
    fn an_older_database_gains_a_new_column_on_upgrade() {
        let mut conn = Connection::open_in_memory().unwrap();
        // Simulate the old home: only v1 exists at build time.
        apply(&mut conn, "test", &[V1]).unwrap();
        assert_eq!(user_version(&conn), 1);
        conn.execute("INSERT INTO t(a) VALUES('kept')", []).unwrap();
        assert_eq!(column_names(&conn, "t"), vec!["a"]);

        // New binary ships v2; opening the same DB migrates it in place.
        apply(&mut conn, "test", &[V1, V2]).unwrap();
        assert_eq!(user_version(&conn), 2);
        assert_eq!(column_names(&conn, "t"), vec!["a", "b"]);
        // Pre-existing rows survive; the new column defaults to NULL.
        let (a, b): (String, Option<String>) = conn
            .query_row("SELECT a, b FROM t", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(a, "kept");
        assert_eq!(b, None);
    }

    /// A migration whose batch fails *after* an earlier statement succeeded must
    /// roll back the whole batch — the created object AND the version bump — not
    /// leave a partially-applied schema stamped as upgraded.
    #[test]
    fn a_failing_migration_rolls_back_the_whole_batch() {
        let mut conn = Connection::open_in_memory().unwrap();
        apply(&mut conn, "test", &[V1]).unwrap();
        let broken = Migration {
            version: 2,
            description: "a failing batch",
            rebuilds_tables: false,
            // First statement succeeds, second fails: proves batch atomicity, not
            // just "an all-failing migration doesn't advance the version".
            sql: "CREATE TABLE u(x INTEGER); \
                  ALTER TABLE does_not_exist ADD COLUMN b TEXT;",
        };
        let err = apply(&mut conn, "test", &[V1, broken]).unwrap_err();
        assert_eq!(err.error_code(), "STORE_ERROR");
        assert!(err.to_string().contains("migration v2 failed"), "{err}");
        // The version stayed at the last good one...
        assert_eq!(user_version(&conn), 1);
        // ...and the successful first statement of the failed batch rolled back too.
        let u_exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='u')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            !u_exists,
            "partial DDL from a failed migration must roll back"
        );
    }

    #[test]
    fn a_misordered_migration_list_is_refused() {
        let mut conn = Connection::open_in_memory().unwrap();
        let bad = [
            V1,
            Migration {
                version: 3, // gap: should be 2
                description: "misordered",
                rebuilds_tables: false,
                sql: "SELECT 1;",
            },
        ];
        let err = apply(&mut conn, "test", &bad).unwrap_err();
        assert!(err.to_string().contains("contiguous"), "{err}");
    }

    #[test]
    fn a_newer_database_is_refused_as_a_downgrade() {
        let mut conn = Connection::open_in_memory().unwrap();
        apply(&mut conn, "test", &[V1, V2]).unwrap();
        // Older binary that only knows v1 opening a v2 DB.
        let err = apply(&mut conn, "test", &[V1]).unwrap_err();
        assert_eq!(err.error_code(), "STORE_ERROR");
        assert!(err.to_string().contains("newer aggountant"), "{err}");
        assert!(
            err.to_string()
                .contains("aggountant version that wrote it, or a newer one"),
            "{err}"
        );
        assert_refusal_gives_no_reset_advice(&err.to_string());
        // The downgrade guard must not have touched the version.
        assert_eq!(user_version(&conn), 2);
    }

    /// A `user_version == 0` DB that already holds application tables predates the
    /// framework and is refused (rather than silently stamped to v1) — the fix for
    /// the "legacy DB missing an inline-added column" timebomb.
    #[test]
    fn a_pre_framework_database_with_tables_is_refused() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute("CREATE TABLE legacy(a TEXT)", []).unwrap();
        assert_eq!(user_version(&conn), 0);
        let err = apply(&mut conn, "test", &[V1, V2]).unwrap_err();
        assert_eq!(err.error_code(), "STORE_ERROR");
        assert!(err.to_string().contains("predates"), "{err}");
        assert!(
            err.to_string()
                .contains("aggountant version that wrote it."),
            "{err}"
        );
        assert_refusal_gives_no_reset_advice(&err.to_string());
        // Nothing applied: the DB is left untouched at v0.
        assert_eq!(user_version(&conn), 0);
    }

    #[test]
    fn a_negative_user_version_is_refused_as_corruption() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", -5).unwrap();
        let err = apply(&mut conn, "test", &[V1, V2]).unwrap_err();
        assert!(err.to_string().contains("negative user_version"), "{err}");
        assert_refusal_gives_no_reset_advice(&err.to_string());
    }

    #[test]
    fn an_empty_migration_list_is_a_noop() {
        let mut conn = Connection::open_in_memory().unwrap();
        apply(&mut conn, "test", &[]).unwrap();
        assert_eq!(user_version(&conn), 0);
    }
    /// A step that rebuilds a table (SQLite's twelve-step procedure) runs with
    /// foreign keys off, keeps data, sees the version not yet stamped inside the
    /// verification hook, and stamps it only at the end.
    #[test]
    fn a_rebuilding_step_runs_with_foreign_keys_off_and_version_last() {
        let mut conn = Connection::open_in_memory().unwrap();
        let base = Migration {
            version: 1,
            description: "parent and child",
            rebuilds_tables: false,
            sql: "PRAGMA foreign_keys=OFF;
                  CREATE TABLE parent(id INTEGER PRIMARY KEY);
                  CREATE TABLE child(
                     id INTEGER PRIMARY KEY,
                     parent_id INTEGER NOT NULL REFERENCES parent(id)
                  );
                  INSERT INTO parent VALUES(1);
                  INSERT INTO child VALUES(1, 1);",
        };
        apply(&mut conn, "test", &[base]).unwrap();
        let rebuild = Migration {
            version: 2,
            description: "rebuild child with an extra column",
            rebuilds_tables: true,
            sql: "CREATE TABLE child_new(
                     id INTEGER PRIMARY KEY,
                     parent_id INTEGER NOT NULL REFERENCES parent(id),
                     note TEXT NOT NULL DEFAULT ''
                  );
                  INSERT INTO child_new(id, parent_id, note)
                     SELECT id, parent_id, '' FROM child;
                  DROP TABLE child;
                  ALTER TABLE child_new RENAME TO child;",
        };
        let checked = std::cell::Cell::new(false);
        apply_with_verifier(&mut conn, "test", &[base, rebuild], &|tx| {
            let fk: bool = tx.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
            assert!(!fk, "foreign keys must be OFF during a migration");
            let version: i32 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            assert_eq!(version, 1, "version is stamped after verification");
            let row: (i64, i64, String) =
                tx.query_row("SELECT id, parent_id, note FROM child", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?;
            assert_eq!(row, (1, 1, String::new()));
            checked.set(true);
            Ok(())
        })
        .unwrap();
        assert!(checked.get());
        assert_eq!(user_version(&conn), 2);
        let plan = plan("test", &[base, rebuild], 1, true).unwrap();
        assert_eq!(plan.from_version, 1);
        assert_eq!(plan.to_version, 2);
        assert_eq!(plan.steps.len(), 1);
        assert_eq!(plan.steps[0].version, 2);
        assert_eq!(plan.steps[0].kind, "rebuild");
        assert!(plan.steps[0].description.contains("rebuild"));
    }

    /// A rebuild that leaves a foreign-key violation fails before the version is
    /// stamped, rolling back the whole transaction and leaving the old table and
    /// version usable.
    #[test]
    fn a_foreign_key_violation_rolls_back_the_rebuild() {
        let mut conn = Connection::open_in_memory().unwrap();
        let base = Migration {
            version: 1,
            description: "parent and child",
            rebuilds_tables: false,
            sql: "CREATE TABLE parent(id INTEGER PRIMARY KEY);
                  CREATE TABLE child(
                     id INTEGER PRIMARY KEY,
                     parent_id INTEGER NOT NULL REFERENCES parent(id)
                  );
                  INSERT INTO parent VALUES(1);
                  INSERT INTO child VALUES(1, 1);",
        };
        apply(&mut conn, "test", &[base]).unwrap();
        let broken = Migration {
            version: 2,
            description: "rebuild that drops the parent row",
            rebuilds_tables: true,
            sql: "DELETE FROM parent WHERE id = 1;",
        };
        let err = apply(&mut conn, "test", &[base, broken]).unwrap_err();
        assert!(err.to_string().contains("foreign-key violation"), "{err}");
        assert_eq!(user_version(&conn), 1);
        let parent_count: i64 = conn
            .query_row("SELECT count(*) FROM parent", [], |r| r.get(0))
            .unwrap();
        assert_eq!(parent_count, 1, "the delete must roll back");
    }

    /// A verification failure after the SQL ran and before the commit rolls back
    /// both the schema change and the version stamp; the same store can then be
    /// migrated again successfully.
    #[test]
    fn a_failure_before_commit_leaves_the_old_store_and_allows_retry() {
        let mut conn = Connection::open_in_memory().unwrap();
        apply(&mut conn, "test", &[V1]).unwrap();
        conn.execute("INSERT INTO t(a) VALUES('kept')", []).unwrap();
        let err = apply_with_verifier(&mut conn, "test", &[V1, V2], &|_| {
            Err(LedgerError::Store("synthetic chain check failed".into()))
        })
        .unwrap_err();
        assert!(
            err.to_string().contains("synthetic chain check failed"),
            "{err}"
        );
        assert_eq!(user_version(&conn), 1);
        assert_eq!(column_names(&conn, "t"), vec!["a"]);
        // The next attempt with a working verifier succeeds and keeps the row.
        apply_with_verifier(&mut conn, "test", &[V1, V2], &|_| Ok(())).unwrap();
        assert_eq!(user_version(&conn), 2);
        let value: String = conn.query_row("SELECT a FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(value, "kept");
    }

    /// A connection dropped with an uncommitted migration transaction (the shape
    /// of a process crash during the step or before commit) leaves the old
    /// version and schema; the next run migrates again.
    #[test]
    fn an_uncommitted_transaction_dropped_by_disconnect_leaves_the_old_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite");
        {
            let mut conn = Connection::open(&path).unwrap();
            apply(&mut conn, "test", &[V1]).unwrap();
            conn.execute("INSERT INTO t(a) VALUES('old')", []).unwrap();
            // Crash mid-step: SQL ran and the version was written, but no COMMIT.
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 ALTER TABLE t ADD COLUMN b TEXT;
                 PRAGMA user_version = 2;",
            )
            .unwrap();
            // Dropping the connection rolls the open transaction back.
        }
        let mut conn = Connection::open(&path).unwrap();
        assert_eq!(user_version(&conn), 1);
        assert_eq!(column_names(&conn, "t"), vec!["a"]);
        apply_with_verifier(&mut conn, "test", &[V1, V2], &|_| Ok(())).unwrap();
        assert_eq!(user_version(&conn), 2);
        assert_eq!(column_names(&conn, "t"), vec!["a", "b"]);
        let value: String = conn.query_row("SELECT a FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(value, "old");
    }
}
