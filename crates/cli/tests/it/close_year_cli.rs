//! `close-year answer` never assumes an answer: approving `ApproveStatements`
//! seals the fiscal year irreversibly, so the approval cannot be given by
//! omitting `--answer`. Every close-year command says what comes next, and its
//! help is written in plain terms.

use std::io::Write;
use std::process::{Command, Output, Stdio};

use aggountant_domain::PolicySet;
use aggountant_ledger::{Ledger, SealRequest};
use aggountant_model::{AccountId, Currency, Date, Money, PeriodId, Posting, Side, VoucherDraft};

fn invoke(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .args(args)
        .env_remove("AGGOUNTANT_HOME")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn answer_without_an_explicit_answer_is_a_usage_error() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path().to_str().unwrap();
    assert_eq!(invoke(&["--home", home, "init"]).status.code(), Some(0));

    let output = invoke(&[
        "--home",
        home,
        "close-year",
        "answer",
        "--run-id",
        "cy-does-not-exist",
        "--gate",
        "ApproveStatements",
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--answer"), "stderr: {stderr}");
    // Refused by the parser, before any run is looked up.
    assert!(!stderr.contains("RUN_NOT_FOUND"), "stderr: {stderr}");
}

#[test]
fn answer_help_names_the_gates_and_the_permanent_approvals() {
    let output = invoke(&["close-year", "answer", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8_lossy(&output.stdout);
    for gate in [
        "ApproveAdjustments",
        "ApproveTaseErittelyt",
        "ApproveLiitetiedot",
        "ApproveStatements",
    ] {
        assert!(help.contains(gate), "help does not name {gate}:\n{help}");
    }
    assert!(help.contains("seals the fiscal"), "{help}");
    assert!(help.contains("no default"), "{help}");
    assert!(!help.contains("[default: approve]"), "{help}");
    for flag in ["--run-id <RUN_ID>", "--gate <GATE>", "--answer <ANSWER>"] {
        let line = help
            .lines()
            .find(|line| line.trim_start().starts_with(flag))
            .unwrap_or_else(|| panic!("no {flag} in help:\n{help}"));
        assert!(
            line.trim() != flag,
            "{flag} has no help text on its line:\n{help}"
        );
    }
}

#[test]
fn help_uses_plain_descriptions_not_design_labels() {
    for args in [
        &["close-year", "--help"][..],
        &["close-year", "start", "--help"],
        &["close-year", "answer", "--help"],
        &["close-year", "seal-correction", "--help"],
        &["close-year", "resume", "--help"],
        &["close-year", "show", "--help"],
    ] {
        let output = invoke(args);
        assert_eq!(output.status.code(), Some(0));
        let help = String::from_utf8_lossy(&output.stdout);
        for label in ["RF6", "S6", "D7", "SealYear", "reconcil"] {
            assert!(!help.contains(label), "{args:?} help uses {label}:\n{help}");
        }
    }
    let help =
        String::from_utf8_lossy(&invoke(&["close-year", "seal-correction", "--help"]).stdout)
            .to_string();
    assert!(help.contains("reclassification"), "{help}");
}

#[test]
fn start_and_answer_name_the_open_gate_and_the_next_command() {
    let home = tempfile::tempdir().unwrap();
    let home_str = home.path().to_str().unwrap();
    assert_eq!(invoke(&["--home", home_str, "init"]).status.code(), Some(0));
    let ledger = Ledger::open(home.path()).unwrap();
    for q in 1..=4 {
        let period = PeriodId::new(2024, q).unwrap();
        let auth = ledger.begin_close(&period, "cp-test", "test").unwrap();
        ledger.seal_period(&period, &auth, "test").unwrap();
    }

    let mut child = Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .args(["--home", home_str, "--json", "close-year", "start"])
        .env_remove("AGGOUNTANT_HOME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"year": 2024, "comparison": {"kind": "first_fiscal_year"}, "income_tax": {"mode": "not_computed"}}"#)
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let started: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let run_id = started["run_id"].as_str().unwrap().to_string();
    assert_eq!(
        started["next_command"],
        format!("aggountant close-year show --run-id {run_id}")
    );
    let message = started["message"].as_str().unwrap();
    assert!(
        message.contains("Open gate: ApproveAdjustments"),
        "{message}"
    );

    let shown: serde_json::Value = serde_json::from_slice(
        &invoke(&[
            "--home",
            home_str,
            "--json",
            "close-year",
            "show",
            "--run-id",
            &run_id,
        ])
        .stdout,
    )
    .unwrap();
    assert_eq!(
        shown["next_command"],
        format!(
            "aggountant close-year answer --run-id {run_id} --gate ApproveAdjustments --answer '<approve|reject>'"
        )
    );

    let answered: serde_json::Value = serde_json::from_slice(
        &invoke(&[
            "--home",
            home_str,
            "--json",
            "close-year",
            "answer",
            "--run-id",
            &run_id,
            "--gate",
            "ApproveAdjustments",
            "--answer",
            "reject",
        ])
        .stdout,
    )
    .unwrap();
    assert_eq!(answered["status"], "rejected");
    assert!(answered["next_command"].is_null());
    assert!(answered["message"].as_str().unwrap().contains("rejected"));
}

fn invoke_with_stdin(args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .args(args)
        .env_remove("AGGOUNTANT_HOME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn start_dry_run_shows_rates_and_depreciation_without_starting_a_run() {
    let home_dir = tempfile::tempdir().unwrap();
    let home = home_dir.path().to_str().unwrap();
    assert_eq!(invoke(&["--home", home, "init"]).status.code(), Some(0));
    let input = r#"{"year": 2026, "comparison": {"kind": "first_fiscal_year"}, "income_tax": {"mode": "not_computed"}, "assets": [{
        "asset_id": "machine-1", "asset_class": "koneet-ja-kalusto",
        "expense_account": "6000", "accumulated_account": "1160",
        "acquisition_cost": {"amount": "10000.00", "currency": "EUR"},
        "book_value_start": {"amount": "8000.00", "currency": "EUR"}}]}"#;

    let output = invoke_with_stdin(
        &["--home", home, "--json", "close-year", "start", "--dry-run"],
        input,
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["dry_run"], true);
    // The months of 2026 are open, so a start is blocked; the figures still show.
    assert_eq!(value["would_start"], false);
    assert!(value["blockers"].as_array().is_some_and(|b| !b.is_empty()));
    let line = &value["depreciation"][0];
    assert_eq!(line["method"], "reducing-balance");
    assert_eq!(line["rate_percent"], "25.0");
    assert_eq!(line["amount"]["amount"], "2000.00");
    let asset = &value["asset_register"]["assets"][0];
    assert_eq!(asset["source"], "input");
    assert_eq!(asset["book_value_end"]["amount"], "6000.00");
    assert!(value["opening_register_year"].is_null());
    assert!(value["message"]
        .as_str()
        .unwrap()
        .contains("nothing was written"));

    // No run was created.
    let runs = home_dir.path().join("process/runs");
    assert_eq!(std::fs::read_dir(runs).map_or(0, |d| d.count()), 0);

    // An unknown field is refused in a dry run as it is in a start.
    let output = invoke_with_stdin(
        &["--home", home, "--json", "close-year", "start", "--dry-run"],
        r#"{"year": 2026, "asset": []}"#,
    );
    assert_ne!(output.status.code(), Some(0));
}

#[test]
fn start_help_explains_the_register_and_the_dry_run() {
    let output = invoke(&["close-year", "start", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8_lossy(&output.stdout);
    for needle in [
        "--dry-run",
        "removed_assets",
        "THE ASSET REGISTER",
        "opening_register_year",
        "statements",
        "CLOSE_YEAR_ASSET_NOT_DEPRECIATED",
        "CLOSE_YEAR_ASSET_OUTSIDE_REGISTER",
        "CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT",
        "CLOSE_YEAR_FIRST_YEAR_PRIOR_ACTIVITY",
        "ASSET_DEPRECIATION_ACCOUNTS_REQUIRED",
        "long_term_accounts",
        "comparison",
        "comparison_missing",
        "comparison-required",
        "first_fiscal_year",
    ] {
        assert!(
            help.contains(needle),
            "help does not mention {needle}:\n{help}"
        );
    }
}

#[test]
fn start_dry_run_prints_the_projected_statements_without_starting_a_run() {
    let home_dir = tempfile::tempdir().unwrap();
    let home = home_dir.path().to_str().unwrap();
    assert_eq!(invoke(&["--home", home, "init"]).status.code(), Some(0));
    let ledger = Ledger::open(home_dir.path()).unwrap();
    let eur = Currency::new("EUR").unwrap();
    let money = |amount: &str| Money::parse(amount, eur.clone()).unwrap();
    let seal = |date: &str, debit: &str, credit: &str, amount: &str, key: &str| {
        let date = Date::parse(date).unwrap();
        let draft = VoucherDraft::new(
            date,
            date,
            "test voucher".into(),
            vec![
                Posting {
                    account: AccountId::new(debit).unwrap(),
                    amount: money(amount),
                    side: Side::Debit,
                    vat_code: None,
                },
                Posting {
                    account: AccountId::new(credit).unwrap(),
                    amount: money(amount),
                    side: Side::Credit,
                    vat_code: None,
                },
            ],
            None,
        )
        .unwrap();
        ledger
            .seal(
                &draft,
                &SealRequest {
                    natural_key: key.into(),
                    actor: "test".into(),
                    policy_set: PolicySet::default(),
                },
            )
            .unwrap();
    };
    seal("2025-01-05", "1910", "2000", "5000.00", "cap");
    seal("2025-06-30", "1910", "3000", "10000.00", "sale");
    seal("2025-06-30", "7690", "1910", "1000.00", "exp");
    for q in 1..=4 {
        let period = PeriodId::new(2025, q).unwrap();
        let auth = ledger
            .begin_close(&period, &format!("cp-2025-{q}"), "test")
            .unwrap();
        ledger.seal_period(&period, &auth, "test").unwrap();
    }
    let input = r#"{"year": 2025, "comparison": {"kind": "first_fiscal_year"}, "income_tax": {"mode": "not_computed"}, "accruals": [{
        "accrual_id": "electricity",
        "description": "Fictional electricity accrual",
        "debit_account": "7010",
        "credit_account": "2760",
        "amount": {"amount": "300.00", "currency": "EUR"}
    }]}"#;
    let output = invoke_with_stdin(
        &["--home", home, "--json", "close-year", "start", "--dry-run"],
        input,
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["dry_run"], true);
    assert_eq!(value["comparison_missing"], false);
    assert_eq!(value["would_start"], true, "{:?}", value["blockers"]);
    let statements = &value["statements"];
    assert_eq!(statements["result"], "8700.00");
    assert_eq!(statements["assets_total"], "14000.00");
    assert_eq!(statements["balanced"], true);
    assert!(!statements["income"].as_array().unwrap().is_empty());
    assert!(!statements["balance"].as_array().unwrap().is_empty());
    assert_eq!(
        statements["maturity_notice"]["accounts"][0]["account"],
        "2760"
    );
    let runs = home_dir.path().join("process/runs");
    assert_eq!(std::fs::read_dir(runs).map_or(0, |d| d.count()), 0);
}

#[test]
fn an_asset_without_class_or_stated_book_value_is_refused_with_an_explained_code() {
    let home = tempfile::tempdir().unwrap();
    let home_str = home.path().to_str().unwrap();
    assert_eq!(invoke(&["--home", home_str, "init"]).status.code(), Some(0));
    let start = |input: &str, dry_run: bool| {
        let mut args = vec!["--home", home_str, "--json", "close-year", "start"];
        if dry_run {
            args.push("--dry-run");
        }
        let mut child = Command::new(env!("CARGO_BIN_EXE_aggountant"))
            .args(&args)
            .env_remove("AGGOUNTANT_HOME")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let asset = |extra: &str| {
        format!(
            r#"{{"year": 2024, "comparison": {{"kind": "first_fiscal_year"}}, "income_tax": {{"mode": "not_computed"}}, "assets": [{{"asset_id": "kone-1", "expense_account": "6000",
            "accumulated_account": "1160",
            "acquisition_cost": {{"amount": "10000.00", "currency": "EUR"}},
            "book_value_start": {{"amount": "10000.00", "currency": "EUR"}}{extra}}}]}}"#
        )
    };
    for (input, code) in [
        (asset(""), "ASSET_BOOK_VALUE_END_REQUIRED"),
        (
            asset(r#", "book_value_end": {"amount": "10000.01", "currency": "EUR"}"#),
            "ASSET_BOOK_VALUE_END_INVALID",
        ),
    ] {
        for dry_run in [true, false] {
            let output = start(&input, dry_run);
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stdout.is_empty());
            let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
            assert_eq!(error["error_code"], code);
            assert_eq!(error["error_kind"], "user");
            assert!(error["message"].as_str().unwrap().contains("kone-1"));
            assert!(error["hint"].as_str().is_some_and(|hint| !hint.is_empty()));
        }
        for lang in ["fi", "en"] {
            let explained = invoke(&["explain", code, "--lang", lang, "--json"]);
            assert_eq!(explained.status.code(), Some(0), "{code} in {lang}");
        }
    }
    let help =
        String::from_utf8_lossy(&invoke(&["close-year", "start", "--help"]).stdout).to_string();
    for word in [
        "book_value_end",
        "ASSET_BOOK_VALUE_END_REQUIRED",
        "ASSET_BOOK_VALUE_END_INVALID",
    ] {
        assert!(help.contains(word), "help does not name {word}:\n{help}");
    }
}

#[test]
fn an_asset_that_would_book_depreciation_needs_its_accounts_and_the_code_is_explained() {
    let home = tempfile::tempdir().unwrap();
    let home_str = home.path().to_str().unwrap();
    assert_eq!(invoke(&["--home", home_str, "init"]).status.code(), Some(0));
    let input = r#"{"year": 2024, "comparison": {"kind": "first_fiscal_year"}, "income_tax": {"mode": "not_computed"}, "assets": [{
        "asset_id": "kone-1", "asset_class": "koneet-ja-kalusto",
        "acquisition_cost": {"amount": "10000.00", "currency": "EUR"},
        "book_value_start": {"amount": "10000.00", "currency": "EUR"}}]}"#;
    for dry_run in [true, false] {
        let mut args = vec!["--home", home_str, "--json", "close-year", "start"];
        if dry_run {
            args.push("--dry-run");
        }
        let output = invoke_with_stdin(&args, input);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error_code"], "ASSET_DEPRECIATION_ACCOUNTS_REQUIRED");
        assert!(error["message"]
            .as_str()
            .unwrap()
            .contains("expense_account"));
    }
    for lang in ["fi", "en"] {
        let explained = invoke(&[
            "explain",
            "ASSET_DEPRECIATION_ACCOUNTS_REQUIRED",
            "--lang",
            lang,
            "--json",
        ]);
        assert_eq!(explained.status.code(), Some(0), "{lang}");
    }
    let help =
        String::from_utf8_lossy(&invoke(&["close-year", "start", "--help"]).stdout).to_string();
    for word in [
        "ASSET_DEPRECIATION_ACCOUNTS_REQUIRED",
        "CLOSE_YEAR_ASSET_NOT_DEPRECIATED",
        "CLOSE_YEAR_ASSET_OUTSIDE_REGISTER",
    ] {
        assert!(help.contains(word), "help does not name {word}:\n{help}");
    }
}

#[test]
fn a_synthetic_year_using_every_new_chart_edition_account_closes_on_the_built_binary() {
    let home_dir = tempfile::tempdir().unwrap();
    let home = home_dir.path().to_str().unwrap();
    assert_eq!(invoke(&["--home", home, "init"]).status.code(), Some(0));

    let seal = |date: &str, key: &str, postings: &[(&str, &str, &str)]| {
        let postings: Vec<serde_json::Value> = postings
            .iter()
            .map(|(account, side, amount)| {
                serde_json::json!({
                    "account": account,
                    "amount": {"amount": amount, "currency": "EUR"},
                    "side": side
                })
            })
            .collect();
        let envelope = serde_json::json!({
            "draft": {
                "document_date": date,
                "posting_date": date,
                "description": format!("Synthetic {key}"),
                "postings": postings
            },
            "natural_key": key,
            "actor": "test"
        });
        let output = invoke_with_stdin(
            &["--home", home, "--json", "voucher", "seal"],
            &envelope.to_string(),
        );
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };

    // Opening balances and one year's activity covering all sixteen new
    // accounts of edition B.
    seal(
        "2025-01-02",
        "opening",
        &[
            ("1910", "debit", "1600.00"),
            ("1500", "debit", "200.00"),
            ("1150", "debit", "100.00"),
            ("1530", "debit", "100.00"),
            ("2000", "credit", "2000.00"),
        ],
    );
    seal(
        "2025-03-31",
        "stock-production-impairment",
        &[
            ("4110", "debit", "100.00"),
            ("1500", "credit", "100.00"),
            ("1520", "debit", "250.00"),
            ("4200", "credit", "250.00"),
            ("1520", "debit", "120.00"),
            ("4300", "credit", "120.00"),
            ("6110", "debit", "40.00"),
            ("1150", "credit", "40.00"),
            ("6120", "debit", "15.00"),
            ("1530", "credit", "15.00"),
        ],
    );
    seal(
        "2025-06-30",
        "group-income-expense-contribution",
        &[
            ("1910", "debit", "450.00"),
            ("8030", "credit", "300.00"),
            ("8040", "credit", "80.00"),
            ("8041", "credit", "20.00"),
            ("8050", "credit", "50.00"),
            ("8320", "debit", "10.00"),
            ("1910", "credit", "10.00"),
            ("8840", "debit", "60.00"),
            ("1910", "credit", "60.00"),
        ],
    );
    seal(
        "2025-09-30",
        "group-balances",
        &[
            ("1240", "debit", "400.00"),
            ("1910", "credit", "400.00"),
            ("1722", "debit", "200.00"),
            ("1910", "credit", "200.00"),
            ("1723", "debit", "150.00"),
            ("1910", "credit", "150.00"),
            ("1910", "debit", "500.00"),
            ("2521", "credit", "500.00"),
            ("1910", "debit", "100.00"),
            ("2731", "credit", "100.00"),
        ],
    );

    for quarter in 1..=4 {
        let period = format!("2025-Q{quarter}");
        let started = invoke(&[
            "--home",
            home,
            "--json",
            "run",
            "start",
            "close-period",
            "--period",
            &period,
        ]);
        assert_eq!(
            started.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&started.stderr)
        );
        let run_id = serde_json::from_slice::<serde_json::Value>(&started.stdout).unwrap()
            ["run_id"]
            .as_str()
            .unwrap()
            .to_string();
        let answered = invoke(&[
            "--home",
            home,
            "--json",
            "run",
            "answer",
            "--run-id",
            &run_id,
            "--gate",
            "ApproveClose",
            "--answer",
            "approve",
        ]);
        assert_eq!(
            answered.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&answered.stderr)
        );
    }

    let input = r#"{"year": 2025, "comparison": {"kind": "first_fiscal_year"},
        "income_tax": {"mode": "not_computed"},
        "assets": [{"asset_id": "kone-1",
            "acquisition_cost": {"amount": "100.00", "currency": "EUR"},
            "book_value_start": {"amount": "100.00", "currency": "EUR"},
            "book_value_end": {"amount": "60.00", "currency": "EUR"}}],
        "removed_assets": [], "accruals": [], "corrections": []}"#;
    let dry = invoke_with_stdin(
        &["--home", home, "--json", "close-year", "start", "--dry-run"],
        input,
    );
    assert_eq!(
        dry.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&dry.stderr)
    );
    let preview: serde_json::Value = serde_json::from_slice(&dry.stdout).unwrap();
    assert_eq!(preview["would_start"], true, "{:?}", preview["blockers"]);
    let statements = &preview["statements"];
    let rows = |statement: &str| {
        statements[statement]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["row_id"].as_str().unwrap().to_string(),
                    row["amount"].as_str().unwrap().to_string(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let income = rows("income");
    let balance = rows("balance");
    for (row, amount) in [
        ("IS-2", "250.00"),
        ("IS-3", "120.00"),
        ("IS-5ab", "100.00"),
        ("IS-7b", "40.00"),
        ("IS-7c", "15.00"),
        ("IS-10a", "300.00"),
        ("IS-10c", "100.00"),
        ("IS-10c-group", "20.00"),
        ("IS-10d-group", "50.00"),
        ("IS-10g", "10.00"),
        ("IS-10g-group", "10.00"),
        ("IS-12c", "60.00"),
        ("IS-15", "595.00"),
    ] {
        assert_eq!(income.get(row).map(String::as_str), Some(amount), "{row}");
    }
    for (row, amount) in [
        ("BS-A-AIII2", "400.00"),
        ("BS-A-BII2", "350.00"),
        ("BS-LD8", "600.00"),
        ("BS-A", "3195.00"),
        ("BS-L", "3195.00"),
    ] {
        assert_eq!(balance.get(row).map(String::as_str), Some(amount), "{row}");
    }
    assert_eq!(statements["result"], "595.00");
    let outside = preview["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|warning| warning["code"] == "CLOSE_YEAR_ASSET_OUTSIDE_REGISTER")
        .expect("new 12xx receivable warns on the outside-register check");
    assert!(outside["message"].as_str().unwrap().contains("1240"));

    let started = invoke_with_stdin(&["--home", home, "--json", "close-year", "start"], input);
    assert_eq!(
        started.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    let run_id = serde_json::from_slice::<serde_json::Value>(&started.stdout).unwrap()["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    for gate in [
        "ApproveAdjustments",
        "ApproveTaseErittelyt",
        "ApproveLiitetiedot",
        "ApproveStatements",
    ] {
        let answered = invoke(&[
            "--home",
            home,
            "--json",
            "close-year",
            "answer",
            "--run-id",
            &run_id,
            "--gate",
            gate,
            "--answer",
            "approve",
        ]);
        assert_eq!(
            answered.status.code(),
            Some(0),
            "{gate}: {}",
            String::from_utf8_lossy(&answered.stderr)
        );
    }

    let archived: serde_json::Value = serde_json::from_slice(
        &std::fs::read(home_dir.path().join("archive/2025/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        archived["statements"]["provenance"]["chart_version"],
        "fi-general-2026@a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06"
    );
    assert_eq!(archived["statements"]["result"], "595.00");
    assert_eq!(archived["statements"]["balanced"], true);

    let verified = invoke(&["--home", home, "--json", "voucher", "verify"]);
    assert_eq!(verified.status.code(), Some(0));
    let report: serde_json::Value = serde_json::from_slice(&verified.stdout).unwrap();
    assert_eq!(report["ok"], true);
}

#[test]
fn start_dry_run_shows_the_income_tax_computation_line_by_line() {
    let home_dir = tempfile::tempdir().unwrap();
    let home = home_dir.path().to_str().unwrap();
    assert_eq!(invoke(&["--home", home, "init"]).status.code(), Some(0));
    let ledger = Ledger::open(home_dir.path()).unwrap();
    let eur = Currency::new("EUR").unwrap();
    let money = |amount: &str| Money::parse(amount, eur.clone()).unwrap();
    let seal = |date: &str, debit: &str, credit: &str, amount: &str, key: &str| {
        let date = Date::parse(date).unwrap();
        let draft = VoucherDraft::new(
            date,
            date,
            "test voucher".into(),
            vec![
                Posting {
                    account: AccountId::new(debit).unwrap(),
                    amount: money(amount),
                    side: Side::Debit,
                    vat_code: None,
                },
                Posting {
                    account: AccountId::new(credit).unwrap(),
                    amount: money(amount),
                    side: Side::Credit,
                    vat_code: None,
                },
            ],
            None,
        )
        .unwrap();
        ledger
            .seal(
                &draft,
                &SealRequest {
                    natural_key: key.into(),
                    actor: "test".into(),
                    policy_set: PolicySet::default(),
                },
            )
            .unwrap();
    };
    ledger
        .define_fiscal_year(
            Date::parse("2025-07-01").unwrap(),
            Date::parse("2026-06-30").unwrap(),
            "test",
        )
        .unwrap();
    seal("2025-08-02", "1910", "2000", "10000.00", "cap");
    seal("2026-03-31", "1910", "3020", "10000.00", "sale");
    for period in ledger.year_close_periods(2026).unwrap() {
        let auth = ledger
            .begin_close(&period, &format!("cp-{period}"), "test")
            .unwrap();
        ledger.seal_period(&period, &auth, "test").unwrap();
    }
    let input = r#"{"year": 2026, "comparison": {"kind": "first_fiscal_year"}}"#;
    let output = invoke_with_stdin(
        &["--home", home, "--json", "close-year", "start", "--dry-run"],
        input,
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["would_start"], true, "{:?}", value["blockers"]);
    let tax = &value["income_tax"];
    assert_eq!(tax["kind"], "computed");
    assert_eq!(tax["tax"], "2000.00");
    assert_eq!(tax["prepayments"], "0.00");
    assert_eq!(tax["proposed_entry"]["credit_account"], "2761");
    assert_eq!(tax["rounding"]["rule"], "round-half-up-to-cent");
    assert_eq!(tax["rounding"]["status"], "assumption");
    let lines = tax["lines"].as_array().unwrap();
    assert!(lines.len() >= 2, "{lines:?}");
    for line in lines {
        assert!(
            line["rule"].as_str().is_some_and(|r| !r.is_empty()),
            "{line:?}"
        );
        let has_accounts = line["accounts"].as_array().is_some_and(|a| !a.is_empty());
        let has_input = line["input"].as_str().is_some_and(|s| !s.is_empty());
        assert!(
            has_accounts || has_input,
            "line lacks accounts and input: {line:?}"
        );
    }
    assert_eq!(value["statements"]["result"], "8000.00");
}

#[test]
fn start_help_explains_income_tax_and_its_limits() {
    let output = invoke(&["close-year", "start", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8_lossy(&output.stdout);
    for needle in [
        "income_tax",
        "not_computed",
        "INCOME_TAX_RATE_UNCONFIRMED",
        "depreciation_difference",
        "ownership_change",
        "group contribution",
        "basket-",
        "sourced income",
        "participation exemption",
        "tax return",
    ] {
        assert!(
            help.contains(needle),
            "help does not mention {needle}:\n{help}"
        );
    }
}

#[test]
fn document_show_writes_a_new_private_file_and_leaves_the_home_unchanged() {
    let home_dir = tempfile::tempdir().unwrap();
    let home = home_dir.path().to_str().unwrap();
    assert_eq!(invoke(&["--home", home, "init"]).status.code(), Some(0));
    let ledger = Ledger::open(home_dir.path()).unwrap();
    let eur = Currency::new("EUR").unwrap();
    let money = |amount: &str| Money::parse(amount, eur.clone()).unwrap();
    let seal = |date: &str, debit: &str, credit: &str, amount: &str, key: &str| {
        let date = Date::parse(date).unwrap();
        let draft = VoucherDraft::new(
            date,
            date,
            "test voucher".into(),
            vec![
                Posting {
                    account: AccountId::new(debit).unwrap(),
                    amount: money(amount),
                    side: Side::Debit,
                    vat_code: None,
                },
                Posting {
                    account: AccountId::new(credit).unwrap(),
                    amount: money(amount),
                    side: Side::Credit,
                    vat_code: None,
                },
            ],
            None,
        )
        .unwrap();
        ledger
            .seal(
                &draft,
                &SealRequest {
                    natural_key: key.into(),
                    actor: "test".into(),
                    policy_set: PolicySet::default(),
                },
            )
            .unwrap();
    };
    seal("2025-01-02", "1910", "2000", "10000.00", "cap");
    seal("2025-03-31", "1910", "3020", "5000.00", "sale");
    for period in ledger.year_close_periods(2025).unwrap() {
        let auth = ledger
            .begin_close(&period, &format!("cp-{period}"), "test")
            .unwrap();
        ledger.seal_period(&period, &auth, "test").unwrap();
    }
    drop(ledger);

    let snapshot = |root: &std::path::Path| {
        fn walk(
            root: &std::path::Path,
            dir: &std::path::Path,
            files: &mut std::collections::BTreeMap<String, Vec<u8>>,
        ) {
            let mut entries: Vec<_> = std::fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap())
                .collect();
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                let path = entry.path();
                if path.is_dir() {
                    walk(root, &path, files);
                } else {
                    files.insert(
                        path.strip_prefix(root)
                            .unwrap()
                            .to_string_lossy()
                            .to_string(),
                        std::fs::read(&path).unwrap(),
                    );
                }
            }
        }
        let mut files = std::collections::BTreeMap::new();
        walk(root, root, &mut files);
        files
    };

    let input = r#"{"year": 2025, "comparison": {"kind": "first_fiscal_year"}, "income_tax": {"mode": "not_computed"}}"#;
    let before = snapshot(home_dir.path());
    let drafts = tempfile::tempdir().unwrap();
    let path = drafts.path().join("luonnos.html");
    let target = path.to_str().unwrap();
    let show = [
        "--home",
        home,
        "--json",
        "close-year",
        "document",
        "show",
        "--output",
        target,
    ];
    let output = invoke_with_stdin(&show, input);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["year"], 2025);
    assert_eq!(value["revision"], 0);
    assert!(value["stable_keys"].is_array());
    assert!(value["points"].is_array());
    assert!(value["next_action"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(value["notes_available"], false);
    assert_eq!(value["statements_available"], true);
    assert_eq!(value["output"], target);
    assert!(value.get("content").is_none() && value.get("html").is_none());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "only the owner can read the draft");
    }
    let html = std::fs::read_to_string(&path).unwrap();
    assert!(html.contains("Luonnos"));
    assert!(html.contains("1.1.–31.12.2025"));
    assert!(html.contains("5\u{a0}000,00"));
    assert!(html.contains("Avoimet kysymykset ovat luonnoksen alussa"));
    assert!(html.contains("Miksi kysytään"));
    assert!(html.contains("Esimerkiksi"));
    assert!(!html.contains("<script"));
    assert_eq!(
        snapshot(home_dir.path()),
        before,
        "showing the draft changed no home file"
    );

    // A second draft never replaces the first.
    let again = invoke_with_stdin(&show, input);
    assert_eq!(again.status.code(), Some(1));
    let error: serde_json::Value = serde_json::from_slice(&again.stderr).unwrap();
    assert_eq!(error["error_code"], "OUTPUT_EXISTS");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), html);

    // Without --output the draft itself is the output, as in `report statements`.
    let piped = invoke_with_stdin(&["--home", home, "close-year", "document", "show"], input);
    assert_eq!(piped.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&piped.stdout), html);
    let piped = invoke_with_stdin(
        &[
            "--home",
            home,
            "--json",
            "close-year",
            "document",
            "show",
            "--output",
            "-",
        ],
        input,
    );
    let piped: serde_json::Value = serde_json::from_slice(&piped.stdout).unwrap();
    assert_eq!(piped["output"], "-");
    assert_eq!(piped["content"], html);

    // Human output names the file, the next action and every point.
    let second = drafts.path().join("toinen.html");
    let human = invoke_with_stdin(
        &[
            "--home",
            home,
            "close-year",
            "document",
            "show",
            "--output",
            second.to_str().unwrap(),
        ],
        input,
    );
    assert_eq!(human.status.code(), Some(0));
    let human = String::from_utf8_lossy(&human.stdout);
    assert!(human.contains("year-end draft 2025"), "{human}");
    assert!(human.contains(second.to_str().unwrap()), "{human}");
    assert!(
        human.contains("[Vastaa] Mikä on yhtiön virallinen nimi"),
        "{human}"
    );

    // The same command follows a run by --run-id.
    let started = invoke_with_stdin(&["--home", home, "--json", "close-year", "start"], input);
    assert_eq!(
        started.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    let run_id = serde_json::from_slice::<serde_json::Value>(&started.stdout).unwrap()["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    let before = snapshot(home_dir.path());
    let output = invoke(&[
        "--home",
        home,
        "--json",
        "close-year",
        "document",
        "show",
        "--run-id",
        &run_id,
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["run_id"], run_id);
    assert_eq!(value["year"], 2025);
    assert_eq!(snapshot(home_dir.path()), before);

    let request = serde_json::json!({"year":2025,"revision":value["revision"],"binding":value["binding"],
        "context":{"kind":"run","run_id":run_id},"answer":{"key":"staff","value":{"current":"0","previous":null}},
        "respondent":"Board chair","source":"Made-up payroll register","source_date":"2025-12-31",
        "evidence":"Synthetic private confirmation."});
    let update = ["--home", home, "--json", "close-year", "document", "update"];
    let mut dry_run = update.to_vec();
    dry_run.push("--dry-run");
    let checked = invoke_with_stdin(&dry_run, &request.to_string());
    assert_eq!(
        checked.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    assert_eq!(snapshot(home_dir.path()), before);
    let saved = invoke_with_stdin(&update, &request.to_string());
    assert_eq!(
        saved.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    let returned: serde_json::Value = serde_json::from_slice(&saved.stdout).unwrap();
    assert_eq!(returned["revision"], 1);
    assert_eq!(
        returned["notes"][0]["text"],
        "Henkilöstön keskimääräinen lukumäärä tilikauden aikana: 0."
    );
    assert!(!String::from_utf8_lossy(&saved.stderr).contains("Synthetic private confirmation"));
    assert!(!String::from_utf8_lossy(&saved.stdout).contains("Synthetic private confirmation"));
    let malformed = invoke_with_stdin(
        &update,
        &request
            .to_string()
            .replace("2025-12-31", "Private invalid date"),
    );
    assert_eq!(malformed.status.code(), Some(1));
    assert!(!String::from_utf8_lossy(&malformed.stderr).contains("Private invalid date"));

    let help =
        String::from_utf8_lossy(&invoke(&["close-year", "document", "--help"]).stdout).to_string();
    for needle in [
        "show",
        "update",
        "stdin",
        "--run-id",
        "Luonnos",
        "interview",
    ] {
        assert!(
            help.contains(needle),
            "document help lacks {needle}:\n{help}"
        );
    }
    let show_help =
        String::from_utf8_lossy(&invoke(&["close-year", "document", "show", "--help"]).stdout)
            .to_string();
    for needle in [
        "--run-id",
        "--output",
        "OUTPUT_EXISTS",
        "year",
        "revision",
        "stable keys",
        "numbered points",
    ] {
        assert!(
            show_help.contains(needle),
            "document show help lacks {needle}:\n{show_help}"
        );
    }
}
