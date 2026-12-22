use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::SystemTime;

use aggountant_broker::Outbox;
use rusqlite::Connection;
use serde_json::Value;

fn command(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_aggountant"));
    command
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("USERPROFILE", root);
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
    for status in ["ok", "warn", "fail"] {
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
fn snapshot(root: &Path) -> BTreeMap<PathBuf, (SystemTime, Option<Vec<u8>>)> {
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

#[test]
fn wal_side_files_are_left_byte_identical_and_do_not_yield_a_stale_ok() {
    let (root, home) = setup();
    let writer = Connection::open(home.join("fiscal.sqlite")).unwrap();
    writer.execute_batch("PRAGMA user_version=1;").unwrap();
    let before = snapshot(root.path());
    assert!(before.contains_key(&home.join("fiscal.sqlite-wal")));
    assert!(before.contains_key(&home.join("fiscal.sqlite-shm")));
    let output = report(&run(root.path(), &home, &["doctor", "--json"]), 1);
    assert!(check(&output, "store.fiscal", "fail")["message"]
        .as_str()
        .unwrap()
        .contains("WAL side files"));
    check(&output, "ledger.voucher_chain", "skipped");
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
    assert!(text.lines().last().unwrap().ends_with("2 warn, 0 fail"));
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
