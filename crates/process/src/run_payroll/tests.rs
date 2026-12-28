//! Exercise persisted legacy runs without substituting a resolver unavailable in production.

use aggountant_domain::{compute_payslip, EmployeeIntent, ResolvedRates, TaxCard};
use rust_decimal::Decimal;
use serde_json::json;

use super::*;
use crate::RunStatus;

fn legacy_batch(engine: &ProcessEngine) -> String {
    let run_id = new_run_id_with("rp");
    let run_dir = engine.run_dir(&run_id);
    fs::create_dir_all(&run_dir).unwrap();
    let journal = Journal::new(&run_dir);
    let policy_set = PolicySet::default().id;
    journal
        .append(EventPayload::RunStarted {
            workflow: "run-payroll".into(),
            workflow_version: crate::payroll_workflow_version(),
            git_commit: crate::git_commit(),
            policy_set: policy_set.clone(),
            period: "2026-Q1".into(),
        })
        .unwrap();
    let line: EmployeeIntent = serde_json::from_value(json!({
        "employee_id":"e-1", "gross":{"amount":"3000.00","currency":"EUR"}, "tulolaji":"201"
    }))
    .unwrap();
    let rates = ResolvedRates {
        rates_version: "retired-test-edition".into(),
        tyel_employee_pct: Decimal::new(700, 2),
        tyel_employer_pct: Decimal::new(1700, 2),
        sava_employer_pct: Decimal::ONE,
        unemployment_employee_pct: Decimal::ONE,
        unemployment_employer_pct: Decimal::ONE,
    };
    let state = PayrollState {
        payment_date: "2026-02-27".into(),
        posting_date: "2026-02-27".into(),
        period: "2026-Q1".into(),
        policy_set,
        rates_version: rates.rates_version.clone(),
        employees: vec![EmployeePlan {
            employee_id: "e-1".into(),
            tulolaji: "201".into(),
            payslip: compute_payslip(
                &line,
                &TaxCard {
                    withholding_pct: "20".into(),
                },
                &rates,
            )
            .unwrap(),
            pay_sent_hash: "synthetic-pay".into(),
            report_sent_hash: "synthetic-report".into(),
            report_deadline: "2026-03-04".into(),
        }],
        erillisilmoitus: Some(Erillisilmoitus {
            month: "2026-02".into(),
            total_employer_tyel: "510.00".into(),
            total_employer_sava: "30.00".into(),
            total_employer_unemployment: "30.00".into(),
            total_withholding: "600.00".into(),
            sent_hash: "synthetic-monthly-report".into(),
        }),
    };
    engine.write_payroll_state(&run_id, &state).unwrap();
    for (effect_key, effect_type) in [
        (k_compute("e-1"), "Compute"),
        (k_record("e-1"), "RecordVoucher"),
        (k_pay("e-1"), "ExchangeAdapter(pankki-maksu)"),
        (
            k_report("e-1"),
            "ExchangeAdapter(tulorekisteri:palkkatietoilmoitus)",
        ),
        (
            EFFECT_ERILLISILMOITUS.into(),
            "ExchangeAdapter(tulorekisteri:erillisilmoitus)",
        ),
    ] {
        journal
            .append(EventPayload::EffectPlanned {
                effect_key,
                effect_type: effect_type.into(),
            })
            .unwrap();
    }
    journal
        .append(EventPayload::EffectSucceeded {
            effect_key: k_compute("e-1"),
            note: "legacy computation".into(),
        })
        .unwrap();
    journal
        .append(EventPayload::GateOpened {
            gate_id: GATE_APPROVE_RUN.into(),
            gate_kind: GATE_APPROVE_RUN.into(),
            snapshot_hash: batch_hash(&state),
        })
        .unwrap();
    run_id
}

#[test]
fn a_bound_legacy_batch_can_only_be_rejected() {
    let home = tempfile::tempdir().unwrap();
    let engine = ProcessEngine::open(home.path());
    let run_id = legacy_batch(&engine);
    let journal = engine.open_journal(&run_id).unwrap();
    let count = journal.read_all().unwrap().len();
    assert_eq!(
        engine.show(&run_id).unwrap().status,
        RunStatus::AwaitingGate
    );
    assert_eq!(
        engine
            .answer_run_payroll(&run_id, "approve", None)
            .unwrap_err()
            .error_code(),
        "PAYROLL_RATES"
    );
    assert_eq!(journal.read_all().unwrap().len(), count);
    assert_eq!(
        engine
            .answer_run_payroll(&run_id, "reject", None)
            .unwrap()
            .status,
        RunStatus::Rejected
    );
    assert_eq!(journal.read_all().unwrap().len(), count + 1);
    assert!(!home.path().join("fiscal.sqlite").exists());
}

#[test]
fn an_approved_legacy_batch_is_not_replayed_or_mislabeled_as_rejected() {
    let home = tempfile::tempdir().unwrap();
    let engine = ProcessEngine::open(home.path());
    let run_id = legacy_batch(&engine);
    let journal = engine.open_journal(&run_id).unwrap();
    journal
        .append(EventPayload::GateAnswered {
            gate_id: GATE_APPROVE_RUN.into(),
            answer: "approve".into(),
        })
        .unwrap();
    journal
        .append(EventPayload::EffectRejected {
            effect_key: k_pay("e-1"),
            error_code: "OUTCOME_UNKNOWN".into(),
        })
        .unwrap();
    let count = journal.read_all().unwrap().len();
    for error in [
        engine.resume_run_payroll(&run_id, None).unwrap_err(),
        engine
            .handle_payment_failure(&run_id, "e-1", None)
            .unwrap_err(),
    ] {
        assert_eq!(error.error_code(), "PAYROLL_RATES");
        assert!(error
            .to_string()
            .contains("reconcile any attempted postings, payments or filings"));
    }
    let error = engine
        .answer_run_payroll(&run_id, "reject", None)
        .unwrap_err();
    assert_eq!(error.error_code(), "GATE_NOT_OPEN");
    assert!(error.to_string().contains("already answered (approve)"));
    assert_eq!(
        engine.show(&run_id).unwrap().status,
        RunStatus::NeedsAttention
    );
    assert_eq!(journal.read_all().unwrap().len(), count);
    assert!(!home.path().join("fiscal.sqlite").exists());
}

#[test]
fn a_payee_without_an_iban_or_a_tax_card_never_becomes_a_payment() {
    let complete = EmployeeState {
        employee_id: "e-1".into(),
        name: "Esimerkki Eero".into(),
        hetu: "070379-934E".into(),
        iban: Some("FI2112345600000785".into()),
        tax_card: Some(TaxCard {
            withholding_pct: "20".into(),
        }),
        payment: None,
    };
    assert!(payroll_inputs(&complete).is_ok());
    for iban in [None, Some(" ".into())] {
        let payee = EmployeeState {
            iban,
            ..complete.clone()
        };
        assert_eq!(payment_account(&payee), Err("EMPLOYEE_IBAN_MISSING"));
        assert_eq!(payroll_inputs(&payee).err(), Some("EMPLOYEE_IBAN_MISSING"));
    }
    let payee = EmployeeState {
        tax_card: None,
        ..complete
    };
    assert_eq!(
        payroll_inputs(&payee).err(),
        Some("EMPLOYEE_TAX_CARD_MISSING")
    );
}
