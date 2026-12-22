use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};

use crate::common;

const EXAMPLE: &str = include_str!("../../data/hourly-pay-example.json");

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
        assert_eq!(
            ok(run(
                home,
                &["voucher", "validate"],
                &draft.to_string(),
                true
            ))["ok"],
            true
        );
        ok(run(home, &["voucher", "seal"], &draft.to_string(), true));
    }
    assert_eq!(
        ok(run(home, &["voucher", "verify"], "", true))["voucher_count"],
        2
    );
    let human = run(home, &["payroll", "compute"], EXAMPLE, false);
    assert!(human.status.success());
    let human = String::from_utf8(human.stdout).unwrap();
    assert!(human.contains("Pay the employee €794.60 on 2027-01-08"));
    assert!(human.contains("Nothing was posted, paid or filed."));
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
    }
}
