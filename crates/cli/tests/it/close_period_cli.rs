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

fn json_command(home: &std::path::Path, args: &[&str], stdin: &str) -> Value {
    let (code, out, err) = run(home, args, stdin);
    assert_eq!(code, 0, "{args:?}: {err}");
    serde_json::from_str(&out).unwrap()
}

fn assert_human_notice(home: &std::path::Path, args: &[&str], code: &str) {
    let output = bin().arg("--home").arg(home).args(args).output().unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains(code), "{text}");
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

fn seal_postings(
    home: &std::path::Path,
    date: &str,
    key: &str,
    debit: &str,
    credit: &str,
    amount: &str,
) {
    json_command(
        home,
        &["voucher", "seal"],
        &serde_json::json!({
            "draft": {
                "document_date": date, "posting_date": date, "description": key,
                "postings": [
                    {"account": debit, "amount": {"amount": amount, "currency": "EUR"}, "side": "debit"},
                    {"account": credit, "amount": {"amount": amount, "currency": "EUR"}, "side": "credit"},
                ]
            },
            "natural_key": key
        })
        .to_string(),
    );
}

#[test]
fn a_month_with_only_a_credit_note_closes_with_a_vat_notice() {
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
    assert_eq!(
        preview["next_command"],
        "aggountant run start close-period --period 2026-02"
    );
    assert_eq!(preview["blockers"], serde_json::json!([]));
    let notices = preview["content"]["notices"].as_array().unwrap();
    assert_eq!(notices.len(), 1, "{notices:?}");
    let notice = &notices[0];
    assert_eq!(notice["code"], "CLOSE_VAT_UNCOMPUTABLE");
    assert_eq!(notice["related_issue"], "vat-negative-period-filing");
    let message = notice["message"].as_str().unwrap();
    assert!(message.contains("cannot be computed as such"), "{message}");
    assert!(message.contains("must be non-negative totals"), "{message}");
    assert!(message.contains("sales VAT -102.00 EUR"), "{message}");
    assert!(
        message.contains("If VAT is filed for a longer period"),
        "{message}"
    );
    assert!(message.contains("vat-negative-period-filing"), "{message}");
    assert!(message.contains("can still proceed"), "{message}");
    assert!(!preview["content"]["locks"]
        .as_str()
        .unwrap()
        .contains("VAT return is made"));

    let started = json_command(
        home,
        &["run", "start", "close-period", "--period", "2026-02"],
        "",
    );
    let gate = &started["open_gate"];
    assert_eq!(gate["bound"], true);
    assert_eq!(gate["content"], preview["content"]);
    let run_id = started["run_id"].as_str().unwrap();
    assert_eq!(
        started["next_command"],
        format!(
            "aggountant run answer --run-id {run_id} --gate ApproveClose --answer '<approve|reject>'"
        )
    );
    assert_human_notice(
        home,
        &["run", "show", "--run-id", run_id],
        "CLOSE_VAT_UNCOMPUTABLE",
    );
    assert_human_notice(
        home,
        &["run", "preview", "close-period", "--period", "2026-02"],
        "CLOSE_VAT_UNCOMPUTABLE",
    );
    assert_eq!(
        json_command(home, &month_answer(run_id, "approve"), "")["status"],
        "completed"
    );
    let (_, stdout, _) = run(home, &["period", "show", "--period", "2026-02"], "");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["state"],
        "sealed"
    );

    let (code, _, err) = run(home, &["file-vat", "preview", "--period", "2026-02"], "");
    assert_ne!(code, 0, "filing is still uncomputable");
    assert!(
        err.contains("VAT_CURRENCY") && err.contains("must be non-negative totals"),
        "{err}"
    );
}

#[test]
fn wrong_sign_balances_are_noticed_and_do_not_block_the_month_close() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    json_command(home, &["init"], "");
    let seal =
        |key, debit, credit, amount| seal_postings(home, "2025-12-10", key, debit, credit, amount);
    seal("purchase-invoice", "4000", "2700", "627.50");
    seal("first-payment", "2700", "1910", "627.50");
    seal("duplicate-payment", "2700", "1910", "627.50");
    seal("customer-overpayment", "1910", "1700", "45.00");
    seal("credit-on-long-term-receivable", "1910", "1250", "50.00");
    seal("accumulated-depreciation", "6000", "1130", "100.00");

    let preview = json_command(
        home,
        &["run", "preview", "close-period", "--period", "2025-12"],
        "",
    );
    assert_eq!(preview["ready"], true);
    assert_eq!(
        preview["next_command"],
        "aggountant run start close-period --period 2025-12"
    );
    let notices = preview["content"]["notices"].as_array().unwrap();
    assert_eq!(notices.len(), 3, "{notices:?}");
    for (notice, (account, amount)) in
        notices
            .iter()
            .zip([("1250", "-50.00"), ("1700", "-45.00"), ("2700", "-627.50")])
    {
        assert_eq!(notice["code"], "CLOSE_WRONG_SIGN_BALANCE");
        assert_eq!(notice["account"], account);
        assert_eq!(notice["amount"], amount);
        let message = notice["message"].as_str().unwrap();
        assert!(
            message.contains(account) && message.contains(amount),
            "{message}"
        );
        assert!(message.contains("can still proceed"), "{message}");
    }
    assert!(!notices.iter().any(|n| n["account"] == "1130"));

    let started = json_command(
        home,
        &["run", "start", "close-period", "--period", "2025-12"],
        "",
    );
    let run_id = started["run_id"].as_str().unwrap();
    assert_human_notice(
        home,
        &["run", "show", "--run-id", run_id],
        "CLOSE_WRONG_SIGN_BALANCE",
    );
    assert_eq!(
        json_command(home, &month_answer(run_id, "approve"), "")["status"],
        "completed"
    );
}

#[test]
fn a_supplier_prepaid_one_month_and_invoiced_the_next_closes_both_months() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    json_command(home, &["init"], "");
    // March: the supplier is paid before the invoice is dated.
    seal_postings(home, "2026-03-28", "prepayment", "2700", "1910", "627.50");
    let march = json_command(
        home,
        &["run", "preview", "close-period", "--period", "2026-03"],
        "",
    );
    assert_eq!(march["ready"], true);
    let notices = march["content"]["notices"].as_array().unwrap();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0]["code"], "CLOSE_WRONG_SIGN_BALANCE");
    assert_eq!(notices[0]["account"], "2700");
    assert_eq!(notices[0]["amount"], "-627.50");
    let march_run = json_command(
        home,
        &["run", "start", "close-period", "--period", "2026-03"],
        "",
    );
    let march_id = march_run["run_id"].as_str().unwrap();
    assert_eq!(
        json_command(home, &month_answer(march_id, "approve"), "")["status"],
        "completed"
    );

    // April: the invoice arrives and clears the prepayment.
    seal_postings(home, "2026-04-02", "invoice", "4000", "2700", "627.50");
    let april = json_command(
        home,
        &["run", "preview", "close-period", "--period", "2026-04"],
        "",
    );
    assert_eq!(april["ready"], true);
    assert!(april["content"]["notices"].is_null(), "{april}");
    let april_run = json_command(
        home,
        &["run", "start", "close-period", "--period", "2026-04"],
        "",
    );
    let april_id = april_run["run_id"].as_str().unwrap();
    assert_eq!(
        json_command(home, &month_answer(april_id, "approve"), "")["status"],
        "completed"
    );
}

#[test]
fn a_payment_of_last_years_payable_says_the_sign_check_was_not_made() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    json_command(home, &["init"], "");
    seal_postings(
        home,
        "2025-12-10",
        "purchase-invoice",
        "4000",
        "2700",
        "627.50",
    );
    seal_postings(home, "2026-01-05", "payment", "2700", "1910", "627.50");
    let january = json_command(
        home,
        &["run", "preview", "close-period", "--period", "2026-01"],
        "",
    );
    assert_eq!(january["ready"], true);
    let balance = &january["content"]["balance_sheet"];
    let note = balance["opening_note"].as_str().unwrap();
    assert!(note.contains("sign check was not made"), "{note}");
    assert!(balance["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["account"] == "2700" && a["balance"] == "-627.50"));
    assert!(january["content"]["notices"].is_null(), "{january}");
    let month = json_command(
        home,
        &["run", "start", "close-period", "--period", "2026-01"],
        "",
    );
    let run_id = month["run_id"].as_str().unwrap();
    assert_eq!(
        json_command(home, &month_answer(run_id, "approve"), "")["status"],
        "completed"
    );
}
