//! `chart editions`, `chart activate` and `chart rollback` through the built
//! binary: preview/apply/retry, no-write dry run, stale approval, wrong target
//! and rollback refusal, with standard JSON error details.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

const B_VERSION: &str =
    "fi-general-2026@a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06";

fn run(home: &Path, args: &[&str], stdin: &str) -> (i32, Value, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .arg("--home")
        .arg(home)
        .arg("--json")
        .args(args)
        .env_remove("AGGOUNTANT_HOME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn aggountant");
    crate::common::feed_stdin(&mut child, stdin.as_bytes());
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let value = serde_json::from_str(&stdout).unwrap_or(Value::Null);
    (
        out.status.code().unwrap_or(-1),
        value,
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.insert(
                    path.strip_prefix(dir).unwrap().to_path_buf(),
                    std::fs::read(&path).unwrap(),
                );
            }
        }
    }
    files
}

fn seal_input(date: &str, key: &str, debit: &str, credit: &str, amount: &str) -> String {
    format!(
        r#"{{"draft":{{"document_date":"{date}","posting_date":"{date}","description":"Synthetic {key}","postings":[{{"account":"{debit}","amount":{{"amount":"{amount}","currency":"EUR"}},"side":"debit"}},{{"account":"{credit}","amount":{{"amount":"{amount}","currency":"EUR"}},"side":"credit"}}]}},"natural_key":"{key}","actor":"test"}}"#
    )
}

#[test]
fn chart_editions_lists_installed_available_selection_and_eligibility() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let (code, value, stderr) = run(home.path(), &["chart", "editions", "--year", "2026"], "");
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["fiscal_year"]["year"], 2026);
    assert_eq!(value["fiscal_year"]["start"], "2026-01-01");
    assert_eq!(
        value["selected_version"],
        "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b"
    );
    let editions = value["editions"].as_array().unwrap();
    assert_eq!(editions.len(), 2);
    assert_eq!(editions[1]["chart_version"], B_VERSION);
    assert_eq!(editions[1]["installed"], true);
    assert_eq!(editions[1]["activate_eligible"], true);
    assert_eq!(editions[1]["rollback_eligible"], false);
    assert!(value["eligibility"]["activate"].is_array());
    assert!(value["blockers"].is_array());
}

#[test]
fn activate_dry_run_writes_nothing_apply_retries_and_rollback_converges() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    // Give the home a completed run so the tree includes process state too.
    assert_eq!(
        run(
            home.path(),
            &["run", "start", "close-period", "--period", "2026-01"],
            ""
        )
        .1["status"],
        "awaiting_gate"
    );
    let run_id = run(home.path(), &["run", "list"], "").1["runs"][0]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        run(
            home.path(),
            &[
                "run",
                "answer",
                "--run-id",
                &run_id,
                "--gate",
                "ApproveClose",
                "--answer",
                "approve",
            ],
            ""
        )
        .0,
        0
    );

    // A home without its optional PII database or artifacts directory: a
    // read-only dry-run must not create either.
    std::fs::remove_file(home.path().join("masterdata").join("pii.sqlite")).unwrap();
    std::fs::remove_dir_all(home.path().join("artifacts")).unwrap();
    let before = tree(home.path());
    let (code, dry, stderr) = run(
        home.path(),
        &[
            "chart",
            "activate",
            "--from-year",
            "2027",
            "--version",
            B_VERSION,
            "--dry-run",
        ],
        "",
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(dry["schema_version"], 1);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["changed"], false);
    assert_eq!(dry["would_change"], true);
    assert!(dry["would"].is_array());
    assert_eq!(dry["resolved_dates"]["start"], "2027-01-01");
    assert_eq!(dry["account_diff"]["added"].as_array().unwrap().len(), 40);
    assert_eq!(dry["proof"]["status"], "verified");
    assert_eq!(dry["boundary"]["year"], 2027);
    assert!(dry["evidence"]["fiscal_heads"].is_array());
    assert!(dry["evidence"]["run_state"].is_array());
    assert_eq!(dry["boundary"]["version"], B_VERSION);
    assert_eq!(tree(home.path()), before, "dry-run wrote nothing at all");
    let hash = dry["plan_hash"].as_str().unwrap().to_string();

    // A dry-run with --expect is refused as invalid input; apply requires it.
    let (code, _, stderr) = run(
        home.path(),
        &[
            "chart",
            "activate",
            "--from-year",
            "2027",
            "--version",
            B_VERSION,
            "--apply",
        ],
        "",
    );
    assert_eq!(code, 1);
    let err: Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(err["error_code"], "INVALID_INPUT");
    assert!(err["details"]["next_action"].as_str().is_some());

    let (code, applied, stderr) = run(
        home.path(),
        &[
            "chart",
            "activate",
            "--from-year",
            "2027",
            "--version",
            B_VERSION,
            "--apply",
            "--expect",
            &hash,
        ],
        "",
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(applied["dry_run"], false);
    assert_eq!(applied["changed"], true);
    assert_eq!(applied["selected_version"], B_VERSION);
    assert_eq!(applied["boundary"]["year"], 2027);

    // Exact already-achieved retry succeeds without rewriting, even with the old
    // reply's hash.
    let raw = std::fs::read(home.path().join("masterdata/reference/chart_version")).unwrap();
    let (code, retry, stderr) = run(
        home.path(),
        &[
            "chart",
            "activate",
            "--from-year",
            "2027",
            "--version",
            B_VERSION,
            "--apply",
            "--expect",
            &hash,
        ],
        "",
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(retry["changed"], false);
    assert_eq!(
        std::fs::read(home.path().join("masterdata/reference/chart_version")).unwrap(),
        raw
    );

    // Rolling back before use removes the boundary and keeps the v2 fence.
    let (code, rollback_dry, stderr) = run(
        home.path(),
        &[
            "chart",
            "rollback",
            "--from-year",
            "2027",
            "--version",
            B_VERSION,
            "--dry-run",
        ],
        "",
    );
    assert_eq!(code, 0, "{stderr}");
    assert!(rollback_dry["downgrade_warning"].as_str().is_some());
    let rollback_hash = rollback_dry["plan_hash"].as_str().unwrap().to_string();
    let (code, rollback, stderr) = run(
        home.path(),
        &[
            "chart",
            "rollback",
            "--from-year",
            "2027",
            "--version",
            B_VERSION,
            "--apply",
            "--expect",
            &rollback_hash,
        ],
        "",
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(rollback["changed"], true);
    let doc: Value = serde_json::from_slice(
        &std::fs::read(home.path().join("masterdata/reference/chart_version")).unwrap(),
    )
    .unwrap();
    assert_eq!(doc["schema_version"], 2);
    assert_eq!(doc["changes"], serde_json::json!([]));
}

#[test]
fn stale_approval_wrong_target_and_rollback_after_use_have_structured_details() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let (_, dry, _) = run(
        home.path(),
        &[
            "chart",
            "activate",
            "--from-year",
            "2027",
            "--version",
            B_VERSION,
            "--dry-run",
        ],
        "",
    );
    let stale_hash = dry["plan_hash"].as_str().unwrap().to_string();
    assert_eq!(
        run(
            home.path(),
            &["voucher", "seal"],
            &seal_input("2026-10-01", "stale", "1910", "3000", "10.00")
        )
        .0,
        0
    );
    std::fs::remove_file(home.path().join("masterdata").join("pii.sqlite")).unwrap();
    std::fs::remove_dir_all(home.path().join("artifacts")).unwrap();
    let before_stale = tree(home.path());
    let (code, _, stderr) = run(
        home.path(),
        &[
            "chart",
            "activate",
            "--from-year",
            "2027",
            "--version",
            B_VERSION,
            "--apply",
            "--expect",
            &stale_hash,
        ],
        "",
    );
    assert_eq!(code, 1);
    assert_eq!(
        tree(home.path()),
        before_stale,
        "stale refusal wrote nothing"
    );
    let err: Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(err["error_code"], "CHART_APPROVAL_STALE");
    assert!(err["details"]["offending_id"].is_string());
    assert!(err["details"]["reason"].is_string());
    assert!(err["details"]["next_action"].is_string());

    // Wrong target.
    let (code, _, stderr) = run(
        home.path(),
        &[
            "chart",
            "activate",
            "--from-year",
            "2027",
            "--version",
            "fi-general-2026@".to_string().as_str(),
            "--dry-run",
        ],
        "",
    );
    assert_eq!(code, 1);
    let err: Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(err["error_code"], "CHART_TARGET_NOT_ALLOWED");
    assert!(err["details"]["offending_id"].is_string());

    // Activate and seal a B voucher, then rollback is refused by name.
    let (_, dry, _) = run(
        home.path(),
        &[
            "chart",
            "activate",
            "--from-year",
            "2027",
            "--version",
            B_VERSION,
            "--dry-run",
        ],
        "",
    );
    let hash = dry["plan_hash"].as_str().unwrap().to_string();
    assert_eq!(
        run(
            home.path(),
            &[
                "chart",
                "activate",
                "--from-year",
                "2027",
                "--version",
                B_VERSION,
                "--apply",
                "--expect",
                &hash,
            ],
            ""
        )
        .0,
        0
    );
    assert_eq!(
        run(
            home.path(),
            &["voucher", "seal"],
            &seal_input("2027-01-05", "b-use", "1910", "8020", "25.00")
        )
        .0,
        0
    );
    let (code, _, stderr) = run(
        home.path(),
        &[
            "chart",
            "rollback",
            "--from-year",
            "2027",
            "--version",
            B_VERSION,
            "--dry-run",
        ],
        "",
    );
    assert_eq!(code, 1);
    let err: Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(err["error_code"], "CHART_CHANGE_BLOCKED");
    assert_eq!(err["details"]["offending_id"], "voucher 2");
    let message = err["message"].as_str().unwrap();
    assert!(message.contains("voucher 2") && message.contains(B_VERSION));
    assert!(!message.contains("git checkout"));
}

#[test]
fn help_documents_modes_expect_and_the_additive_rule() {
    for args in [
        &["chart", "--help"][..],
        &["chart", "activate", "--help"],
        &["chart", "rollback", "--help"],
        &["chart", "editions", "--help"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_aggountant"))
            .args(args)
            .env_remove("AGGOUNTANT_HOME")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0));
        let help = String::from_utf8(out.stdout).unwrap();
        assert!(!help.is_empty());
        if args.contains(&"activate") || args.contains(&"rollback") {
            assert!(help.contains("--dry-run"));
            assert!(help.contains("--apply"));
            assert!(help.contains("--expect"));
            assert!(help.contains("plan_hash"));
        }
    }
    let help = String::from_utf8(
        Command::new(env!("CARGO_BIN_EXE_aggountant"))
            .args(["chart", "activate", "--help"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert!(help.contains("strictly additive"));
    let help = String::from_utf8(
        Command::new(env!("CARGO_BIN_EXE_aggountant"))
            .args(["chart", "rollback", "--help"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert!(help.contains("before its first durable use"));
}

#[test]
fn doctor_reports_a_selection_that_does_not_match_the_sealed_vouchers() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let activate = |mode: &[&str]| {
        let mut args = vec!["chart", "activate", "--from-year", "2027", "--version"];
        args.push(B_VERSION);
        args.extend(mode);
        let (code, value, stderr) = run(home.path(), &args, "");
        assert_eq!(code, 0, "{stderr}");
        value
    };
    let plan = activate(&["--dry-run"]);
    activate(&["--apply", "--expect", plan["plan_hash"].as_str().unwrap()]);
    let input = seal_input("2027-01-05", "on-b", "1910", "2000", "10.00");
    let (code, _, stderr) = run(home.path(), &["voucher", "seal"], &input);
    assert_eq!(code, 0, "{stderr}");
    let selection_check = || {
        let (_, report, _) = run(home.path(), &["doctor"], "");
        let checks = report["checks"].as_array().unwrap();
        let find = |id: &str| {
            checks
                .iter()
                .find(|check| check["id"] == id)
                .unwrap_or_else(|| panic!("{id} missing: {report}"))["status"]
                .clone()
        };
        (find("ledger.chart_vat_roles"), find("ledger.voucher_chain"))
    };
    assert_eq!(selection_check(), ("ok".into(), "ok".into()));

    // A selection copied from elsewhere: valid in itself, but the voucher
    // sealed in 2027 is on the edition it selects only from 2028.
    let selector = home.path().join("masterdata/reference/chart_version");
    let text = std::fs::read_to_string(&selector).unwrap();
    let moved = text
        .replace("2027-01-01", "2028-01-01")
        .replace("\"year\":2027", "\"year\":2028")
        .replace("\"year\": 2027", "\"year\": 2028");
    assert_ne!(moved, text);
    std::fs::write(&selector, moved).unwrap();
    assert_eq!(selection_check(), ("fail".into(), "ok".into()));
}
