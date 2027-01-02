//! Independent check of cash wage reporting: attempts to report a wrong or a
//! second figure. Synthetic data and local scripted responses only.
use super::file_wage::{cash_home, cash_input, prepare_cash, seal_cash};
use super::file_wage_correction::{broker, cancel, replace, Answer, StatusAnswer};
use aggountant_domain::payroll::{MonthPayments, ReportMonth};
use aggountant_ledger::Ledger;
use aggountant_model::{Instant, Side, VoucherDraft};
use aggountant_process::{
    EmployerReportInput, ProcessEngine, ProcessError, WageMonthInput, WageReportState,
};
use serde_json::{json, Value};
use std::path::Path;

fn at(text: &str) -> Instant {
    text.parse().unwrap()
}

fn code<T>(result: Result<T, ProcessError>) -> &'static str {
    match result {
        Ok(_) => "OK",
        Err(error) => error.error_code(),
    }
}

/// A January 2027 payment earned in January, so no accrual is involved.
fn january(reference: &str, day: u8) -> Value {
    let mut input = cash_input();
    let c = &mut input["calculation"];
    c["earnings_start"] = json!("2027-01-01");
    c["earnings_end"] = json!("2027-01-07");
    c["payment_date"] = json!(format!("2027-01-{day:02}"));
    c["pay_reference"] = json!(reference);
    c["only_payment_in_month"] = json!(false);
    input
}

fn file(e: &ProcessEngine, h: &Path, input: &Value) -> String {
    seal_cash(h, input);
    let report = prepare_cash(e, input).unwrap();
    let when = at(&format!("{}T12:00:00Z", report.payment_date));
    let preview = e.preview_wage(&report, when).unwrap();
    let run = e.start_wage(&report, when).unwrap().run_id;
    let (b, _) = broker(h, Answer::Accept);
    e.approve_wage(&run, &preview.record_hash, &b).unwrap();
    run
}

/// Seal a voucher labelled as the reversal of payment `number`, mirroring its
/// postings; `skew` changes the first amount so the reversal is not exact.
fn reverse(h: &Path, number: u64, label: &str, skew: bool) -> u64 {
    let ledger = Ledger::open(h).unwrap();
    let old = ledger.voucher(number).unwrap();
    let mut postings: Vec<_> = old
        .body
        .postings()
        .iter()
        .cloned()
        .map(|mut p| {
            p.side = match p.side {
                Side::Debit => Side::Credit,
                Side::Credit => Side::Debit,
            };
            p
        })
        .collect();
    if skew {
        // Move one euro between two postings: balanced, but not the mirror.
        let one = rust_decimal::Decimal::ONE;
        let money = |p: &aggountant_model::Posting, d| {
            aggountant_model::Money::new(p.amount.amount() + d, p.amount.currency().clone())
        };
        postings[1].amount = money(&postings[1], one);
        postings[2].amount = money(&postings[2], -one);
    }
    let date = old.body.posting_date();
    let draft = VoucherDraft::new(date, date, label.to_string(), postings, None).unwrap();
    ledger
        .seal(
            &draft,
            &aggountant_ledger::SealRequest {
                natural_key: format!("synthetic-reversal-{number}-{skew}"),
                actor: "test".into(),
                policy_set: Default::default(),
            },
        )
        .unwrap()
        .number
}

fn month(runs: &[&str]) -> EmployerReportInput {
    EmployerReportInput {
        month: ReportMonth::parse("2027-01").unwrap(),
        payments: MonthPayments::Wages,
        wage_month: Some(WageMonthInput {
            all_payments_confirmed: true,
            wage_runs: runs.iter().map(|r| r.to_string()).collect(),
        }),
        replace: false,
        previous_pension_insurances: None,
    }
}

fn voucher_of(e: &ProcessEngine, run: &str) -> u64 {
    e.wage_report_status(run)
        .unwrap()
        .report
        .cash
        .unwrap()
        .payment_voucher
}

const FEB: &str = "2027-02-02T10:00:00Z";

fn label(number: u64) -> String {
    format!("Reverse wage payment voucher #{number}")
}

fn none_paid() -> EmployerReportInput {
    EmployerReportInput {
        payments: MonthPayments::None,
        wage_month: None,
        ..month(&[])
    }
}

/// A voucher that says it reverses the payment but does not mirror it used to
/// be ignored, so the month was filed with the old payment in its total.
#[test]
fn a_labelled_reversal_that_is_not_exact_refuses_the_month_and_the_report() {
    for (suffix, skew) in [("", true), (" corrected", false)] {
        let h = cash_home();
        let e = ProcessEngine::open(h.path());
        let mut input = january("pay-a", 8);
        let run = file(&e, h.path(), &input);
        let number = voucher_of(&e, &run);
        assert_eq!(
            code(e.preview_employer_report(month(&[&run]), at(FEB))),
            "OK"
        );
        let reversal = reverse(
            h.path(),
            number,
            &format!("{}{suffix}", label(number)),
            skew,
        );
        let error = e
            .preview_employer_report(month(&[&run]), at(FEB))
            .err()
            .unwrap();
        assert_eq!(error.error_code(), "MONTH_INCOMPLETE");
        let message = error.to_string();
        assert!(
            message.contains(&format!("#{reversal}")) && message.contains(&format!("#{number}")),
            "{message}"
        );
        // Neither a replacement backed by it nor one that keeps the old
        // voucher goes out.
        let mut unchanged = input.clone();
        unchanged["occupational_class"] = json!("25110");
        let keep = replace(
            e.prepare_cash_replacement(&run, &serde_json::from_value(unchanged).unwrap())
                .unwrap(),
        );
        let when = at("2027-01-20T12:00:00Z");
        assert_eq!(
            code(e.preview_wage_correction(&run, &keep, when)),
            "CASH_WAGE_VOUCHER_MISMATCH"
        );
        input["calculation"]["pay_reference"] = json!("pay-a2");
        input["calculation"]["lines"] = json!([{"hours":"10","hourly_eur":"25.00"}]);
        input["reversal_voucher"] = json!(reversal);
        seal_cash(h.path(), &input);
        let changed = replace(
            e.prepare_cash_replacement(&run, &serde_json::from_value(input).unwrap())
                .unwrap(),
        );
        assert_eq!(
            code(e.preview_wage_correction(&run, &changed, when)),
            "CASH_WAGE_VOUCHER_MISMATCH"
        );
    }
}

/// A reversal that names voucher #1 is not taken for one of voucher #10.
#[test]
fn a_reversal_label_is_matched_on_the_whole_voucher_number() {
    let h = cash_home();
    let e = ProcessEngine::open(h.path());
    let run = file(&e, h.path(), &january("pay-a", 8));
    let number = voucher_of(&e, &run);
    // Not exact, and named after another number that starts the same way.
    reverse(h.path(), number, &format!("{}0", label(number)), true);
    assert_eq!(
        code(e.preview_employer_report(month(&[&run]), at(FEB))),
        "OK"
    );
}

#[test]
fn the_month_follows_a_reversal_a_replacement_and_a_lost_reply() {
    let h = cash_home();
    let e = ProcessEngine::open(h.path());
    let mut input = january("pay-a", 8);
    let run = file(&e, h.path(), &input);
    let (b, _) = broker(h.path(), Answer::Accept);
    let mut correct = |hours: &str, reference: &str, day: u8, b: &aggountant_broker::Broker| {
        let old = voucher_of(&e, &run);
        let reversal = reverse(h.path(), old, &label(old), false);
        // The books are corrected, the report is not yet.
        assert_eq!(
            code(e.preview_employer_report(month(&[&run]), at(FEB))),
            "MONTH_INCOMPLETE"
        );
        input["calculation"]["pay_reference"] = json!(reference);
        input["calculation"]["lines"] = json!([{"hours":hours,"hourly_eur":"25.00"}]);
        input["reversal_voucher"] = json!(reversal);
        seal_cash(h.path(), &input);
        let r = replace(
            e.prepare_cash_replacement(&run, &serde_json::from_value(input.clone()).unwrap())
                .unwrap(),
        );
        let when = at(&format!("2027-01-{day}T12:00:00Z"));
        let p = e.preview_wage_correction(&run, &r, when).unwrap();
        e.submit_wage_correction(&run, &r, when, &p.record_hash, b, when)
            .unwrap()
            .state
    };
    assert_eq!(correct("10", "pay-a2", 20, &b), WageReportState::Replaced);
    let totals = e
        .preview_employer_report(month(&[&run]), at(FEB))
        .unwrap()
        .wage_totals
        .unwrap();
    assert_eq!(totals.payment_vouchers, [voucher_of(&e, &run)]);
    assert_eq!(totals.gross_eur, "250.00");
    assert_eq!(totals.withheld_eur, "31.25");
    assert_eq!(totals.contribution_eur, "4.68");
    let (lost, _) = broker(
        h.path(),
        Answer::Timeout {
            status: StatusAnswer::Pending,
        },
    );
    assert_eq!(
        correct("12", "pay-a3", 21, &lost),
        WageReportState::CorrectionOutcomeUnknown
    );
    assert_eq!(
        code(e.preview_employer_report(month(&[&run]), at(FEB))),
        "MONTH_INCOMPLETE"
    );
}

#[test]
fn a_second_payment_on_the_day_and_an_unfinished_month_refuse() {
    let h = cash_home();
    let e = ProcessEngine::open(h.path());
    let first = file(&e, h.path(), &january("pay-a", 8));
    let second = january("pay-b", 8);
    seal_cash(h.path(), &second);
    let report = prepare_cash(&e, &second).unwrap();
    assert_eq!(
        code(e.preview_wage(&report, at("2027-01-08T12:00:00Z"))),
        "CASH_WAGE_CORRECTION_REQUIRED"
    );
    // Its voucher is in the books without a report, so the month is not whole.
    assert_eq!(
        code(e.preview_employer_report(month(&[&first]), at(FEB))),
        "MONTH_INCOMPLETE"
    );
    assert_eq!(
        code(e.preview_employer_report(month(&[&first]), at("2027-01-31T21:00:00Z"))),
        "MONTH_INCOMPLETE"
    );
}

/// A payment sealed without `report_employee_id`, as every build before cash
/// reporting sealed it, carries no commitment and is never reported from a
/// recomputation; its month is not reported as empty either.
#[test]
fn a_payment_sealed_without_the_commitment_is_refused_by_name() {
    let h = cash_home();
    let e = ProcessEngine::open(h.path());
    let mut input = january("pay-a", 8);
    let mut plain = input.clone();
    plain["calculation"]
        .as_object_mut()
        .unwrap()
        .remove("report_employee_id");
    plain["calculation"]["only_payment_in_month"] = json!(true);
    seal_cash(h.path(), &plain);
    let error = prepare_cash(&e, &input).err().unwrap();
    assert_eq!(error.error_code(), "CASH_WAGE_VOUCHER_MISMATCH");
    assert!(error.to_string().contains("e-service"), "{error}");
    input["calculation"]["report_employee_id"] = json!("emp-2");
    assert_eq!(code(prepare_cash(&e, &input)), "CASH_WAGE_VOUCHER_MISMATCH");
    assert_eq!(
        code(e.preview_employer_report(none_paid(), at(FEB))),
        "EMPLOYER_REPORT_PAYMENTS_CONFLICT"
    );
}

#[test]
fn a_cancelled_report_its_successor_and_an_e_service_acceptance_in_the_month() {
    let h = cash_home();
    let e = ProcessEngine::open(h.path());
    let mut input = january("pay-a", 8);
    let run = file(&e, h.path(), &input);
    let (b, _) = broker(h.path(), Answer::Accept);
    let when = at("2027-01-10T12:00:00Z");
    let p = e.preview_wage_correction(&run, &cancel(), when).unwrap();
    e.submit_wage_correction(&run, &cancel(), when, &p.record_hash, &b, when)
        .unwrap();
    // Cancelled, voucher still in the books: neither a wage month nor an empty one.
    for runs in [&[run.as_str()][..], &[]] {
        assert_eq!(
            code(e.preview_employer_report(month(runs), at(FEB))),
            "MONTH_INCOMPLETE"
        );
    }
    assert_eq!(
        code(e.preview_employer_report(none_paid(), at(FEB))),
        "EMPLOYER_REPORT_PAYMENTS_CONFLICT"
    );
    input["after_cancellation"] = json!(&run);
    let report = prepare_cash(&e, &input).unwrap();
    let p = e.preview_wage(&report, when).unwrap();
    let new = e.start_wage(&report, when).unwrap().run_id;
    assert_ne!(new, run);
    // Started but not sent: the month waits for it.
    assert_eq!(
        code(e.preview_employer_report(month(&[&new]), at(FEB))),
        "MONTH_INCOMPLETE"
    );
    e.approve_wage(&new, &p.record_hash, &b).unwrap();
    assert_eq!(
        code(e.preview_employer_report(month(&[&new, &run]), at(FEB))),
        "MONTH_INCOMPLETE"
    );
    let totals = e
        .preview_employer_report(month(&[&new]), at(FEB))
        .unwrap()
        .wage_totals
        .unwrap();
    assert_eq!(totals.gross_eur, "1000.00");
    assert_eq!(totals.contribution_eur, "18.70");

    // A report given in the e-service while the program's own was waiting:
    // its content is not known here, so the month total is not computed from it.
    let h = cash_home();
    let e = ProcessEngine::open(h.path());
    let input = january("pay-a", 8);
    seal_cash(h.path(), &input);
    let report = prepare_cash(&e, &input).unwrap();
    let when = at("2027-01-08T12:00:00Z");
    let run = e.start_wage(&report, when).unwrap().run_id;
    e.complete_wage_manual(
        &run,
        "11111111222233334444555555555555",
        "22222222222233334444555555555555",
    )
    .unwrap();
    assert_eq!(
        e.wage_report_status(&run).unwrap().state,
        WageReportState::Accepted
    );
    let error = e
        .preview_employer_report(month(&[&run]), at(FEB))
        .err()
        .unwrap();
    assert_eq!(error.error_code(), "MONTH_INCOMPLETE");
    assert!(error.to_string().contains("e-service"), "{error}");
}

/// Travel allowances for the same person in the same month are their own
/// report and stay out of the contribution base.
#[test]
fn travel_allowances_in_a_wage_month_do_not_enter_the_base() {
    let h = cash_home();
    let e = ProcessEngine::open(h.path());
    let run = file(&e, h.path(), &january("pay-a", 8));
    let travel: aggountant_domain::WageReport = serde_json::from_value(json!({"business_id":"1234567-1","source_reference":"trip-1","employee_id":"emp-1","payment_date":"2027-01-08","period_start":"2027-01-01","period_end":"2027-01-07","joint_owner":false,"contact_name":"Fictional Contact","contact_phone":"+358 40 1234567","lines":[{"income_type":"311","amount":"120.00","kilometers":200}]})).unwrap();
    let when = at("2027-01-08T12:00:00Z");
    let p = e.preview_wage(&travel, when).unwrap();
    let trip = e.start_wage(&travel, when).unwrap().run_id;
    let (b, _) = broker(h.path(), Answer::Accept);
    e.approve_wage(&trip, &p.record_hash, &b).unwrap();
    assert_eq!(
        code(e.preview_employer_report(month(&[&run, &trip]), at(FEB))),
        "MONTH_INCOMPLETE"
    );
    let mut travel_only = none_paid();
    travel_only.payments = MonthPayments::TaxFreeReimbursementsOnly;
    assert_eq!(
        code(e.preview_employer_report(travel_only, at(FEB))),
        "EMPLOYER_REPORT_PAYMENTS_CONFLICT"
    );
    let totals = e
        .preview_employer_report(month(&[&run]), at(FEB))
        .unwrap()
        .wage_totals
        .unwrap();
    assert_eq!(totals.gross_eur, "1000.00");
    assert_eq!(totals.contribution_eur, "18.70");
}

/// A home restored from a backup taken before the report was sent proposes
/// the same report again: it carries the same report reference, so the
/// register's duplicate answer parks it instead of creating a second report.
#[test]
fn a_restored_home_reuses_the_report_reference_and_parks_on_the_duplicate() {
    use aggountant_process::RunStatus;
    let input = january("pay-a", 8);
    let original = cash_home();
    let e = ProcessEngine::open(original.path());
    let first = file(&e, original.path(), &input);

    let restored = cash_home();
    let e = ProcessEngine::open(restored.path());
    seal_cash(restored.path(), &input);
    let report = prepare_cash(&e, &input).unwrap();
    let when = at("2027-01-09T09:00:00Z");
    let p = e.preview_wage(&report, when).unwrap();
    let run = e.start_wage(&report, when).unwrap().run_id;
    assert_eq!(run, first);
    let (b, sends, _) =
        super::file_wage::scripted_broker(restored.path(), true, false, Some(false));
    let held = e.approve_wage(&run, &p.record_hash, &b).unwrap();
    assert_eq!(held.status, RunStatus::NeedsAttention);
    assert_eq!(sends.load(std::sync::atomic::Ordering::SeqCst), 1);
    e.approve_wage(&run, &p.record_hash, &b).unwrap();
    assert_eq!(sends.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(e.wage_report_status(&run).unwrap().current.is_none());
    assert_eq!(
        code(e.preview_employer_report(month(&[&run]), at(FEB))),
        "MONTH_INCOMPLETE"
    );
}
