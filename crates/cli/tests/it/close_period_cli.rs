//! S2 done-criterion: the thin `close-period` Run runs **end to end via the CLI**
//! (Open → Closing → ApproveClose → Sealed), and the ADR-6 gate holds through the
//! binary boundary — a bare `voucher seal` into the Closing period is refused
//! `PERIOD_CLOSING` with exit code 1.

use crate::common;

use std::process::{Command, Stdio};

use serde_json::Value;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_aggountant"))
}

fn run(home: &std::path::Path, args: &[&str], stdin: &str) -> (i32, String, String) {
    let mut cmd = bin();
    cmd.arg("--home").arg(home).arg("--json");
    cmd.args(args);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn aggountant");
    common::feed_stdin(&mut child, stdin.as_bytes());
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn json_command(home: &std::path::Path, args: &[&str], stdin: &str) -> Value {
    let (code, out, err) = run(home, args, stdin);
    assert_eq!(code, 0, "{args:?}: {err}");
    serde_json::from_str(&out).unwrap()
}

fn assert_human_finding(home: &std::path::Path, args: &[&str], code: &str) {
    let output = bin().arg("--home").arg(home).args(args).output().unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains(code), "{text}");
}

fn assert_refusal(home: &std::path::Path, args: &[&str], error_code: &str, remedy: &str) {
    let (exit, out, err) = run(home, args, "");
    assert_eq!(exit, 1, "{args:?}: {out} {err}");
    let error: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(error["error_code"], error_code, "{error}");
    assert_eq!(error["error_kind"], "user", "{error}");
    assert!(
        error["message"].as_str().unwrap().contains(remedy),
        "{error}"
    );
}

fn month_answer<'a>(run_id: &'a str, answer: &'a str) -> [&'a str; 8] {
    [
        "run",
        "answer",
        "--run-id",
        run_id,
        "--gate",
        "ApproveClose",
        "--answer",
        answer,
    ]
}

#[test]
fn a_month_with_only_a_credit_note_cannot_be_approved() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    json_command(home, &["init"], "");
    let credit_note = r#"{
      "draft": {
        "document_date": "2026-02-15",
        "posting_date": "2026-02-15",
        "description": "Credit note for earlier sale",
        "postings": [
          {"account":"3000","amount":{"amount":"400.00","currency":"EUR"},"side":"debit","vat_code":"sales-domestic-standard"},
          {"account":"1910","amount":{"amount":"400.00","currency":"EUR"},"side":"credit"}
        ]
      },
      "natural_key": "credit-note"
    }"#;
    json_command(home, &["voucher", "seal"], credit_note);

    let preview = json_command(
        home,
        &["run", "preview", "close-period", "--period", "2026-02"],
        "",
    );
    assert_eq!(preview["ready"], true);
    assert_eq!(preview["content"]["vouchers"]["count"], 1);
    let started = json_command(
        home,
        &["run", "start", "close-period", "--period", "2026-02"],
        "",
    );
    let gate = &started["open_gate"];
    assert_eq!(gate["bound"], true);
    assert_eq!(gate["content"], preview["content"]);
    let findings = gate["content"]["blocking_findings"].as_array().unwrap();
    assert_eq!(
        findings.len(),
        1,
        "the negative bank balance is not a blocking finding"
    );
    let finding = &findings[0];
    assert_eq!(finding["code"], "CLOSE_VAT_UNCOMPUTABLE");
    assert_eq!(finding["related_issue"], "vat-negative-period-filing");
    let message = finding["message"].as_str().unwrap();
    assert!(message.contains("cannot be computed yet"), "{message}");
    assert!(message.contains("must be non-negative totals"), "{message}");
    assert!(message.contains("sales VAT -102.00 EUR"), "{message}");
    assert!(!gate["content"]["locks"]
        .as_str()
        .unwrap()
        .contains("VAT return is made"));
    let run_id = started["run_id"].as_str().unwrap();
    let show = ["run", "show", "--run-id", run_id];
    assert_human_finding(home, &show, "CLOSE_VAT_UNCOMPUTABLE");
    assert_human_finding(
        home,
        &["run", "preview", "close-period", "--period", "2026-02"],
        "CLOSE_VAT_UNCOMPUTABLE",
    );
    for _ in 0..2 {
        assert_refusal(
            home,
            &month_answer(run_id, "approve"),
            "CLOSE_VAT_UNCOMPUTABLE",
            "vat-negative-period-filing",
        );
    }
    let shown = json_command(home, &show, "");
    assert_eq!(&shown["open_gate"], gate);
    assert!(shown["next_command"]
        .as_str()
        .unwrap()
        .ends_with("--answer reject"));

    let (code, _, err) = run(home, &["file-vat", "preview", "--period", "2026-02"], "");
    assert_ne!(code, 0, "filing is still uncomputable");
    assert!(
        err.contains("VAT_CURRENCY") && err.contains("must be non-negative totals"),
        "{err}"
    );
}

fn seal_postings(
    home: &std::path::Path,
    date: &str,
    key: &str,
    debit: &str,
    credit: &str,
    amount: &str,
) {
    json_command(home, &["voucher", "seal"], &serde_json::json!({
        "draft": {
            "document_date": date, "posting_date": date, "description": key,
            "postings": [
                {"account": debit, "amount": {"amount": amount, "currency": "EUR"}, "side": "debit"},
                {"account": credit, "amount": {"amount": amount, "currency": "EUR"}, "side": "credit"},
            ]
        },
        "natural_key": key
    }).to_string());
}

#[test]
fn a_payment_of_last_years_payable_does_not_block_when_opening_balances_are_unavailable() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    json_command(home, &["init"], "");
    seal_postings(
        home,
        "2026-12-10",
        "purchase-invoice",
        "4000",
        "2700",
        "627.50",
    );
    seal_postings(home, "2027-01-05", "payment", "2700", "1910", "627.50");
    let january = json_command(
        home,
        &["run", "preview", "close-period", "--period", "2027-01"],
        "",
    );
    assert_eq!(january["ready"], true);
    let balance = &january["content"]["balance_sheet"];
    assert!(balance["opening_note"].is_string());
    assert!(balance["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| { a["account"] == "2700" && a["balance"] == "-627.50" }));
    assert!(january["content"]["blocking_findings"].is_null());
    let month = json_command(
        home,
        &["run", "start", "close-period", "--period", "2027-01"],
        "",
    );
    let run_id = month["run_id"].as_str().unwrap();
    assert_eq!(
        json_command(home, &month_answer(run_id, "approve"), "")["status"],
        "completed"
    );
}

fn seal_wrong_sign_fixture(home: &std::path::Path) {
    json_command(home, &["init"], "");
    let seal =
        |key, debit, credit, amount| seal_postings(home, "2026-12-10", key, debit, credit, amount);
    seal("purchase-invoice", "4000", "2700", "627.50");
    seal("first-payment", "2700", "1910", "627.50");
    seal("duplicate-payment", "2700", "1910", "627.50");
    seal("customer-overpayment", "1910", "1700", "45.00");
    seal("credit-on-long-term-receivable", "1910", "1250", "50.00");
    seal("accumulated-depreciation", "6000", "1130", "100.00");
}

const RECLASSIFICATIONS: [(&str, &str, &str, &str); 3] = [
    ("loan-overpayment", "1250", "2740", "50.00"),
    ("customer-overpayment", "1700", "2740", "45.00"),
    ("duplicate-supplier-payment", "1730", "2700", "627.50"),
];

fn assert_wrong_sign_findings(findings: &Value) {
    let findings = findings.as_array().unwrap();
    assert_eq!(findings.len(), 3, "{findings:?}");
    for (finding, (account, balance)) in
        findings
            .iter()
            .zip([("1250", "-50.00"), ("1700", "-45.00"), ("2700", "-627.50")])
    {
        assert_eq!(finding["code"], "CLOSE_WRONG_SIGN_BALANCE");
        assert_eq!(finding["account"], account);
        assert_eq!(finding["balance"], balance);
    }
}

#[test]
fn wrong_sign_balances_block_month_close_until_reclassified() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    seal_wrong_sign_fixture(home);
    let start = || {
        json_command(
            home,
            &["run", "start", "close-period", "--period", "2026-12"],
            "",
        )
    };
    let month = start();
    assert_wrong_sign_findings(&month["open_gate"]["content"]["blocking_findings"]);
    let run_id = month["run_id"].as_str().unwrap();
    assert_human_finding(
        home,
        &["run", "show", "--run-id", run_id],
        "CLOSE_WRONG_SIGN_BALANCE",
    );
    assert_refusal(
        home,
        &month_answer(run_id, "approve"),
        "CLOSE_WRONG_SIGN_BALANCE",
        "reclassify",
    );
    assert_eq!(
        json_command(home, &month_answer(run_id, "reject"), "")["status"],
        "rejected"
    );

    for (key, debit, credit, amount) in RECLASSIFICATIONS {
        seal_postings(
            home,
            "2026-12-31",
            &format!("reclassify-{key}"),
            debit,
            credit,
            amount,
        );
    }
    let month = start();
    assert!(month["open_gate"]["content"]["blocking_findings"].is_null());
    let run_id = month["run_id"].as_str().unwrap();
    assert_eq!(
        json_command(home, &month_answer(run_id, "approve"), "")["status"],
        "completed"
    );
}

fn year_answer<'a>(run_id: &'a str, gate: &'a str, answer: &'a str) -> [&'a str; 8] {
    [
        "close-year",
        "answer",
        "--run-id",
        run_id,
        "--gate",
        gate,
        "--answer",
        answer,
    ]
}

#[test]
fn wrong_sign_balances_block_year_end_balance_specs_until_reclassified() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    seal_wrong_sign_fixture(home);

    // Model a year whose months were sealed before the close checks blocked approval.
    let ledger = aggountant_ledger::Ledger::open(home).unwrap();
    for month in 1..=12 {
        let period = aggountant_model::PeriodId::parse(&format!("2026-{month:02}")).unwrap();
        let authority = ledger.begin_close(&period, "cp-test", "test").unwrap();
        ledger.seal_period(&period, &authority, "test").unwrap();
    }
    let year = json_command(home, &["close-year", "start"], r#"{"year":2026}"#);
    let run_id = year["run_id"].as_str().unwrap();
    let gate = "ApproveTaseErittelyt";
    json_command(
        home,
        &year_answer(run_id, "ApproveAdjustments", "approve"),
        "",
    );
    let show = ["close-year", "show", "--run-id", run_id];
    let shown = json_command(home, &show, "");
    assert_eq!(shown["open_gate"]["gate_id"], gate);
    assert_wrong_sign_findings(&shown["open_gate"]["blocking_findings"]);
    assert!(shown["next_command"]
        .as_str()
        .unwrap()
        .ends_with("--answer reject"));
    assert_human_finding(home, &show, "CLOSE_WRONG_SIGN_BALANCE");
    assert_refusal(
        home,
        &year_answer(run_id, gate, "approve"),
        "CLOSE_WRONG_SIGN_BALANCE",
        "year-end corrections",
    );
    assert_eq!(
        json_command(home, &year_answer(run_id, gate, "reject"), "")["status"],
        "rejected"
    );

    let corrections: Vec<_> = RECLASSIFICATIONS
        .into_iter()
        .map(|(key, debit, credit, amount)| {
            serde_json::json!({"correction_id": key, "description": format!("Reclassify {key}"),
            "debit_account": debit, "credit_account": credit,
            "amount": {"amount": amount, "currency": "EUR"}})
        })
        .collect();
    let year = json_command(
        home,
        &["close-year", "start"],
        &serde_json::json!({"year":2026, "corrections": corrections}).to_string(),
    );
    let run_id = year["run_id"].as_str().unwrap();
    for (key, ..) in RECLASSIFICATIONS {
        json_command(
            home,
            &[
                "close-year",
                "seal-correction",
                "--run-id",
                run_id,
                "--correction",
                key,
            ],
            "",
        );
    }
    json_command(
        home,
        &year_answer(run_id, "ApproveAdjustments", "approve"),
        "",
    );
    let show = ["close-year", "show", "--run-id", run_id];
    let shown = json_command(home, &show, "");
    assert_eq!(shown["open_gate"]["gate_id"], gate);
    assert!(shown["open_gate"]["blocking_findings"].is_null());
    json_command(home, &year_answer(run_id, gate, "approve"), "");
    let shown = json_command(home, &show, "");
    assert_eq!(shown["open_gate"]["gate_id"], "ApproveLiitetiedot");
    assert!(shown["open_gate"]["blocking_findings"].is_null());
}

const SEAL_INPUT: &str = r#"{
  "draft": {
    "document_date": "2026-02-10",
    "posting_date": "2026-02-10",
    "description": "Hosting",
    "postings": [
      { "account": "7690", "amount": { "amount": "100.00", "currency": "EUR" }, "side": "debit" },
      { "account": "1910", "amount": { "amount": "100.00", "currency": "EUR" }, "side": "credit" }
    ]
  },
  "natural_key": "co:receipt-1"
}"#;

#[test]
fn close_period_run_end_to_end_via_cli() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();

    assert_eq!(run(home, &["init"], "").0, 0);

    // A voucher seals into the Open period.
    let (code, _, err) = run(home, &["voucher", "seal"], SEAL_INPUT);
    assert_eq!(code, 0, "seal into Open period must succeed: {err}");

    // Start the close-period Run: it transitions Open→Closing and parks on the gate.
    let (code, stdout, _) = run(
        home,
        &["run", "start", "close-period", "--period", "2026-Q1"],
        "",
    );
    assert_eq!(code, 0);
    let started: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(started["status"], "awaiting_gate");
    let run_id = started["run_id"].as_str().unwrap().to_string();

    // period show → Closing.
    let (code, stdout, _) = run(home, &["period", "show", "--period", "2026-Q1"], "");
    assert_eq!(code, 0);
    let view: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(view["state"], "closing");
    assert_eq!(view["owning_run_id"], run_id);

    // The ADR-6 gate through the CLI: a bare seal into the Closing period is refused.
    let (code, _, stderr) = run(
        home,
        &["voucher", "seal"],
        &SEAL_INPUT.replace("receipt-1", "receipt-2"),
    );
    assert_eq!(code, 1, "a user error exits 1");
    let e: Value = serde_json::from_str(&stderr).unwrap();
    assert_eq!(e["error_code"], "PERIOD_CLOSING");

    // run show reflects the derived state.
    let (code, stdout, _) = run(home, &["run", "show", "--run-id", &run_id], "");
    assert_eq!(code, 0);
    let shown: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(shown["status"], "awaiting_gate");

    // Answer the gate → SealPeriod → Sealed.
    let (code, stdout, _) = run(
        home,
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
        "",
    );
    assert_eq!(code, 0);
    let done: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(done["status"], "completed");

    // period show → Sealed; chain verifies.
    let (code, stdout, _) = run(home, &["period", "show", "--period", "2026-Q1"], "");
    assert_eq!(code, 0);
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["state"],
        "sealed"
    );

    let (code, stdout, _) = run(home, &["voucher", "verify"], "");
    assert_eq!(code, 0);
    let report: Value = serde_json::from_str(&stdout).unwrap();
    assert!(report["ok"].as_bool().unwrap());
    assert_eq!(report["period_count"], 1);

    // run list shows the run.
    let (code, stdout, _) = run(home, &["run", "list"], "");
    assert_eq!(code, 0);
    let list: Value = serde_json::from_str(&stdout).unwrap();
    assert!(list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r == &run_id));
}

#[test]
fn rejected_close_reopens_the_period_via_cli() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    assert_eq!(run(home, &["init"], "").0, 0);
    let start = |home| {
        let (code, stdout, stderr) = run(
            home,
            &["run", "start", "close-period", "--period", "2026-Q1"],
            "",
        );
        assert_eq!(code, 0, "{stderr}");
        serde_json::from_str::<Value>(&stdout).unwrap()["run_id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let answer = |home, run_id: &str, answer: &str| {
        let (code, stdout, stderr) = run(
            home,
            &[
                "run",
                "answer",
                "--run-id",
                run_id,
                "--gate",
                "ApproveClose",
                "--answer",
                answer,
            ],
            "",
        );
        assert_eq!(code, 0, "{stderr}");
        serde_json::from_str::<Value>(&stdout).unwrap()
    };

    let first = start(home);
    let rejected = answer(home, &first, "reject");
    assert_eq!(rejected["status"], "rejected");
    let (_, stdout, _) = run(home, &["period", "show", "--period", "2026-Q1"], "");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["state"],
        "open"
    );

    // The month takes a voucher again, and a new close seals it.
    let (code, _, stderr) = run(home, &["voucher", "seal"], SEAL_INPUT);
    assert_eq!(code, 0, "seal after a rejected close: {stderr}");
    let second = start(home);
    assert_eq!(answer(home, &second, "approve")["status"], "completed");
    let (code, stdout, _) = run(home, &["voucher", "verify"], "");
    assert_eq!(code, 0);
    assert!(serde_json::from_str::<Value>(&stdout).unwrap()["ok"]
        .as_bool()
        .unwrap());
}

#[test]
fn run_migrate_requires_confirm() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    assert_eq!(run(home, &["init"], "").0, 0);
    let (_, stdout, _) = run(
        home,
        &["run", "start", "close-period", "--period", "2026-Q1"],
        "",
    );
    let run_id = serde_json::from_str::<Value>(&stdout).unwrap()["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (code, _, stderr) = run(home, &["run", "migrate", "--run-id", &run_id], "");
    assert_eq!(code, 1);
    assert_eq!(
        serde_json::from_str::<Value>(&stderr).unwrap()["error_code"],
        "CONFIRM_REQUIRED"
    );
}

#[test]
fn cli_closes_july_without_locking_august_and_rejects_loose_month_syntax() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    assert_eq!(run(home, &["init"], "").0, 0);

    let july_input = SEAL_INPUT
        .replace("2026-02-10", "2026-07-31")
        .replace("receipt-1", "july-receipt");
    assert_eq!(run(home, &["voucher", "seal"], &july_input).0, 0);
    let (code, stdout, error) = run(
        home,
        &["run", "start", "close-period", "--period", "2026-07"],
        "",
    );
    assert_eq!(code, 0, "{error}");
    let run_id = serde_json::from_str::<Value>(&stdout).unwrap()["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        run(
            home,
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
            "",
        )
        .0,
        0
    );

    let august_input = SEAL_INPUT
        .replace("2026-02-10", "2026-08-01")
        .replace("receipt-1", "august-receipt");
    assert_eq!(run(home, &["voucher", "seal"], &august_input).0, 0);

    let (code, _, error) = run(home, &["period", "show", "--period", "2026-7"], "");
    assert_eq!(code, 1);
    assert_eq!(
        serde_json::from_str::<Value>(&error).unwrap()["error_code"],
        "INVALID_PERIOD_ID"
    );
}

#[test]
fn close_preview_and_gate_show_what_the_user_approves_via_cli() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    assert_eq!(run(home, &["init"], "").0, 0);
    assert_eq!(run(home, &["voucher", "seal"], SEAL_INPUT).0, 0);

    let (code, stdout, stderr) = run(
        home,
        &["run", "preview", "close-period", "--period", "2026-02"],
        "",
    );
    assert_eq!(code, 0, "{stderr}");
    let preview: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(preview["ready"], true);
    assert_eq!(preview["state"], "open");
    assert_eq!(preview["content"]["vouchers"]["count"], 1);
    assert_eq!(preview["content"]["income_statement"]["result"], "-100.00");
    let (_, stdout, _) = run(home, &["period", "show", "--period", "2026-02"], "");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["state"],
        "open",
        "a preview changes nothing"
    );

    let (code, stdout, stderr) = run(
        home,
        &["run", "start", "close-period", "--period", "2026-02"],
        "",
    );
    assert_eq!(code, 0, "{stderr}");
    let started: Value = serde_json::from_str(&stdout).unwrap();
    let gate = &started["open_gate"];
    assert_eq!(gate["gate_id"], "ApproveClose");
    assert_eq!(gate["bound"], true);
    assert_eq!(gate["content_hash"], preview["content_hash"]);
    assert_eq!(gate["snapshot_hash"], started["gates"][0]["snapshot_hash"]);
    let run_id = started["run_id"].as_str().unwrap();
    assert_eq!(
        started["next_command"],
        format!("aggountant run answer --run-id {run_id} --gate ApproveClose --answer '<approve|reject>'")
    );

    // `run show` carries the same content; the human form prints it.
    let (_, stdout, _) = run(home, &["run", "show", "--run-id", run_id], "");
    let shown: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(shown["open_gate"]["content"], gate["content"]);
    let out = bin()
        .arg("--home")
        .arg(home)
        .args(["run", "show", "--run-id", run_id])
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("1 voucher(s) #1..#1"), "{text}");
    assert!(text.contains("1910 Pankkitili"), "{text}");

    let (code, _, stderr) = run(
        home,
        &["run", "preview", "file-vat", "--period", "2026-02"],
        "",
    );
    assert_eq!(code, 1);
    assert_eq!(
        serde_json::from_str::<Value>(&stderr).unwrap()["error_code"],
        "UNKNOWN_WORKFLOW"
    );
}
