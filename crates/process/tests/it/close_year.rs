//! S6 `close-year` (RF6) process tests — the point of the slice is *these*: the
//! precondition + must-seal gating, the D7 pre-close reclassification invariant, the
//! long multi-gate resume, the `ApproveStatements` Preview tamper-refusal, the
//! irreversible `SealYear`, version-pin resume, and restart-from-fiscal.

use std::fs;

use aggountant_domain::{depreciation_voucher, AccrualInput, AssetInput, AssetSource, PolicySet};
use aggountant_ledger::{FiscalYearState, Ledger, MonthlyReportOptions, SealRequest};
use aggountant_model::{AccountId, Currency, Date, Money, PeriodId, Posting, Side, VoucherDraft};
use aggountant_process::{
    CloseYearInput, CloseYearNext, CloseYearNextFor, CloseYearShow, CorrectionInput, EffectStatus,
    GateContent, ProcessEngine, RunStatus, RunView,
};

fn eur() -> Currency {
    Currency::new("EUR").unwrap()
}
fn money(s: &str) -> Money {
    Money::parse(s, eur()).unwrap()
}
fn acct(s: &str) -> AccountId {
    AccountId::new(s).unwrap()
}

fn init_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    Ledger::init(home.path()).unwrap();
    home
}

fn posting(acc: &str, amount: &str, side: Side) -> Posting {
    Posting {
        account: acct(acc),
        amount: money(amount),
        side,
        vat_code: None,
    }
}

/// Seal a balanced voucher (`debit`/`credit` accounts) on `date` into its (Open) period.
fn seal_voucher(
    ledger: &Ledger,
    date: &str,
    debit: &str,
    credit: &str,
    amount: &str,
    nk: &str,
) -> u64 {
    let d = Date::parse(date).unwrap();
    let draft = VoucherDraft::new(
        d,
        d,
        "test voucher".into(),
        vec![
            posting(debit, amount, Side::Debit),
            posting(credit, amount, Side::Credit),
        ],
        None,
    )
    .unwrap();
    ledger
        .seal(
            &draft,
            &SealRequest {
                natural_key: nk.to_string(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap()
        .number
}

/// Seed a year with some sealed activity, then seal all four quarters.
fn setup_sealed_year(home: &std::path::Path, year: i32) -> u64 {
    let ledger = Ledger::open(home).unwrap();
    // Capital injection + a sale + an expense, spread across quarters.
    let capital = seal_voucher(
        &ledger,
        &format!("{year}-01-05"),
        "1910",
        "2000",
        "5000.00",
        "cap",
    );
    seal_voucher(
        &ledger,
        &format!("{year}-03-31"),
        "1910",
        "3000",
        "10000.00",
        "sale",
    );
    seal_voucher(
        &ledger,
        &format!("{year}-06-30"),
        "7690",
        "1910",
        "2000.00",
        "exp",
    );
    for q in 1..=4 {
        let p = PeriodId::new(year, q).unwrap();
        let auth = ledger
            .begin_close(&p, &format!("cp-{year}-{q}"), "test")
            .unwrap();
        ledger.seal_period(&p, &auth, "test").unwrap();
    }
    capital
}

fn asset() -> AssetInput {
    AssetInput {
        asset_id: "kone-1".into(),
        asset_class: "koneet-ja-kalusto".into(),
        expense_account: acct("6000"),
        accumulated_account: acct("1160"),
        acquisition_cost: money("10000.00"),
        book_value_start: money("8000.00"),
    }
}

fn base_input(year: i32) -> CloseYearInput {
    CloseYearInput {
        year,
        assets: vec![asset()],
        accruals: vec![AccrualInput {
            accrual_id: "sahko".into(),
            description: "sähkölaskun jaksotus".into(),
            debit_account: acct("7010"),
            credit_account: acct("2760"),
            amount: money("300.00"),
        }],
        removed_assets: vec![],
        corrections: vec![],
    }
}

fn eff(view: &RunView, key: &str) -> EffectStatus {
    view.effects.iter().find(|e| e.key == key).unwrap().status
}

fn approve(engine: &ProcessEngine, run_id: &str, gate: &str) -> RunView {
    engine.answer_close_year(run_id, gate, "approve").unwrap()
}

#[test]
fn happy_path_seals_the_year_and_verifies() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());

    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    assert_eq!(started.run.status, RunStatus::AwaitingGate);
    assert_eq!(started.run.gates[0].gate_id, "ApproveAdjustments");
    // Depreciation is a Domain output (25 % of 8000 = 2000.00), not agent input.
    assert_eq!(started.depreciation[0].amount.amount_str(), "2000.00");
    let run_id = started.run.run_id.clone();

    let v = approve(&engine, &run_id, "ApproveAdjustments");
    assert_eq!(eff(&v, "seal-adjustments"), EffectStatus::Succeeded);
    assert_eq!(eff(&v, "compute-statements"), EffectStatus::Succeeded);
    assert_eq!(
        v.gates.iter().last().unwrap().gate_id,
        "ApproveTaseErittelyt"
    );

    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");
    let done = approve(&engine, &run_id, "ApproveStatements");
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(eff(&done, "seal-year"), EffectStatus::Succeeded);

    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Sealed
    );
    // The bound statements_hash is present on the sealed year (what-approved ==
    // what-sealed).
    assert!(ledger
        .fiscal_year_view(2026)
        .unwrap()
        .statements_hash
        .is_some());
    assert!(ledger.verify().unwrap().ok);
    // The depreciation and accrual vouchers were sealed into the next open period
    // (2027-Q1) and attributed to 2026, the year whose statements they belong to.
    let q1 = ledger
        .period_vouchers(&PeriodId::new(2027, 1).unwrap())
        .unwrap();
    let depreciation = q1
        .iter()
        .find(|v| {
            v.postings()
                .iter()
                .any(|p| p.account.as_str() == "6000" && p.amount.amount_str() == "2000.00")
        })
        .unwrap();
    assert_eq!(depreciation.posting_date().to_string(), "2027-01-01");
    assert_eq!(q1.len(), 2);
    for voucher in &q1 {
        assert_eq!(
            ledger
                .adjustment_attribution(voucher.number())
                .unwrap()
                .unwrap()
                .effective_year,
            2026
        );
    }
    assert!(ledger.year_vouchers(2027).unwrap().is_empty());
    // The sealed result includes them: 10 000 sales - 2 000 expense - 2 000
    // depreciation - 300 accrual.
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archive["statements"]["result"], "5700.00");
}

#[test]
fn refuses_to_start_with_an_unsealed_subperiod() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    // Seal only Q1..Q3.
    for q in 1..=3 {
        let p = PeriodId::new(2026, q).unwrap();
        let auth = ledger.begin_close(&p, "cp", "test").unwrap();
        ledger.seal_period(&p, &auth, "test").unwrap();
    }
    let engine = ProcessEngine::open(home.path());
    let err = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    assert!(err.to_string().contains("subperiod-not-sealed:2026-Q4"));
}

#[test]
fn must_seal_blocks_on_an_open_obligation() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let obl = engine
        .obligations()
        .create(
            &PeriodId::new(2026, 2).unwrap(),
            "ajopaivakirja-missing",
            "ajopäiväkirja puuttuu",
            "2027-01-31",
            "some-run",
        )
        .unwrap();
    let err = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    assert!(err
        .to_string()
        .contains(&format!("open-obligation:{}", obl.id)));
}

#[test]
fn a_d7_correction_must_be_sealed_before_approve_adjustments() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let mut input = base_input(2026);
    input.corrections = vec![CorrectionInput {
        correction_id: "reclass-1".into(),
        description: "uudelleenluokittelu".into(),
        debit_account: acct("6000"),
        credit_account: acct("7690"),
        amount: money("150.00"),
    }];
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();

    // The statements are computed when ApproveAdjustments is approved, so the
    // approval is blocked while the D7 correction is unsealed.
    let err = engine
        .answer_close_year(&run_id, "ApproveAdjustments", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    let msg = err.to_string();
    assert!(msg.contains("correction:reclass-1"));
    assert!(
        msg.contains("ApproveAdjustments is blocked"),
        "names the blocked gate: {msg}"
    );
    assert!(!msg.contains("ApproveStatements"), "{msg}");
    assert!(
        msg.contains(&format!(
            "close-year seal-correction --run-id {run_id} --correction <id>"
        )),
        "tells how to seal: {msg}"
    );

    // Seal the correction on its own approval, then the gate is reachable.
    let v = engine
        .seal_close_year_correction(&run_id, "reclass-1")
        .unwrap();
    assert_eq!(eff(&v, "correction:reclass-1"), EffectStatus::Succeeded);
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    let v2 = approve(&engine, &run_id, "ApproveLiitetiedot");
    assert_eq!(v2.gates.iter().last().unwrap().gate_id, "ApproveStatements");
    let done = approve(&engine, &run_id, "ApproveStatements");
    assert_eq!(done.status, RunStatus::Completed);

    // The correction is attributed to 2026 like the adjustments, and the sealed
    // statements carry it: 150.00 moved from other expenses (7690) to depreciation.
    let ledger = Ledger::open(home.path()).unwrap();
    let correction = ledger
        .year_vouchers(2026)
        .unwrap()
        .into_iter()
        .find(|v| v.description().starts_with("Oikaisu (D7)"))
        .unwrap();
    assert_eq!(correction.posting_date().to_string(), "2027-01-01");
    assert_eq!(
        ledger.adjustment_attributions_for_year(2026).unwrap().len(),
        3
    );
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    let statements = &archive["statements"];
    assert_eq!(statements["result"], "5700.00");
    let row = |id: &str| {
        statements["income"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["row_id"] == id)
            .unwrap()["amount"]
            .clone()
    };
    assert_eq!(row("IS-POISTOT"), "2150.00");
    assert_eq!(row("IS-MUUT-KULUT"), "2150.00");
}

#[test]
fn crash_across_gate_three_resumes_to_gate_three() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    // Parked at gate 3 (ApproveLiitetiedot). Simulate a process restart.
    drop(engine);
    let engine2 = ProcessEngine::open(home.path());
    let resumed = engine2.resume_close_year(&run_id).unwrap();
    assert_eq!(resumed.status, RunStatus::AwaitingGate);
    let open_gate = resumed.gates.iter().find(|g| g.answered.is_none()).unwrap();
    assert_eq!(open_gate.gate_id, "ApproveLiitetiedot");
    // And the run can still complete from there.
    approve(&engine2, &run_id, "ApproveLiitetiedot");
    let done = approve(&engine2, &run_id, "ApproveStatements");
    assert_eq!(done.status, RunStatus::Completed);
}

#[test]
fn approve_statements_refuses_tampered_statement_bytes() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");

    // Tamper the persisted statements (change the sealed result), then approve.
    let state_path = home
        .path()
        .join("process/runs")
        .join(&run_id)
        .join("close_year_state.json");
    let raw = fs::read_to_string(&state_path).unwrap();
    let tampered = raw.replace("\"result\": \"5700.00\"", "\"result\": \"9999.00\"");
    assert_ne!(raw, tampered, "the tamper must actually change the bytes");
    fs::write(&state_path, tampered).unwrap();

    let err = engine
        .answer_close_year(&run_id, "ApproveStatements", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "JOURNAL_CORRUPT");
    // The year is not sealed — the tamper was refused.
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Open
    );
}

#[test]
fn statements_computation_refuses_a_tampered_voucher_chain() {
    let home = init_home();
    let first_voucher = setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    {
        let connection = rusqlite::Connection::open(home.path().join("fiscal.sqlite")).unwrap();
        connection
            .execute(
                "UPDATE vouchers SET prev_hash = ?1 WHERE number = ?2",
                rusqlite::params![vec![7u8; 32], first_voucher],
            )
            .unwrap();
    }
    let err = engine
        .answer_close_year(&run_id, "ApproveAdjustments", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN", "{err}");
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Open
    );
}

#[test]
fn a_sealed_year_refuses_a_second_close_year() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");
    approve(&engine, &run_id, "ApproveStatements");

    let err = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap_err();
    assert!(err.to_string().contains("already sealed"));
}

#[test]
fn version_pin_resume_holds_for_its_own_version() {
    // A close-year Run started under the engine's version resumes under it without
    // tripping WORKFLOW_VERSION_MISMATCH (M1 version-pin, `workflow-migration §4`).
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    // A fresh engine of the same build resumes cleanly (no migrate needed).
    let engine2 = ProcessEngine::open(home.path());
    let resumed = engine2.resume_close_year(&run_id).unwrap();
    assert_eq!(resumed.status, RunStatus::AwaitingGate);
}

#[test]
fn restart_from_fiscal_reconstructs_from_sealed_facts() {
    // M3 restart-from-fiscal: a fresh close-year Run seeded from the sealed
    // subperiods re-plans and completes; the adjustment seals are idempotent
    // (ledger natural_key), so nothing double-books.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());

    // Drive the first Run partway (through sealing the adjustments), then abandon it.
    let first = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    approve(&engine, &first.run.run_id, "ApproveAdjustments");

    // A brand-new Run (the process Run is disposable; fiscal facts are the truth).
    let second = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    let run_id = second.run.run_id.clone();
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");
    let done = approve(&engine, &run_id, "ApproveStatements");
    assert_eq!(done.status, RunStatus::Completed);

    // The depreciation voucher was booked exactly once despite two Runs sealing it,
    // and both Runs' attributions agree on it.
    let ledger = Ledger::open(home.path()).unwrap();
    let dep_count = ledger
        .year_vouchers(2026)
        .unwrap()
        .iter()
        .filter(|v| v.postings().iter().any(|p| p.account.as_str() == "6000"))
        .count();
    assert_eq!(
        dep_count, 1,
        "the adjustment seal is idempotent across Runs"
    );
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn duplicate_asset_ids_are_refused() {
    // Two assets sharing an id would collide their natural key `closeyear:Y:dep:id`
    // and silently drop the second — reject up front.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let mut input = base_input(2026);
    input.assets = vec![asset(), asset()]; // same asset_id "kone-1"
    let err = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "INVALID_ANSWER");
    assert!(err.to_string().contains("duplicate asset_id"));
}

#[test]
fn rejecting_a_gate_declines_the_close() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    let v = engine
        .answer_close_year(&run_id, "ApproveAdjustments", "reject")
        .unwrap();
    assert_eq!(v.status, RunStatus::Rejected);
    // The year stays Open — a declined close seals nothing.
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Open
    );
}

#[test]
fn monthly_year_uses_twelve_months_and_next_month_for_adjustments() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    for month in 1..=12 {
        let period = PeriodId::new_month(2026, month).unwrap();
        let authority = ledger
            .begin_close(&period, &format!("month-{month:02}"), "test")
            .unwrap();
        ledger.seal_period(&period, &authority, "test").unwrap();
    }
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    assert_eq!(started.run.period, "2026-12");
    let state: serde_json::Value = serde_json::from_slice(
        &fs::read(
            home.path()
                .join("process/runs")
                .join(&started.run.run_id)
                .join("close_year_state.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(state["subperiods"].as_array().unwrap().len(), 12);
    assert_eq!(state["next_open_period"], "2027-01");
    assert_eq!(
        engine
            .migrate(&started.run.run_id)
            .unwrap_err()
            .error_code(),
        "INVALID_ANSWER",
        "a current close-year run must not migrate to close-period's version"
    );

    let run_id = started.run.run_id;
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");
    let done = approve(&engine, &run_id, "ApproveStatements");
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Sealed
    );
    assert!(!ledger
        .period_vouchers(&PeriodId::parse("2027-01").unwrap())
        .unwrap()
        .is_empty());
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn monthly_close_year_uses_the_target_years_active_quarter() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    for month in 1..=12 {
        let period = PeriodId::new_month(2026, month).unwrap();
        let authority = ledger.begin_close(&period, "monthly", "test").unwrap();
        ledger.seal_period(&period, &authority, "test").unwrap();
    }
    let q1_2027 = PeriodId::parse("2027-Q1").unwrap();
    let authority = ledger.begin_close(&q1_2027, "q1-2027", "test").unwrap();
    ledger.seal_period(&q1_2027, &authority, "test").unwrap();

    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    let state: serde_json::Value = serde_json::from_slice(
        &fs::read(
            home.path()
                .join("process/runs")
                .join(&started.run.run_id)
                .join("close_year_state.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(state["next_open_period"], "2027-Q2");
    assert_eq!(state["posting_date"], "2027-04-01");

    let run_id = started.run.run_id;
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");
    assert_eq!(
        approve(&engine, &run_id, "ApproveStatements").status,
        RunStatus::Completed
    );
    assert!(ledger.verify().unwrap().ok);
}

/// A July–June company (issue `non-calendar-fiscal-year`): 1.7.2026–30.6.2027 is
/// fiscal year 2027, closed by its twelve months.
fn setup_sealed_july_year(home: &std::path::Path) {
    let ledger = Ledger::open(home).unwrap();
    ledger
        .define_fiscal_year(
            Date::parse("2026-07-01").unwrap(),
            Date::parse("2027-06-30").unwrap(),
            "test",
        )
        .unwrap();
    seal_voucher(&ledger, "2026-07-01", "1910", "2000", "5000.00", "cap");
    seal_voucher(&ledger, "2026-11-30", "1910", "3000", "10000.00", "sale");
    seal_voucher(&ledger, "2027-06-30", "7690", "1910", "2000.00", "exp");
    for period in ledger.year_close_periods(2027).unwrap() {
        let auth = ledger
            .begin_close(&period, &format!("cp-{period}"), "test")
            .unwrap();
        ledger.seal_period(&period, &auth, "test").unwrap();
    }
}

#[test]
fn a_july_to_june_year_closes_into_july() {
    let home = init_home();
    setup_sealed_july_year(home.path());
    let engine = ProcessEngine::open(home.path());

    let started = engine
        .start_close_year(&base_input(2027), &PolicySet::default())
        .unwrap();
    assert_eq!(started.depreciation[0].amount.amount_str(), "2000.00");
    let run_id = started.run.run_id.clone();
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");
    let done = approve(&engine, &run_id, "ApproveStatements");
    assert_eq!(done.status, RunStatus::Completed);

    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.fiscal_year_view(2027).unwrap().state,
        FiscalYearState::Sealed
    );
    // Adjustments are dated the fiscal year's last day and posted to the first open
    // month of the next fiscal year.
    let depreciation = ledger
        .period_vouchers(&PeriodId::new_month(2027, 7).unwrap())
        .unwrap()
        .into_iter()
        .find(|v| v.postings().iter().any(|p| p.account.as_str() == "6000"))
        .unwrap();
    assert_eq!(depreciation.document_date().to_string(), "2027-06-30");
    assert_eq!(depreciation.posting_date().to_string(), "2027-07-01");

    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2027/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archive["statements"]["fiscal_year"], 2027);
    assert_eq!(archive["statements"]["period"]["start"], "2026-07-01");
    assert_eq!(archive["statements"]["period"]["end"], "2027-06-30");
    assert_eq!(archive["statements"]["result"], "5700.00");
    assert_eq!(
        ledger
            .adjustment_attribution(depreciation.number())
            .unwrap()
            .unwrap()
            .effective_year,
        2027
    );
}

#[test]
fn depreciation_in_a_short_fiscal_year_is_refused() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    ledger
        .define_fiscal_year(
            Date::parse("2026-07-01").unwrap(),
            Date::parse("2026-12-31").unwrap(),
            "test",
        )
        .unwrap();
    for period in ledger.year_close_periods(2026).unwrap() {
        let auth = ledger
            .begin_close(&period, &format!("cp-{period}"), "test")
            .unwrap();
        ledger.seal_period(&period, &auth, "test").unwrap();
    }
    let engine = ProcessEngine::open(home.path());
    let err = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    assert!(err.to_string().contains("DEPRECIATION"), "{err}");
    assert!(err.to_string().contains("6 months"), "{err}");

    // The way out the refusal names: the year's depreciation, calculated by hand,
    // given as a correction. It is attributed to the short year like any adjustment.
    let input = CloseYearInput {
        year: 2026,
        assets: vec![],
        accruals: vec![],
        removed_assets: vec![],
        corrections: vec![CorrectionInput {
            correction_id: "poisto-kone-1".into(),
            description: "lyhyen tilikauden poisto".into(),
            debit_account: acct("6000"),
            credit_account: acct("1160"),
            amount: money("1000.00"),
        }],
    };
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id;
    engine
        .seal_close_year_correction(&run_id, "poisto-kone-1")
        .unwrap();
    assert_eq!(approve_all(&engine, &run_id).status, RunStatus::Completed);
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archive["statements"]["result"], "-1000.00");
}

/// Seal all twelve months of `year`.
fn seal_months(ledger: &Ledger, year: i32) {
    for month in 1..=12 {
        let period = PeriodId::new_month(year, month).unwrap();
        let authority = ledger
            .begin_close(&period, &format!("month-{year}-{month:02}"), "test")
            .unwrap();
        ledger.seal_period(&period, &authority, "test").unwrap();
    }
}

fn approve_all(engine: &ProcessEngine, run_id: &str) -> RunView {
    approve(engine, run_id, "ApproveAdjustments");
    approve(engine, run_id, "ApproveTaseErittelyt");
    approve(engine, run_id, "ApproveLiitetiedot");
    approve(engine, run_id, "ApproveStatements")
}

#[test]
fn the_sealed_result_includes_depreciation_and_the_next_year_does_not_count_it_again() {
    // One purchase (98.80 expense, 25.20 input VAT), twelve sealed months, one
    // machine of 2 000.00: the 500.00 depreciation sealed on 2027-01-01 belongs to
    // the result of 2026.
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let d = Date::parse("2026-03-10").unwrap();
    let purchase = VoucherDraft::new(
        d,
        d,
        "purchase".into(),
        vec![
            posting("7690", "98.80", Side::Debit),
            posting("1763", "25.20", Side::Debit),
            posting("1910", "124.00", Side::Credit),
        ],
        None,
    )
    .unwrap();
    ledger
        .seal(
            &purchase,
            &SealRequest {
                natural_key: "purchase".into(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap();
    seal_months(&ledger, 2026);

    let engine = ProcessEngine::open(home.path());
    let input = CloseYearInput {
        year: 2026,
        assets: vec![AssetInput {
            acquisition_cost: money("2000.00"),
            book_value_start: money("2000.00"),
            ..asset()
        }],
        accruals: vec![],
        removed_assets: vec![],
        corrections: vec![],
    };
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(started.depreciation[0].amount.amount_str(), "500.00");
    let done = approve_all(&engine, &started.run.run_id);
    assert_eq!(done.status, RunStatus::Completed);

    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archive["statements"]["result"], "-598.80");
    assert_eq!(archive["statements"]["balanced"], true);

    // The next year opens from the closing year including the depreciation: the
    // accumulated depreciation is in the opening balance, and no 2027 voucher counts
    // it in 2027's result.
    let next = ledger.fiscal_year_data(2027).unwrap();
    assert!(next.vouchers.is_empty());
    let opening = next.opening_balance.unwrap();
    let accumulated = opening
        .postings()
        .iter()
        .find(|p| p.account.as_str() == "1160")
        .unwrap();
    assert_eq!(accumulated.side, Side::Credit);
    assert_eq!(accumulated.amount.amount_str(), "500.00");

    let report = ledger
        .monthly_statements_report(
            &PeriodId::new_month(2027, 1).unwrap(),
            "Esimerkki Oy",
            MonthlyReportOptions::default(),
        )
        .unwrap();
    assert_eq!(report.sections.month_income.result, "0.00");
    assert_eq!(report.sections.year_to_date_income.result, "0.00");
    assert!(report.sources.is_empty());
    assert!(report.sections.balance.balanced);
    // 25.20 VAT receivable - 124.00 cash - 500.00 accumulated depreciation.
    assert_eq!(report.sections.balance.assets_total, "-598.80");
    // The voucher itself stays in the period it was sealed into, which is what the
    // period close and the VAT return read.
    assert_eq!(
        ledger
            .period_vouchers(&PeriodId::new_month(2027, 1).unwrap())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn an_adjustment_sealed_but_not_attributed_is_attributed_when_the_run_continues() {
    // An interruption between sealing an adjustment and attributing it leaves the
    // voucher in the books without an attribution. Continuing the Run replays the
    // seal and records the attribution before the statements are computed.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    let ledger = Ledger::open(home.path()).unwrap();
    let draft = depreciation_voucher(
        &started.depreciation[0],
        Date::parse("2026-12-31").unwrap(),
        Date::parse("2027-01-01").unwrap(),
    )
    .unwrap();
    let sealed = ledger
        .seal(
            &draft,
            &SealRequest {
                natural_key: "closeyear:2026:dep:kone-1".into(),
                actor: "process:close-year".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap();
    assert!(ledger
        .adjustment_attribution(sealed.number)
        .unwrap()
        .is_none());

    let done = approve_all(&engine, &started.run.run_id);
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(
        ledger
            .adjustment_attribution(sealed.number)
            .unwrap()
            .unwrap()
            .effective_year,
        2026
    );
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Sealed
    );
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archive["statements"]["result"], "5700.00");
}

#[test]
fn statements_are_not_bound_while_a_run_voucher_is_unattributed() {
    // A Run whose plan names a voucher that is not attributed to the closing year
    // (here: an accrual added to the persisted plan after the statements were
    // computed) must not bind or seal those statements.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");

    let state_path = home
        .path()
        .join("process/runs")
        .join(&run_id)
        .join("close_year_state.json");
    let mut state: serde_json::Value =
        serde_json::from_slice(&fs::read(&state_path).unwrap()).unwrap();
    let mut late = state["input"]["accruals"][0].clone();
    late["accrual_id"] = "myohainen".into();
    state["input"]["accruals"]
        .as_array_mut()
        .unwrap()
        .push(late);
    fs::write(&state_path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();

    let err = engine
        .answer_close_year(&run_id, "ApproveStatements", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    assert!(
        err.to_string().contains("closeyear:2026:acc:myohainen"),
        "{err}"
    );
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Open
    );
}

#[test]
fn a_resumed_run_does_not_seal_statements_another_run_has_made_stale() {
    // Run A's statements are approved but SealYear fails (a subperiod was reopened).
    // Meanwhile Run B for the same year seals and attributes a correction, so the
    // year's figures no longer match A's approved statements. Resuming A must not
    // seal them.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let mut b_input = base_input(2026);
    b_input.corrections = vec![CorrectionInput {
        correction_id: "myohainen".into(),
        description: "myöhäinen oikaisu".into(),
        debit_account: acct("7690"),
        credit_account: acct("1910"),
        amount: money("100.00"),
    }];
    let b = engine
        .start_close_year(&b_input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");
    approve(&engine, &a, "ApproveTaseErittelyt");
    approve(&engine, &a, "ApproveLiitetiedot");

    let ledger = Ledger::open(home.path()).unwrap();
    let q4 = PeriodId::new(2026, 4).unwrap();
    let authority = ledger.acquire_authority(&q4, "cp-2026-4").unwrap();
    ledger
        .reopen_period(
            &q4,
            &authority,
            aggountant_ledger::PeriodState::Closing,
            "test",
        )
        .unwrap();
    engine
        .answer_close_year(&a, "ApproveStatements", "approve")
        .unwrap_err();
    ledger.seal_period(&q4, &authority, "test").unwrap();

    engine.seal_close_year_correction(&b, "myohainen").unwrap();
    let err = engine.resume_close_year(&a).unwrap_err();
    assert_eq!(err.error_code(), "JOURNAL_CORRUPT", "{err}");
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Open
    );

    // Run B, whose statements include the correction, completes the close.
    assert_eq!(approve_all(&engine, &b).status, RunStatus::Completed);
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archive["statements"]["result"], "5600.00");
}

/// The gate's snapshot hash recomputed here, independently of the engine, from the
/// shown content: sha256 over the depreciation JSON, the accrual JSON and, when the
/// Run has one, the asset-register JSON for the adjustments, and the type's `statements_hash()` for the rest.
fn independent_hash(content: &GateContent) -> String {
    use sha2::{Digest, Sha256};
    match content {
        GateContent::Adjustments(a) => {
            let mut h = Sha256::new();
            h.update(serde_json::to_vec(&a.depreciation).unwrap());
            h.update(serde_json::to_vec(&a.accruals).unwrap());
            if let Some(register) = &a.asset_register {
                h.update(serde_json::to_vec(register).unwrap());
            }
            hex::encode(h.finalize())
        }
        GateContent::TaseErittelyt(te) => te.statements_hash(),
        GateContent::Liitetiedot(lt) => lt.statements_hash(),
        GateContent::Statements(st) => st.statements_hash(),
    }
}

/// The open gate's id, after checking that the shown content hashes to the gate's
/// `snapshot_hash` as recorded in the Run.
fn assert_shown_content_is_bound(shown: &CloseYearShow) -> String {
    let gate = shown.open_gate.as_ref().expect("a gate is open");
    let recorded = shown
        .run
        .gates
        .iter()
        .find(|g| g.answered.is_none())
        .unwrap();
    assert_eq!(gate.gate_id, recorded.gate_id);
    assert_eq!(gate.snapshot_hash, recorded.snapshot_hash);
    assert_eq!(independent_hash(&gate.content), recorded.snapshot_hash);
    assert_eq!(gate.content.snapshot_hash(), recorded.snapshot_hash);
    gate.gate_id.clone()
}

fn state_path(home: &std::path::Path, run_id: &str) -> std::path::PathBuf {
    home.join("process/runs")
        .join(run_id)
        .join("close_year_state.json")
}

#[test]
fn every_gate_shows_the_content_its_hash_binds_also_after_a_restart() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let mut input = base_input(2026);
    input.corrections = vec![CorrectionInput {
        correction_id: "reclass-1".into(),
        description: "uudelleenluokittelu".into(),
        debit_account: acct("6000"),
        credit_account: acct("7690"),
        amount: money("150.00"),
    }];
    let run_id = {
        let engine = ProcessEngine::open(home.path());
        engine
            .start_close_year(&input, &PolicySet::default())
            .unwrap()
            .run
            .run_id
    };

    // Each gate is read by a fresh engine after the previous process has gone, and
    // after a resume, as a user returning in a later session would.
    let gates = [
        "ApproveAdjustments",
        "ApproveTaseErittelyt",
        "ApproveLiitetiedot",
        "ApproveStatements",
    ];
    for expected in gates {
        let engine = ProcessEngine::open(home.path());
        engine.resume_close_year(&run_id).unwrap();
        let shown = engine.show_close_year(&run_id).unwrap();
        assert_eq!(assert_shown_content_is_bound(&shown), expected);
        let gate = shown.open_gate.as_ref().unwrap();
        match (&gate.content, expected) {
            (GateContent::Adjustments(a), "ApproveAdjustments") => {
                assert_eq!(a.depreciation[0].amount.amount_str(), "2000.00");
                assert_eq!(a.accruals[0].accrual_id, "sahko");
                // The correction is listed, outside the hash, with its seal state.
                assert_eq!(gate.corrections.len(), 1);
                assert!(!gate.corrections[0].sealed);
                engine
                    .seal_close_year_correction(&run_id, "reclass-1")
                    .unwrap();
                let again = engine.show_close_year(&run_id).unwrap();
                assert_shown_content_is_bound(&again);
                assert!(again.open_gate.unwrap().corrections[0].sealed);
            }
            (GateContent::TaseErittelyt(te), "ApproveTaseErittelyt") => {
                assert_eq!(te.fiscal_year, 2026);
                assert!(!te.lines.is_empty());
                assert!(gate.corrections.is_empty());
            }
            (GateContent::Liitetiedot(lt), "ApproveLiitetiedot") => {
                assert_eq!(lt.depreciation_notes[0].asset_class, "koneet-ja-kalusto");
            }
            (GateContent::Statements(st), "ApproveStatements") => {
                assert_eq!(st.result, "5700.00");
            }
            (content, gate) => panic!("{gate} showed {content:?}"),
        }
        approve(&engine, &run_id, expected);
    }

    let engine = ProcessEngine::open(home.path());
    let done = engine.show_close_year(&run_id).unwrap();
    assert_eq!(done.run.status, RunStatus::Completed);
    assert!(done.open_gate.is_none());

    // The archive keeps what was approved: the persisted tase-erittelyt and
    // liitetiedot, byte for byte.
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(state_path(home.path(), &run_id)).unwrap()).unwrap();
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archive["tase_erittelyt"], state["tase_erittelyt"]);
    assert_eq!(archive["liitetiedot"], state["liitetiedot"]);
}

#[test]
fn shown_content_has_a_stable_json_shape() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let run_id = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let value = serde_json::to_value(engine.show_close_year(&run_id).unwrap()).unwrap();
    assert_eq!(value["run_id"], run_id.as_str());
    let gate = &value["open_gate"];
    assert_eq!(gate["gate_id"], "ApproveAdjustments");
    assert_eq!(gate["kind"], "adjustments");
    assert_eq!(
        gate["content"]["depreciation"][0]["amount"]["amount"],
        "2000.00"
    );
    assert_eq!(gate["content"]["accruals"][0]["accrual_id"], "sahko");
    assert!(gate.get("corrections").is_none());

    approve(&engine, &run_id, "ApproveAdjustments");
    let value = serde_json::to_value(engine.show_close_year(&run_id).unwrap()).unwrap();
    assert_eq!(value["open_gate"]["kind"], "tase_erittelyt");
    assert_eq!(value["open_gate"]["content"]["fiscal_year"], 2026);
}

#[test]
fn changed_gate_content_is_neither_shown_nor_approved() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let run_id = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &run_id, "ApproveAdjustments");

    // Change the persisted tase-erittelyt behind the open gate.
    let path = state_path(home.path(), &run_id);
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["tase_erittelyt"]["fiscal_year"] = serde_json::json!(2025);
    fs::write(&path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();

    let err = engine.show_close_year(&run_id).unwrap_err();
    assert_eq!(err.error_code(), "JOURNAL_CORRUPT");
    let err = engine
        .answer_close_year(&run_id, "ApproveTaseErittelyt", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "JOURNAL_CORRUPT");
    // The gate stays open and can still be rejected.
    let v = engine
        .answer_close_year(&run_id, "ApproveTaseErittelyt", "reject")
        .unwrap();
    assert_eq!(v.status, RunStatus::Rejected);
}

#[test]
fn a_run_started_before_content_was_persisted_shows_a_checked_rebuild() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let run_id = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &run_id, "ApproveAdjustments");

    // A state file written by an earlier version has none of the persisted content.
    let path = state_path(home.path(), &run_id);
    let strip = |path: &std::path::Path| {
        let mut state: serde_json::Value =
            serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let map = state.as_object_mut().unwrap();
        map.remove("depreciation");
        map.remove("tase_erittelyt");
        map.remove("liitetiedot");
        fs::write(path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();
    };
    strip(&path);
    let shown = engine.show_close_year(&run_id).unwrap();
    assert_eq!(
        assert_shown_content_is_bound(&shown),
        "ApproveTaseErittelyt"
    );

    // A rebuild that no longer matches the bound hash is refused. (Here the run's
    // policy set changes, which the rebuilt provenance carries; in use it would be
    // the books changing after the gate opened.)
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["policy_set"] = serde_json::json!("other-policy");
    fs::write(&path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();
    let err = engine.show_close_year(&run_id).unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
}

#[test]
fn approved_breakdowns_made_stale_by_another_run_are_not_sealed() {
    // Run A has approved its tase-erittelyt. Run B for the same year then seals a
    // correction between two cash accounts on the same balance-sheet row, so A's
    // statements are unchanged but its approved breakdown no longer matches the
    // books. A must not seal the year with that breakdown.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let mut b_input = base_input(2026);
    b_input.corrections = vec![CorrectionInput {
        correction_id: "siirto".into(),
        description: "siirto pankkitilien välillä".into(),
        debit_account: acct("1920"),
        credit_account: acct("1910"),
        amount: money("100.00"),
    }];
    let b = engine
        .start_close_year(&b_input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");
    approve(&engine, &a, "ApproveTaseErittelyt");
    approve(&engine, &a, "ApproveLiitetiedot");

    engine.seal_close_year_correction(&b, "siirto").unwrap();
    let err = engine
        .answer_close_year(&a, "ApproveStatements", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "JOURNAL_CORRUPT", "{err}");
    assert!(err.to_string().contains("ApproveTaseErittelyt"), "{err}");
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Open
    );
}

#[test]
fn approved_breakdowns_changed_in_the_run_state_are_not_sealed() {
    // The archive writes the persisted tase-erittelyt, so a state file changed after
    // the approval must not reach it even though the books still match.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let run_id = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");

    let path = state_path(home.path(), &run_id);
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["tase_erittelyt"]["fiscal_year"] = serde_json::json!(2025);
    fs::write(&path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();

    let err = engine
        .answer_close_year(&run_id, "ApproveStatements", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "JOURNAL_CORRUPT", "{err}");
    assert!(err.to_string().contains("persisted"), "{err}");
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Open
    );
    assert!(!home.path().join("archive/2026/tilinpaatos.json").exists());
}

#[test]
fn resuming_a_superseded_run_leaves_the_sealing_runs_archive_alone() {
    // Run A approves its breakdowns and stops. Run B seals a transfer between two
    // cash accounts on the same balance-sheet row (equal statements, a different
    // breakdown), completes and seals the year. Resuming A must not claim the seal
    // or overwrite B's archive with A's stale breakdowns.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let mut b_input = base_input(2026);
    b_input.corrections = vec![CorrectionInput {
        correction_id: "siirto".into(),
        description: "siirto pankkitilien välillä".into(),
        debit_account: acct("1920"),
        credit_account: acct("1910"),
        amount: money("100.00"),
    }];
    let b = engine
        .start_close_year(&b_input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");
    approve(&engine, &a, "ApproveTaseErittelyt");
    approve(&engine, &a, "ApproveLiitetiedot");

    engine.seal_close_year_correction(&b, "siirto").unwrap();
    for gate in [
        "ApproveAdjustments",
        "ApproveTaseErittelyt",
        "ApproveLiitetiedot",
        "ApproveStatements",
    ] {
        approve(&engine, &b, gate);
    }
    let archive_path = home.path().join("archive/2026/tilinpaatos.json");
    let sealed_by_b = fs::read(&archive_path).unwrap();
    let a_state: serde_json::Value =
        serde_json::from_slice(&fs::read(state_path(home.path(), &a)).unwrap()).unwrap();
    let b_archive: serde_json::Value = serde_json::from_slice(&sealed_by_b).unwrap();
    assert_eq!(
        a_state["statements"]["result"],
        b_archive["statements"]["result"]
    );
    assert_ne!(a_state["tase_erittelyt"], b_archive["tase_erittelyt"]);

    engine.resume_close_year(&a).unwrap();
    assert_eq!(fs::read(&archive_path).unwrap(), sealed_by_b);
    // A can only be ended, and says so.
    let n = engine.close_year_next(&a, CloseYearNextFor::Show).unwrap();
    assert!(
        n.message.contains("Another close-year run sealed"),
        "{}",
        n.message
    );
    assert_eq!(
        n.next_command,
        Some(format!(
            "aggountant close-year answer --run-id {a} --gate ApproveStatements --answer reject"
        ))
    );
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger
            .fiscal_year_view(2026)
            .unwrap()
            .sealed_by_run_id
            .as_deref(),
        Some(b.as_str())
    );
}

fn second_asset() -> AssetInput {
    AssetInput {
        asset_id: "kone-2".into(),
        ..asset()
    }
}

/// The vouchers in the books for `year` and the attributions to `year`, so a test
/// can show that a refused call left the books as they were.
fn books_of(ledger: &Ledger, year: i32) -> (usize, usize) {
    (
        ledger.year_vouchers(year).unwrap().len(),
        ledger
            .adjustment_attributions_for_year(year - 1)
            .unwrap()
            .len(),
    )
}

#[test]
fn approving_adjustments_after_another_run_sealed_the_year_books_nothing() {
    // Run A (kone-1 and kone-2) stops at ApproveAdjustments; Run B (kone-1 only)
    // completes and seals 2026. Approving A must not seal kone-2's depreciation into
    // 2027, where it could no longer be attributed to the sealed 2026.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let mut a_input = base_input(2026);
    a_input.assets.push(second_asset());
    let a = engine
        .start_close_year(&a_input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let b = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    assert_eq!(approve_all(&engine, &b).status, RunStatus::Completed);

    let ledger = Ledger::open(home.path()).unwrap();
    let before = books_of(&ledger, 2027);
    let err = engine
        .answer_close_year(&a, "ApproveAdjustments", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    assert!(err.to_string().contains("already sealed"), "{err}");
    assert!(err.to_string().contains(&b), "names the sealing run: {err}");
    assert_eq!(books_of(&ledger, 2027), before);

    // The gate stays open, so the Run can still be declined.
    let rejected = engine
        .answer_close_year(&a, "ApproveAdjustments", "reject")
        .unwrap();
    assert_eq!(rejected.status, RunStatus::Rejected);
    assert_eq!(books_of(&ledger, 2027), before);
}

#[test]
fn sealing_a_correction_after_another_run_sealed_the_year_books_nothing() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let mut a_input = base_input(2026);
    a_input.corrections = vec![CorrectionInput {
        correction_id: "myohassa".into(),
        description: "myöhässä tullut oikaisu".into(),
        debit_account: acct("7690"),
        credit_account: acct("1910"),
        amount: money("100.00"),
    }];
    let a = engine
        .start_close_year(&a_input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let b = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    assert_eq!(approve_all(&engine, &b).status, RunStatus::Completed);

    let ledger = Ledger::open(home.path()).unwrap();
    let before = books_of(&ledger, 2027);
    let err = engine
        .seal_close_year_correction(&a, "myohassa")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    assert_eq!(books_of(&ledger, 2027), before);
    let view = engine.show_close_year(&a).unwrap().run;
    assert_eq!(eff(&view, "correction:myohassa"), EffectStatus::Planned);
}

#[test]
fn a_rejected_run_does_not_seal_its_correction() {
    // Run A's ApproveAdjustments is rejected, so the Run is declined. Its 100.00
    // correction must not reach 2026, where a later run would seal it into the
    // result without any of its gates naming the entry.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let mut a_input = base_input(2026);
    a_input.corrections = vec![CorrectionInput {
        correction_id: "hylatty".into(),
        description: "hylätyn ajon oikaisu".into(),
        debit_account: acct("7690"),
        credit_account: acct("1910"),
        amount: money("100.00"),
    }];
    let a = engine
        .start_close_year(&a_input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let rejected = engine
        .answer_close_year(&a, "ApproveAdjustments", "reject")
        .unwrap();
    assert_eq!(rejected.status, RunStatus::Rejected);

    let ledger = Ledger::open(home.path()).unwrap();
    let before = books_of(&ledger, 2027);
    let err = engine
        .seal_close_year_correction(&a, "hylatty")
        .unwrap_err();
    assert_eq!(err.error_code(), "GATE_NOT_OPEN", "{err}");
    assert_eq!(books_of(&ledger, 2027), before);
    assert!(ledger
        .adjustment_attributions_for_year(2026)
        .unwrap()
        .is_empty());
}

fn only_asset_input(year: i32) -> CloseYearInput {
    CloseYearInput {
        year,
        assets: vec![asset()],
        accruals: vec![],
        removed_assets: vec![],
        corrections: vec![],
    }
}

#[test]
fn a_run_without_depreciation_another_run_booked_is_refused_at_start() {
    // Run A (kone-1) approves ApproveAdjustments, so its 2,000.00 depreciation is
    // sealed and attributed to 2026, and is then abandoned. A run without kone-1
    // would seal statements carrying that depreciation with empty notes.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let a = engine
        .start_close_year(&only_asset_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");

    let mut without = only_asset_input(2026);
    without.assets.clear();
    let err = engine
        .start_close_year(&without, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    assert!(
        err.to_string().contains("closeyear:2026:dep:kone-1"),
        "{err}"
    );

    // Re-supplying the asset replays its seal, and the notes cover it.
    let b = engine
        .start_close_year(&only_asset_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    assert_eq!(approve_all(&engine, &b).status, RunStatus::Completed);
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.adjustment_attributions_for_year(2026).unwrap().len(),
        1
    );
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    let poistot = archive["statements"]["income"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["row_id"] == "IS-POISTOT")
        .unwrap()["amount"]
        .clone();
    assert_eq!(poistot, "2000.00");
    let notes = archive["liitetiedot"]["depreciation_notes"]
        .as_array()
        .unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["asset_class"], "koneet-ja-kalusto");
}

#[test]
fn approving_adjustments_is_refused_while_another_runs_entry_is_outside_the_plan() {
    // Run B (no assets) starts before Run A (kone-1) books its depreciation. B's
    // approval must not go on to compute statements whose notes miss it, and the
    // gate stays open so B can be declined.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let a = engine
        .start_close_year(&only_asset_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let mut without = only_asset_input(2026);
    without.assets.clear();
    let b = engine
        .start_close_year(&without, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");

    let err = engine
        .answer_close_year(&b, "ApproveAdjustments", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    assert!(
        err.to_string().contains("closeyear:2026:dep:kone-1"),
        "{err}"
    );
    let shown = engine.show_close_year(&b).unwrap();
    assert_eq!(
        shown.open_gate.map(|g| g.gate_id).as_deref(),
        Some("ApproveAdjustments")
    );
    let rejected = engine
        .answer_close_year(&b, "ApproveAdjustments", "reject")
        .unwrap();
    assert_eq!(rejected.status, RunStatus::Rejected);
}

#[test]
fn a_resumed_run_with_an_entry_outside_its_plan_can_still_be_rejected() {
    // Run A's ApproveAdjustments approval is recorded, then the process stops before
    // the statements are computed. Meanwhile Run B seals a correction A's plan does
    // not have. Resuming A must reach a gate that can be rejected, and A must not
    // seal statements whose approvals never named the correction.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let mut b_input = base_input(2026);
    b_input.corrections = vec![CorrectionInput {
        correction_id: "myohainen".into(),
        description: "myöhäinen oikaisu".into(),
        debit_account: acct("7690"),
        credit_account: acct("1910"),
        amount: money("100.00"),
    }];
    let b = engine
        .start_close_year(&b_input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");
    // Drop A's journal events after the recorded answer: the crash point.
    let events = home.path().join("process/runs").join(&a).join("events");
    let mut files: Vec<_> = fs::read_dir(&events)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    let answered = files
        .iter()
        .position(|p| {
            let event: serde_json::Value = serde_json::from_slice(&fs::read(p).unwrap()).unwrap();
            event["event_type"] == "gate_answered"
        })
        .unwrap();
    for path in &files[answered + 1..] {
        fs::remove_file(path).unwrap();
    }
    engine.seal_close_year_correction(&b, "myohainen").unwrap();

    let resumed = engine.resume_close_year(&a).unwrap();
    assert_eq!(resumed.status, RunStatus::AwaitingGate);
    approve(&engine, &a, "ApproveTaseErittelyt");
    approve(&engine, &a, "ApproveLiitetiedot");
    let err = engine
        .answer_close_year(&a, "ApproveStatements", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    assert!(
        err.to_string().contains("closeyear:2026:corr:myohainen"),
        "{err}"
    );
    let rejected = engine
        .answer_close_year(&a, "ApproveStatements", "reject")
        .unwrap();
    assert_eq!(rejected.status, RunStatus::Rejected);
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Open
    );
}

/// Seal kone-1's 2026 depreciation the way a close-year Run does, and stop before
/// attributing it: the state an interrupted Run leaves between the two commits.
fn seal_depreciation_without_attribution(
    ledger: &Ledger,
    line: &aggountant_domain::DepreciationLine,
) -> u64 {
    let draft = depreciation_voucher(
        line,
        Date::parse("2026-12-31").unwrap(),
        Date::parse("2027-01-01").unwrap(),
    )
    .unwrap();
    let sealed = ledger
        .seal(
            &draft,
            &SealRequest {
                natural_key: "closeyear:2026:dep:kone-1".into(),
                actor: "process:close-year".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap();
    assert!(ledger
        .adjustment_attribution(sealed.number)
        .unwrap()
        .is_none());
    sealed.number
}

#[test]
fn a_run_without_a_voucher_an_abandoned_run_never_attributed_is_refused_at_start() {
    // Run A (kone-1, 2,000.00) stops after sealing the depreciation on 2027-01-01
    // but before attributing it to 2026, and is abandoned. A run without kone-1
    // would seal 2026 without the depreciation and leave it in 2027's result.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let a = engine
        .start_close_year(&only_asset_input(2026), &PolicySet::default())
        .unwrap();
    let ledger = Ledger::open(home.path()).unwrap();
    let number = seal_depreciation_without_attribution(&ledger, &a.depreciation[0]);

    let mut without = only_asset_input(2026);
    without.assets.clear();
    let err = engine
        .start_close_year(&without, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    let message = err.to_string();
    assert!(message.contains("closeyear:2026:dep:kone-1"), "{message}");
    assert!(message.contains(&format!("voucher {number}")), "{message}");
    assert!(message.contains("correction"), "{message}");
    assert!(ledger.adjustment_attribution(number).unwrap().is_none());

    // Re-supplying the asset reuses the voucher and attributes it to 2026.
    let b = engine
        .start_close_year(&only_asset_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    assert_eq!(approve_all(&engine, &b).status, RunStatus::Completed);
    assert_eq!(
        ledger
            .adjustment_attribution(number)
            .unwrap()
            .unwrap()
            .effective_year,
        2026
    );
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    // 10,000.00 sale - 2,000.00 expense - 2,000.00 depreciation.
    assert_eq!(archive["statements"]["result"], "6000.00");
    assert!(ledger.fiscal_year_data(2027).unwrap().vouchers.is_empty());
}

#[test]
fn statements_are_not_sealed_while_another_runs_voucher_is_unattributed() {
    // Run B (no assets) has its statements computed, then Run A (kone-1) seals its
    // depreciation and stops before attributing it. B's statements are unchanged by
    // a 2027 voucher, so only the unattributed close-year voucher can stop B from
    // sealing 2026 without it; B's last gate stays open so it can be declined.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let a = engine
        .start_close_year(&only_asset_input(2026), &PolicySet::default())
        .unwrap();
    let mut without = only_asset_input(2026);
    without.assets.clear();
    let b = engine
        .start_close_year(&without, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &b, "ApproveAdjustments");
    approve(&engine, &b, "ApproveTaseErittelyt");
    approve(&engine, &b, "ApproveLiitetiedot");
    let ledger = Ledger::open(home.path()).unwrap();
    seal_depreciation_without_attribution(&ledger, &a.depreciation[0]);

    let err = engine
        .answer_close_year(&b, "ApproveStatements", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    assert!(
        err.to_string().contains("closeyear:2026:dep:kone-1"),
        "{err}"
    );
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Open
    );
    let rejected = engine
        .answer_close_year(&b, "ApproveStatements", "reject")
        .unwrap();
    assert_eq!(rejected.status, RunStatus::Rejected);
}

fn next(engine: &ProcessEngine, run_id: &str, reported_by: CloseYearNextFor) -> CloseYearNext {
    engine.close_year_next(run_id, reported_by).unwrap()
}

#[test]
fn every_step_names_the_open_gate_what_it_seals_and_the_next_command() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let mut input = base_input(2026);
    input.corrections = vec![CorrectionInput {
        correction_id: "reclass-1".into(),
        description: "uudelleenluokittelu".into(),
        debit_account: acct("6000"),
        credit_account: acct("7690"),
        amount: money("150.00"),
    }];
    let run_id = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let show = format!("aggountant close-year show --run-id {run_id}");
    let answer = |gate: &str| {
        format!(
            "aggountant close-year answer --run-id {run_id} --gate {gate} --answer '<approve|reject>'"
        )
    };

    // A command other than show points at show; show points at the command that acts
    // on what it showed: here the unsealed correction comes first.
    let n = next(&engine, &run_id, CloseYearNextFor::Other);
    assert_eq!(n.next_command.as_deref(), Some(show.as_str()));
    assert!(
        n.message.contains("Open gate: ApproveAdjustments"),
        "{}",
        n.message
    );
    assert!(n
        .message
        .contains("seals the depreciation and accrual vouchers permanently"));
    assert!(n.message.contains("[reclass-1]"), "{}", n.message);
    let n = next(&engine, &run_id, CloseYearNextFor::Show);
    assert_eq!(
        n.next_command.as_deref(),
        Some(
            format!(
                "aggountant close-year seal-correction --run-id {run_id} --correction reclass-1"
            )
            .as_str()
        )
    );
    assert!(
        n.message.contains("only after the user has approved it"),
        "{}",
        n.message
    );

    engine
        .seal_close_year_correction(&run_id, "reclass-1")
        .unwrap();
    let n = next(&engine, &run_id, CloseYearNextFor::Show);
    assert_eq!(n.next_command, Some(answer("ApproveAdjustments")));
    assert!(!n.message.contains("reclass-1"), "{}", n.message);

    approve(&engine, &run_id, "ApproveAdjustments");
    for gate in ["ApproveTaseErittelyt", "ApproveLiitetiedot"] {
        let n = next(&engine, &run_id, CloseYearNextFor::Other);
        assert_eq!(n.next_command.as_deref(), Some(show.as_str()));
        assert!(
            n.message.contains(&format!("Open gate: {gate}")),
            "{}",
            n.message
        );
        assert!(n.message.contains("it seals nothing"), "{}", n.message);
        assert_eq!(
            next(&engine, &run_id, CloseYearNextFor::Show).next_command,
            Some(answer(gate))
        );
        approve(&engine, &run_id, gate);
    }

    let n = next(&engine, &run_id, CloseYearNextFor::Show);
    assert_eq!(n.next_command, Some(answer("ApproveStatements")));
    assert!(
        n.message.contains("seals fiscal year 2026") && n.message.contains("cannot be undone"),
        "{}",
        n.message
    );

    approve(&engine, &run_id, "ApproveStatements");
    let n = next(&engine, &run_id, CloseYearNextFor::Other);
    assert_eq!(n.next_command, None);
    assert!(
        n.message.contains("Fiscal year 2026 is sealed"),
        "{}",
        n.message
    );
    assert!(n.message.contains("tilinpaatos.json"), "{}", n.message);
}

#[test]
fn the_answer_placeholder_in_next_command_is_not_a_valid_answer() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let run_id = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let command = next(&engine, &run_id, CloseYearNextFor::Show)
        .next_command
        .unwrap();
    // The placeholder as a shell would pass it: quoted, one argument.
    let placeholder = command
        .rsplit("--answer ")
        .next()
        .unwrap()
        .trim_matches('\'');
    assert_eq!(placeholder, "<approve|reject>");
    let err = engine
        .answer_close_year(&run_id, "ApproveAdjustments", placeholder)
        .unwrap_err();
    assert_eq!(err.error_code(), "INVALID_ANSWER");
}

#[test]
fn a_rejected_run_has_no_next_command() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let run_id = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    engine
        .answer_close_year(&run_id, "ApproveAdjustments", "reject")
        .unwrap();
    let n = next(&engine, &run_id, CloseYearNextFor::Other);
    assert_eq!(n.next_command, None);
    assert!(n.message.contains("rejected"), "{}", n.message);
}

#[test]
fn a_failed_archive_write_is_reported_and_resume_rewrites_it() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let run_id = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    // A directory where the archive file goes makes its write fail.
    let archive = home.path().join("archive/2026/tilinpaatos.json");
    fs::create_dir_all(&archive).unwrap();

    let done = approve_all(&engine, &run_id);
    // The seal is not undone or hidden: the year is sealed and the run completed.
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(
        Ledger::open(home.path())
            .unwrap()
            .fiscal_year_view(2026)
            .unwrap()
            .state,
        FiscalYearState::Sealed
    );
    // While the obstruction stays, the archive is reported missing and resume
    // fails loudly rather than claiming it is written.
    let n = next(&engine, &run_id, CloseYearNextFor::Other);
    assert!(n.message.contains("is missing"), "{}", n.message);
    let err = engine.resume_close_year(&run_id).unwrap_err();
    assert!(err.to_string().contains("could not be written"), "{err}");

    fs::remove_dir(&archive).unwrap();
    let n = next(&engine, &run_id, CloseYearNextFor::Other);
    assert_eq!(
        n.next_command.as_deref(),
        Some(format!("aggountant close-year resume --run-id {run_id}").as_str())
    );
    assert!(n.message.contains("is missing"), "{}", n.message);
    // The reason recorded when the write failed.
    assert!(n.message.contains("archive not written"), "{}", n.message);

    let resumed = engine.resume_close_year(&run_id).unwrap();
    assert_eq!(resumed.status, RunStatus::Completed);
    let written: serde_json::Value = serde_json::from_slice(&fs::read(&archive).unwrap()).unwrap();
    assert_eq!(written["sealed_by_run"], run_id.as_str());
    let n = next(&engine, &run_id, CloseYearNextFor::Other);
    assert_eq!(n.next_command, None);
    assert!(n.message.contains("is sealed"), "{}", n.message);
}

#[test]
fn a_failing_archive_rewrite_on_resume_is_an_error() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let run_id = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve_all(&engine, &run_id);
    let archive_dir = home.path().join("archive/2026");
    fs::remove_dir_all(&archive_dir).unwrap();
    // A file where the archive directory goes.
    fs::write(&archive_dir, b"").unwrap();
    let err = engine.resume_close_year(&run_id).unwrap_err();
    assert!(
        err.to_string().contains("fiscal year 2026 is sealed"),
        "{err}"
    );
}

// --- fixed-asset register ---------------------------------------------------

/// Seal the four quarters of `year` without any activity of its own.
fn seal_quarters(ledger: &Ledger, year: i32) {
    for q in 1..=4 {
        let p = PeriodId::new(year, q).unwrap();
        let auth = ledger
            .begin_close(&p, &format!("cp-{year}-{q}"), "test")
            .unwrap();
        ledger.seal_period(&p, &auth, "test").unwrap();
    }
}

/// Close 2026 with the machine of [`asset`] (8 000.00 → 6 000.00) and seal the
/// quarters of 2027, so 2027 can be closed next.
fn close_2026_with_the_machine(home: &std::path::Path) -> ProcessEngine {
    setup_sealed_year(home, 2026);
    let engine = ProcessEngine::open(home);
    let started = engine
        .start_close_year(&only_asset_input(2026), &PolicySet::default())
        .unwrap();
    assert_eq!(started.opening_register_year, None);
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    seal_quarters(&Ledger::open(home).unwrap(), 2027);
    engine
}

fn no_assets_input(year: i32) -> CloseYearInput {
    CloseYearInput {
        year,
        assets: vec![],
        accruals: vec![],
        removed_assets: vec![],
        corrections: vec![],
    }
}

#[test]
fn the_next_close_opens_each_asset_at_the_sealed_closing_book_value() {
    let home = init_home();
    let engine = close_2026_with_the_machine(home.path());
    let ledger = Ledger::open(home.path()).unwrap();

    // The sealed year holds the register, and its archive a copy.
    let sealed = ledger.asset_register(2026).unwrap().expect("2026 register");
    assert_eq!(sealed.assets.len(), 1);
    assert_eq!(sealed.assets[0].book_value_start, money("8000.00"));
    assert_eq!(sealed.assets[0].depreciation, money("2000.00"));
    assert_eq!(sealed.assets[0].book_value_end, money("6000.00"));
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        archive["asset_register"],
        serde_json::to_value(&sealed).unwrap()
    );

    // 2027 names no asset: the machine is carried and depreciated from 6 000.00.
    let started = engine
        .start_close_year(&no_assets_input(2027), &PolicySet::default())
        .unwrap();
    assert_eq!(started.opening_register_year, Some(2026));
    assert_eq!(started.depreciation.len(), 1);
    assert_eq!(started.depreciation[0].amount, money("1500.00"));
    let line = &started.asset_register.assets[0];
    assert_eq!(line.source, AssetSource::Carried);
    assert_eq!(line.book_value_start, money("6000.00"));
    assert_eq!(line.book_value_end, money("4500.00"));

    // The gate shows and binds the register.
    let shown = engine.show_close_year(&started.run.run_id).unwrap();
    assert_eq!(assert_shown_content_is_bound(&shown), "ApproveAdjustments");
    let GateContent::Adjustments(content) = &shown.open_gate.as_ref().unwrap().content else {
        panic!("adjustments gate expected");
    };
    assert_eq!(
        content.asset_register.as_ref(),
        Some(&started.asset_register)
    );

    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    let sealed = ledger.asset_register(2027).unwrap().expect("2027 register");
    assert_eq!(sealed.assets[0].book_value_end, money("4500.00"));
}

#[test]
fn a_typed_opening_value_that_disagrees_with_the_sealed_year_is_refused() {
    let home = init_home();
    let engine = close_2026_with_the_machine(home.path());

    // Restating the carried asset exactly is accepted and changes nothing.
    let mut input = no_assets_input(2027);
    input.assets = vec![AssetInput {
        book_value_start: money("6000.00"),
        ..asset()
    }];
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(preview.depreciation[0].amount, money("1500.00"));
    assert_eq!(
        preview.asset_register.assets[0].source,
        AssetSource::Carried
    );

    // The value typed from last year's opening, not its closing, is refused.
    input.assets[0].book_value_start = money("8000.00");
    for err in [
        engine
            .preview_close_year(&input, &PolicySet::default())
            .unwrap_err(),
        engine
            .start_close_year(&input, &PolicySet::default())
            .unwrap_err(),
    ] {
        assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
        let message = err.to_string();
        assert!(message.contains("kone-1"), "{message}");
        assert!(message.contains("6000.00"), "{message}");
        assert!(message.contains("removed_assets"), "{message}");
    }
}

#[test]
fn a_removed_asset_leaves_the_register_and_can_be_given_again() {
    let home = init_home();
    let engine = close_2026_with_the_machine(home.path());
    let ledger = Ledger::open(home.path()).unwrap();

    // Removing something the register does not hold is refused.
    let mut input = no_assets_input(2027);
    input.removed_assets = vec!["kone-9".into()];
    let err = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    assert!(err.to_string().contains("kone-1"), "{err}");

    // Removed and given again with a new book value: the input's value is used.
    input.removed_assets = vec!["kone-1".into()];
    input.assets = vec![AssetInput {
        book_value_start: money("4000.00"),
        ..asset()
    }];
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(preview.depreciation[0].amount, money("1000.00"));
    assert_eq!(preview.asset_register.assets[0].source, AssetSource::Input);

    // Removed only: no depreciation, and the sealed register no longer carries it.
    input.assets = vec![];
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(started.depreciation.is_empty());
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    let sealed = ledger.asset_register(2027).unwrap().unwrap();
    assert!(sealed.assets.is_empty());
    assert_eq!(sealed.removed, vec!["kone-1".to_string()]);
    assert_eq!(ledger.opening_asset_register(2028).unwrap(), Some(sealed));
}

#[test]
fn a_dry_run_shows_the_computation_and_the_blockers_and_writes_nothing() {
    let home = init_home();
    let runs = home.path().join("process/runs");
    let run_count = |runs: &std::path::Path| fs::read_dir(runs).map_or(0, |d| d.count());
    let engine = ProcessEngine::open(home.path());

    // Months not sealed yet: the depreciation is still shown, with what blocks.
    let preview = engine
        .preview_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    assert!(preview.dry_run);
    assert!(!preview.would_start);
    assert!(
        preview
            .blockers
            .iter()
            .any(|b| b.starts_with("subperiod-not-sealed:")),
        "{:?}",
        preview.blockers
    );
    assert_eq!(preview.depreciation[0].amount, money("2000.00"));
    assert_eq!(preview.depreciation[0].rate_percent, "25.0");
    assert_eq!(preview.opening_register_year, None);
    assert_eq!(run_count(&runs), 0);

    // A malformed input is an error, as it is for the start.
    let mut bad = base_input(2026);
    bad.assets[0].asset_class = "ei-ole".into();
    assert_eq!(
        engine
            .preview_close_year(&bad, &PolicySet::default())
            .unwrap_err()
            .error_code(),
        "CLOSE_YEAR_BLOCKED"
    );

    // Once the year can be closed the dry run says so, and the start that follows
    // computes the same figures.
    setup_sealed_year(home.path(), 2026);
    let preview = engine
        .preview_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    assert_eq!(preview.adjustment_period.as_deref(), Some("2027-Q1"));
    assert_eq!(run_count(&runs), 0);
    assert!(Ledger::open(home.path())
        .unwrap()
        .asset_register(2026)
        .unwrap()
        .is_none());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    assert_eq!(started.depreciation, preview.depreciation);
    assert_eq!(started.asset_register, preview.asset_register);
}

#[test]
fn a_run_started_before_the_register_existed_still_seals_one() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = ProcessEngine::open(home.path());
    let run_id = engine
        .start_close_year(&only_asset_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &run_id, "ApproveAdjustments");
    // Such a Run's state has no register (its first gate, answered above, was
    // hashed without one).
    let path = state_path(home.path(), &run_id);
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state.as_object_mut().unwrap().remove("asset_register");
    fs::write(&path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();

    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");
    let done = approve(&engine, &run_id, "ApproveStatements");
    assert_eq!(done.status, RunStatus::Completed);
    let sealed = Ledger::open(home.path())
        .unwrap()
        .asset_register(2026)
        .unwrap()
        .expect("register planned at the seal");
    assert_eq!(sealed.assets[0].book_value_end, money("6000.00"));
}

#[test]
fn a_close_does_not_start_while_the_previous_year_is_open() {
    // 2025 has real activity and closed quarters but is not sealed, so 2026 has
    // neither a frozen opening position nor a register to carry assets from.
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(&ledger, "2025-06-30", "7690", "1910", "100.00", "exp-2025");
    seal_quarters(&ledger, 2025);
    seal_quarters(&ledger, 2026);
    let engine = ProcessEngine::open(home.path());

    let preview = engine
        .preview_close_year(&only_asset_input(2026), &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    assert_eq!(preview.blockers, vec!["previous-year-not-sealed:2025"]);

    let err = engine
        .start_close_year(&only_asset_input(2026), &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    assert!(
        err.to_string().contains("previous-year-not-sealed:2025"),
        "{err}"
    );
}
