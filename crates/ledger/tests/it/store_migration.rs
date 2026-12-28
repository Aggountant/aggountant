//! Explicit fiscal store migration, its verified whole-home backup, and the
//! refusal of an old store by every ordinary open path.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use aggountant_domain::PolicySet;
use aggountant_ledger::{Ledger, LedgerError, SealRequest};
use aggountant_model::{AccountId, Currency, Date, Money, Posting, Side, VoucherDraft};
use rusqlite::{Connection, OpenFlags};

fn draft(amount: &str) -> VoucherDraft {
    let date = Date::parse("2026-03-14").unwrap();
    let posting = |account: &str, side| Posting {
        account: AccountId::new(account).unwrap(),
        amount: Money::parse(amount, Currency::new("EUR").unwrap()).unwrap(),
        side,
        vat_code: None,
    };
    VoucherDraft::new(
        date,
        date,
        "Hosting invoice".into(),
        vec![posting("7690", Side::Debit), posting("1910", Side::Credit)],
        None,
    )
    .unwrap()
}

fn seal(ledger: &Ledger, key: &str, amount: &str) -> u64 {
    ledger
        .seal(
            &draft(amount),
            &SealRequest {
                natural_key: key.into(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap()
        .number
}

fn downgrade_to_v8(home: &Path) {
    let conn = Connection::open(home.join("fiscal.sqlite")).unwrap();
    conn.execute_batch(
        "DROP INDEX bank_source_observation_by_artifact;
         DROP TABLE bank_source_observation;
         DROP TABLE bank_event;
         PRAGMA user_version = 8;
         PRAGMA wal_checkpoint(TRUNCATE);",
    )
    .unwrap();
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let src = entry.path();
        let dest = to.join(entry.file_name());
        let meta = fs::symlink_metadata(&src).unwrap();
        if meta.is_dir() {
            copy_tree(&src, &dest);
        } else if meta.is_file() {
            fs::copy(&src, &dest).unwrap();
        }
    }
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else if path.is_file() {
                out.insert(
                    path.strip_prefix(root).unwrap().to_path_buf(),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn version(path: &Path) -> i32 {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn an_old_store_is_refused_until_explicitly_migrated_behind_a_verified_backup() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("Esimerkki Oy");
    let ledger = Ledger::init(&home).unwrap();
    seal(&ledger, "receipt-1", "100.00");
    seal(&ledger, "receipt-2", "200.00");
    let before = ledger.verify().unwrap();
    drop(ledger);
    // Whole-home material that must be in the backup besides fiscal.sqlite.
    fs::create_dir_all(home.join("process/runs/run-1")).unwrap();
    fs::write(home.join("process/runs/run-1/note"), b"run state").unwrap();
    fs::create_dir_all(home.join("artifacts")).unwrap();
    fs::write(home.join("artifacts/receipt.txt"), b"receipt").unwrap();
    fs::write(home.join("masterdata/company.json"), b"{}").unwrap();
    fs::write(home.join(".hidden"), b"hidden").unwrap();
    fs::create_dir_all(home.join("integration/outbox")).unwrap();
    {
        let conn = Connection::open(home.join("integration/outbox/outbox.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE entries(name TEXT);
             INSERT INTO entries VALUES('synthetic');",
        )
        .unwrap();
    }
    downgrade_to_v8(&home);

    let before_refusal = snapshot(&home);
    let err = match Ledger::open(&home) {
        Ok(_) => panic!("an old store must be refused"),
        Err(e) => e,
    };
    assert_eq!(err.error_code(), "STORE_MIGRATION_REQUIRED");
    let message = err.to_string();
    assert!(
        message.contains("aggountant home migrate --dry-run"),
        "{message}"
    );
    assert!(
        message.contains("aggountant home migrate --apply"),
        "{message}"
    );
    assert_eq!(
        snapshot(&home),
        before_refusal,
        "a refused open changes nothing"
    );

    let plan = Ledger::fiscal_migration_plan(8, true).unwrap();
    assert_eq!(plan.from_version, 8);
    assert_eq!(plan.to_version, 9);
    assert_eq!(plan.steps.len(), 1);
    assert_eq!(plan.steps[0].version, 9);
    assert_eq!(plan.steps[0].kind, "additive");
    assert!(plan.steps[0].description.contains("bank event"));
    assert!(Ledger::fiscal_migration_plan(9, true)
        .unwrap()
        .steps
        .is_empty());
    assert_eq!(
        Ledger::fiscal_migration_plan(99, true)
            .unwrap_err()
            .error_code(),
        "STORE_ERROR"
    );

    let expected_path = Ledger::migration_backup_path(&home, None, 8, 9).unwrap();
    let backup = Ledger::backup_home_for_migration(&home, None, 8, 9).unwrap();
    assert_eq!(backup, expected_path);
    assert!(backup.is_dir());
    assert!(!backup.starts_with(&home));
    assert_eq!(version(&backup.join("fiscal.sqlite")), 8);
    assert_eq!(
        fs::read(backup.join("process/runs/run-1/note")).unwrap(),
        b"run state"
    );
    assert_eq!(
        fs::read(backup.join("artifacts/receipt.txt")).unwrap(),
        b"receipt"
    );
    assert_eq!(fs::read(backup.join(".hidden")).unwrap(), b"hidden");
    assert!(!fs::read(backup.join("integration/outbox/outbox.db"))
        .unwrap()
        .is_empty());
    // Backup verification opened the outbox copy; its row is still there.
    let outbox = Connection::open(backup.join("integration/outbox/outbox.db")).unwrap();
    let name: String = outbox
        .query_row("SELECT name FROM entries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "synthetic");
    assert!(fs::read_dir(home.parent().unwrap())
        .unwrap()
        .all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".partial")));

    let applied = Ledger::migrate_fiscal_store(&home).unwrap();
    assert_eq!(applied.from_version, 8);
    assert_eq!(applied.to_version, 9);
    assert_eq!(applied.steps.len(), 1);
    let ledger = Ledger::open(&home).unwrap();
    let after = ledger.verify().unwrap();
    assert_eq!(after.head_hash, before.head_hash);
    assert_eq!(after.voucher_count, before.voucher_count);
    // A second migration is a no-op.
    let again = Ledger::migrate_fiscal_store(&home).unwrap();
    assert_eq!(again.from_version, 9);
    assert_eq!(again.to_version, 9);
    assert!(again.steps.is_empty());
}

#[test]
fn wal_content_in_the_backup_restores_to_the_same_books() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("company");
    let ledger = Ledger::init(&home).unwrap();
    let first_number = seal(&ledger, "receipt-1", "100.00");
    seal(&ledger, "receipt-2", "200.00");
    let expected = ledger.verify().unwrap();
    drop(ledger);

    // Hold a read transaction open so the schema downgrade stays in the WAL.
    let reader =
        Connection::open_with_flags(home.join("fiscal.sqlite"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    reader
        .execute_batch("BEGIN; SELECT * FROM sqlite_schema;")
        .unwrap();
    {
        let writer = Connection::open(home.join("fiscal.sqlite")).unwrap();
        writer
            .execute_batch(
                "DROP INDEX bank_source_observation_by_artifact;
                 DROP TABLE bank_source_observation;
                 DROP TABLE bank_event;
                 PRAGMA user_version = 8;",
            )
            .unwrap();
    }
    let wal = home.join("fiscal.sqlite-wal");
    assert!(
        fs::metadata(&wal).unwrap().len() > 0,
        "WAL must hold uncheckpointed content"
    );

    let backup = Ledger::backup_home_for_migration(&home, None, 8, 9).unwrap();
    assert_eq!(version(&backup.join("fiscal.sqlite")), 8);

    let applied = Ledger::migrate_fiscal_store(&home).unwrap();
    assert_eq!(applied.to_version, 9);
    drop(reader);
    let migrated = Ledger::open(&home).unwrap().verify().unwrap();
    assert_eq!(migrated.head_hash, expected.head_hash);
    assert_eq!(migrated.voucher_count, expected.voucher_count);

    // Restore the backup into an empty destination and migrate it: same books.
    let restored = dir.path().join("restored");
    copy_tree(&backup, &restored);
    let err = match Ledger::open(&restored) {
        Ok(_) => panic!("an old store must be refused"),
        Err(e) => e,
    };
    assert_eq!(err.error_code(), "STORE_MIGRATION_REQUIRED");
    let applied = Ledger::migrate_fiscal_store(&restored).unwrap();
    assert_eq!(applied.from_version, 8);
    assert_eq!(applied.to_version, 9);
    let restored_report = Ledger::open(&restored).unwrap().verify().unwrap();
    assert_eq!(restored_report.head_hash, expected.head_hash);
    assert_eq!(restored_report.voucher_count, expected.voucher_count);
    let restored_ledger = Ledger::open(&restored).unwrap();
    assert_eq!(
        restored_ledger.voucher(first_number).unwrap().voucher_hash,
        Ledger::open(&home)
            .unwrap()
            .voucher(first_number)
            .unwrap()
            .voucher_hash
    );
}

#[test]
fn a_stale_partial_backup_is_skipped_and_a_backup_inside_home_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("company");
    let ledger = Ledger::init(&home).unwrap();
    drop(ledger);
    downgrade_to_v8(&home);
    let expected = Ledger::migration_backup_path(&home, None, 8, 9).unwrap();
    let mut partial = expected.as_os_str().to_os_string();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    fs::create_dir_all(&partial).unwrap();
    fs::write(partial.join("interrupted"), b"partial").unwrap();
    let before = snapshot(&home);
    let backup = Ledger::backup_home_for_migration(&home, None, 8, 9).unwrap();
    assert_ne!(backup, expected);
    assert!(backup
        .file_name()
        .unwrap()
        .to_string_lossy()
        .ends_with("-2"));
    assert!(backup.is_dir());
    assert!(
        partial.exists(),
        "the stale partial directory is left untouched"
    );
    assert_eq!(snapshot(&home), before);

    let inside = home.join("nested");
    fs::create_dir_all(&inside).unwrap();
    let err = Ledger::backup_home_for_migration(&home, Some(&inside), 8, 9).unwrap_err();
    assert!(matches!(err, LedgerError::BackupFailed(_)));
    assert_eq!(err.error_code(), "BACKUP_FAILED");
}

fn snapshot_stamped(root: &Path) -> BTreeMap<PathBuf, (u64, std::time::SystemTime, Vec<u8>)> {
    fn walk(
        root: &Path,
        dir: &Path,
        out: &mut BTreeMap<PathBuf, (u64, std::time::SystemTime, Vec<u8>)>,
    ) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                walk(root, &path, out);
            } else if meta.is_file() {
                out.insert(
                    path.strip_prefix(root).unwrap().to_path_buf(),
                    (
                        meta.len(),
                        meta.modified().unwrap(),
                        fs::read(&path).unwrap(),
                    ),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn read_only_and_proposal_paths_refuse_an_old_store_without_changing_it() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("company");
    let ledger = Ledger::init(&home).unwrap();
    let number = seal(&ledger, "receipt-1", "100.00");
    drop(ledger);
    downgrade_to_v8(&home);

    // Leave a committed WAL frame behind with no live SQLite connection: a
    // live connection would checkpoint it, but the refusal must not even open
    // the live store.
    let reader =
        Connection::open_with_flags(home.join("fiscal.sqlite"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    reader
        .execute_batch("BEGIN; SELECT * FROM sqlite_schema;")
        .unwrap();
    {
        let writer = Connection::open(home.join("fiscal.sqlite")).unwrap();
        writer
            .execute(
                "UPDATE vouchers SET sent_hash = 'wal-frame' WHERE number = ?1;",
                rusqlite::params![number],
            )
            .unwrap();
    }
    drop(reader);
    let wal = home.join("fiscal.sqlite-wal");
    assert!(
        fs::metadata(&wal).unwrap().len() > 0,
        "WAL must hold committed frames before the refusal"
    );
    let before = snapshot_stamped(&home);

    let err = match Ledger::open(&home) {
        Ok(_) => panic!("an old store must be refused"),
        Err(e) => e,
    };
    assert_eq!(err.error_code(), "STORE_MIGRATION_REQUIRED");
    assert!(err.to_string().contains("home migrate --apply"));
    assert_eq!(
        snapshot_stamped(&home),
        before,
        "Ledger::open must not checkpoint or remove WAL side files"
    );

    let err = match Ledger::voucher_proposal_context(&home) {
        Ok(_) => panic!("an old store must be refused"),
        Err(e) => e,
    };
    assert_eq!(err.error_code(), "STORE_MIGRATION_REQUIRED");
    assert!(err.to_string().contains("home migrate --apply"));
    assert_eq!(
        snapshot_stamped(&home),
        before,
        "voucher_proposal_context must not create or remove SQLite side files"
    );

    let applied = Ledger::migrate_fiscal_store(&home).unwrap();
    assert_eq!(applied.to_version, 9);
    assert!(Ledger::open(&home).unwrap().verify().unwrap().ok);
}
