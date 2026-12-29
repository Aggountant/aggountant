//! `file-vat status` and `reconcile` through the CLI: `--json` shape, exit codes,
//! that a failed authority read is `VAT_STATUS_UNKNOWN`, never "not filed", and
//! that an unknown filing outcome refuses a new Run.

use crate::common;

use std::path::Path;
use std::process::{Command, Stdio};

use aggountant_broker::{Attempt, AttemptOutcome, Outbox, SVC_VERO_FILE_VAT_RETURN};
use serde_json::{json, Value};

fn run(home: &Path, script: Option<&Path>, args: &[&str], stdin: &str) -> (i32, Value, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_aggountant"));
    cmd.arg("--home").arg(home).arg("--json");
    for key in [
        "AGGOUNTANT_BROKER_SCRIPT",
        "AGGOUNTANT_VERO_API_BASE_URL",
        "AGGOUNTANT_VERO_CREDENTIALS_FILE",
        "AGGOUNTANT_VERO_ENV",
        "AGGOUNTANT_VERO_PRODUCTION_APPROVED",
    ] {
        cmd.env_remove(key);
    }
    if let Some(script) = script {
        cmd.env("AGGOUNTANT_BROKER_SCRIPT", script);
    }
    let mut child = cmd
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    common::feed_stdin(&mut child, stdin.as_bytes());
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    (
        out.status.code().unwrap_or(-1),
        serde_json::from_str(&stdout).unwrap_or(Value::Null),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn seal(home: &Path, key: &str, tagged: &str, counter: &str, base: &str, code: &str) {
    let (tagged_side, counter_side) = if code.starts_with("sales-") {
        ("credit", "debit")
    } else {
        ("debit", "credit")
    };
    let line = |account: &str, side: &str, vat: Option<&str>| {
        let mut line = json!({
            "account": account,
            "amount": {"amount": base, "currency": "EUR"},
            "side": side,
        });
        if let Some(vat) = vat {
            line["vat_code"] = json!(vat);
        }
        line
    };
    let input = json!({
        "draft": {
            "document_date": "2026-02-15",
            "posting_date": "2026-02-15",
            "description": key,
            "postings": [line(tagged, tagged_side, Some(code)), line(counter, counter_side, None)],
        },
        "natural_key": key,
    });
    let (code, _, err) = run(home, None, &["voucher", "seal"], &input.to_string());
    assert_eq!(code, 0, "{err}");
}

/// Esimerkki Oy's Q1: 2550,00 sales VAT and 1020,00 deductible VAT, sealed.
fn sealed_q1(home: &Path) {
    assert_eq!(run(home, None, &["init"], "").0, 0);
    let stored = run(
        home,
        None,
        &["tax-payments", "set"],
        r#"{"schema_version":1,"self_assessed_reference":"12345672"}"#,
    );
    assert_eq!(stored.0, 0, "{}", stored.2);
    seal(
        home,
        "sales",
        "3000",
        "1700",
        "10000.00",
        "sales-domestic-standard",
    );
    seal(
        home,
        "purchase",
        "4000",
        "1910",
        "4000.00",
        "purchase-domestic-standard",
    );
    let (code, started, err) = run(
        home,
        None,
        &["run", "start", "close-period", "--period", "2026-Q1"],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let run_id = started["run_id"].as_str().unwrap();
    let args = [
        "run",
        "answer",
        "--run-id",
        run_id,
        "--gate",
        "ApproveClose",
        "--answer",
        "approve",
    ];
    assert_eq!(run(home, None, &args, "").0, 0);
}

const INPUT: &str = r#"{
  "period": "2026-Q1",
  "sales_vat": { "amount": "2550.00", "currency": "EUR" },
  "purchase_vat": { "amount": "1020.00", "currency": "EUR" },
  "business_id": "1234567-1",
  "contact_name": "Esimerkki Oy",
  "contact_phone": "+358401234567",
  "payee_iban": "FI2112345600000785"
}"#;

fn missing_q1_periods() -> Value {
    json!([{"status": 200, "body": {"FilingPeriod": [{
        "Period": "2026-03-31", "Frequency": "VATQTR",
        "StartDate": "2026-01-01", "EndDate": "2026-03-31",
        "Status": "Missing", "DueDate": "2026-05-12"
    }]}}])
}

/// File Q1 through the scripted seam; returns the approved request JSON.
pub(super) fn filed_q1(home: &Path) -> Value {
    sealed_q1(home);
    let script = home.join("file-script.json");
    std::fs::write(
        &script,
        json!({
            "vero-vat-periods": missing_q1_periods(),
            "vero-file-vat-return": [{"status": 200, "body": {
                "UniqueIdentifier": "VERO-R1", "AcceptedTimestamp": "2026-05-01T10:00:00Z"
            }}]
        })
        .to_string(),
    )
    .unwrap();
    let (code, started, err) = run(home, Some(&script), &["file-vat", "start"], INPUT);
    assert_eq!(code, 0, "{err}");
    let run_id = started["run_id"].as_str().unwrap();
    let (code, _, err) = run(
        home,
        Some(&script),
        &["file-vat", "approve-filing", "--run-id", run_id],
        "",
    );
    assert_eq!(code, 0, "{err}");
    serde_json::from_str(started["filing_request"].as_str().unwrap()).unwrap()
}

/// A script that offers only the GetFiledVATReturn read. A FileVATReturn request
/// would find no scripted response and fail the command.
fn status_script(home: &Path, step: Value) -> std::path::PathBuf {
    let script = home.join("status-script.json");
    std::fs::write(
        &script,
        json!({ "vero-filed-vat-return": [step] }).to_string(),
    )
    .unwrap();
    script
}

const STATUS: [&str; 4] = ["file-vat", "status", "--period", "2026-Q1"];

#[test]
fn status_reports_a_processed_return_from_the_receipt() {
    let home = tempfile::tempdir().unwrap();
    let request = filed_q1(home.path());
    let details = &request["VATDetails"];
    let script = status_script(
        home.path(),
        json!({"status": 200, "body": {
            "Status": "Processed", "SubmittedDate": "2026-05-02",
            "VATOnDomesticSales": details["VATOnDomesticSalesByTaxRate"],
            "VATOnPurchasesAndImports": details["VATOnPurchasesAndImports"],
            "DeductibleTax": {"DeductibleVAT": details["DeductibleVAT"]},
            "SalesPurchasesImports": details["SalesPurchasesImports"],
        }}),
    );
    let (code, status, err) = run(home.path(), Some(&script), &STATUS, "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(status["status"], "processed");
    assert_eq!(status["authority_checked"], true);
    assert_eq!(status["receipt"]["unique_identifier"], "VERO-R1");
    assert_eq!(status["next_command"], Value::Null);
}

#[test]
fn status_reports_received_while_the_return_is_not_visible() {
    let home = tempfile::tempdir().unwrap();
    filed_q1(home.path());
    let script = status_script(
        home.path(),
        json!({"status": 200, "body": {"Status": "Missing"}}),
    );
    let (code, status, err) = run(home.path(), Some(&script), &STATUS, "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(status["status"], "received");
}

#[test]
fn a_failed_read_is_status_unknown_with_a_system_exit() {
    let home = tempfile::tempdir().unwrap();
    filed_q1(home.path());
    let script = status_script(home.path(), json!({"timeout": true}));
    let (code, _, stderr) = run(home.path(), Some(&script), &STATUS, "");
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("VAT_STATUS_UNKNOWN"), "{stderr}");
    assert!(stderr.contains("VERO-R1"), "{stderr}");
    assert!(!stderr.contains("not_filed"), "{stderr}");
}

#[test]
fn missing_vero_readiness_is_status_unknown_not_not_filed() {
    let home = tempfile::tempdir().unwrap();
    filed_q1(home.path());
    let (code, _, stderr) = run(home.path(), None, &STATUS, "");
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("VAT_STATUS_UNKNOWN"), "{stderr}");
    assert!(stderr.contains("VERO_NOT_READY"), "{stderr}");
}

#[test]
fn dotfile_only_run_directories_are_ignored_by_status_start_and_doctor() {
    let home = tempfile::tempdir().unwrap();
    sealed_q1(home.path());
    let runs = home.path().join("process/runs");
    let lone = runs.join("rp-0000-lone");
    std::fs::create_dir_all(&lone).unwrap();
    std::fs::write(lone.join(".DS_Store"), b"stray").unwrap();
    let lease = runs.join("rp-0000-lease");
    std::fs::create_dir_all(&lease).unwrap();
    std::fs::write(lease.join("lease"), b"2099-01-01T00:00:00Z\n").unwrap();
    std::fs::write(lease.join(".DS_Store"), b"stray").unwrap();

    let (code, listed, err) = run(home.path(), None, &["run", "list", "--open"], "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(listed["runs"], json!([]));

    let (code, status, err) = run(home.path(), None, &STATUS, "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(status["status"], "not_filed");

    let (code, diagnostics, err) = run(home.path(), None, &["doctor"], "");
    assert_eq!(code, 0, "{diagnostics} {err}");
    let open_runs = diagnostics["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "process.open_runs")
        .unwrap();
    assert_eq!(open_runs["status"], "ok", "{diagnostics}");

    let script = home.path().join("start-script.json");
    std::fs::write(
        &script,
        json!({"vero-vat-periods": missing_q1_periods()}).to_string(),
    )
    .unwrap();
    let (code, started, err) = run(home.path(), Some(&script), &["file-vat", "start"], INPUT);
    assert_eq!(code, 0, "{err}");
    assert!(started["run_id"].as_str().is_some(), "{started}");
}

#[test]
fn run_state_without_journal_names_the_directory_and_next_step() {
    let home = tempfile::tempdir().unwrap();
    sealed_q1(home.path());
    let dir = home.path().join("process/runs/rp-0000-synthetic");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("payroll_intent.json"), b"{}").unwrap();

    let script = home.path().join("start-script.json");
    std::fs::write(
        &script,
        json!({
            "vero-vat-periods": missing_q1_periods(),
            "vero-file-vat-return": [{"status": 200, "body": {
                "UniqueIdentifier": "VERO-R2", "AcceptedTimestamp": "2026-05-01T10:00:00Z"
            }}],
        })
        .to_string(),
    )
    .unwrap();
    for (script, args, input) in [
        (None, &STATUS[..], ""),
        (Some(&script), &["file-vat", "start"][..], INPUT),
    ] {
        let (code, _, stderr) = run(home.path(), script.map(|path| path.as_path()), args, input);
        assert_ne!(code, 0, "{args:?}");
        assert!(stderr.contains("JOURNAL_CORRUPT"), "{args:?}: {stderr}");
        assert!(
            stderr.contains("process/runs/rp-0000-synthetic"),
            "{args:?}: {stderr}"
        );
        assert!(stderr.contains("evidence"), "{args:?}: {stderr}");
        assert!(
            stderr.contains("If a filing may have been sent"),
            "{args:?}: {stderr}"
        );
        assert!(
            stderr.contains("resolve its outcome first"),
            "{args:?}: {stderr}"
        );
        assert!(
            stderr.contains("move the directory out of process/runs"),
            "{args:?}: {stderr}"
        );
    }

    let (code, diagnostics, err) = run(home.path(), None, &["doctor"], "");
    assert_eq!(code, 1, "{diagnostics} {err}");
    let open_runs = diagnostics["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "process.open_runs")
        .unwrap();
    assert_eq!(open_runs["status"], "fail", "{diagnostics}");
    let next = open_runs["fix_suggestion"].as_str().unwrap();
    assert!(
        next.contains("move the directory out of `process/runs`"),
        "{next}"
    );
    assert!(next.contains("evidence"), "{next}");
    assert!(next.contains("filing may have been sent"), "{next}");
    assert!(next.contains("resolve its outcome first"), "{next}");
}

#[test]
fn an_unfiled_period_needs_no_credentials() {
    let home = tempfile::tempdir().unwrap();
    sealed_q1(home.path());
    // A refused reconcile on a mistyped id creates no directory, and an old
    // empty directory is not a Run and must not affect status, discovery or
    // the dispatch guard.
    let script = status_script(home.path(), json!({"timeout": true}));
    let (code, _, err) = run(
        home.path(),
        Some(&script),
        &["file-vat", "reconcile", "--run-id", "nope"],
        "",
    );
    assert_ne!(code, 0);
    assert!(err.contains("RUN_NOT_FOUND"), "{err}");
    assert!(!home.path().join("process/runs/nope").exists());
    let (code, listed, err) = run(home.path(), None, &["run", "list", "--open"], "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(listed["runs"], json!([]));
    let (code, diagnostics, err) = run(home.path(), None, &["doctor"], "");
    assert_eq!(code, 0, "{diagnostics} {err}");

    // No script and no readiness: answered from local records alone.
    let (code, status, err) = run(home.path(), None, &STATUS, "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(status["status"], "not_filed");
    assert_eq!(status["authority_checked"], false);
}

#[cfg(unix)]
#[test]
fn unreadable_run_inventory_refuses_status_and_dispatch() {
    use std::os::unix::fs::symlink;

    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    sealed_q1(home);
    let script = home.join("file-script.json");
    std::fs::write(
        &script,
        json!({
            "vero-vat-periods": missing_q1_periods(),
            "vero-file-vat-return": [{"timeout": true}],
        })
        .to_string(),
    )
    .unwrap();
    let (code, started, err) = run(home, Some(&script), &["file-vat", "start"], INPUT);
    assert_eq!(code, 0, "{err}");
    let run_id = started["run_id"].as_str().unwrap();
    let approve = ["file-vat", "approve-filing", "--run-id", run_id];
    let root = home.join("process/runs");
    let dangling = root.join("dangling");

    let check = |reason, entry| {
        for args in [&["run", "list"][..], &STATUS, &approve] {
            let (code, _, err) = run(home, Some(&script), args, "");
            assert_ne!(code, 0, "{args:?}");
            assert!(
                err.contains("PROCESS_STORE") && err.contains(reason) && err.contains(entry),
                "{args:?}: {err}"
            );
        }
        assert!(
            Outbox::open(home)
                .unwrap()
                .load(SVC_VERO_FILE_VAT_RETURN, "submit-filing:2026-Q1")
                .unwrap()
                .is_none(),
            "dispatch reached the outbox"
        );
    };
    symlink("missing", &dangling).unwrap();
    check("No such file", "process/runs/dangling");
    std::fs::remove_file(dangling).unwrap();
    // macOS file systems refuse to create a name that is not UTF-8.
    #[cfg(target_os = "linux")]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        std::fs::create_dir(root.join(OsStr::from_bytes(b"not-utf8-\xff"))).unwrap();
        check("not valid UTF-8", "process/runs/not-utf8-");
    }
}

#[cfg(unix)]
#[test]
fn doctor_unlisted_run_inventory_still_warns_not_to_resend_unknown_filings() {
    use std::os::unix::fs::symlink;

    let home = tempfile::tempdir().unwrap();
    sealed_q1(home.path());
    let script = home.path().join("unknown-script.json");
    std::fs::write(
        &script,
        json!({
            "vero-vat-periods": missing_q1_periods(),
            "vero-file-vat-return": [{"timeout": true}],
        })
        .to_string(),
    )
    .unwrap();
    let (code, started, err) = run(home.path(), Some(&script), &["file-vat", "start"], INPUT);
    assert_eq!(code, 0, "{err}");
    let run_id = started["run_id"].as_str().unwrap();
    let approve = ["file-vat", "approve-filing", "--run-id", run_id];
    let (code, parked, err) = run(home.path(), Some(&script), &approve, "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(parked["status"], "needs_attention");

    let filing_check = |report: &Value| {
        report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|check| check["id"] == "process.unknown_filings")
            .unwrap()
            .clone()
    };
    let (code, report, err) = run(home.path(), None, &["doctor"], "");
    assert_eq!(code, 0, "{report} {err}");
    assert_eq!(filing_check(&report)["status"], "warn", "{report}");

    let dangling = home.path().join("process/runs/dangling");
    symlink("missing", &dangling).unwrap();

    let (code, _, stderr) = run(home.path(), None, &["run", "list", "--open"], "");
    assert_ne!(code, 0);
    assert!(stderr.contains("PROCESS_STORE"), "{stderr}");
    assert!(stderr.contains("process/runs/dangling"), "{stderr}");

    let (code, report, err) = run(home.path(), None, &["doctor"], "");
    assert_eq!(code, 1, "{report} {err}");
    let open_runs = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "process.open_runs")
        .unwrap();
    assert_eq!(open_runs["status"], "fail", "{report}");
    let filings = filing_check(&report);
    assert_eq!(filings["status"], "fail", "{report}");
    assert!(
        filings["message"]
            .as_str()
            .unwrap()
            .contains("Filing outcomes are unverified"),
        "{report}"
    );
    assert!(
        filings["fix_suggestion"]
            .as_str()
            .unwrap()
            .contains("Do not resend"),
        "{report}"
    );
}

fn copy_home(from: &Path, to: &Path) {
    // Copy the directory, not the tracked files (or a glob that skips dotfiles).
    let output = Command::new("cp")
        .arg("-R")
        .arg(from)
        .arg(to)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn filing_attempts(home: &Path) -> Vec<Attempt> {
    Outbox::open(home)
        .unwrap()
        .load(SVC_VERO_FILE_VAT_RETURN, "submit-filing:2026-Q1")
        .unwrap()
        .expect("the filing attempt must survive the restore")
        .attempts
}

#[test]
fn restoring_an_unknown_filing_still_refuses_a_new_run_and_allows_reconciliation() {
    let fixture = tempfile::tempdir().unwrap();
    let home = &fixture.path().join("company");
    sealed_q1(home);
    let older_backup = &fixture.path().join("before-approval");
    let script = fixture.path().join("unknown-script.json");
    let periods = missing_q1_periods();
    std::fs::write(
        &script,
        json!({
            "vero-vat-periods": periods,
            "vero-file-vat-return": [{"timeout": true}],
        })
        .to_string(),
    )
    .unwrap();
    let (code, started, err) = run(home, Some(&script), &["file-vat", "start"], INPUT);
    assert_eq!(code, 0, "{err}");
    let run_id = started["run_id"].as_str().unwrap().to_string();
    assert_eq!(started["status"], "awaiting_gate");
    copy_home(home, older_backup);
    let approve = ["file-vat", "approve-filing", "--run-id", &run_id];
    let (code, parked, err) = run(home, Some(&script), &approve, "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(parked["status"], "needs_attention");

    // All CLI processes have exited. Take an ordinary directory backup and
    // restore it to a new path; neither the original nor backup is used below.
    let backup = &fixture.path().join("backup");
    let restored = &fixture.path().join("restored");
    copy_home(home, backup);
    copy_home(backup, restored);
    let attempts = filing_attempts(restored);
    assert_eq!(attempts.len(), 1);
    assert!(matches!(
        attempts[0].outcome,
        AttemptOutcome::Unknown { .. }
    ));

    // A pre-send copy still shows the old gate and cannot tell whether a
    // later dispatch reached Vero. Do not approve the restored gate.
    let show = ["run", "show", "--run-id", &run_id];
    let (code, stale_run, err) = run(older_backup, None, &show, "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(stale_run["status"], "awaiting_gate");
    let (code, status, err) = run(older_backup, Some(&script), &STATUS, "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(status["status"], "not_filed");
    assert_eq!(status["authority_checked"], false);

    let (code, diagnostics, err) = run(restored, None, &["doctor"], "");
    assert_eq!(code, 0, "{err}\n{diagnostics}");
    let filing_check = diagnostics["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "process.unknown_filings")
        .unwrap();
    assert_eq!(filing_check["status"], "warn", "{diagnostics}");
    assert!(filing_check["fix_suggestion"]
        .as_str()
        .unwrap()
        .contains("Do not resend"));
    assert!(!diagnostics.to_string().contains(&run_id));

    // A failed voucher chain must not become books that settle the filing
    // outcome: the journal's do-not-resend warning must survive.
    let broken_chain = fixture.path().join("broken-chain");
    copy_home(restored, &broken_chain);
    rusqlite::Connection::open(broken_chain.join("fiscal.sqlite"))
        .unwrap()
        .execute_batch("UPDATE chain_head SET head_num=999;")
        .unwrap();
    let (code, diagnostics, err) = run(&broken_chain, None, &["doctor"], "");
    assert_eq!(code, 1, "{diagnostics} {err}");
    let check = |id: &str| {
        diagnostics["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|check| check["id"] == id)
            .unwrap()
    };
    assert_eq!(check("ledger.voucher_chain")["status"], "fail");
    assert_eq!(check("process.unknown_filings")["status"], "warn");
    assert!(check("process.unknown_filings")["fix_suggestion"]
        .as_str()
        .unwrap()
        .contains("Do not resend"));
    assert!(check("process.unknown_filings")["message"]
        .as_str()
        .unwrap()
        .contains("books could not be consulted"));

    // Even without fiscal, the journal independently proves a filing is in
    // doubt. The home still fails, but the do-not-resend warning must survive.
    let unreadable = fixture.path().join("unreadable-fiscal");
    copy_home(restored, &unreadable);
    let fiscal = unreadable.join("fiscal.sqlite");
    std::fs::write(&fiscal, b"not SQLite").unwrap();
    for fails in [1, 2] {
        let before = super::doctor_cli::snapshot(&unreadable);
        let (code, diagnostics, err) = run(&unreadable, None, &["doctor"], "");
        assert_eq!(super::doctor_cli::snapshot(&unreadable), before);
        assert_eq!(code, 1, "{diagnostics} {err}");
        assert_eq!(diagnostics["summary"]["fail"], fails);
        assert_eq!(diagnostics["summary"]["skipped"], 2);
        for skipped in ["ledger.voucher_chain", "ledger.artifact_references"] {
            let check = diagnostics["checks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|check| check["id"] == skipped)
                .unwrap();
            assert_eq!(check["status"], "skipped", "{diagnostics}");
        }
        let filing_check = diagnostics["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|check| check["id"] == "process.unknown_filings")
            .unwrap();
        assert_eq!(filing_check["status"], "warn", "{diagnostics}");
        assert!(filing_check["message"]
            .as_str()
            .unwrap()
            .contains("books could not be consulted"));
        assert!(filing_check["fix_suggestion"]
            .as_str()
            .unwrap()
            .contains("Do not resend"));
        if fails == 1 {
            std::fs::remove_file(&fiscal).unwrap();
        }
    }

    // A second Run would receive a receipt if it were allowed to send.
    let again = fixture.path().join("again-script.json");
    std::fs::write(
        &again,
        json!({
            "vero-vat-periods": periods,
            "vero-file-vat-return": [{"status": 200, "body": {
                "UniqueIdentifier": "VERO-R2", "AcceptedTimestamp": "2026-05-01T10:00:00Z"
            }}],
        })
        .to_string(),
    )
    .unwrap();
    let (code, _, stderr) = run(restored, Some(&again), &["file-vat", "start"], INPUT);
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("VAT_FILING_UNRESOLVED"), "{stderr}");
    assert!(stderr.contains(&run_id), "{stderr}");

    // A partial restore that loses the journal but keeps Run state is not
    // an empty lease directory. Report the damage and still refuse a new send.
    let missing_journal = fixture.path().join("missing-journal");
    copy_home(restored, &missing_journal);
    std::fs::rename(
        missing_journal
            .join("process/runs")
            .join(&run_id)
            .join("events"),
        fixture.path().join("missing-events"),
    )
    .unwrap();
    let (code, listed, err) = run(&missing_journal, None, &["run", "list", "--open"], "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(listed["runs"], json!([run_id]));
    assert_eq!(
        listed["entries"][0]["error"]["error_code"],
        "JOURNAL_CORRUPT"
    );
    let (code, report, err) = run(&missing_journal, None, &["doctor"], "");
    assert_eq!(code, 1, "{report} {err}");
    assert_eq!(report["summary"]["fail"], 1);
    assert_eq!(report["summary"]["skipped"], 1);
    for (args, input) in [(&STATUS[..], ""), (&["file-vat", "start"][..], INPUT)] {
        let (code, _, err) = run(&missing_journal, Some(&again), args, input);
        assert_ne!(code, 0, "{args:?}");
        assert!(err.contains("JOURNAL_CORRUPT"), "{args:?}: {err}");
    }
    assert_eq!(filing_attempts(&missing_journal).len(), 1);

    let script = status_script(
        fixture.path(),
        json!({"status": 200, "body": {"Status": "Missing"}}),
    );
    let reconcile = ["file-vat", "reconcile", "--run-id", &run_id];
    let (code, answer, err) = run(restored, Some(&script), &reconcile, "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(answer["run_id"], run_id.as_str());
    assert_eq!(answer["status"], "needs_attention");
    assert_eq!(answer["outcome"], "not_found");
    assert_eq!(answer["remote_status"], "Missing");
    assert_eq!(answer["authority_checks"].as_array().unwrap().len(), 1);
    assert!(answer["next_check_from"].is_string());

    let (code, status, err) = run(restored, None, &STATUS, "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(status["status"], "outcome_unknown");
    let after = filing_attempts(restored);
    assert_eq!(after.len(), 1, "a restored filing must not be sent again");
    assert_eq!(after[0].outcome, attempts[0].outcome);

    // An operator resolves the uncertain attempt and records the manual filing.
    // The existing Run journal remains parked; the fiscal entry settles it.
    let (code, _, err) = run(
        restored,
        None,
        &[
            "file-vat",
            "complete-manual",
            "--period",
            "2026-Q1",
            "--channel",
            "omavero",
            "--evidence-ref",
            "synthetic-receipt",
            "--remote-status-evidence-ref",
            "synthetic-status",
        ],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let (code, diagnostics, err) = run(restored, None, &["doctor"], "");
    assert_eq!(code, 0, "{err}\n{diagnostics}");
    let filing_check = diagnostics["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "process.unknown_filings")
        .unwrap();
    assert_eq!(filing_check["status"], "ok", "{diagnostics}");
}
