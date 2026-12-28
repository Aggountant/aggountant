//! `home migrate` through the built binary: an old home is left byte for byte
//! unchanged by every other command and named `STORE_MIGRATION_REQUIRED`, the
//! dry run lists pending steps, unfinished runs and unresolved submissions, and
//! `--apply` writes a verified whole-home backup before migrating.

use std::path::{Path, PathBuf};
use std::process::Command;

use rusqlite::Connection;
use serde_json::{json, Value};

fn run_json(home: &Path, args: &[&str]) -> (i32, Value, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .arg("--home")
        .arg(home)
        .arg("--json")
        .args(args)
        .output()
        .expect("spawn aggountant");
    let stdout = String::from_utf8(out.stdout).unwrap();
    let value = serde_json::from_str(&stdout).unwrap_or(Value::Null);
    (
        out.status.code().unwrap_or(-1),
        value,
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn init(home: &Path) {
    let (code, _, stderr) = run_json(home, &["init"]);
    assert_eq!(code, 0, "{stderr}");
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

fn fiscal_version(home: &Path) -> i32 {
    let conn = Connection::open(home.join("fiscal.sqlite")).unwrap();
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

fn backup_version(path: &Path) -> i32 {
    let conn = Connection::open(path.join("fiscal.sqlite")).unwrap();
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

fn write_outbox_unresolved(home: &Path) {
    drop(aggountant_broker::Outbox::open(home).unwrap());
    let conn = Connection::open(home.join("integration/outbox/outbox.db")).unwrap();
    conn.execute_batch(
        r#"INSERT INTO outbox_entries(service, effect_key, natural_key, sent_hash)
           VALUES('vero-file-vat-return', 'submit-filing:2026-03', 'nv-1', 'hash-1'),
                 ('tulorekisteri', 'report:2026-01', 'nv-2', 'hash-2');
           INSERT INTO outbox_attempts(service, effect_key, attempt, sent_hash, status, outcome_json, provenance_json)
           VALUES('vero-file-vat-return', 'submit-filing:2026-03', 1, 'hash-1', 'in_flight', NULL, '{}'),
                 ('tulorekisteri', 'report:2026-01', 1, 'hash-2', 'resolved', '{"kind":"unknown","code":"TIMEOUT","detail":"synthetic"}', '{}');"#,
    )
    .unwrap();
}

#[test]
fn read_commands_leave_an_old_home_byte_for_byte_unchanged() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("company");
    init(&home);
    downgrade_to_v8(&home);
    let before = super::doctor_cli::snapshot(root.path());

    for args in [
        &["voucher", "verify"][..],
        &["chart", "list"][..],
        &["run", "list"][..],
        &["employee", "list"][..],
        &["period", "show", "--period", "2026-01"][..],
        &["home", "upgrade", "--dry-run"][..],
    ] {
        let (code, stdout, stderr) = run_json(&home, args);
        assert_eq!(code, 1, "{args:?}: {stderr}");
        assert_eq!(stdout, Value::Null, "{args:?}: wrote stdout");
        let error: Value = serde_json::from_str(stderr.trim()).unwrap();
        assert_eq!(error["error_code"], "STORE_MIGRATION_REQUIRED", "{args:?}");
        let message = error["message"].as_str().unwrap();
        assert!(
            message.contains("aggountant home migrate --dry-run")
                && message.contains("aggountant home migrate --apply"),
            "{args:?}: {message}"
        );
        assert!(error["hint"]
            .as_str()
            .unwrap_or("")
            .contains("home migrate"));
        assert_eq!(
            super::doctor_cli::snapshot(root.path()),
            before,
            "{args:?} changed the old home"
        );
    }
}

#[test]
fn dry_run_names_migration_steps_unfinished_runs_and_unresolved_submissions_without_writing() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("company");
    init(&home);
    write_outbox_unresolved(&home);
    let (code, started, stderr) = run_json(
        &home,
        &["run", "start", "close-period", "--period", "2026-01"],
    );
    assert_eq!(code, 0, "{stderr}");
    let run_id = started["run_id"].as_str().unwrap().to_string();
    downgrade_to_v8(&home);
    let before = super::doctor_cli::snapshot(root.path());

    let (code, plan, stderr) = run_json(&home, &["home", "migrate", "--dry-run"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(plan["schema_version"], 1);
    assert_eq!(plan["dry_run"], true);
    assert_eq!(plan["status"], "migration_needed");
    assert_eq!(plan["needs_migration"], true);
    assert_eq!(plan["migrated"], false);
    assert_eq!(plan["fiscal"]["from_version"], 8);
    assert_eq!(plan["fiscal"]["to_version"], 9);
    let steps = plan["fiscal"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0]["version"], 9);
    assert_eq!(steps[0]["kind"], "additive");
    assert!(steps[0]["description"]
        .as_str()
        .unwrap()
        .contains("bank event"));
    assert_eq!(plan["backup"]["required"], true);
    assert_eq!(plan["backup"]["taken"], false);
    assert_eq!(plan["backup"]["verified"], false);
    let planned = PathBuf::from(plan["backup"]["path"].as_str().unwrap());
    assert!(!planned.starts_with(&home), "{planned:?}");
    assert!(planned
        .file_name()
        .unwrap()
        .to_string_lossy()
        .contains("backup-v8-to-v9"));
    let contents = plan["backup"]["contents"].to_string();
    for part in [
        "fiscal.sqlite",
        "pii.sqlite",
        "outbox.db",
        "process/",
        "artifacts/",
        "masterdata/",
    ] {
        assert!(
            contents.contains(part),
            "backup contents miss {part}: {contents}"
        );
    }
    let runs = plan["unfinished_runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1, "{plan}");
    assert_eq!(runs[0]["run_id"], run_id);
    assert_eq!(runs[0]["workflow"], "close-period");
    assert_eq!(runs[0]["status"], "awaiting_gate");
    let submissions = plan["unresolved_submissions"].as_array().unwrap();
    assert_eq!(submissions.len(), 2, "{plan}");
    assert_eq!(submissions[0]["service"], "tulorekisteri");
    assert_eq!(submissions[0]["effect_key"], "report:2026-01");
    assert_eq!(submissions[0]["outcome"], "unknown");
    assert_eq!(submissions[0]["code"], "TIMEOUT");
    assert_eq!(submissions[1]["service"], "vero-file-vat-return");
    assert_eq!(submissions[1]["effect_key"], "submit-filing:2026-03");
    assert_eq!(submissions[1]["code"], "CRASH_UNRESOLVED");
    assert!(!planned.exists(), "dry run must not create the backup");
    assert_eq!(super::doctor_cli::snapshot(root.path()), before);

    // The text form names the same run and submissions.
    let out = Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .arg("--home")
        .arg(&home)
        .args(["home", "migrate", "--dry-run"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains(&run_id), "{text}");
    assert!(text.contains("submit-filing:2026-03"), "{text}");
    assert_eq!(super::doctor_cli::snapshot(root.path()), before);
}

#[test]
fn apply_backs_up_the_whole_home_migrates_and_is_idempotent() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("company");
    init(&home);
    std::fs::create_dir_all(home.join("process/runs/run-1")).unwrap();
    std::fs::write(home.join("process/runs/run-1/note"), b"run state").unwrap();
    std::fs::create_dir_all(home.join("artifacts")).unwrap();
    std::fs::write(home.join("artifacts/receipt.txt"), b"receipt").unwrap();
    std::fs::write(home.join(".hidden"), b"hidden").unwrap();
    downgrade_to_v8(&home);
    let backups = root.path().join("backups");
    std::fs::create_dir_all(&backups).unwrap();
    let backup_dir_arg = backups.to_str().unwrap();

    let (code, applied, stderr) = run_json(
        &home,
        &["home", "migrate", "--apply", "--backup-dir", backup_dir_arg],
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(applied["dry_run"], false);
    assert_eq!(applied["status"], "migrated");
    assert_eq!(applied["migrated"], true);
    assert_eq!(applied["needs_migration"], false);
    assert_eq!(applied["fiscal"]["from_version"], 8);
    assert_eq!(applied["fiscal"]["to_version"], 9);
    assert_eq!(applied["fiscal"]["steps"].as_array().unwrap().len(), 1);
    assert_eq!(applied["backup"]["required"], true);
    assert_eq!(applied["backup"]["taken"], true);
    assert_eq!(applied["backup"]["verified"], true);
    let backup = PathBuf::from(applied["backup"]["path"].as_str().unwrap());
    assert!(backup.starts_with(&backups));
    assert!(backup.is_dir());
    assert_eq!(backup_version(&backup), 8);
    assert_eq!(
        std::fs::read(backup.join("process/runs/run-1/note")).unwrap(),
        b"run state"
    );
    assert_eq!(
        std::fs::read(backup.join("artifacts/receipt.txt")).unwrap(),
        b"receipt"
    );
    assert_eq!(std::fs::read(backup.join(".hidden")).unwrap(), b"hidden");
    assert_eq!(fiscal_version(&home), 9);
    let (code, verified, stderr) = run_json(&home, &["voucher", "verify"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(verified["ok"], true);

    let backup_count = std::fs::read_dir(&backups).unwrap().count();
    let (code, again, stderr) = run_json(
        &home,
        &["home", "migrate", "--apply", "--backup-dir", backup_dir_arg],
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(again["migrated"], false);
    assert_eq!(again["status"], "up_to_date");
    assert_eq!(again["needs_migration"], false);
    assert_eq!(again["backup"]["required"], false);
    assert_eq!(again["backup"]["taken"], false);
    assert_eq!(again["backup"]["path"], Value::Null);
    assert_eq!(std::fs::read_dir(&backups).unwrap().count(), backup_count);

    let (code, plan, stderr) = run_json(&home, &["home", "migrate", "--dry-run"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(plan["status"], "up_to_date");
    assert_eq!(plan["needs_migration"], false);
    assert_eq!(plan["fiscal"]["steps"], json!([]));
}

#[test]
fn apply_skips_a_stale_partial_backup_and_refuses_a_destination_inside_the_home() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("company");
    init(&home);
    downgrade_to_v8(&home);
    let expected = aggountant_ledger::Ledger::migration_backup_path(&home, None, 8, 9).unwrap();
    let mut partial = expected.as_os_str().to_os_string();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    std::fs::create_dir_all(&partial).unwrap();
    std::fs::write(partial.join("interrupted"), b"x").unwrap();

    let nested = home.join("nested-backup");
    std::fs::create_dir_all(&nested).unwrap();
    let (code, _, stderr) = run_json(
        &home,
        &[
            "home",
            "migrate",
            "--apply",
            "--backup-dir",
            nested.to_str().unwrap(),
        ],
    );
    assert_eq!(code, 2, "{stderr}");
    let error: Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(error["error_code"], "BACKUP_FAILED");
    assert_eq!(error["details"]["stage"], "backup");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("outside the company home"), "{message}");
    assert!(error["hint"]
        .as_str()
        .unwrap_or("")
        .contains("home migrate"));
    assert_eq!(fiscal_version(&home), 8);

    let (code, applied, stderr) = run_json(&home, &["home", "migrate", "--apply"]);
    assert_eq!(code, 0, "{stderr}");
    let backup = PathBuf::from(applied["backup"]["path"].as_str().unwrap());
    assert_ne!(backup, expected);
    assert!(backup
        .file_name()
        .unwrap()
        .to_string_lossy()
        .ends_with("-2"));
    assert!(partial.exists());
    assert_eq!(fiscal_version(&home), 9);
}

#[test]
fn doctor_names_the_migration_and_a_newer_store_is_refused_as_before() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("company");
    init(&home);
    downgrade_to_v8(&home);
    let before = super::doctor_cli::snapshot(root.path());
    let (code, report, stderr) = run_json(&home, &["doctor"]);
    assert_eq!(code, 1, "{stderr}");
    let check = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "store.fiscal")
        .unwrap();
    assert_eq!(check["status"], "fail");
    let message = check["message"].as_str().unwrap();
    assert!(
        message.contains("version 8") && message.contains("migration to version 9"),
        "{message}"
    );
    let fix = check["fix_suggestion"].as_str().unwrap();
    assert!(
        fix.contains("aggountant home migrate --dry-run")
            && fix.contains("aggountant home migrate --apply"),
        "{fix}"
    );
    assert_eq!(super::doctor_cli::snapshot(root.path()), before);

    let conn = Connection::open(home.join("fiscal.sqlite")).unwrap();
    conn.execute_batch("PRAGMA user_version = 99;").unwrap();
    for args in [
        &["home", "migrate", "--dry-run"][..],
        &["voucher", "verify"][..],
    ] {
        let (code, _, stderr) = run_json(&home, args);
        assert_eq!(code, 2, "{args:?}: {stderr}");
        let error: Value = serde_json::from_str(stderr.trim()).unwrap();
        assert_eq!(error["error_code"], "STORE_ERROR", "{args:?}");
        assert!(error["message"]
            .as_str()
            .unwrap()
            .contains("newer aggountant"));
    }
}

#[test]
fn migrate_requires_a_mode_and_an_initialized_home() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("company");
    init(&home);
    let (code, _, stderr) = run_json(&home, &["home", "migrate"]);
    assert_eq!(code, 1, "a mode is required: {stderr}");
    assert!(stderr.contains("--dry-run"));
    let missing = root.path().join("missing");
    let (code, _, stderr) = run_json(&missing, &["home", "migrate", "--dry-run"]);
    assert_eq!(code, 1);
    let error: Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(error["error_code"], "HOME_NOT_INITIALIZED");
    assert!(!missing.exists());
}

#[test]
fn a_failed_migration_rolls_back_keeps_the_backup_and_can_be_retried() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("company");
    init(&home);
    downgrade_to_v8(&home);
    // A pre-existing object with the name v9's CREATE INDEX needs makes the
    // migration SQL fail after the backup was taken and verified.
    {
        let conn = Connection::open(home.join("fiscal.sqlite")).unwrap();
        conn.execute_batch("CREATE TABLE bank_source_observation_by_artifact(x TEXT);")
            .unwrap();
    }
    let backups = root.path().join("backups");
    std::fs::create_dir_all(&backups).unwrap();
    let backup_dir_arg = backups.to_str().unwrap();

    let (code, _, stderr) = run_json(
        &home,
        &["home", "migrate", "--apply", "--backup-dir", backup_dir_arg],
    );
    assert_eq!(code, 2, "{stderr}");
    let error: Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(error["error_code"], "STORE_MIGRATION_FAILED");
    assert_eq!(error["details"]["stage"], "migrate");
    let backup = PathBuf::from(error["details"]["backup_path"].as_str().unwrap());
    assert!(backup.is_dir());
    assert_eq!(backup_version(&backup), 8);
    assert_eq!(
        fiscal_version(&home),
        8,
        "the failed migration must roll back"
    );

    // Remove the obstacle and retry: the old store is still usable and the
    // backup is kept.
    {
        let conn = Connection::open(home.join("fiscal.sqlite")).unwrap();
        conn.execute_batch("DROP TABLE bank_source_observation_by_artifact;")
            .unwrap();
    }
    let (code, applied, stderr) = run_json(
        &home,
        &["home", "migrate", "--apply", "--backup-dir", backup_dir_arg],
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(applied["migrated"], true);
    assert_eq!(fiscal_version(&home), 9);
    assert!(backup.is_dir(), "the first backup is kept");
    assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 2);
}
