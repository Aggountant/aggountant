use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::SystemTime;

use aggountant_broker::Outbox;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

fn command(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_aggountant"));
    command
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("USERPROFILE", root)
        .env("TMPDIR", std::env::temp_dir());
    if let Ok(offset) = std::env::var("AGGOUNTANT_TEST_VOUCHER_NUMBER_OFFSET") {
        command.env("AGGOUNTANT_TEST_VOUCHER_NUMBER_OFFSET", offset);
    }
    command
}

fn setup() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    // Include filename bytes that would change SQLite URI semantics if not escaped.
    let home = root.path().join(if cfg!(windows) {
        "Esimerkki Oy"
    } else {
        "Esimerkki Oy #?%"
    });
    super::common::init_home(&home);
    (root, home)
}

fn run(root: &Path, home: &Path, args: &[&str]) -> Output {
    command(root)
        .arg("--home")
        .arg(home)
        .args(args)
        .output()
        .unwrap()
}

fn report(out: &Output, code: i32) -> Value {
    assert_eq!(
        out.status.code(),
        Some(code),
        "{} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stderr.is_empty());
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["schema_version"], 1);
    let checks = value["checks"].as_array().unwrap();
    let mut ids = std::collections::BTreeSet::new();
    for check in checks {
        assert_eq!(check.as_object().unwrap().len(), 4);
        assert!(
            ids.insert(check["id"].as_str().unwrap()),
            "duplicate id: {check}"
        );
    }
    for status in ["ok", "warn", "fail", "skipped"] {
        assert_eq!(
            value["summary"][status],
            checks
                .iter()
                .filter(|check| check["status"] == status)
                .count()
        );
    }
    value
}

fn check<'a>(value: &'a Value, id: &str, status: &str) -> &'a Value {
    let check = value["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == id)
        .unwrap();
    assert_eq!(check["status"], status, "{value}");
    check
}

// Include directory mtimes to catch transient files that may be gone by exit.
// Compare bytes and mtimes, not access times (a read may advance atime).
pub(super) fn snapshot(root: &Path) -> BTreeMap<PathBuf, (SystemTime, Option<Vec<u8>>)> {
    fn walk(path: &Path, entries: &mut BTreeMap<PathBuf, (SystemTime, Option<Vec<u8>>)>) {
        let meta = fs::metadata(path).unwrap();
        entries.insert(
            path.into(),
            (
                meta.modified().unwrap(),
                (!meta.is_dir()).then(|| fs::read(path).unwrap()),
            ),
        );
        if meta.is_dir() {
            for entry in fs::read_dir(path).unwrap() {
                walk(&entry.unwrap().path(), entries);
            }
        }
    }
    let mut entries = BTreeMap::new();
    walk(root, &mut entries);
    entries
}

#[test]
fn fresh_home_and_existing_outbox_are_checked_without_writing_any_files() {
    let (root, home) = setup();
    let installed = command(root.path())
        .args(["skill", "install"])
        .output()
        .unwrap();
    assert!(installed.status.success());
    let before = snapshot(root.path());
    let output = report(&run(root.path(), &home, &["doctor", "--json"]), 0);
    for id in [
        "home.initialized",
        "store.fiscal",
        "store.pii",
        "store.outbox",
        "ledger.voucher_chain",
        "ledger.chart_vat_roles",
        "authority.vero_fi",
        "authority.tulorekisteri",
        "skill.sync",
    ] {
        check(&output, id, "ok");
    }
    let locator = check(&output, "home.resolution", "ok")["message"]
        .as_str()
        .unwrap();
    assert!(
        locator.contains("~/Esimerkki Oy") && locator.contains("--home"),
        "{locator}"
    );
    assert_eq!(output["summary"]["warn"], 0);
    assert_eq!(snapshot(root.path()), before);

    drop(Outbox::open(&home).unwrap());
    // Opening via the normal outbox path would re-add an exclusion file here.
    fs::remove_file(home.join("integration/outbox/.gitignore")).unwrap();
    let before = snapshot(root.path());
    let output = report(&run(root.path(), &home, &["doctor", "--json"]), 0);
    assert!(check(&output, "store.outbox", "ok")["message"]
        .as_str()
        .unwrap()
        .contains("schema version 0"));
    assert_eq!(snapshot(root.path()), before);
}

#[test]
fn old_fiscal_and_pii_schemas_are_reported_but_not_migrated() {
    let (root, home) = setup();
    Connection::open(home.join("fiscal.sqlite"))
        .unwrap()
        .execute_batch(
            "DROP TABLE bank_source_observation; DROP TABLE bank_event; PRAGMA user_version=8;",
        )
        .unwrap();
    Connection::open(home.join("masterdata/pii.sqlite"))
        .unwrap()
        .execute_batch(
            "DROP TABLE claimant_fact; DROP TABLE claimant_place; PRAGMA user_version=1;",
        )
        .unwrap();
    let before = snapshot(root.path());
    let output = report(&run(root.path(), &home, &["doctor", "--json"]), 1);
    assert!(check(&output, "store.fiscal", "fail")["message"]
        .as_str()
        .unwrap()
        .contains("version 8"));
    assert!(check(&output, "store.pii", "fail")["message"]
        .as_str()
        .unwrap()
        .contains("version 1"));
    check(&output, "ledger.voucher_chain", "skipped");
    check(&output, "ledger.chart_vat_roles", "ok");
    assert_eq!(snapshot(root.path()), before);
}

// Keep a read transaction open through a writer's close. SQLite cannot clean
// up the WAL then, and the final read-only connection cannot clean it either.
fn wal_reader(path: &Path) -> Connection {
    let reader = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    reader
        .execute_batch("BEGIN; SELECT * FROM sqlite_schema;")
        .unwrap();
    reader
}

#[test]
fn a_real_outbox_with_idle_sqlite_side_files_passes() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("Esimerkki Oy");
    super::file_vat_status_cli::filed_q1(&home);
    let path = Outbox::path(&home);
    assert!(path.is_file()); // The synthetic filing, not doctor, created it.
                             // Normal standalone commands closed cleanly in this experiment.
    assert!(!path.with_extension("db-wal").exists());
    let outbox = Outbox::open(&home).unwrap();
    assert!(outbox
        .load("synthetic-service", "no-attempt")
        .unwrap()
        .is_none());
    let reader = wal_reader(&path);
    drop(outbox);
    drop(reader);
    let wal = path.with_extension("db-wal");
    let shm = path.with_extension("db-shm");
    assert_eq!(fs::metadata(&wal).unwrap().len(), 0);
    assert!(shm.is_file());

    for remove in [None, Some(&shm)] {
        if let Some(side) = remove {
            fs::remove_file(side).unwrap();
        }
        let before = snapshot(root.path());
        let output = report(&run(root.path(), &home, &["doctor", "--json"]), 0);
        check(&output, "store.outbox", "ok");
        assert_eq!(snapshot(root.path()), before);
    }
    fs::remove_file(wal).unwrap();
    // SQLite's SHM is derived state even if it is the only file left.
    fs::write(shm, []).unwrap();
    let before = snapshot(root.path());
    let output = report(&run(root.path(), &home, &["doctor", "--json"]), 0);
    check(&output, "store.outbox", "ok");
    assert_eq!(snapshot(root.path()), before);
}

#[test]
fn committed_wal_is_read_on_a_copy_without_changing_the_idle_source() {
    let (root, home) = setup();
    let path = home.join("fiscal.sqlite");
    let writer = Connection::open(&path).unwrap();
    let reader = wal_reader(&path);
    writer
        .execute_batch("UPDATE chain_head SET head_num=1;")
        .unwrap();
    drop(writer);
    drop(reader);
    let wal = path.with_extension("sqlite-wal");
    assert!(fs::metadata(&wal).unwrap().len() > 0);
    let before = snapshot(root.path());
    let output = report(&run(root.path(), &home, &["doctor", "--json"]), 1);
    check(&output, "store.fiscal", "ok");
    check(&output, "ledger.voucher_chain", "fail");
    assert_eq!(snapshot(root.path()), before);

    let out = command(root.path())
        .arg("--home")
        .arg(&home)
        .args(["doctor", "--json"])
        .env("TMPDIR", &home)
        .output()
        .unwrap();
    let output = report(&out, 1);
    assert!(check(&output, "store.fiscal", "fail")["fix_suggestion"]
        .as_str()
        .unwrap()
        .contains("rerun doctor"));
    check(&output, "ledger.voucher_chain", "skipped");
    assert_eq!(snapshot(root.path()), before);

    // Without an explicit header check SQLite ignores this WAL and the old,
    // structurally valid main database can appear healthy.
    let mut bytes = fs::read(&wal).unwrap();
    bytes[24] ^= 1; // Header checksum, not a trailing or uncommitted frame.
    fs::write(&wal, bytes).unwrap();
    let before = snapshot(root.path());
    let output = report(&run(root.path(), &home, &["doctor", "--json"]), 1);
    assert!(check(&output, "store.fiscal", "fail")["message"]
        .as_str()
        .unwrap()
        .contains("invalid header"));
    check(&output, "ledger.voucher_chain", "skipped");
    assert_eq!(snapshot(root.path()), before);
}

#[test]
fn existing_pii_and_outbox_that_cannot_be_checked_fail_independently_of_fiscal() {
    let (root, home) = setup();
    drop(Outbox::open(&home).unwrap());
    fs::write(home.join("masterdata/pii.sqlite-wal"), b"torn").unwrap();
    fs::write(Outbox::path(&home).with_extension("db-wal"), b"torn").unwrap();
    let before = snapshot(root.path());
    let output = report(&run(root.path(), &home, &["doctor", "--json"]), 1);
    check(&output, "store.pii", "fail");
    check(&output, "store.outbox", "fail");
    check(&output, "ledger.voucher_chain", "ok");
    assert_eq!(output["summary"]["fail"], 2);
    assert_eq!(output["summary"]["skipped"], 0);
    assert_eq!(snapshot(root.path()), before);
}

#[test]
fn hot_rollback_journal_is_recovered_only_on_a_copy() {
    let (root, home) = setup();
    let fiscal = home.join("fiscal.sqlite");
    let staged = root.path().join("staged.sqlite");
    fs::copy(&fiscal, &staged).unwrap();
    let writer = Connection::open(&staged).unwrap();
    writer
        .execute_batch(
            "PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL; BEGIN; UPDATE chain_head SET head_num=1;",
        )
        .unwrap();
    writer.cache_flush().unwrap();
    // Freeze the on-disk database and journal while the uncommitted change is
    // flushed. With the writer absent from this copy, the journal is hot.
    fs::copy(&staged, &fiscal).unwrap();
    fs::copy(
        staged.with_extension("sqlite-journal"),
        fiscal.with_extension("sqlite-journal"),
    )
    .unwrap();
    drop(writer);
    let main_file_only = root.path().join("main-only.sqlite");
    fs::copy(&fiscal, &main_file_only).unwrap();
    let head: i32 = Connection::open(main_file_only)
        .unwrap()
        .query_row("SELECT head_num FROM chain_head", [], |row| row.get(0))
        .unwrap();
    assert_eq!(head, 1);
    let before = snapshot(root.path());
    let output = report(&run(root.path(), &home, &["doctor", "--json"]), 0);
    check(&output, "store.fiscal", "ok");
    check(&output, "ledger.voucher_chain", "ok");
    assert_eq!(snapshot(root.path()), before);

    // A rollback journal ending in the super-journal marker must not be used
    // for recovery in an isolated copy. The format can name an external path.
    use std::io::Write as _;
    fs::OpenOptions::new()
        .append(true)
        .open(fiscal.with_extension("sqlite-journal"))
        .unwrap()
        .write_all(&[0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7])
        .unwrap();
    let before = snapshot(root.path());
    let output = report(&run(root.path(), &home, &["doctor", "--json"]), 1);
    check(&output, "store.fiscal", "fail");
    check(&output, "ledger.voucher_chain", "skipped");
    assert_eq!(snapshot(root.path()), before);
}

#[test]
fn skills_absent_at_default_target_and_found_at_explicit_target() {
    let (root, home) = setup();
    let target = root.path().join("custom-skills");
    let args = target.to_str().unwrap();
    let installed = command(root.path())
        .args(["skill", "install", "aggountant-init", "--target", args])
        .output()
        .unwrap();
    assert!(installed.status.success());
    let before = snapshot(root.path());
    let output = report(&run(root.path(), &home, &["doctor", "--json"]), 0);
    let message = check(&output, "skill.sync", "warn")["message"]
        .as_str()
        .unwrap();
    assert!(
        message.contains("No installed aggountant skills found at the default installation target")
    );
    assert!(message.contains("other locations were not checked"));
    let output = report(
        &run(
            root.path(),
            &home,
            &["doctor", "--skill-target", args, "--json"],
        ),
        0,
    );
    check(&output, "skill.sync", "ok");
    assert_eq!(snapshot(root.path()), before);
}

#[test]
fn missing_home_is_not_created_and_marked_as_skipped() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("missing");
    let output = report(&run(root.path(), &home, &["doctor", "--json"]), 1);
    check(&output, "home.resolution", "ok");
    check(&output, "home.initialized", "fail");
    for id in [
        "store.fiscal",
        "store.pii",
        "store.outbox",
        "ledger.chart_vat_roles",
        "authority.vero_fi",
        "authority.tulorekisteri",
        "process.open_runs",
        "process.unknown_filings",
    ] {
        check(&output, id, "skipped");
    }
    assert!(!home.exists());
}

#[test]
fn genuine_chain_failure_is_not_a_schema_failure() {
    let (root, home) = setup();
    Connection::open(home.join("fiscal.sqlite"))
        .unwrap()
        .execute_batch("UPDATE chain_head SET head_num=1;")
        .unwrap();
    let output = report(&run(root.path(), &home, &["doctor", "--json"]), 1);
    check(&output, "store.fiscal", "ok");
    check(&output, "ledger.voucher_chain", "fail");
}

#[test]
fn missing_vat_roles_suggest_the_read_only_upgrade_plan() {
    let (root, home) = setup();
    fs::remove_file(home.join("masterdata/reference/vat-account-roles.json")).unwrap();
    let before = snapshot(root.path());
    let value = report(&run(root.path(), &home, &["doctor", "--json"]), 1);
    check(&value, "ledger.voucher_chain", "ok");
    assert!(
        check(&value, "ledger.chart_vat_roles", "fail")["fix_suggestion"]
            .as_str()
            .unwrap()
            .contains("aggountant home upgrade --dry-run")
    );
    let plan = run(root.path(), &home, &["home", "upgrade", "--dry-run"]);
    assert!(
        plan.status.success(),
        "{}",
        String::from_utf8_lossy(&plan.stderr)
    );
    assert_eq!(snapshot(root.path()), before);
}

#[test]
fn drift_and_open_run_warn_and_problems_appear_first_in_text() {
    let (root, home) = setup();
    let skill_dir = root.path().join(".claude/skills/aggountant-init");
    fs::create_dir_all(&skill_dir).unwrap();
    fs::write(skill_dir.join("SKILL.md"), "SYNTHETIC_OLD_SKILL_CONTENT").unwrap();
    let opened = run(
        root.path(),
        &home,
        &[
            "--json",
            "run",
            "start",
            "close-period",
            "--period",
            "2026-01",
        ],
    );
    assert!(opened.status.success());
    let opened: Value = serde_json::from_slice(&opened.stdout).unwrap();
    let run_id = opened["run_id"].as_str().unwrap();
    let out = run(root.path(), &home, &["doctor", "--json"]);
    let output = report(&out, 0);
    check(&output, "skill.sync", "warn");
    check(&output, "process.open_runs", "warn");
    check(&output, "process.unknown_filings", "ok");
    let stdout = std::str::from_utf8(&out.stdout).unwrap();
    assert!(!stdout.contains("SYNTHETIC_OLD_SKILL_CONTENT") && !stdout.contains(run_id));
    let text = run(root.path(), &home, &["doctor"]);
    assert!(text.status.success());
    let text = std::str::from_utf8(&text.stdout).unwrap();
    assert!(text.starts_with("WARN "));
    assert!(text
        .lines()
        .last()
        .unwrap()
        .ends_with("2 warn, 0 fail, 0 skipped"));
}

#[test]
fn authority_diagnostics_never_echo_profile_fields_or_credential_paths() {
    let (root, home) = setup();
    let profile = aggountant_broker::VeroFilingProfile {
        mode: aggountant_broker::VeroFilingMode::Production,
        contact_name: Some(
            aggountant_model::FilingContactName::parse("Maija Meikäläinen").unwrap(),
        ),
        ..Default::default()
    };
    aggountant_broker::write_vero_profile(&home, &profile).unwrap();
    let credential = root.path().join("SYNTHETIC_CREDENTIAL_PATH");
    fs::write(&credential, "SYNTHETIC_SECRET_CONTENT").unwrap();
    let out = command(root.path())
        .arg("--home")
        .arg(&home)
        .args(["doctor", "--json"])
        .env("AGGOUNTANT_VERO_CREDENTIALS_FILE", credential)
        .output()
        .unwrap();
    let output = report(&out, 1);
    assert!(check(&output, "authority.vero_fi", "fail")["message"]
        .as_str()
        .unwrap()
        .contains("VERO_CREDENTIAL_INVALID"));
    let stdout = std::str::from_utf8(&out.stdout).unwrap();
    for forbidden in [
        "Maija",
        "Meikäläinen",
        "SYNTHETIC_CREDENTIAL_PATH",
        "SYNTHETIC_SECRET_CONTENT",
    ] {
        assert!(!stdout.contains(forbidden));
    }
}
