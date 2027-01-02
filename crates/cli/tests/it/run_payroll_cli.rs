use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};

use crate::common;

const EXAMPLE: &str = include_str!("../../data/hourly-pay-example.json");
const WEEKLY_EXAMPLE: &str = include_str!("../../data/weekly-pay-example.json");

fn run(home: &Path, args: &[&str], input: &str, json: bool) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_aggountant"));
    cmd.arg("--home").arg(home);
    if json {
        cmd.arg("--json");
    }
    let mut child = cmd
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    common::feed_stdin(&mut child, input.as_bytes());
    child.wait_with_output().unwrap()
}

fn ok(out: Output) -> Value {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn refuse(out: Output) -> Value {
    assert_eq!(out.status.code(), Some(1), "{:?}", out);
    assert!(out.stdout.is_empty());
    serde_json::from_slice(&out.stderr).unwrap()
}

fn practice_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    ok(run(home.path(), &["init"], "", true));
    home
}

#[test]
fn legacy_run_refuses_to_compute_placeholder_rates_without_creating_a_run() {
    let dir = practice_home();
    let home = dir.path();
    let input = r#"{"payment_date":"2026-02-27","employees":[{"employee_id":"e-1","gross":{"amount":"3000.00","currency":"EUR"},"tulolaji":"201"}]}"#;
    let error = refuse(run(home, &["run-payroll", "start"], input, true));
    assert_eq!(error["error_code"], "PAYROLL_RATES");
    assert_explained(home, "PAYROLL_RATES");
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains("payroll compute"));
    assert_eq!(ok(run(home, &["run", "list"], "", true))["runs"], json!([]));
    assert_eq!(
        ok(run(home, &["voucher", "verify"], "", true))["voucher_count"],
        0
    );
}

fn seal_input(proposal: &Value) -> String {
    json!({"draft": proposal["draft"], "natural_key": proposal["natural_key"]}).to_string()
}

fn close_period(home: &Path, period: &str, seal: bool) {
    let close = ok(run(
        home,
        &["run", "start", "close-period", "--period", period],
        "",
        true,
    ));
    assert_eq!(close["status"], "awaiting_gate");
    if seal {
        let closed = ok(run(
            home,
            &[
                "run",
                "answer",
                "--run-id",
                close["run_id"].as_str().unwrap(),
                "--gate",
                "ApproveClose",
                "--answer",
                "approve",
            ],
            "",
            true,
        ));
        assert_eq!(closed["status"], "completed");
    }
}

#[test]
fn january_wage_and_both_vouchers_match_to_the_cent() {
    let dir = practice_home();
    let home = dir.path();
    // The calculation is read-only and has no reason to open/recreate the employee store.
    let pii = home.join("masterdata/pii.sqlite");
    std::fs::remove_file(&pii).unwrap();
    let out = ok(run(home, &["payroll", "compute"], EXAMPLE, true));
    assert!(!pii.exists());
    assert_eq!(out["schema_version"], 1);
    let v = &out["calculation"];
    assert_eq!(
        v["pay_lines"],
        json!([
            {"income_type": 201, "name": "Time-rate pay", "hours": "20", "hourly_eur": "25.00",
             "supplement_percent": null, "amount": {"amount": "500.00", "currency": "EUR"}},
            {"income_type": 221, "name": "Sunday work compensation", "hours": "20", "hourly_eur": "25.00",
             "supplement_percent": "100", "amount": {"amount": "500.00", "currency": "EUR"}}
        ])
    );
    for (field, amount) in [
        ("gross", "1000.00"),
        ("employee_tyel", "73.00"),
        ("employee_unemployment", "7.40"),
        ("net", "794.60"),
        ("total_deductions", "205.40"),
        ("employer_health", "18.70"),
        ("tax_payment", "143.70"),
        ("unemployment_invoice_estimate", "10.00"),
        ("daily_allowance_in_withholding", "8.20"),
        ("employer_total_cost_estimate", "1205.30"),
    ] {
        assert_eq!(v[field]["amount"], amount, "{field}");
    }
    for (field, amount) in [
        ("tyel_total_estimate", "252.00"),
        ("employer_tyel_estimate", "179.00"),
        ("employer_unemployment_estimate", "2.60"),
        ("employer_accident_estimate", "5.00"),
    ] {
        assert_eq!(v[field]["amount"]["amount"], amount, "{field}");
        assert_eq!(v[field]["estimated"], true, "{field}");
    }
    assert_eq!(v["withholding"]["amount"]["amount"], "125.00");
    assert_eq!(v["withholding"]["ceiling_remaining"]["amount"], "24000.00");
    assert_eq!(v["withholding"]["ceiling_crossed"], false);
    assert_eq!(v["year_totals_after"]["year"], 2027);
    assert_eq!(v["year_totals_after"]["payments"], 1);
    assert_eq!(v["year_totals_after"]["net"]["amount"], "794.60");
    assert_eq!(v["earnings_report_due"], "2027-01-13");
    assert_eq!(v["employer_report_due"], "2027-02-05");
    assert_eq!(v["tax_payment_due"], "2027-02-12");
    for (code, amount) in [
        ("201", "500.00"),
        ("221", "500.00"),
        ("402", "125.00"),
        ("413", "73.00"),
        ("414", "7.40"),
    ] {
        assert_eq!(v["earnings_report_lines"][code]["amount"], amount);
    }
    assert_eq!(v["employer_report_lines"]["102"]["amount"], "18.70");
    assert_eq!(
        ok(run(home, &["voucher", "verify"], "", true))["voucher_count"],
        0
    );
    let drafts = v["voucher_proposals"].as_array().unwrap();
    assert_eq!(drafts.len(), 2);
    assert!(v["voucher_blocker"].is_null());
    assert_eq!(
        drafts[1]["requires_accrual_natural_key"],
        drafts[0]["natural_key"]
    );
    assert_eq!(v["accounts"].as_object().unwrap().len(), 8);
    assert_eq!(v["accounts"]["wages"]["id"], "5000");
    let human = run(home, &["payroll", "compute"], EXAMPLE, false);
    assert!(human.status.success());
    let human = String::from_utf8(human.stdout).unwrap();
    assert!(human.contains("Pay the employee €794.60 on 2027-01-08"));
    assert!(human.contains("If it is refused, do not seal the payment voucher"));
    let name = v["accounts"]["wages"]["name"].as_str().unwrap();
    assert!(human.contains(&format!("wages: 5000 {name}")));
    assert!(human.contains("Nothing was posted, paid or filed."));
    let accrual = &drafts[0]["draft"];
    let payment = &drafts[1]["draft"];
    assert_eq!(accrual["posting_date"], "2026-12-31");
    assert_eq!(payment["posting_date"], "2027-01-08");
    type Posting<'a> = (&'a str, &'a str, &'a str);
    let accrual_postings: &[Posting] = &[
        ("5000", "debit", "1000.00"),
        ("5400", "debit", "179.00"),
        ("5500", "debit", "26.30"),
        ("2760", "credit", "1205.30"),
    ];
    let payment_postings: &[Posting] = &[
        ("2760", "debit", "1205.30"),
        ("2790", "credit", "794.60"),
        ("2770", "credit", "125.00"),
        ("2780", "credit", "18.70"),
        ("2740", "credit", "267.00"),
    ];
    for (draft, expected) in [(accrual, accrual_postings), (payment, payment_postings)] {
        let postings: Vec<_> = draft["postings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    p["account"].as_str().unwrap(),
                    p["side"].as_str().unwrap(),
                    p["amount"]["amount"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(postings, expected);
        assert!(!draft["description"]
            .as_str()
            .unwrap()
            .contains("Example employee"));
    }
    for draft in drafts {
        let input = seal_input(draft);
        assert_eq!(
            ok(run(home, &["voucher", "validate"], &input, true))["ok"],
            true
        );
        ok(run(home, &["voucher", "seal"], &input, true));
    }
    assert_eq!(
        ok(run(home, &["voucher", "verify"], "", true))["voucher_count"],
        2
    );
    let again = ok(run(home, &["payroll", "compute"], EXAMPLE, true));
    assert_eq!(again["calculation"]["voucher_proposals"], json!([]));
    assert_eq!(
        again["calculation"]["voucher_blocker"]["code"],
        "NATURAL_KEY_ALREADY_SEALED"
    );
}

#[test]
fn weekly_example_matches_the_help_and_clears_the_sealed_december_accrual() {
    let dir = practice_home();
    let home = dir.path();
    let help = run(home, &["payroll", "compute", "--help"], "", false);
    assert!(help.status.success());
    let help = String::from_utf8(help.stdout).unwrap();
    let shown = help
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("[{\"weeks\""))
        .unwrap();
    let input: Value = serde_json::from_str(WEEKLY_EXAMPLE).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(shown).unwrap(),
        input["lines"]
    );

    let out = ok(run(home, &["payroll", "compute"], WEEKLY_EXAMPLE, true));
    let v = &out["calculation"];
    assert_eq!(
        v["pay_lines"],
        json!([
            {"income_type": 201, "name": "Time-rate pay", "weeks": "3", "weekly_eur": "500.00",
             "amount": {"amount": "1500.00", "currency": "EUR"}},
            {"income_type": 201, "name": "Time-rate pay", "hours": "10", "agreed_hours": "37.5", "weekly_eur": "500.00",
             "amount": {"amount": "133.33", "currency": "EUR"}}
        ])
    );
    for (field, amount) in [
        ("gross", "1633.33"),
        ("net", "1297.84"),
        ("employee_tyel", "119.23"),
        ("employee_unemployment", "12.09"),
        ("employer_health", "30.54"),
        ("employer_total_cost_estimate", "1968.66"),
        ("tax_payment", "234.71"),
    ] {
        assert_eq!(v[field]["amount"], amount, "{field}");
    }
    assert_eq!(v["withholding"]["amount"]["amount"], "204.17");
    assert_eq!(v["earnings_report_lines"]["201"]["amount"], "1633.33");
    assert!(v["earnings_report_lines"].get("221").is_none());
    let proposals = v["voucher_proposals"].as_array().unwrap();
    assert_eq!(proposals.len(), 2);
    assert_eq!(
        proposals[1]["requires_accrual_natural_key"],
        proposals[0]["natural_key"]
    );
    for (proposal, date) in proposals.iter().zip(["2026-12-31", "2027-01-08"]) {
        assert_eq!(proposal["draft"]["posting_date"], date);
        let input = seal_input(proposal);
        assert_eq!(
            ok(run(home, &["voucher", "validate"], &input, true))["ok"],
            true
        );
        ok(run(home, &["voucher", "seal"], &input, true));
    }
    assert_eq!(
        ok(run(home, &["voucher", "verify"], "", true))["voucher_count"],
        2
    );
    for (number, side) in [("1", "credit"), ("2", "debit")] {
        let sealed = ok(run(home, &["voucher", "show", number], "", true));
        let postings = sealed["body"]["postings"].as_array().unwrap();
        let accrual: Vec<_> = postings.iter().filter(|p| p["account"] == "2760").collect();
        assert_eq!(accrual.len(), 1);
        assert_eq!(accrual[0]["side"], side);
        assert_eq!(accrual[0]["amount"]["amount"], "1968.66");
    }
}

#[test]
fn whole_or_partial_weeks_and_mixed_pay_use_the_agreed_basis() {
    let dir = practice_home();
    let home = dir.path();
    let mut input: Value = serde_json::from_str(WEEKLY_EXAMPLE).unwrap();
    let hourly = json!({"hours":"5","hourly_eur":"20.00"});
    for (lines, expected, gross) in [
        (
            json!([{"weeks":"0","weekly_eur":"500.00","partial_weeks":[{"hours":"10","agreed_hours":"37.5"}]}]),
            vec!["133.33"],
            "133.33",
        ),
        (
            json!([{"weeks":"4","weekly_eur":"500.00"}]),
            vec!["2000.00"],
            "2000.00",
        ),
        // December 2026 has five Tue–Thu stretches for an employee who
        // works those three days each week. The two boundary weeks count.
        (
            json!([{"weeks":"5","weekly_eur":"500.00"}]),
            vec!["2500.00"],
            "2500.00",
        ),
        // 4.03 × 1.5 / 3 = 2.015; 4.03 × 2 / 8 = 1.0075. Round separately.
        (
            json!([hourly, {"weeks":"0","weekly_eur":"4.03","partial_weeks":[{"hours":"1.5","agreed_hours":"3"},{"hours":"2","agreed_hours":"8"}]}]),
            vec!["100.00", "2.02", "1.01"],
            "103.03",
        ),
    ] {
        input["lines"] = lines;
        let out = ok(run(home, &["payroll", "compute"], &input.to_string(), true));
        let v = &out["calculation"];
        let amounts: Vec<_> = v["pay_lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line["amount"]["amount"].as_str().unwrap())
            .collect();
        assert_eq!(amounts, expected);
        assert_eq!(v["gross"]["amount"], gross);
        assert_eq!(v["earnings_report_lines"]["201"]["amount"], gross);
    }
}

#[test]
fn invalid_weekly_lines_refuse_without_figures_and_name_the_remedy() {
    let dir = practice_home();
    let home = dir.path();
    let mut input: Value = serde_json::from_str(WEEKLY_EXAMPLE).unwrap();
    for (line, code, field, remedy) in [
        (
            json!({"weeks":"1","weekly_eur":"500","sunday":{"hours":"1","percent":"100"}}),
            "INVALID_HOURLY_PAY",
            "sunday",
            "agreed hourly basis",
        ),
        (
            json!({"weeks":"1","weekly_eur":"500","holiday":true}),
            "INVALID_INPUT",
            "holiday",
            "accepted fields",
        ),
        (
            json!({"weeks":"3.5","weekly_eur":"500"}),
            "INVALID_HOURLY_PAY",
            "weeks",
            "put fractions in partial_weeks",
        ),
        (
            json!({"weekly_eur":"500"}),
            "INVALID_HOURLY_PAY",
            "weeks",
            "supply weeks",
        ),
        (
            json!({"weeks":"03","weekly_eur":"500"}),
            "INVALID_HOURLY_PAY",
            "weeks",
            "leading zeros",
        ),
        (
            json!({"weeks":"0","weekly_eur":"500","partial_weeks":[{"hours":"37.5","agreed_hours":"37.5"}]}),
            "INVALID_HOURLY_PAY",
            "partial_weeks[0].hours",
            "state a completed week in weeks",
        ),
        (
            json!({"weeks":"0","weekly_eur":"500","partial_weeks":[{"hours":"38","agreed_hours":"37.5"}]}),
            "INVALID_HOURLY_PAY",
            "partial_weeks[0].hours",
            "handle any overtime separately",
        ),
        (
            json!({"weeks":"0","weekly_eur":"500","partial_weeks":[{"hours":"1","agreed_hours":"0"}]}),
            "INVALID_HOURLY_PAY",
            "partial_weeks[0].agreed_hours",
            "supply the positive agreed hours",
        ),
        (
            json!({"weeks":"1","weekly_eur":"500","partial_weeks":[{"hours":"0","agreed_hours":"37.5"}]}),
            "INVALID_HOURLY_PAY",
            "partial_weeks[0].hours",
            "omit this unpaid partial week",
        ),
        (
            json!({"weeks":"1","weekly_eur":"0.01","partial_weeks":[{"hours":"1","agreed_hours":"37.5"}]}),
            "INVALID_HOURLY_PAY",
            "partial_weeks[0].hours",
            "omit this unpaid partial week",
        ),
        (
            json!({"weeks":"1","weekly_eur":"0.00"}),
            "INVALID_HOURLY_PAY",
            "weekly_eur",
            "supply a positive weekly wage",
        ),
        (
            json!({"weeks":"0","weekly_eur":"500"}),
            "INVALID_HOURLY_PAY",
            "weeks",
            "supply at least one whole or partial week",
        ),
        (
            json!({"weeks":"7","weekly_eur":"500"}),
            "INVALID_HOURLY_PAY",
            "weeks",
            "only this period's weeks, once each",
        ),
        (
            json!({"weeks":"4","weekly_eur":"500","partial_weeks":vec![json!({"hours":"10","agreed_hours":"37.5"}); 3]}),
            "INVALID_HOURLY_PAY",
            "partial_weeks",
            "only this period's weeks, once each",
        ),
        (
            json!({"weeks":"1","weekly_eur":"500","hours":"1","hourly_eur":"20"}),
            "INVALID_HOURLY_PAY",
            "hourly_eur",
            "use a separate hourly line",
        ),
        (
            json!({"weeks":"1","weekly_eur":"500","partial_weeks":[{"hours":"1","agreement_hours":"37.5"}]}),
            "INVALID_INPUT",
            "agreement_hours",
            "agreed_hours",
        ),
    ] {
        input["lines"] = json!([{"hours":"5","hourly_eur":"20.00"}, line]);
        let error = refuse(run(home, &["payroll", "compute"], &input.to_string(), true));
        assert_eq!(error["error_code"], code, "{line}");
        let message = error["message"].as_str().unwrap();
        assert!(
            message.contains("lines[1]") && message.contains(field) && message.contains(remedy),
            "{message}"
        );
    }
    input["lines"] = json!([{"weeks":"3","weekly_eur":"500"}, {"weeks":"2","weekly_eur":"501"}]);
    // December 2026 touches five calendar weeks, February 2027 only four. The limit
    // is shared between rates/lines rather than applied to each in isolation.
    let out = ok(run(home, &["payroll", "compute"], &input.to_string(), true));
    assert_eq!(out["calculation"]["gross"]["amount"], "2502.00");
    input["earnings_start"] = json!("2027-02-01");
    input["earnings_end"] = json!("2027-02-28");
    input["payment_date"] = json!("2027-03-08");
    let error = refuse(run(home, &["payroll", "compute"], &input.to_string(), true));
    assert_eq!(error["error_code"], "INVALID_HOURLY_PAY");
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains("lines[1].weeks exceed the whole weeks"));
}

#[test]
fn weekly_week_cap_follows_the_earnings_period() {
    let dir = practice_home();
    let home = dir.path();
    let mut input: Value = serde_json::from_str(WEEKLY_EXAMPLE).unwrap();
    input["tax_card"] = json!({"status":"no_card","prior_year_rate_applies":false});
    input["year_totals_before"] = Value::Null;
    input["earnings_start"] = json!("2026-12-28");
    input["earnings_end"] = json!("2026-12-31");

    input["lines"] = json!([{"weeks":"6","weekly_eur":"500.00"}]);
    let error = refuse(run(home, &["payroll", "compute"], &input.to_string(), true));
    assert_eq!(error["error_code"], "INVALID_HOURLY_PAY");
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains("lines[0].weeks"));

    input["lines"] = json!([{"weeks":"1","weekly_eur":"500.00"}]);
    let out = ok(run(home, &["payroll", "compute"], &input.to_string(), true));
    assert_eq!(out["calculation"]["gross"]["amount"], "500.00");

    input["earnings_start"] = json!("2026-12-03");
    input["earnings_end"] = json!("2026-12-08");
    input["lines"] = json!([{"weeks":"2","weekly_eur":"500.00"}]);
    let out = ok(run(home, &["payroll", "compute"], &input.to_string(), true));
    assert_eq!(out["calculation"]["gross"]["amount"], "1000.00");

    input["earnings_start"] = json!("2026-12-31");
    input["earnings_end"] = json!("2026-12-31");
    input["lines"] = json!([{"weeks":"1","weekly_eur":"500.00"}]);
    let error = refuse(run(home, &["payroll", "compute"], &input.to_string(), true));
    assert_eq!(error["error_code"], "INVALID_HOURLY_PAY");
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains("lines[0].weeks"));

    input["lines"] = json!([{"weeks":"0","weekly_eur":"500.00","partial_weeks":[{"hours":"7.5","agreed_hours":"37.5"}]}]);
    let out = ok(run(home, &["payroll", "compute"], &input.to_string(), true));
    assert_eq!(out["calculation"]["gross"]["amount"], "100.00");

    // Eight days touch two calendar weeks; both may be partial.
    input["earnings_start"] = json!("2026-12-01");
    input["earnings_end"] = json!("2026-12-08");
    input["payment_date"] = json!("2027-01-08");
    input["tax_card"] = json!({
        "status":"valid","valid_from":"2027-01-01","valid_to":"2027-12-31",
        "basic_percent":"12.5","additional_percent":"35",
        "income_ceiling_eur":"25000.00","earnings_already_counted_eur":"0.00"
    });
    input["lines"] = json!([{"weeks":"0","weekly_eur":"500.00","partial_weeks":[{"hours":"10","agreed_hours":"37.5"},{"hours":"20","agreed_hours":"37.5"}]}]);
    let out = ok(run(home, &["payroll", "compute"], &input.to_string(), true));
    assert_eq!(out["calculation"]["gross"]["amount"], "400.00");
}

#[test]
fn weekly_week_split_over_two_months_shares_the_weekly_wage() {
    let dir = practice_home();
    let home = dir.path();
    let base: Value = serde_json::from_str(WEEKLY_EXAMPLE).unwrap();
    let mut amounts = Vec::new();
    for (start, end, payment, hours) in [
        ("2026-11-01", "2026-11-30", "2026-12-05", "20"),
        ("2026-12-01", "2026-12-31", "2027-01-08", "17.5"),
    ] {
        let mut input = base.clone();
        input["earnings_start"] = json!(start);
        input["earnings_end"] = json!(end);
        input["payment_date"] = json!(payment);
        if payment.starts_with("2026") {
            input["tax_card"] = json!({"status":"no_card","prior_year_rate_applies":false});
            input["year_totals_before"] = Value::Null;
        }
        input["lines"] = json!([{"weeks":"0","weekly_eur":"500.00","partial_weeks":[{"hours":hours,"agreed_hours":"37.5"}]}]);
        let out = ok(run(home, &["payroll", "compute"], &input.to_string(), true));
        amounts.push(
            out["calculation"]["pay_lines"][0]["amount"]["amount"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    assert_eq!(amounts, vec!["266.67", "233.33"]);
    let cents: i64 = amounts
        .iter()
        .map(|amount| {
            let (whole, frac) = amount.split_once('.').unwrap();
            whole.parse::<i64>().unwrap() * 100 + frac.parse::<i64>().unwrap()
        })
        .sum();
    assert_eq!(cents, 50_000);
}

#[test]
fn weekly_wage_in_the_same_fiscal_year_needs_no_accrual_and_works_without_a_card() {
    let dir = practice_home();
    let home = dir.path();
    let mut input: Value = serde_json::from_str(WEEKLY_EXAMPLE).unwrap();
    input["payment_date"] = json!("2026-12-31");
    input["tax_card"] = json!({
        "status":"valid","valid_from":"2026-01-01","valid_to":"2026-12-31",
        "basic_percent":"12.5","additional_percent":"35",
        "income_ceiling_eur":"25000.00","earnings_already_counted_eur":"0.00"
    });
    input["year_totals_before"] = Value::Null;
    input["lines"] = json!([{"weeks":"3","weekly_eur":"500.00"}]);
    let out = ok(run(home, &["payroll", "compute"], &input.to_string(), true));
    let c = &out["calculation"];
    assert_eq!(c["gross"]["amount"], "1500.00");
    assert_eq!(c["withholding"]["amount"]["amount"], "187.50");
    let proposals = c["voucher_proposals"].as_array().unwrap();
    assert_eq!(proposals.len(), 1);
    assert!(proposals[0].get("requires_accrual_natural_key").is_none());
    assert_eq!(proposals[0]["draft"]["posting_date"], "2026-12-31");

    input["tax_card"] = json!({"status":"no_card","prior_year_rate_applies":false});
    let out = ok(run(home, &["payroll", "compute"], &input.to_string(), true));
    let c = &out["calculation"];
    assert_eq!(c["withholding"]["amount"]["amount"], "900.00");
    assert_eq!(c["withholding"]["source"], "statutory_no_card_rate");
    assert_eq!(c["net"]["amount"], "477.15");
    assert_eq!(c["voucher_proposals"].as_array().unwrap().len(), 1);

    input["tax_card"] = Value::Null;
    let error = refuse(run(home, &["payroll", "compute"], &input.to_string(), true));
    assert_eq!(error["error_code"], "TAX_CARD_MISSING");
}

#[test]
fn unsuitable_periods_and_changed_accruals_do_not_hide_the_wage() {
    for (period, seal, accrual, changed, same_year, code) in [
        ("2025-12", true, false, false, false, "PERIOD_SEALED"),
        ("2025-12", false, false, false, false, "PERIOD_CLOSING"),
        ("2025-Q4", true, false, false, false, "PERIOD_SEALED"),
        ("2025-12", true, true, false, false, ""),
        ("2025-12", true, true, true, false, "IDEMPOTENCY_KEY_REUSE"),
        ("2026-01", true, false, false, false, "PERIOD_SEALED"),
        ("2026-01", true, false, false, true, "PERIOD_SEALED"),
    ] {
        let dir = practice_home();
        let home = dir.path();
        let mut input: Value = serde_json::from_str(EXAMPLE).unwrap();
        // Keep the cross-year accrual and payment in ended periods so the test
        // does not depend on today's date.
        input["payment_date"] = json!("2026-01-08");
        input["earnings_start"] = json!("2025-12-13");
        input["earnings_end"] = json!("2025-12-31");
        input["tax_card"]["valid_from"] = json!("2026-01-01");
        input["tax_card"]["valid_to"] = json!("2026-12-31");
        input["year_totals_before"]["year"] = json!(2026);
        if same_year {
            input["earnings_start"] = json!("2026-01-01");
            input["earnings_end"] = json!("2026-01-07");
        }
        let first = ok(run(home, &["payroll", "compute"], &input.to_string(), true));
        let first = first["calculation"]["voucher_proposals"]
            .as_array()
            .unwrap();
        let key = if period.starts_with("2025") {
            &first[0]["natural_key"]
        } else {
            &first.last().unwrap()["natural_key"]
        };
        if accrual {
            ok(run(
                home,
                &["voucher", "seal"],
                &seal_input(&first[0]),
                true,
            ));
        }
        close_period(home, period, seal);
        if changed {
            input["accident_insurance_percent"] = json!("1.00");
        }
        let out = ok(run(home, &["payroll", "compute"], &input.to_string(), true));
        let c = &out["calculation"];
        assert_eq!(c["net"]["amount"], "793.10");
        if code.is_empty() {
            assert!(c["voucher_blocker"].is_null());
            assert_eq!(c["voucher_proposals"], json!([first[1]]));
            let human = run(home, &["payroll", "compute"], &input.to_string(), false);
            assert!(human.status.success());
            assert!(String::from_utf8(human.stdout)
                .unwrap()
                .contains("only the payment voucher is proposed"));
        } else {
            assert_eq!(c["voucher_proposals"], json!([]));
            assert_eq!(c["voucher_blocker"]["code"], code);
            assert_eq!(&c["voucher_blocker"]["natural_key"], key);
            assert!(c["warnings"]
                .as_array()
                .unwrap()
                .contains(&c["voucher_blocker"]["message"]));
        }
        assert_eq!(
            ok(run(home, &["voucher", "verify"], "", true))["voucher_count"],
            u8::from(accrual)
        );
    }
}

#[test]
fn moving_the_payday_into_the_earnings_year_does_not_duplicate_a_sealed_accrual() {
    let dir = practice_home();
    let home = dir.path();
    let before = ok(run(home, &["payroll", "compute"], EXAMPLE, true));
    let accrual = &before["calculation"]["voucher_proposals"][0];
    ok(run(home, &["voucher", "seal"], &seal_input(accrual), true));

    let mut input: Value = serde_json::from_str(EXAMPLE).unwrap();
    input["payment_date"] = json!("2026-12-31");
    input["tax_card"] = json!({"status":"no_card","prior_year_rate_applies":false});
    input["year_totals_before"] = Value::Null;
    let computed = ok(run(home, &["payroll", "compute"], &input.to_string(), true));
    let calculation = &computed["calculation"];
    assert_eq!(calculation["net"]["amount"], "318.10");
    assert_eq!(calculation["voucher_proposals"], json!([]));
    let blocker = &calculation["voucher_blocker"];
    assert_eq!(blocker["code"], "PAYROLL_ACCRUAL_ALREADY_SEALED");
    assert_eq!(blocker["natural_key"], accrual["natural_key"]);
    assert_explained(home, "PAYROLL_ACCRUAL_ALREADY_SEALED");
}

#[test]
fn a_payment_sealed_out_of_order_is_reported_with_its_missing_accrual() {
    let dir = practice_home();
    let home = dir.path();
    let before = ok(run(home, &["payroll", "compute"], EXAMPLE, true));
    let proposals = &before["calculation"]["voucher_proposals"];
    ok(run(
        home,
        &["voucher", "seal"],
        &seal_input(&proposals[1]),
        true,
    ));
    let computed = ok(run(home, &["payroll", "compute"], EXAMPLE, true));
    let calculation = &computed["calculation"];
    assert_eq!(calculation["voucher_proposals"], json!([]));
    let blocker = &calculation["voucher_blocker"];
    assert_eq!(blocker["code"], "NATURAL_KEY_ALREADY_SEALED");
    assert!(blocker["message"].as_str().unwrap().contains(&format!(
        "required accrual {} is not sealed",
        proposals[0]["natural_key"].as_str().unwrap()
    )));
}

#[test]
fn payroll_preview_reads_with_a_writer_and_without_a_migration() {
    let dir = practice_home();
    let home = dir.path();
    let mut conn = rusqlite::Connection::open(home.join("fiscal.sqlite")).unwrap();
    // The existing calendar-only preview already accepted v7. Later additions
    // must not be required or installed by the new period/key check.
    conn.execute_batch("DROP TABLE bank_source_observation; DROP TABLE bank_event; DROP TABLE fiscal_year_asset_register; PRAGMA user_version=7;").unwrap();
    let writer = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    let out = ok(run(home, &["payroll", "compute"], EXAMPLE, true));
    assert_eq!(
        out["calculation"]["voucher_proposals"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        writer
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        7
    );
}

#[test]
fn vouchers_follow_the_company_fiscal_year_not_the_payment_tax_year() {
    let dir = practice_home();
    let home = dir.path();
    for (start, end) in [("2026-07-01", "2027-06-30"), ("2027-07-01", "2028-06-30")] {
        ok(run(
            home,
            &["fiscal-year", "define", "--start", start, "--end", end],
            "",
            true,
        ));
    }
    let out = ok(run(home, &["payroll", "compute"], EXAMPLE, true));
    assert_eq!(
        out["calculation"]["voucher_proposals"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let mut v: Value = serde_json::from_str(EXAMPLE).unwrap();
    v["earnings_start"] = json!("2027-06-01");
    v["earnings_end"] = json!("2027-06-20");
    v["payment_date"] = json!("2027-07-08");
    let out = ok(run(home, &["payroll", "compute"], &v.to_string(), true));
    assert_eq!(
        out["calculation"]["voucher_proposals"][0]["draft"]["document_date"],
        "2027-06-20"
    );
    assert_eq!(
        out["calculation"]["voucher_proposals"][0]["draft"]["posting_date"],
        "2027-06-30"
    );
    assert_eq!(
        out["calculation"]["voucher_proposals"][1]["draft"]["posting_date"],
        "2027-07-08"
    );
}

#[test]
fn supplements_ceiling_and_year_totals_do_not_require_payslip_arithmetic() {
    let dir = practice_home();
    let compute = |v: &Value| {
        ok(run(
            dir.path(),
            &["payroll", "compute"],
            &v.to_string(),
            true,
        ))["calculation"]
            .clone()
    };
    let mut v: Value = serde_json::from_str(EXAMPLE).unwrap();
    v["lines"][0]["sunday"] = Value::Null;
    v["year_totals_before"] = Value::Null;
    let out = compute(&v);
    assert_eq!(out["net"]["amount"], "397.30");
    assert!(out["year_totals_after"].is_null());
    assert!(out["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w.as_str().unwrap().contains("Year totals unavailable")));
    v = serde_json::from_str(EXAMPLE).unwrap();
    v["payment_date"] = json!("2027-02-08");
    v["tax_card"]["earnings_already_counted_eur"] = json!("24600.00");
    v["year_totals_before"] = json!({"year":2027,"gross_eur":"24600.00","withholding_eur":"3075.00","tyel_eur":"1795.80","unemployment_eur":"182.04","net_eur":"19547.16","payments":1});
    let out = compute(&v);
    assert_eq!(out["withholding"]["amount"]["amount"], "260.00");
    assert_eq!(out["net"]["amount"], "659.60");
    assert_eq!(out["withholding"]["bands"][0]["amount"]["amount"], "50.00");
    assert_eq!(out["withholding"]["bands"][1]["amount"]["amount"], "210.00");
    assert_eq!(out["withholding"]["ceiling_remaining"]["amount"], "0.00");
    assert_eq!(out["withholding"]["ceiling_crossed"], true);
    for (field, amount) in [
        ("gross", "25600.00"),
        ("withholding", "3335.00"),
        ("tyel", "1868.80"),
        ("unemployment", "189.44"),
        ("net", "20206.76"),
    ] {
        assert_eq!(out["year_totals_after"][field]["amount"], amount, "{field}");
    }
    assert_eq!(out["year_totals_after"]["payments"], 2);

    // Both bands individually round up but the legal final result rounds only once.
    v["tax_card"]["earnings_already_counted_eur"] = json!("24600.05");
    v["tax_card"]["basic_percent"] = json!("10");
    v["tax_card"]["additional_percent"] = json!("50");
    let out = compute(&v);
    assert_eq!(out["withholding"]["amount"]["amount"], "340.02");
    assert_eq!(out["withholding"]["bands"][0]["amount"]["amount"], "40.00");
    assert_eq!(out["withholding"]["bands"][1]["amount"]["amount"], "300.02");
}

#[test]
fn earlier_rate_edition_and_explicit_no_card_are_separate_from_missing_inputs() {
    let dir = practice_home();
    let mut v: Value = serde_json::from_str(EXAMPLE).unwrap();
    v["payment_date"] = json!("2026-12-31");
    v["tax_card"] = json!({"status":"no_card","prior_year_rate_applies":false});
    v["year_totals_before"] = Value::Null;
    let out = ok(run(
        dir.path(),
        &["payroll", "compute"],
        &v.to_string(),
        true,
    ));
    let c = &out["calculation"];
    assert_eq!(c["rates"]["valid_to"], "2026-12-31");
    assert_eq!(c["net"]["amount"], "318.10");
    assert_eq!(
        c["withholding_without_card_rate"]["valid_from"],
        "2026-01-01"
    );
    assert_eq!(c["withholding_without_card_rate"]["valid_to"], "2027-12-31");
    assert_eq!(c["employer_health"]["amount"], "19.10");
    assert_eq!(
        c["employer_unemployment_estimate"]["amount"]["amount"],
        "3.10"
    );
    assert_eq!(c["earnings_report_due"], "2027-01-05");
    assert_eq!(c["voucher_proposals"].as_array().unwrap().len(), 1);
    v["payment_date"] = json!("2027-01-01");
    v["accident_insurance_percent"] = Value::Null;
    let out = ok(run(
        dir.path(),
        &["payroll", "compute"],
        &v.to_string(),
        true,
    ));
    let c = &out["calculation"];
    assert_eq!(c["earnings_report_due"], "2027-01-07");
    assert!(c["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w.as_str().unwrap().contains("not a Finnish bank day")));
    assert_eq!(c["voucher_proposals"], json!([]));
    assert!(c["employer_total_cost_estimate"].is_null());
    assert_eq!(c["voucher_blocker"]["code"], "ACCIDENT_RATE_MISSING");
    assert_explained(dir.path(), "ACCIDENT_RATE_MISSING");
}

#[test]
fn unsupported_or_incomplete_wages_return_no_calculation() {
    let dir = practice_home();
    let example: Value = serde_json::from_str(EXAMPLE).unwrap();
    for (pointer, value, code) in [
        ("/payment_date", json!("2028-01-08"), "RATE_UNCONFIRMED"),
        ("/age_at_payment", json!(65), "CONTRIBUTION_AGE_UNSUPPORTED"),
        ("/employment", json!("yel_owner"), "YEL_OWNER_UNSUPPORTED"),
        ("/employment", json!("part_owner"), "PART_OWNER_UNSUPPORTED"),
        ("/employment", json!("other"), "EMPLOYMENT_UNSUPPORTED"),
        (
            "/other_pay_cases",
            json!(["group_life_insurance"]),
            "GROUP_LIFE_INSURANCE_UNSUPPORTED",
        ),
        (
            "/other_pay_cases",
            json!(["temporary_employer"]),
            "TEMPORARY_EMPLOYER_UNSUPPORTED",
        ),
        (
            "/other_pay_cases",
            json!(["non_monthly_tax_period"]),
            "NON_MONTHLY_TAX_PERIOD_UNSUPPORTED",
        ),
        (
            "/lines",
            json!([{"hours":"1","hourly_eur":"25"}]),
            "LOW_GROSS_UNSUPPORTED",
        ),
        (
            "/earnings_start",
            json!("2026-11-30"),
            "MULTI_MONTH_EARNINGS_UNSUPPORTED",
        ),
        (
            "/estimated_annual_unemployment_payroll",
            Value::Null,
            "UNEMPLOYMENT_PAYROLL_MISSING",
        ),
        (
            "/other_pay_cases",
            json!(["benefits_in_kind"]),
            "BENEFITS_IN_KIND_UNSUPPORTED",
        ),
        (
            "/other_pay_cases",
            json!(["distraint"]),
            "DISTRAINT_UNSUPPORTED",
        ),
        (
            "/other_pay_cases",
            json!(["holiday_pay"]),
            "HOLIDAY_PAY_UNSUPPORTED",
        ),
        ("/tax_card", Value::Null, "TAX_CARD_MISSING"),
        (
            "/tax_card",
            json!({"status":"no_card","prior_year_rate_applies":true}),
            "PRIOR_YEAR_TAX_CARD_UNSUPPORTED",
        ),
        (
            "/tax_card/earnings_already_counted_eur",
            Value::Null,
            "TAX_CARD_TOTAL_MISSING",
        ),
        (
            "/tax_card/valid_from",
            json!("2026-01-01"),
            "TAX_CARD_INVALID_DATE",
        ),
        ("/tyel_total_percent", Value::Null, "TYEL_RATE_MISSING"),
        (
            "/only_payment_in_month",
            json!(false),
            "MULTIPLE_MONTHLY_PAYMENTS_UNSUPPORTED",
        ),
        (
            "/estimated_annual_unemployment_payroll",
            json!("1600.00"),
            "UNEMPLOYMENT_BRACKET_UNSUPPORTED",
        ),
        ("/accounts/wages", json!("2780"), "PAYROLL_ACCOUNT_INVALID"),
        ("/accounts/wages", json!("5400"), "PAYROLL_ACCOUNT_INVALID"),
        (
            "/accounts/withholding_payable",
            json!("2939"),
            "PAYROLL_ACCOUNT_INVALID",
        ),
        (
            "/accounts/insurance_payable",
            json!("2790"),
            "PAYROLL_ACCOUNT_INVALID",
        ),
        (
            "/year_totals_before/year",
            json!(2026),
            "INVALID_YEAR_TOTALS",
        ),
        (
            "/year_totals_before/net_eur",
            json!("10.00"),
            "INVALID_YEAR_TOTALS",
        ),
        ("/lines/0/sunday/hours", json!("21"), "INVALID_HOURLY_PAY"),
    ] {
        let mut v = example.clone();
        *v.pointer_mut(pointer).unwrap() = value;
        let err = refuse(run(
            dir.path(),
            &["payroll", "compute"],
            &v.to_string(),
            true,
        ));
        assert_eq!(err["error_code"], code, "{err}");
        assert_explained(dir.path(), code);
    }
    let mut earlier = example;
    earlier["earnings_start"] = json!("2025-12-01");
    earlier["earnings_end"] = json!("2025-12-20");
    let err = refuse(run(
        dir.path(),
        &["payroll", "compute"],
        &earlier.to_string(),
        true,
    ));
    assert_eq!(err["error_code"], "PAYROLL_FISCAL_YEARS_UNSUPPORTED");
    assert_explained(dir.path(), "PAYROLL_FISCAL_YEARS_UNSUPPORTED");
}

fn assert_explained(home: &Path, code: &str) {
    for lang in ["en", "fi"] {
        let out = ok(run(home, &["explain", code, "--lang", lang], "", true));
        assert_eq!(out["code"], code);
        assert_eq!(out["lang"], lang);
    }
}

#[test]
fn accounts_are_checked_without_proposals_and_sharing_is_role_based() {
    let dir = practice_home();
    let home = dir.path();
    let mut input: Value = serde_json::from_str(EXAMPLE).unwrap();
    input["accounts"]["insurance_payable"] = input["accounts"]["accrual"].clone();
    input["accounts"]["health_payable"] = input["accounts"]["withholding_payable"].clone();
    let out = ok(run(home, &["payroll", "compute"], &input.to_string(), true));
    assert_eq!(
        out["calculation"]["voucher_proposals"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let payment = &out["calculation"]["voucher_proposals"][1];
    assert_eq!(
        ok(run(
            home,
            &["voucher", "validate"],
            &seal_input(payment),
            true
        ))["ok"],
        true
    );
    input["accident_insurance_percent"] = Value::Null;
    input["accounts"]["wages"] = json!("9999");
    assert_eq!(
        refuse(run(home, &["payroll", "compute"], &input.to_string(), true))["error_code"],
        "PAYROLL_ACCOUNT_INVALID"
    );
    input = serde_json::from_str(EXAMPLE).unwrap();
    input["payment_date"] = json!("2026-12-31");
    input["tax_card"] = json!({"status":"no_card","prior_year_rate_applies":false});
    input["year_totals_before"] = Value::Null;
    input["accounts"]["accrual"] = json!("9999");
    assert_eq!(
        refuse(run(home, &["payroll", "compute"], &input.to_string(), true))["error_code"],
        "PAYROLL_ACCOUNT_INVALID"
    );
}

#[test]
fn separate_report_due_date_rolls_from_a_saturday() {
    let dir = practice_home();
    let mut input: Value = serde_json::from_str(EXAMPLE).unwrap();
    input["payment_date"] = json!("2027-05-07");
    let out = ok(run(
        dir.path(),
        &["payroll", "compute"],
        &input.to_string(),
        true,
    ));
    assert_eq!(out["calculation"]["employer_report_due"], "2027-06-07");
}

#[test]
fn payslip_writes_a_private_maksu_html_named_by_its_calculation() {
    let dir = practice_home();
    let home = dir.path();
    let out = ok(run(
        home,
        &["payroll", "compute", "--payslip"],
        EXAMPLE,
        true,
    ));
    let id = out["payslip"]["calculation_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(id.len(), 12);
    let path = out["payslip"]["path"].as_str().unwrap().to_string();
    let name = std::path::Path::new(&path)
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let prefix = format!("example-2027-01-{id}-");
    assert!(name.starts_with(&prefix), "{path}");
    assert!(name.ends_with(".html"), "{path}");
    let facts_id = &name[prefix.len()..name.len() - ".html".len()];
    assert_eq!(facts_id.len(), 12, "{path}");
    assert!(facts_id.chars().all(|c| c.is_ascii_hexdigit()), "{path}");
    assert!(path.ends_with(&format!("payslips/{name}")), "{path}");
    let file = std::path::Path::new(&path);
    assert!(file.is_file());
    let dir_path = home.join("payslips");
    let html = std::fs::read_to_string(file).unwrap();
    for expected in [
        "<!doctype html>",
        "<html lang=\"fi\">",
        "<article class=\"sheet maksu\">",
        "Aino Mallikas, sinulle maksetaan <span class=\"num\">8.1.2027</span>",
        "794,60\u{a0}€",
        "Mistä palkka tulee",
        "Tuntipalkka<span class=\"basis\">20 t × 25,00 €",
        "Sunnuntaityön lisä<span class=\"basis\">20 t × 25,00 € × 100\u{a0}%</span>",
        "Palkka ennen vähennyksiä",
        "Vero, jonka työnantaja maksaa puolestasi Verohallinnolle. Verokorttisi perusprosentti, <span class=\"num\">12,5\u{a0}%</span> palkasta. Sisältää sairausvakuutuksen sairaanhoito- ja päivärahamaksun.",
        "Sinun osuutesi työeläkevakuutuksesta, <span class=\"num\">7,30\u{a0}%</span> palkasta.",
        "Sinun osuutesi työttömyysturvan rahoituksesta, <span class=\"num\">0,74\u{a0}%</span> palkasta.",
        "Sinulle maksetaan",
        "Vuonna 2027 yhteensä, ensimmäinen maksu",
        "Palkkakausi",
        "13.–31.12.2026",
        "Maksupäivä",
        "Työsuhde",
        "1.12.2026",
        "Eläkevakuutus",
        "Eläkeyhtiö Esimerkki",
        "Verokortti",
        "1.1.–31.12.2027",
        "Tuloraja",
        "25\u{a0}000,00",
        "jäljellä <span class=\"num\">24\u{a0}000,00</span>",
        "palkat@esimerkki.example",
        "Laskelman tunniste:",
        &id,
    ] {
        assert!(html.contains(expected), "missing {expected:?}\n{html}");
    }
    assert!(!html.contains("proto-picker"));
    assert!(!html.contains("harness"));
    assert!(!html.contains("Tilanne"));
    assert!(!html.contains("http://"));
    assert!(!html.contains("https://"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = std::fs::metadata(&dir_path).unwrap().permissions().mode() & 0o777;
        let file_mode = std::fs::metadata(file).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }
    let ignore = std::fs::read_to_string(dir_path.join(".gitignore")).unwrap();
    assert_eq!(ignore.lines().rfind(|l| !l.trim().is_empty()), Some("*"));
    let root_ignore = std::fs::read_to_string(home.join(".gitignore")).unwrap();
    assert!(root_ignore.contains("/payslips/"));

    // The same calculation is the same file, not a second payslip.
    let again = ok(run(
        home,
        &["payroll", "compute", "--payslip"],
        EXAMPLE,
        true,
    ));
    assert_eq!(
        again["payslip"]["calculation_id"],
        out["payslip"]["calculation_id"]
    );
    assert_eq!(again["payslip"]["path"], out["payslip"]["path"]);
    assert_eq!(std::fs::read_to_string(file).unwrap(), html);
    let count_html = |home: &Path| {
        std::fs::read_dir(home.join("payslips"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "html"))
            .count()
    };
    assert_eq!(count_html(home), 1);

    // A corrected wage under the same pay reference gets its own payslip id
    // and file; the old payslip is not overwritten.
    let mut corrected: Value = serde_json::from_str(EXAMPLE).unwrap();
    corrected["lines"][0]["hours"] = json!("21");
    let changed = ok(run(
        home,
        &["payroll", "compute", "--payslip"],
        &corrected.to_string(),
        true,
    ));
    let changed_id = changed["payslip"]["calculation_id"].as_str().unwrap();
    assert_ne!(changed_id, id);
    let changed_path = changed["payslip"]["path"].as_str().unwrap();
    assert_ne!(changed_path, path);
    let changed_name = std::path::Path::new(changed_path)
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    assert!(changed_name.starts_with(&format!("example-2027-01-{changed_id}-")));
    assert!(changed_name.ends_with(".html"));
    assert_eq!(count_html(home), 2);
    assert!(std::fs::read_to_string(file).unwrap().contains("794,60"));
    assert!(!std::fs::read_to_string(changed_path)
        .unwrap()
        .contains("794,60\u{a0}€</p>"));

    // Changing a payslip fact keeps the earlier file and writes the new facts
    // under a different file name; the same input is still the same file.
    let mut facts_changed: Value = serde_json::from_str(EXAMPLE).unwrap();
    facts_changed["payslip"]["employee"]["name"] = json!("Aino Virtanen");
    facts_changed["payslip"]["employee"]["employment_start"] = json!("2026-11-15");
    let facts_out = ok(run(
        home,
        &["payroll", "compute", "--payslip"],
        &facts_changed.to_string(),
        true,
    ));
    assert_eq!(
        facts_out["payslip"]["calculation_id"],
        out["payslip"]["calculation_id"]
    );
    let facts_path = facts_out["payslip"]["path"].as_str().unwrap();
    assert_ne!(facts_path, path);
    assert_ne!(facts_path, changed_path);
    assert_eq!(count_html(home), 3);
    let facts_again = ok(run(
        home,
        &["payroll", "compute", "--payslip"],
        &facts_changed.to_string(),
        true,
    ));
    assert_eq!(facts_again["payslip"]["path"], facts_path);
    assert_eq!(count_html(home), 3);
    let old_html = std::fs::read_to_string(file).unwrap();
    let new_html = std::fs::read_to_string(facts_path).unwrap();
    assert!(old_html.contains("Aino Mallikas"));
    assert!(!old_html.contains("Aino Virtanen"));
    assert!(new_html.contains("Aino Virtanen"));
    assert!(new_html.contains("15.11.2026"));
    assert!(!new_html.contains("Aino Mallikas"));

    // Without --payslip nothing is written and no payslip facts are required.
    let mut no_payslip: Value = serde_json::from_str(EXAMPLE).unwrap();
    no_payslip.as_object_mut().unwrap().remove("payslip");
    let plain = ok(run(
        home,
        &["payroll", "compute"],
        &no_payslip.to_string(),
        true,
    ));
    assert!(plain.get("payslip").is_none());
    assert_eq!(count_html(home), 3);
}

#[test]
fn payslip_accepts_a_pay_reference_that_is_not_a_valid_account_number() {
    let dir = practice_home();
    let home = dir.path();
    let mut input: Value = serde_json::from_str(EXAMPLE).unwrap();
    input["pay_reference"] = json!("PR20270108AINO01");
    let out = ok(run(
        home,
        &["payroll", "compute", "--payslip"],
        &input.to_string(),
        true,
    ));
    assert_eq!(out["calculation"]["pay_reference"], "PR20270108AINO01");
    let path = out["payslip"]["path"].as_str().unwrap();
    assert!(path.contains("/payslips/PR20270108AINO01-"), "{path}");
    let html = std::fs::read_to_string(path).unwrap();
    assert!(html.contains("PR20270108AINO01"));

    // A reference that really is a valid IBAN, even with a month appended, is
    // still refused, with the reason and what to do, without echoing the value.
    for refused in ["FI2112345600000785", "FI2112345600000785202701"] {
        input["pay_reference"] = json!(refused);
        let out = run(
            home,
            &["payroll", "compute", "--payslip"],
            &input.to_string(),
            true,
        );
        assert_eq!(out.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        let error: Value = serde_json::from_str(stderr.trim()).unwrap();
        assert_eq!(error["error_code"], "PAYSLIP_INPUT_INVALID", "{refused}");
        let message = error["message"].as_str().unwrap();
        assert!(message.contains("pay_reference"), "{message}");
        assert!(message.contains("bank account number"), "{message}");
        assert!(message.contains("use a payment reference"), "{message}");
        assert!(!stderr.contains(refused), "{refused}: {stderr}");
    }
}

fn prototype_example_three() -> Value {
    let mut v: Value = serde_json::from_str(EXAMPLE).unwrap();
    v["earnings_start"] = json!("2027-11-01");
    v["earnings_end"] = json!("2027-11-30");
    v["payment_date"] = json!("2027-12-08");
    v["tax_card"]["earnings_already_counted_eur"] = json!("24600.00");
    v["year_totals_before"] = json!({
        "year": 2027, "gross_eur": "24600.00", "withholding_eur": "3075.01",
        "tyel_eur": "1795.81", "unemployment_eur": "182.05",
        "net_eur": "19547.13", "payments": 11
    });
    v
}

fn prototype_example_five() -> Value {
    let mut v: Value = serde_json::from_str(EXAMPLE).unwrap();
    v["earnings_start"] = json!("2027-05-01");
    v["earnings_end"] = json!("2027-05-31");
    v["payment_date"] = json!("2027-06-08");
    v["lines"] = json!([{
        "hours": "62", "hourly_eur": "25.00",
        "sunday": {"hours": "8", "percent": "100"}
    }]);
    v["tax_card"]["earnings_already_counted_eur"] = json!("9025.00");
    v["year_totals_before"] = json!({
        "year": 2027, "gross_eur": "9025.00", "withholding_eur": "1128.13",
        "tyel_eur": "658.83", "unemployment_eur": "66.79",
        "net_eur": "7171.25", "payments": 5
    });
    v
}

#[test]
fn payslip_renders_the_prototype_examples_weekly_and_a_heavy_month() {
    let dir = practice_home();
    let home = dir.path();
    let nb = '\u{a0}';
    let render = |v: &Value| -> String {
        let out = ok(run(
            home,
            &["payroll", "compute", "--payslip"],
            &v.to_string(),
            true,
        ));
        std::fs::read_to_string(out["payslip"]["path"].as_str().unwrap()).unwrap()
    };

    // Example 1: the December example, now over the prototype's whole month.
    let mut example_one: Value = serde_json::from_str(EXAMPLE).unwrap();
    example_one["earnings_start"] = json!("2026-12-01");
    let one = render(&example_one);
    assert!(one.contains("Palkkakausi</dt><dd><span class=\"num\">1.–31.12.2026</span>"));
    assert!(one.contains(&format!("794,60{nb}€")));

    // Example 2: the same without the supplement.
    let mut example_two = example_one.clone();
    example_two["lines"] = json!([{"hours": "20", "hourly_eur": "25.00"}]);
    let two = render(&example_two);
    assert!(two.contains(&format!("397,30{nb}€")));
    assert!(two.contains("−62,50"));
    assert!(two.contains("−36,50"));
    assert!(two.contains("−3,70"));
    assert!(!two.contains("Sunnuntaityön lisä"));

    // Example 3: a second withholding band and a crossed income ceiling.
    let three = render(&prototype_example_three());
    assert!(three.contains(&format!("659,60{nb}€")));
    assert!(three.contains("Verokorttisi tuloraja ylittyi tässä maksussa."));
    assert!(three.contains(&format!("lisäprosentti <span class=\"num\">35{nb}%</span>")));
    assert!(three.contains(&format!("400,00{nb}€")));
    assert!(three.contains(&format!("50,00{nb}€")));
    assert!(three.contains(&format!("600,00{nb}€")));
    assert!(three.contains(&format!("210,00{nb}€")));
    assert!(three.contains("Ensimmäinen osa mahtui tulorajaan, toinen ylitti sen."));
    assert!(three.contains("Vuonna 2027 yhteensä, 12 maksua"));
    assert!(three.contains(&format!("25{nb}600,00{nb}€")));
    assert!(three.contains(&format!("3{nb}335,01{nb}€")));
    assert!(three.contains(&format!("1{nb}868,81{nb}€")));
    assert!(three.contains(&format!("189,45{nb}€")));
    assert!(three.contains(&format!("20{nb}206,73{nb}€")));
    assert!(three.contains("jäljellä <span class=\"num\">0,00</span>"));

    // Example 5: the year's sixth payment.
    let five = render(&prototype_example_five());
    assert!(five.contains(&format!("1{nb}390,55{nb}€")));
    assert!(five.contains("Vuonna 2027 yhteensä, 6 maksua"));
    assert!(five.contains(&format!("10{nb}775,00{nb}€")));
    assert!(five.contains(&format!("1{nb}346,88{nb}€")));
    assert!(five.contains(&format!("786,58{nb}€")));
    assert!(five.contains(&format!("79,74{nb}€")));
    assert!(five.contains(&format!("8{nb}561,80{nb}€")));
    assert!(five.contains("62 t × 25,00 €"));
    assert!(five.contains(&format!("8 t × 25,00 € × 100{nb}%")));

    // Weekly month: whole weeks and a partial week keep their own wording.
    let mut weekly: Value = serde_json::from_str(WEEKLY_EXAMPLE).unwrap();
    weekly["payslip"] = example_one["payslip"].clone();
    let weekly_out = ok(run(
        home,
        &["payroll", "compute", "--payslip"],
        &weekly.to_string(),
        true,
    ));
    assert_eq!(
        weekly_out["calculation"]["pay_lines"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let weekly_html =
        std::fs::read_to_string(weekly_out["payslip"]["path"].as_str().unwrap()).unwrap();
    assert!(weekly_html.contains("Viikkopalkka<span class=\"basis\">3 viikkoa × 500,00 €</span>"));
    assert!(weekly_html.contains(
        "Viikkopalkka, vajaa viikko<span class=\"basis\">500,00 € × 10 t ÷ 37,5 t</span>"
    ));
    assert!(weekly_html.contains(&format!("1{nb}297,84{nb}€")));

    // Heavy month: six pay lines and a crossed ceiling.
    let mut heavy = prototype_example_three();
    heavy["lines"] = json!([
        {"hours": "20", "hourly_eur": "25.00", "sunday": {"hours": "10", "percent": "100"}},
        {"hours": "10", "hourly_eur": "26.00", "sunday": {"hours": "5", "percent": "100"}},
        {"hours": "7", "hourly_eur": "30.00", "sunday": {"hours": "2", "percent": "50"}}
    ]);
    let heavy_out = ok(run(
        home,
        &["payroll", "compute", "--payslip"],
        &heavy.to_string(),
        true,
    ));
    assert_eq!(
        heavy_out["calculation"]["pay_lines"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert_eq!(
        heavy_out["calculation"]["withholding"]["ceiling_crossed"],
        true
    );
    let heavy_html =
        std::fs::read_to_string(heavy_out["payslip"]["path"].as_str().unwrap()).unwrap();
    assert!(heavy_html.contains(&format!("876,05{nb}€")));
    assert!(heavy_html.contains("−393,00"));
    assert!(heavy_html.contains("Verokorttisi tuloraja ylittyi tässä maksussa."));
    assert!(heavy_html.contains("Vuonna 2027 yhteensä, 12 maksua"));
    assert_eq!(heavy_html.matches("<span class=\"basis\">").count(), 6);
}

#[test]
fn payslip_refuses_missing_facts_and_sensitive_values_by_name() {
    let dir = practice_home();
    let home = dir.path();
    let base: Value = serde_json::from_str(EXAMPLE).unwrap();
    let payslips = home.join("payslips");
    let refuse_with = |v: &Value| {
        refuse(run(
            home,
            &["payroll", "compute", "--payslip"],
            &v.to_string(),
            true,
        ))
    };

    let mut no_payslip = base.clone();
    no_payslip.as_object_mut().unwrap().remove("payslip");
    let error = refuse_with(&no_payslip);
    assert_eq!(error["error_code"], "PAYSLIP_FACT_MISSING");
    assert!(error["message"].as_str().unwrap().contains("payslip"));
    assert_explained(home, "PAYSLIP_FACT_MISSING");

    for pointer in [
        "/payslip/employer/name",
        "/payslip/employer/business_id",
        "/payslip/employer/address",
        "/payslip/employer/contact",
        "/payslip/employer/pension_insurer",
        "/payslip/employee/name",
        "/payslip/employee/number",
        "/payslip/employee/employment_start",
    ] {
        let mut v = base.clone();
        let parent = pointer.rsplit_once('/').unwrap().0;
        let key = pointer.rsplit_once('/').unwrap().1;
        v.pointer_mut(parent)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(key);
        let error = refuse_with(&v);
        assert_eq!(error["error_code"], "PAYSLIP_FACT_MISSING", "{pointer}");
        let message = error["message"].as_str().unwrap();
        assert!(message.contains(key), "{pointer}: {message}");
    }

    let mut no_totals = base.clone();
    no_totals
        .as_object_mut()
        .unwrap()
        .remove("year_totals_before");
    let error = refuse_with(&no_totals);
    assert_eq!(error["error_code"], "PAYSLIP_FACT_MISSING");
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains("year_totals_before"));

    let mut no_daily = base.clone();
    no_daily["daily_allowance_applies"] = Value::Null;
    let error = refuse_with(&no_daily);
    assert_eq!(error["error_code"], "PAYSLIP_FACT_MISSING");
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains("daily_allowance_applies"));

    let mut holiday = base.clone();
    holiday["other_pay_cases"] = json!(["holiday_pay"]);
    let error = refuse_with(&holiday);
    assert_eq!(error["error_code"], "HOLIDAY_PAY_UNSUPPORTED");
    assert!(!payslips.exists());

    // A personal identity code or bank account number is refused and never
    // echoed in the error, the output or the page.
    for (pointer, sensitive) in [
        ("/payslip/employer/contact", "131052-308T"),
        ("/payslip/employer/contact", "FI21 1234 5600 0007 85"),
        ("/payslip/employer/contact", "tili fi21 1234 5600 0007 85"),
        ("/payslip/employer/contact", "FI21-1234-5600-0007-85"),
        ("/payslip/employer/contact", "FI 21 1234 5600 0007 85"),
        ("/payslip/employer/contact", "FI-21-1234-5600-0007-85"),
        ("/payslip/employee/name", "Aino 010101-A-123N"),
        ("/payslip/employee/name", "FI2112345600000785"),
        ("/payslip/employee/name", "Aino 010190-900p"),
        ("/payslip/employee/name", "Aino 010190900P"),
        ("/payslip/employee/name", "Aino 010190 - 900P"),
        ("/employee_label", "131052-308T"),
        ("/employee_label", "FI21 1234 5600 0007 85"),
        ("/payslip/employee/employment_start", "131052-308T"),
        ("/payslip/employee/employment_end", "131052-308T"),
    ] {
        let mut v = base.clone();
        let parts: Vec<&str> = pointer.trim_start_matches('/').split('/').collect();
        let mut target = &mut v;
        for part in &parts[..parts.len() - 1] {
            target = target.get_mut(*part).unwrap();
        }
        target[parts[parts.len() - 1]] = json!(sensitive);
        let out = run(
            home,
            &["payroll", "compute", "--payslip"],
            &v.to_string(),
            true,
        );
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        let error: Value = serde_json::from_str(stderr.trim()).unwrap();
        assert_eq!(error["error_code"], "PAYSLIP_INPUT_INVALID", "{pointer}");
        assert!(error["message"]
            .as_str()
            .unwrap()
            .contains(pointer.rsplit('/').next().unwrap()));
        assert!(!stderr.contains(sensitive), "{pointer}: {stderr}");
    }
    assert_explained(home, "PAYSLIP_INPUT_INVALID");

    let mut localized_date: Value = serde_json::from_str(EXAMPLE).unwrap();
    localized_date["payslip"]["employee"]["employment_start"] = json!("1.12.2026");
    let out = run(
        home,
        &["payroll", "compute", "--payslip"],
        &localized_date.to_string(),
        true,
    );
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let error: Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(error["error_code"], "PAYSLIP_INPUT_INVALID");
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains("payslip.employee.employment_start"));
    assert!(!stderr.contains("1.12.2026"), "{stderr}");

    for (field, value) in [("hetu", "131052-308T"), ("iban", "FI2112345600000785")] {
        let mut v = base.clone();
        v["payslip"]["employee"][field] = json!(value);
        let out = run(
            home,
            &["payroll", "compute", "--payslip"],
            &v.to_string(),
            true,
        );
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        let error: Value = serde_json::from_str(stderr.trim()).unwrap();
        assert_eq!(error["error_code"], "INVALID_INPUT", "{field}");
        assert!(!stderr.contains(value), "{field}: {stderr}");
    }
    assert!(!payslips.exists());

    // An invalid Business ID is refused without being echoed.
    let mut bad_id = base.clone();
    bad_id["payslip"]["employer"]["business_id"] = json!("1234567-2");
    let out = run(
        home,
        &["payroll", "compute", "--payslip"],
        &bad_id.to_string(),
        true,
    );
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(!stderr.contains("1234567-2"), "{stderr}");
    let error: Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(error["error_code"], "PAYSLIP_INPUT_INVALID");
    assert!(!payslips.exists());
}

#[test]
fn payslip_accepts_ordinary_text_with_dates_phone_numbers_and_business_ids() {
    let dir = practice_home();
    let home = dir.path();
    let mut ordinary: Value = serde_json::from_str(EXAMPLE).unwrap();
    ordinary["payslip"]["employee"]["name"] = json!("Aino 2026-12-01");
    ordinary["payslip"]["employer"]["contact"] = json!("+358 40 1234567, 010 190 900 palkka-asiat");
    ordinary["payslip"]["employer"]["address"] = json!("Esimerkkikatu 63 00100 Helsinki");
    ordinary["employee_label"] = json!("Employee 1234567-1");
    // Passes the IBAN checksum, but no country issues account numbers as PR.
    ordinary["pay_reference"] = json!("PR20270716AINO01");
    let ordinary_out = ok(run(
        home,
        &["payroll", "compute", "--payslip"],
        &ordinary.to_string(),
        true,
    ));
    let ordinary_html =
        std::fs::read_to_string(ordinary_out["payslip"]["path"].as_str().unwrap()).unwrap();
    assert!(ordinary_html.contains("Aino 2026-12-01"));
    assert!(ordinary_html.contains("+358 40 1234567, 010 190 900 palkka-asiat"));
    assert!(ordinary_html.contains("1234567-1"));
    assert!(ordinary_html.contains("Esimerkkikatu 63 00100 Helsinki"));
    assert!(ordinary_html.contains("PR20270716AINO01"));
}

#[test]
fn payslip_reads_employer_details_from_the_home_and_refuses_profile_conflict() {
    let dir = practice_home();
    let home = dir.path();
    std::fs::create_dir_all(home.join(".aggountant")).unwrap();
    let wage_profile = json!({
        "schema_version": 1,
        "mode": "disabled",
        "business_id": "1234567-1",
        "reporting_permission_active": false,
        "credentials_file": null,
        "employer_report": {
            "registered_from": "2020-02",
            "contact_name": "Maija Meikäläinen",
            "contact_phone": "+358 40 1234567",
            "pension_insurances": [{"provider_code": 46, "policy_number": "12-3456789"}]
        }
    });
    std::fs::write(
        home.join(".aggountant/tulorekisteri.json"),
        serde_json::to_vec_pretty(&wage_profile).unwrap(),
    )
    .unwrap();
    let vero_profile = json!({
        "schema_version": 1,
        "mode": "disabled",
        "business_id": "1234567-1",
        "contact_name": "Vero Contact",
        "contact_phone": "+358 40 9999999",
        "attestations": {}
    });
    std::fs::write(
        home.join("vero-filing.json"),
        serde_json::to_vec_pretty(&vero_profile).unwrap(),
    )
    .unwrap();

    let mut input: Value = serde_json::from_str(EXAMPLE).unwrap();
    input["payslip"]["employer"]
        .as_object_mut()
        .unwrap()
        .remove("business_id");
    input["payslip"]["employer"]
        .as_object_mut()
        .unwrap()
        .remove("contact");
    let out = ok(run(
        home,
        &["payroll", "compute", "--payslip"],
        &input.to_string(),
        true,
    ));
    let html = std::fs::read_to_string(out["payslip"]["path"].as_str().unwrap()).unwrap();
    assert!(html.contains("Esimerkki Oy, <span class=\"num\">1234567-1</span>"));
    assert!(html.contains("Maija Meikäläinen, +358 40 1234567"));
    assert!(!html.contains("Vero Contact"));

    // Two profiles with different Business IDs refuse; an explicit input fact
    // resolves the question.
    let mut conflicting = vero_profile.clone();
    conflicting["business_id"] = json!("1572860-0");
    std::fs::write(
        home.join("vero-filing.json"),
        serde_json::to_vec_pretty(&conflicting).unwrap(),
    )
    .unwrap();
    let error = refuse(run(
        home,
        &["payroll", "compute", "--payslip"],
        &input.to_string(),
        true,
    ));
    assert_eq!(error["error_code"], "PAYSLIP_FACT_CONFLICT");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains(".aggountant/tulorekisteri.json"));
    assert!(message.contains("vero-filing.json"));
    assert_explained(home, "PAYSLIP_FACT_CONFLICT");

    input["payslip"]["employer"]["business_id"] = json!("1234567-1");
    let selected_tulorekisteri = ok(run(
        home,
        &["payroll", "compute", "--payslip"],
        &input.to_string(),
        true,
    ));
    let html = std::fs::read_to_string(selected_tulorekisteri["payslip"]["path"].as_str().unwrap())
        .unwrap();
    assert!(html.contains("Maija Meikäläinen, +358 40 1234567"));
    assert!(!html.contains("Vero Contact"));

    input["payslip"]["employer"]["business_id"] = json!("1572860-0");
    let selected_vero = ok(run(
        home,
        &["payroll", "compute", "--payslip"],
        &input.to_string(),
        true,
    ));
    let html = std::fs::read_to_string(selected_vero["payslip"]["path"].as_str().unwrap()).unwrap();
    assert!(html.contains("Esimerkki Oy, <span class=\"num\">1572860-0</span>"));
    assert!(html.contains("Vero Contact, +358 40 9999999"));
    assert!(!html.contains("Maija Meikäläinen"));
}

#[test]
fn payslip_refuses_an_unreadable_home_profile_by_file_name() {
    let dir = practice_home();
    let home = dir.path();
    std::fs::create_dir_all(home.join(".aggountant")).unwrap();
    std::fs::write(home.join(".aggountant/tulorekisteri.json"), "{broken").unwrap();
    let mut input: Value = serde_json::from_str(EXAMPLE).unwrap();
    input["payslip"]["employer"]
        .as_object_mut()
        .unwrap()
        .remove("business_id");
    input["payslip"]["employer"]
        .as_object_mut()
        .unwrap()
        .remove("contact");
    let error = refuse(run(
        home,
        &["payroll", "compute", "--payslip"],
        &input.to_string(),
        true,
    ));
    assert_eq!(error["error_code"], "PAYSLIP_PROFILE_INVALID");
    let message = error["message"].as_str().unwrap();
    assert!(
        message.contains(".aggountant/tulorekisteri.json"),
        "{message}"
    );
    assert!(!message.contains("Business ID"), "{message}");
    assert_explained(home, "PAYSLIP_PROFILE_INVALID");
    assert!(!home.join("payslips").exists());

    // The same applies to an unreadable Vero profile.
    std::fs::remove_file(home.join(".aggountant/tulorekisteri.json")).unwrap();
    std::fs::write(home.join("vero-filing.json"), "{broken").unwrap();
    let error = refuse(run(
        home,
        &["payroll", "compute", "--payslip"],
        EXAMPLE,
        true,
    ));
    assert_eq!(error["error_code"], "PAYSLIP_PROFILE_INVALID");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("vero-filing.json"), "{message}");
    assert!(!message.contains("Business ID"), "{message}");
    assert!(!home.join("payslips").exists());
}

#[test]
fn payslip_without_a_tax_card_omits_the_card_facts_and_renders() {
    let dir = practice_home();
    let home = dir.path();
    let mut input: Value = serde_json::from_str(EXAMPLE).unwrap();
    input["earnings_start"] = json!("2026-12-01");
    input["payment_date"] = json!("2026-12-31");
    input["tax_card"] = json!({"status": "no_card", "prior_year_rate_applies": false});
    input["daily_allowance_applies"] = json!(false);
    input["year_totals_before"] = json!({
        "year": 2026, "gross_eur": "0.00", "withholding_eur": "0.00",
        "tyel_eur": "0.00", "unemployment_eur": "0.00",
        "net_eur": "0.00", "payments": 0
    });
    let out = ok(run(
        home,
        &["payroll", "compute", "--payslip"],
        &input.to_string(),
        true,
    ));
    let html = std::fs::read_to_string(out["payslip"]["path"].as_str().unwrap()).unwrap();
    assert!(html.contains("318,10\u{a0}€"));
    assert!(html.contains("Ei verokorttia, <span class=\"num\">60\u{a0}%</span> palkasta."));
    assert!(html.contains("Ei verokorttia<br><span class=\"num\">60\u{a0}%</span> palkasta"));
    assert!(html.contains("Ei tulorajaa"));
    assert!(html.contains("Vuonna 2026 yhteensä, ensimmäinen maksu"));
    assert!(html
        .contains("Sisältää sairausvakuutuksen sairaanhoitomaksun; päivärahamaksua ei pidätetä."));
}
