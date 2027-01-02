//! S6 `close-year` (RF6) process tests — the point of the slice is *these*: the
//! precondition + must-seal gating, the D7 pre-close reclassification invariant, the
//! long multi-gate resume, the `ApproveStatements` Preview tamper-refusal, the
//! irreversible `SealYear`, version-pin resume, and restart-from-fiscal.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use aggountant_domain::{
    accrual_voucher, depreciation_voucher, AccrualInput, AssetInput, AssetRegister, AssetSource,
    IncomeTaxDifferenceInput, IncomeTaxDifferenceKind, IncomeTaxInput, IncomeTaxLossInput,
    OwnershipChange, PolicySet, StatementIncomeTax,
};
use aggountant_ledger::{FiscalYearState, Ledger, MonthlyReportOptions, SealRequest};
use aggountant_model::{AccountId, Currency, Date, Money, PeriodId, Posting, Side, VoucherDraft};
use aggountant_process::{
    CloseYearInput, CloseYearNext, CloseYearNextFor, CloseYearShow, ComparisonInput,
    ComparisonRowInput, CorrectionInput, EffectStatus, FixedClock, GateContent, ProcessEngine,
    RunStatus, RunView, WARNING_ASSET_NOT_DEPRECIATED, WARNING_ASSET_OUTSIDE_REGISTER,
    WARNING_FIRST_YEAR_PRIOR_ACTIVITY, WARNING_FIRST_YEAR_PRIOR_RESULT, WARNING_NEGATIVE_EQUITY,
    WARNING_VAT_UNFILED,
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

fn init_legacy_a_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    home
}

/// An engine with a clock past every year these tests close.
fn open_engine(home: &std::path::Path) -> ProcessEngine {
    ProcessEngine::open_at(
        home,
        FixedClock::on_date(Date::parse("2030-01-01").unwrap()),
    )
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
fn seal_voucher(ledger: &Ledger, date: &str, debit: &str, credit: &str, amount: &str, nk: &str) {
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
        .unwrap();
}

/// Seed a year with some sealed activity, then seal all four quarters.
fn seal_attributed_draft(
    ledger: &Ledger,
    draft: &VoucherDraft,
    natural_key: &str,
    year: i32,
    run_id: &str,
) -> u64 {
    let sealed = ledger
        .seal(
            draft,
            &SealRequest {
                natural_key: natural_key.to_string(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap();
    ledger
        .attribute_adjustment(sealed.number, year, run_id, "test")
        .unwrap();
    sealed.number
}

fn correction_draft(debit: &str, credit: &str, amount: &str, description: &str) -> VoucherDraft {
    VoucherDraft::new(
        Date::parse("2026-12-31").unwrap(),
        Date::parse("2027-01-01").unwrap(),
        description.into(),
        vec![
            posting(debit, amount, Side::Debit),
            posting(credit, amount, Side::Credit),
        ],
        None,
    )
    .unwrap()
}

fn seal_year_by_other_run(home: &std::path::Path, year: i32, run_id: &str) {
    let ledger = Ledger::open(home).unwrap();
    ledger
        .seal_year(
            year,
            &"a".repeat(64),
            &AssetRegister::default(),
            run_id,
            "test",
        )
        .unwrap();
}

fn setup_sealed_year(home: &std::path::Path, year: i32) {
    let ledger = Ledger::open(home).unwrap();
    // Capital injection + a sale + an expense, spread across quarters.
    seal_voucher(
        &ledger,
        &format!("{year}-01-02"),
        "1150",
        "1910",
        "8000.00",
        "asset-opening",
    );
    seal_voucher(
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
}

fn asset() -> AssetInput {
    AssetInput {
        asset_id: "kone-1".into(),
        asset_class: Some("koneet-ja-kalusto".into()),
        expense_account: Some(acct("6000")),
        accumulated_account: Some(acct("1160")),
        acquisition_cost: money("10000.00"),
        book_value_start: money("8000.00"),
        book_value_end: None,
    }
}

fn base_input(year: i32) -> CloseYearInput {
    CloseYearInput {
        year,
        comparison: Some(ComparisonInput::FirstFiscalYear),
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

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    }
}

fn eff(view: &RunView, key: &str) -> EffectStatus {
    view.effects.iter().find(|e| e.key == key).unwrap().status
}

fn approve(engine: &ProcessEngine, run_id: &str, gate: &str) -> RunView {
    engine.answer_close_year(run_id, gate, "approve").unwrap()
}

#[test]
fn dry_run_and_statement_gate_share_the_maturity_notice() {
    let home = init_home();
    setup_sealed_year(home.path(), 2025);
    let engine = ProcessEngine::open(home.path());
    let input = base_input(2025);
    let policy = PolicySet::default();
    let preview = engine.preview_close_year(&input, &policy).unwrap();
    let notice = preview.maturity_notice.clone().unwrap();
    assert_eq!(notice.code, "STATEMENTS_MATURITY_ASSUMED_CURRENT");
    assert_eq!(notice.accounts[0].account, "2760");
    assert_eq!(notice.accounts[0].amount, "300.00");
    let preview_statements = preview.statements.clone().expect("projected statements");
    assert_eq!(preview_statements.maturity_notice.as_ref(), Some(&notice));
    let run_id = engine.start_close_year(&input, &policy).unwrap().run.run_id;
    for gate in [
        "ApproveAdjustments",
        "ApproveTaseErittelyt",
        "ApproveLiitetiedot",
    ] {
        approve(&engine, &run_id, gate);
    }
    let gate = engine.show_close_year(&run_id).unwrap().open_gate.unwrap();
    let GateContent::Statements(statements) = gate.content else {
        panic!("expected statements at the gate");
    };
    assert_eq!(statements.maturity_notice.as_ref(), Some(&notice));
    assert_eq!(statements.statements_hash(), gate.snapshot_hash);
    assert_eq!(*statements, preview_statements);
}

/// The whole home (books, run journals and state, archive) as path -> bytes.
fn snapshot_tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap())
            .collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                let relative = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .to_string();
                files.insert(relative, fs::read(&path).unwrap());
            }
        }
    }
    let mut files = BTreeMap::new();
    walk(root, root, &mut files);
    files
}

#[test]
fn dry_run_projects_the_statements_with_accruals_and_depreciation() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let mut input = base_input(2026);
    // A tax accrual that depends on the year's result must be visible in the
    // preview, before anything is sealed.
    input.accruals.push(AccrualInput {
        accrual_id: "verot".into(),
        description: "tuloverovaraus".into(),
        debit_account: acct("8900"),
        credit_account: acct("2760"),
        amount: money("1000.00"),
    });
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let statements = preview.statements.as_ref().expect("projected statements");
    let row = |id: &str| {
        statements
            .income
            .iter()
            .find(|row| row.row_id == id)
            .map(|row| row.amount.as_str())
    };
    assert_eq!(row("IS-11"), Some("5700.00"));
    assert_eq!(row("IS-13"), Some("1000.00"));
    assert_eq!(row("IS-15"), Some("4700.00"));
    assert_eq!(statements.result, "4700.00");
    assert_eq!(statements.assets_total, "11000.00");
    assert!(statements.balanced);

    let run_id = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    for gate in [
        "ApproveAdjustments",
        "ApproveTaseErittelyt",
        "ApproveLiitetiedot",
    ] {
        approve(&engine, &run_id, gate);
    }
    let gate = engine.show_close_year(&run_id).unwrap().open_gate.unwrap();
    let GateContent::Statements(gate_statements) = gate.content else {
        panic!("expected statements at the gate");
    };
    assert_eq!(*gate_statements, *statements);
}

#[test]
fn a_dry_run_leaves_books_run_state_and_archive_unchanged() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    assert!(home.path().join("archive/2026/tilinpaatos.json").is_file());

    let before = snapshot_tree(home.path());
    let input = CloseYearInput {
        year: 2027,
        comparison: None,
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    assert!(
        preview
            .blockers
            .iter()
            .any(|blocker| blocker.starts_with("subperiod-not-sealed:")),
        "{:?}",
        preview.blockers
    );
    assert!(preview.statements.is_some(), "statements with blockers");
    assert_eq!(snapshot_tree(home.path()), before);

    // Also a blocked preview of a year whose previous year is still open.
    let open_year = CloseYearInput {
        year: 2028,
        comparison: None,
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let preview = engine
        .preview_close_year(&open_year, &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    assert!(preview.statements.is_none());
    assert_eq!(snapshot_tree(home.path()), before);
}

#[test]
fn a_dry_run_refuses_an_unclassifiable_statement_figure_by_name() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let mut input = base_input(2026);
    input.accruals = vec![AccrualInput {
        accrual_id: "unknown-nature".into(),
        description: "Unclassified exceptional expense".into(),
        debit_account: acct("8650"),
        credit_account: acct("2760"),
        amount: money("10.00"),
    }];
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    assert!(preview.statements.is_none());
    let blocker = preview
        .blockers
        .iter()
        .find(|blocker| blocker.starts_with("statements-refused:"))
        .unwrap();
    assert!(blocker.contains("8650"), "{blocker}");
    // The real run refuses the same figure at the first approval.
    let run_id = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let error = engine
        .answer_close_year(&run_id, "ApproveAdjustments", "approve")
        .unwrap_err();
    assert_eq!(error.error_code(), "STATEMENTS");
    assert!(error.to_string().contains("8650"), "{error}");
}

#[test]
fn preview_after_a_rejected_run_does_not_count_sealed_adjustments_twice() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let policy = PolicySet::default();
    let a = engine
        .start_close_year(&base_input(2026), &policy)
        .unwrap()
        .run
        .run_id;
    for gate in [
        "ApproveAdjustments",
        "ApproveTaseErittelyt",
        "ApproveLiitetiedot",
    ] {
        approve(&engine, &a, gate);
    }
    let shown = engine.show_close_year(&a).unwrap().open_gate.unwrap();
    let GateContent::Statements(statements) = shown.content else {
        panic!("expected statements at the gate");
    };
    engine
        .answer_close_year(&a, "ApproveStatements", "reject")
        .unwrap();

    let preview = engine
        .preview_close_year(&base_input(2026), &policy)
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    assert_eq!(preview.statements.as_ref(), Some(&*statements));
    assert_eq!(preview.statements.as_ref().unwrap().result, "5700.00");

    // A new run with the same input lands on the same statements.
    let b = engine
        .start_close_year(&base_input(2026), &policy)
        .unwrap()
        .run
        .run_id;
    for gate in [
        "ApproveAdjustments",
        "ApproveTaseErittelyt",
        "ApproveLiitetiedot",
    ] {
        approve(&engine, &b, gate);
    }
    let shown = engine.show_close_year(&b).unwrap().open_gate.unwrap();
    let GateContent::Statements(again) = shown.content else {
        panic!("expected statements at the gate");
    };
    assert_eq!(*again, *statements);
}

#[test]
fn a_statement_refusal_leaves_the_adjustments_gate_open_and_seals_nothing() {
    let home = init_home();
    setup_sealed_year(home.path(), 2025);
    let ledger = Ledger::open(home.path()).unwrap();
    let head_before = ledger.verify().unwrap().head_hash;
    let engine = ProcessEngine::open(home.path());
    let input = CloseYearInput {
        year: 2025,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![asset()],
        accruals: vec![AccrualInput {
            accrual_id: "unknown-nature".into(),
            description: "Unclassified exceptional expense".into(),
            debit_account: acct("8650"),
            credit_account: acct("2760"),
            amount: money("10.00"),
        }],
        removed_assets: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let run = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let run_id = &run.run.run_id;
    let error = engine
        .answer_close_year(run_id, "ApproveAdjustments", "approve")
        .unwrap_err();
    assert_eq!(error.error_code(), "STATEMENTS");
    assert!(error.to_string().contains("8650"));
    assert_eq!(ledger.verify().unwrap().head_hash, head_before);
    assert_eq!(
        engine
            .answer_close_year(run_id, "ApproveAdjustments", "reject")
            .unwrap()
            .status,
        RunStatus::Rejected
    );
}

#[test]
fn happy_path_seals_the_year_and_verifies() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());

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
    let engine = open_engine(home.path());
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
    let engine = open_engine(home.path());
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
    let engine = open_engine(home.path());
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
    assert_eq!(row("IS-7a"), "2150.00");
    assert_eq!(row("IS-8"), "2150.00");
}

#[test]
fn crash_across_gate_three_resumes_to_gate_three() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    // Parked at gate 3 (ApproveLiitetiedot). Simulate a process restart.
    drop(engine);
    let engine2 = open_engine(home.path());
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
    let engine = open_engine(home.path());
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
fn a_sealed_year_refuses_a_second_close_year() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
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
    let engine = open_engine(home.path());
    let started = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    // A fresh engine of the same build resumes cleanly (no migrate needed).
    let engine2 = open_engine(home.path());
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
    let engine = open_engine(home.path());

    // Drive the first Run partway (through sealing the adjustments), then decline it.
    let first = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    approve(&engine, &first.run.run_id, "ApproveAdjustments");
    engine
        .answer_close_year(&first.run.run_id, "ApproveTaseErittelyt", "reject")
        .unwrap();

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
    let engine = open_engine(home.path());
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
    let engine = open_engine(home.path());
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
    seal_voucher(
        &ledger,
        "2026-01-02",
        "1150",
        "1910",
        "8000.00",
        "asset-opening",
    );
    for month in 1..=12 {
        let period = PeriodId::new_month(2026, month).unwrap();
        let authority = ledger
            .begin_close(&period, &format!("month-{month:02}"), "test")
            .unwrap();
        ledger.seal_period(&period, &authority, "test").unwrap();
    }
    let engine = open_engine(home.path());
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
    seal_voucher(
        &ledger,
        "2026-01-02",
        "1150",
        "1910",
        "8000.00",
        "asset-opening",
    );
    for month in 1..=12 {
        let period = PeriodId::new_month(2026, month).unwrap();
        let authority = ledger.begin_close(&period, "monthly", "test").unwrap();
        ledger.seal_period(&period, &authority, "test").unwrap();
    }
    let q1_2027 = PeriodId::parse("2027-Q1").unwrap();
    let authority = ledger.begin_close(&q1_2027, "q1-2027", "test").unwrap();
    ledger.seal_period(&q1_2027, &authority, "test").unwrap();

    let engine = open_engine(home.path());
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
    seal_voucher(
        &ledger,
        "2026-07-02",
        "1150",
        "1910",
        "8000.00",
        "asset-opening",
    );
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
    let engine = open_engine(home.path());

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
    seal_voucher(
        &ledger,
        "2026-08-01",
        "1150",
        "1910",
        "1000.00",
        "asset-opening",
    );
    for period in ledger.year_close_periods(2026).unwrap() {
        let auth = ledger
            .begin_close(&period, &format!("cp-{period}"), "test")
            .unwrap();
        ledger.seal_period(&period, &auth, "test").unwrap();
    }
    let engine = open_engine(home.path());
    let err = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    assert!(err.to_string().contains("DEPRECIATION"), "{err}");
    assert!(err.to_string().contains("6 months"), "{err}");

    // The way out the refusal names: the year's depreciation, calculated by hand,
    // given as a correction, and the asset at the value that leaves. It is
    // attributed to the short year like any adjustment.
    let input = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![AssetInput {
            acquisition_cost: money("1000.00"),
            ..hand_kept("1000.00", "0.00")
        }],
        accruals: vec![],
        removed_assets: vec![],
        corrections: vec![CorrectionInput {
            correction_id: "poisto-kone-1".into(),
            description: "lyhyen tilikauden poisto".into(),
            debit_account: acct("6000"),
            credit_account: acct("1160"),
            amount: money("1000.00"),
        }],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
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
    seal_voucher(
        &ledger,
        "2026-03-10",
        "1150",
        "1910",
        "2000.00",
        "asset-opening",
    );
    seal_months(&ledger, 2026);

    let engine = open_engine(home.path());
    let input = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![AssetInput {
            acquisition_cost: money("2000.00"),
            book_value_start: money("2000.00"),
            book_value_end: None,
            ..asset()
        }],
        accruals: vec![],
        removed_assets: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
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
    let engine = open_engine(home.path());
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
    let engine = open_engine(home.path());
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
    // Meanwhile another close-year entry for the same year is sealed and attributed,
    // so the year's figures no longer match A's approved statements. Resuming A must
    // not seal them.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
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

    let draft = correction_draft("7690", "1910", "100.00", "myöhäinen oikaisu");
    seal_attributed_draft(
        &ledger,
        &draft,
        "closeyear:2026:corr:myohainen",
        2026,
        "other-run",
    );
    let err = engine.resume_close_year(&a).unwrap_err();
    assert_eq!(err.error_code(), "JOURNAL_CORRUPT", "{err}");
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Open
    );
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
            if let Some(income_tax) = &a.income_tax {
                h.update(serde_json::to_vec(income_tax).unwrap());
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
        let engine = open_engine(home.path());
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
        let engine = open_engine(home.path());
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

    let engine = open_engine(home.path());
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
    let engine = open_engine(home.path());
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
    let engine = open_engine(home.path());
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
    let engine = open_engine(home.path());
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

    // A changed run policy conflicts with the statements' already persisted
    // provenance. Refuse rather than rebuilding the breakdown under it.
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["policy_set"] = serde_json::json!("other-policy");
    fs::write(&path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();
    let err = engine.show_close_year(&run_id).unwrap_err();
    assert_eq!(err.error_code(), "JOURNAL_CORRUPT");
}

#[test]
fn approved_breakdowns_made_stale_by_another_run_are_not_sealed() {
    // Run A has approved its tase-erittelyt. Another close-year entry for the same
    // year between two cash accounts on the same balance-sheet row leaves A's
    // statements unchanged but its approved breakdown no longer matches the books.
    // A must not seal the year with that breakdown.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");
    approve(&engine, &a, "ApproveTaseErittelyt");
    approve(&engine, &a, "ApproveLiitetiedot");

    let draft = correction_draft("1920", "1910", "100.00", "siirto pankkitilien välillä");
    let ledger = Ledger::open(home.path()).unwrap();
    seal_attributed_draft(
        &ledger,
        &draft,
        "closeyear:2026:corr:siirto",
        2026,
        "other-run",
    );
    let err = engine
        .answer_close_year(&a, "ApproveStatements", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "JOURNAL_CORRUPT", "{err}");
    assert!(err.to_string().contains("ApproveTaseErittelyt"), "{err}");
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
    let engine = open_engine(home.path());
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
    // Run A approves its breakdowns and stops. Another run seals the year, and its
    // archive is in place. Resuming A must not claim the seal or overwrite that
    // archive with A's stale breakdowns.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");
    approve(&engine, &a, "ApproveTaseErittelyt");
    approve(&engine, &a, "ApproveLiitetiedot");

    seal_year_by_other_run(home.path(), 2026, "other-run");
    let archive_path = home.path().join("archive/2026/tilinpaatos.json");
    fs::create_dir_all(archive_path.parent().unwrap()).unwrap();
    let sealed_by_other = b"other run archive".to_vec();
    fs::write(&archive_path, &sealed_by_other).unwrap();

    engine.resume_close_year(&a).unwrap();
    assert_eq!(fs::read(&archive_path).unwrap(), sealed_by_other);
    // A can only be ended, and says so.
    let n = engine.close_year_next(&a, CloseYearNextFor::Show).unwrap();
    assert!(
        n.message.contains("Another close-year run sealed"),
        "{}",
        n.message
    );
    let rejected = engine
        .answer_close_year(&a, "ApproveStatements", "reject")
        .unwrap();
    assert_eq!(rejected.status, RunStatus::Rejected);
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
    // Run A stops at ApproveAdjustments; another run then seals the year. Approving
    // A must not seal its adjustments into the next year, where they could no longer
    // be attributed to the sealed year.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    seal_year_by_other_run(home.path(), 2026, "other-run");

    let ledger = Ledger::open(home.path()).unwrap();
    let before = books_of(&ledger, 2027);
    let err = engine
        .answer_close_year(&a, "ApproveAdjustments", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    assert!(err.to_string().contains("already sealed"), "{err}");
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
    let engine = open_engine(home.path());
    let mut a_input = base_input(2026);
    a_input.corrections = vec![CorrectionInput {
        correction_id: "myöhässä".into(),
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
    seal_year_by_other_run(home.path(), 2026, "other-run");

    let ledger = Ledger::open(home.path()).unwrap();
    let before = books_of(&ledger, 2027);
    let err = engine
        .seal_close_year_correction(&a, "myöhässä")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    assert_eq!(books_of(&ledger, 2027), before);
    let view = engine.show_close_year(&a).unwrap().run;
    assert_eq!(eff(&view, "correction:myöhässä"), EffectStatus::Planned);
}

#[test]
fn a_rejected_run_does_not_seal_its_correction() {
    // Run A's ApproveAdjustments is rejected, so the Run is declined. Its 100.00
    // correction must not reach 2026, where a later run would seal it into the
    // result without any of its gates naming the entry.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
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
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![asset()],
        accruals: vec![],
        removed_assets: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    }
}

#[test]
fn a_run_without_depreciation_another_run_booked_is_refused_at_start() {
    // Run A (kone-1) approves ApproveAdjustments, so its 2,000.00 depreciation is
    // sealed and attributed to 2026, and is then declined. A run without kone-1
    // would seal statements carrying that depreciation with empty notes.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let a = engine
        .start_close_year(&only_asset_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");
    engine
        .answer_close_year(&a, "ApproveTaseErittelyt", "reject")
        .unwrap();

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
        .find(|r| r["row_id"] == "IS-7a")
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
    // Run B starts with base_input; then another close-year entry for 2026 that B's
    // plan does not have is sealed and attributed. B's approval must not go on to
    // compute statements whose notes miss it, and the gate stays open.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let b = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let ledger = Ledger::open(home.path()).unwrap();
    let draft = correction_draft("7690", "1910", "100.00", "myöhäinen oikaisu");
    seal_attributed_draft(
        &ledger,
        &draft,
        "closeyear:2026:corr:myohainen",
        2026,
        "other-run",
    );

    let err = engine
        .answer_close_year(&b, "ApproveAdjustments", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    assert!(
        err.to_string().contains("closeyear:2026:corr:myohainen"),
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
    // the statements are computed. Meanwhile another close-year correction A's plan
    // does not have is sealed and attributed. Resuming A must reach a gate that can
    // be rejected, and A must not seal statements whose approvals never named the
    // correction.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    // Drop A's journal events after the recorded answer: the crash point.
    approve(&engine, &a, "ApproveAdjustments");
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
    let ledger = Ledger::open(home.path()).unwrap();
    let draft = correction_draft("7690", "1910", "100.00", "myöhäinen oikaisu");
    seal_attributed_draft(
        &ledger,
        &draft,
        "closeyear:2026:corr:myohainen",
        2026,
        "other-run",
    );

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
    let engine = open_engine(home.path());
    let a = engine
        .start_close_year(&only_asset_input(2026), &PolicySet::default())
        .unwrap();
    let ledger = Ledger::open(home.path()).unwrap();
    let number = seal_depreciation_without_attribution(&ledger, &a.depreciation[0]);
    engine
        .answer_close_year(&a.run.run_id, "ApproveAdjustments", "reject")
        .unwrap();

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
    // Run B has its statements computed, then another close-year entry for 2026 is
    // sealed without attribution. Its statements are unchanged by a 2027 voucher, so
    // only the unattributed close-year voucher can stop B from sealing 2026 without
    // it; B's last gate stays open so it can be declined.
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let b = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &b, "ApproveAdjustments");
    approve(&engine, &b, "ApproveTaseErittelyt");
    approve(&engine, &b, "ApproveLiitetiedot");
    let ledger = Ledger::open(home.path()).unwrap();
    let late = AccrualInput {
        accrual_id: "myohainen".into(),
        description: "myöhäinen jaksotus".into(),
        debit_account: acct("7010"),
        credit_account: acct("2760"),
        amount: money("100.00"),
    };
    let draft = accrual_voucher(
        &late,
        Date::parse("2026-12-31").unwrap(),
        Date::parse("2027-01-01").unwrap(),
    )
    .unwrap();
    ledger
        .seal(
            &draft,
            &SealRequest {
                natural_key: "closeyear:2026:acc:myohainen".into(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap();

    let err = engine
        .answer_close_year(&b, "ApproveStatements", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    assert!(
        err.to_string().contains("closeyear:2026:acc:myohainen"),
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
    let engine = open_engine(home.path());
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
    let engine = open_engine(home.path());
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
    let engine = open_engine(home.path());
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
    let engine = open_engine(home.path());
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
    let engine = open_engine(home.path());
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
    let engine = open_engine(home);
    let started = engine
        .start_close_year(&only_asset_input(2026), &PolicySet::default())
        .unwrap();
    assert_eq!(started.opening_register_year, None);
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    engine
}

fn no_assets_input(year: i32) -> CloseYearInput {
    CloseYearInput {
        year,
        comparison: None,
        assets: vec![],
        accruals: vec![],
        removed_assets: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    }
}

#[test]
fn the_next_close_opens_each_asset_at_the_sealed_closing_book_value() {
    let home = init_home();
    let engine = close_2026_with_the_machine(home.path());
    let ledger = Ledger::open(home.path()).unwrap();
    seal_quarters(&ledger, 2027);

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
    seal_quarters(&Ledger::open(home.path()).unwrap(), 2027);

    // Restating the carried asset exactly is accepted and changes nothing.
    let mut input = no_assets_input(2027);
    input.assets = vec![AssetInput {
        book_value_start: money("6000.00"),
        book_value_end: None,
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
    seal_voucher(
        &ledger,
        "2027-03-01",
        "1910",
        "1150",
        "6000.00",
        "asset-disposal",
    );
    seal_quarters(&ledger, 2027);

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
        book_value_end: None,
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
    let engine = open_engine(home.path());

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
    bad.assets[0].asset_class = Some("ei-ole".into());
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
    let engine = open_engine(home.path());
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
    let engine = open_engine(home.path());
    // Do not declare a first fiscal year here: the ledger has real 2025 activity.
    let mut input = only_asset_input(2026);
    input.comparison = None;

    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    assert_eq!(preview.blockers, vec!["previous-year-not-sealed:2025"]);

    let err = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    assert!(
        err.to_string().contains("previous-year-not-sealed:2025"),
        "{err}"
    );
}

// --- year-end blocking checks ----------------------------------------------

#[test]
fn a_year_cannot_close_before_its_last_day_has_passed() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let last_day = ProcessEngine::open_at(
        home.path(),
        FixedClock::on_date(Date::parse("2026-12-31").unwrap()),
    );
    let err = last_day
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    assert!(err.to_string().contains("2027-01-01"), "{err}");
    let preview = last_day
        .preview_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    assert!(
        preview
            .blockers
            .iter()
            .any(|b| b.contains("year-not-ended") && b.contains("2027-01-01")),
        "{:?}",
        preview.blockers
    );

    let next_day = ProcessEngine::open_at(
        home.path(),
        FixedClock::on_date(Date::parse("2027-01-01").unwrap()),
    );
    assert!(next_day
        .start_close_year(&base_input(2026), &PolicySet::default())
        .is_ok());
}

#[test]
fn a_non_calendar_year_cannot_close_before_its_last_day_has_passed() {
    let home = init_home();
    setup_sealed_july_year(home.path());
    let last_day = ProcessEngine::open_at(
        home.path(),
        FixedClock::on_date(Date::parse("2027-06-30").unwrap()),
    );
    let err = last_day
        .start_close_year(&base_input(2027), &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    assert!(err.to_string().contains("2027-07-01"), "{err}");
    let next_day = ProcessEngine::open_at(
        home.path(),
        FixedClock::on_date(Date::parse("2027-07-01").unwrap()),
    );
    assert!(next_day
        .start_close_year(&base_input(2027), &PolicySet::default())
        .is_ok());
}

fn machine(asset_id: &str, acquisition_cost: &str, book_value_start: &str) -> AssetInput {
    AssetInput {
        asset_id: asset_id.into(),
        asset_class: Some("koneet-ja-kalusto".into()),
        expense_account: Some(acct("6000")),
        accumulated_account: Some(acct("1160")),
        acquisition_cost: money(acquisition_cost),
        book_value_start: money(book_value_start),
        book_value_end: None,
    }
}

#[test]
fn a_disposal_not_named_as_removed_is_refused_before_anything_is_sealed() {
    // The issue example: machines C 4 000.00 and D 2 000.00 bought in 2025 and
    // carried into 2026; D is sold on 30 June 2026, but the 2026 input does not
    // name it as removed. The register still carries D and says 3 375.00 while the
    // books have 1 875.00 after the planned depreciation.
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(&ledger, "2025-01-10", "1150", "2000", "6000.00", "machines");
    seal_quarters(&ledger, 2025);
    let engine_2025 = ProcessEngine::open_at(
        home.path(),
        FixedClock::on_date(Date::parse("2026-01-02").unwrap()),
    );
    let input_2025 = CloseYearInput {
        year: 2025,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![
            machine("C", "4000.00", "4000.00"),
            machine("D", "2000.00", "2000.00"),
        ],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let started_2025 = engine_2025
        .start_close_year(&input_2025, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine_2025, &started_2025.run.run_id).status,
        RunStatus::Completed
    );

    seal_voucher(&ledger, "2026-06-30", "1910", "1150", "1500.00", "sale-D");
    seal_quarters(&ledger, 2026);
    let engine_2026 = ProcessEngine::open_at(
        home.path(),
        FixedClock::on_date(Date::parse("2027-01-02").unwrap()),
    );
    let carried = CloseYearInput {
        year: 2026,
        comparison: None,
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let runs_path = home.path().join("process/runs");
    let runs_before = fs::read_dir(&runs_path).unwrap().count();
    let err = engine_2026
        .start_close_year(&carried, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    let message = err.to_string();
    for needle in [
        "asset-register-mismatch",
        "1150",
        "1160",
        "1875.00",
        "3375.00",
        "-1500.00",
        "removed_assets",
        "check",
    ] {
        assert!(message.contains(needle), "missing {needle}: {message}");
    }
    assert_eq!(
        fs::read_dir(&runs_path).unwrap().count(),
        runs_before,
        "a refused start creates no run"
    );
    assert!(!ledger
        .adjustment_attributions_for_year(2026)
        .unwrap()
        .iter()
        .any(|a| a.owning_run_id != started_2025.run.run_id));

    // Naming D as removed makes the register and the books agree; the year seals.
    let mut removed = carried;
    removed.removed_assets = vec!["D".into()];
    let started = engine_2026
        .start_close_year(&removed, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine_2026, &started.run.run_id).status,
        RunStatus::Completed
    );
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Sealed
    );
    assert_eq!(
        ledger.asset_register(2026).unwrap().unwrap().assets[0].book_value_end,
        money("2250.00")
    );
}

#[test]
fn fixed_asset_balances_without_a_register_are_refused_with_guidance() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(
        &ledger,
        "2026-03-01",
        "1150",
        "1910",
        "1000.00",
        "machine-in-books",
    );
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());
    let input = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    let blocker = preview
        .blockers
        .iter()
        .find(|b| b.contains("asset-register-mismatch"))
        .unwrap();
    assert!(blocker.contains("1150"), "{blocker}");
    assert!(blocker.contains("no asset register"), "{blocker}");
    assert!(blocker.contains("`assets`"), "{blocker}");
    let err = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    assert!(err.to_string().contains("no asset register"), "{err}");
}

#[test]
fn negative_equity_and_unfiled_vat_periods_are_warnings_not_blockers() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(&ledger, "2026-01-05", "1910", "2000", "100.00", "capital");
    seal_voucher(&ledger, "2026-06-30", "7690", "1910", "1000.00", "expense");
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());
    let input = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let codes: Vec<&str> = preview.warnings.iter().map(|w| w.code.as_str()).collect();
    assert!(codes.contains(&WARNING_NEGATIVE_EQUITY), "{codes:?}");
    assert!(codes.contains(&WARNING_VAT_UNFILED), "{codes:?}");
    let vat = preview
        .warnings
        .iter()
        .find(|w| w.code == WARNING_VAT_UNFILED)
        .unwrap();
    assert!(vat.message.contains("2026-Q1"), "{}", vat.message);

    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(started.warnings, preview.warnings);
    let shown = engine.show_close_year(&started.run.run_id).unwrap();
    assert_eq!(shown.open_gate.unwrap().warnings, preview.warnings);
    // The warnings do not stop the close.
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
}

// --- rerun after a rejected year close -------------------------------------

fn close_quarter(ledger: &Ledger, period: &str) {
    let period = PeriodId::parse(period).unwrap();
    let auth = ledger
        .begin_close(&period, &format!("close-{period}"), "test")
        .unwrap();
    ledger.seal_period(&period, &auth, "test").unwrap();
}

#[test]
fn a_new_run_reuses_the_posting_date_of_adjustments_sealed_by_a_rejected_run() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");
    assert_eq!(
        engine
            .answer_close_year(&a, "ApproveTaseErittelyt", "reject")
            .unwrap()
            .status,
        RunStatus::Rejected
    );

    // The first month of the next year is closed between the runs (for its VAT).
    let ledger = Ledger::open(home.path()).unwrap();
    close_quarter(&ledger, "2027-Q1");
    let before = ledger.adjustment_attributions_for_year(2026).unwrap().len();
    assert_eq!(before, 2);

    let b = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(state_path(home.path(), &b)).unwrap()).unwrap();
    assert_eq!(state["next_open_period"], "2027-Q2");
    assert_eq!(state["posting_date"], "2027-04-01");
    assert_eq!(approve_all(&engine, &b).status, RunStatus::Completed);
    assert_eq!(
        ledger.adjustment_attributions_for_year(2026).unwrap().len(),
        before,
        "the earlier vouchers are reused, not duplicated"
    );
    assert_eq!(
        ledger
            .period_vouchers(&PeriodId::parse("2027-Q1").unwrap())
            .unwrap()
            .len(),
        2
    );
    assert!(ledger
        .period_vouchers(&PeriodId::parse("2027-Q2").unwrap())
        .unwrap()
        .is_empty());
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Sealed
    );
}

#[test]
fn a_rerun_can_add_an_adjustment_alongside_the_sealed_ones() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");
    engine
        .answer_close_year(&a, "ApproveTaseErittelyt", "reject")
        .unwrap();

    let ledger = Ledger::open(home.path()).unwrap();
    close_quarter(&ledger, "2027-Q1");
    let mut input = base_input(2026);
    input.accruals.push(AccrualInput {
        accrual_id: "bonus".into(),
        description: "lisäjaksotus".into(),
        debit_account: acct("7010"),
        credit_account: acct("2760"),
        amount: money("50.00"),
    });
    let b = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    assert_eq!(approve_all(&engine, &b).status, RunStatus::Completed);
    assert_eq!(
        ledger.adjustment_attributions_for_year(2026).unwrap().len(),
        3
    );
    assert_eq!(
        ledger
            .period_vouchers(&PeriodId::parse("2027-Q1").unwrap())
            .unwrap()
            .len(),
        2
    );
    let q2 = ledger
        .period_vouchers(&PeriodId::parse("2027-Q2").unwrap())
        .unwrap();
    assert_eq!(q2.len(), 1);
    assert!(q2[0]
        .postings()
        .iter()
        .any(|p| p.amount.amount_str() == "50.00"));
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Sealed
    );
}

#[test]
fn a_changed_amount_on_an_already_sealed_adjustment_is_refused_before_a_gate_opens() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");
    engine
        .answer_close_year(&a, "ApproveTaseErittelyt", "reject")
        .unwrap();
    let ledger = Ledger::open(home.path()).unwrap();
    let accrual_voucher_number = ledger
        .adjustment_attributions_for_year(2026)
        .unwrap()
        .into_iter()
        .map(|a| ledger.voucher(a.voucher_number).unwrap())
        .find(|v| v.provenance.natural_key == "closeyear:2026:acc:sahko")
        .unwrap()
        .number;

    let mut changed = base_input(2026);
    changed.accruals[0].amount = money("350.00");
    let runs_before = fs::read_dir(home.path().join("process/runs"))
        .unwrap()
        .count();
    let err = engine
        .start_close_year(&changed, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_ADJUSTMENT_CHANGED", "{err}");
    let message = err.to_string();
    assert!(
        message.contains(&format!("voucher {accrual_voucher_number}")),
        "{message}"
    );
    assert!(message.contains("add a new"), "{message}");
    assert_eq!(
        fs::read_dir(home.path().join("process/runs"))
            .unwrap()
            .count(),
        runs_before,
        "the changed input leaves no new run"
    );
    let preview = engine
        .preview_close_year(&changed, &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    assert!(
        preview
            .blockers
            .iter()
            .any(|b| b.contains("sealed-adjustment-changed")),
        "{:?}",
        preview.blockers
    );

    // The original input still seals the year afterwards.
    let b = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    assert_eq!(approve_all(&engine, &b).status, RunStatus::Completed);
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Sealed
    );
}

#[test]
fn a_changed_amount_while_the_gate_is_open_leaves_it_answerable() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");
    engine
        .answer_close_year(&a, "ApproveTaseErittelyt", "reject")
        .unwrap();
    let b = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    // Change the plan in the persisted state behind the open gate.
    let path = state_path(home.path(), &b);
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["input"]["accruals"][0]["amount"]["amount"] = serde_json::json!("350.00");
    fs::write(&path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();
    let err = engine
        .answer_close_year(&b, "ApproveAdjustments", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_ADJUSTMENT_CHANGED");
    let view = engine.show(&b).unwrap();
    assert!(
        view.gates
            .iter()
            .any(|g| g.gate_id == "ApproveAdjustments" && g.answered.is_none()),
        "the gate is still open: {view:?}"
    );
    let rejected = engine
        .answer_close_year(&b, "ApproveAdjustments", "reject")
        .unwrap();
    assert_eq!(rejected.status, RunStatus::Rejected);
}

#[test]
fn one_open_year_close_per_fiscal_year() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let a = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let err = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_ALREADY_OPEN", "{err}");
    let message = err.to_string();
    assert!(message.contains(&a), "{message}");
    assert!(message.contains("resume"), "{message}");
    assert!(message.contains("reject"), "{message}");
    let preview = engine
        .preview_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    assert!(
        preview
            .blockers
            .iter()
            .any(|b| b.contains("open-run:") && b.contains(&a)),
        "{:?}",
        preview.blockers
    );

    let rejected = engine
        .answer_close_year(&a, "ApproveAdjustments", "reject")
        .unwrap();
    assert_eq!(rejected.status, RunStatus::Rejected);
    let b = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    assert_eq!(approve_all(&engine, &b).status, RunStatus::Completed);
}

#[test]
fn a_crash_between_gate_answer_and_sealing_can_still_be_resumed() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let run_id = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &run_id, "ApproveAdjustments");
    // Drop the journal events after the recorded answer: the crash point.
    let events = home
        .path()
        .join("process/runs")
        .join(&run_id)
        .join("events");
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

    let resumed = engine.resume_close_year(&run_id).unwrap();
    assert_eq!(resumed.status, RunStatus::AwaitingGate);
    let open_gate = resumed.gates.iter().find(|g| g.answered.is_none()).unwrap();
    assert_eq!(open_gate.gate_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");
    assert_eq!(
        approve(&engine, &run_id, "ApproveStatements").status,
        RunStatus::Completed
    );
    assert_eq!(
        Ledger::open(home.path())
            .unwrap()
            .fiscal_year_view(2026)
            .unwrap()
            .state,
        FiscalYearState::Sealed
    );
}

#[test]
fn non_depreciable_fixed_assets_do_not_block_the_year_close() {
    // Land in 1100 is a fixed asset the depreciation register cannot represent;
    // it must not make the register check refuse a valid year close.
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(&ledger, "2026-01-10", "1100", "2000", "10000.00", "land");
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());
    let input = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let warning = preview
        .warnings
        .iter()
        .find(|w| w.code == WARNING_ASSET_OUTSIDE_REGISTER)
        .unwrap_or_else(|| panic!("no outside-register warning: {:?}", preview.warnings));
    assert!(warning.message.contains("1100"), "{}", warning.message);
    assert!(warning.message.contains("10000.00"), "{}", warning.message);
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(started.asset_register.assets.is_empty());
    assert_eq!(started.warnings, preview.warnings);
    let shown = engine.show_close_year(&started.run.run_id).unwrap();
    assert_eq!(shown.open_gate.unwrap().warnings, preview.warnings);
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Sealed
    );
}

#[test]
fn a_period_closed_while_the_adjustments_gate_waits_moves_unsealed_adjustments_to_the_next_open_period(
) {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let run_id = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    // Close the first period of the next year while ApproveAdjustments is open.
    let ledger = Ledger::open(home.path()).unwrap();
    close_quarter(&ledger, "2027-Q1");
    // The approval must not be consumed without being able to seal: the new
    // adjustments move to the next open period.
    approve(&engine, &run_id, "ApproveAdjustments");
    let dep = ledger
        .period_vouchers(&PeriodId::parse("2027-Q2").unwrap())
        .unwrap()
        .into_iter()
        .find(|v| v.postings().iter().any(|p| p.account.as_str() == "6000"))
        .expect("the unsealed depreciation moved to 2027-Q2");
    assert_eq!(dep.posting_date().to_string(), "2027-04-01");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");
    assert_eq!(
        approve(&engine, &run_id, "ApproveStatements").status,
        RunStatus::Completed
    );
}

#[test]
fn an_already_sealed_straight_line_last_year_without_remainder_is_replayed() {
    // An older build sealed the last plan year at the floored 100.00 for a
    // 1 000.04 cost at 10 %; the current calculation takes the 100.04 remainder.
    // The unchanged rerun must keep the sealed 100.00 and plan from it.
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(&ledger, "2026-01-10", "1150", "1910", "100.04", "machine");
    seal_quarters(&ledger, 2026);
    let draft = VoucherDraft::new(
        Date::parse("2026-12-31").unwrap(),
        Date::parse("2027-01-01").unwrap(),
        "Poisto kone-1 (aineettomat-oikeudet)".into(),
        vec![
            posting("6000", "100.00", Side::Debit),
            posting("1160", "100.00", Side::Credit),
        ],
        None,
    )
    .unwrap();
    seal_attributed_draft(
        &ledger,
        &draft,
        "closeyear:2026:dep:kone-1",
        2026,
        "old-run",
    );
    let engine = open_engine(home.path());
    let input = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![AssetInput {
            asset_id: "kone-1".into(),
            asset_class: Some("aineettomat-oikeudet".into()),
            expense_account: Some(acct("6000")),
            accumulated_account: Some(acct("1160")),
            acquisition_cost: money("1000.04"),
            book_value_start: money("100.04"),
            book_value_end: None,
        }],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    assert_eq!(preview.depreciation[0].amount, money("100.00"));
    assert_eq!(
        preview.asset_register.assets[0].book_value_end,
        money("0.04")
    );
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(started.depreciation[0].amount, money("100.00"));
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Sealed
    );
}

#[test]
fn a_legacy_zero_depreciation_can_be_replayed_with_a_stated_closing_value() {
    // 25 % of 0.02 is 0.005: the old half-up rule sealed 0.01, truncation yields
    // no line. Stating the closing value must keep the voucher in the plan and
    // preserve the stated value (and also allows reversing it to 0.02).
    for (book_value_end, reverse) in [("0.01", false), ("0.02", true)] {
        let home = init_home();
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-10", "1150", "1910", "0.02", "machine");
        seal_quarters(&ledger, 2026);
        let draft = VoucherDraft::new(
            Date::parse("2026-12-31").unwrap(),
            Date::parse("2027-01-01").unwrap(),
            "Poisto kone-1 (koneet-ja-kalusto)".into(),
            vec![
                posting("6000", "0.01", Side::Debit),
                posting("1160", "0.01", Side::Credit),
            ],
            None,
        )
        .unwrap();
        seal_attributed_draft(
            &ledger,
            &draft,
            "closeyear:2026:dep:kone-1",
            2026,
            "old-run",
        );
        let engine = open_engine(home.path());
        let mut input = CloseYearInput {
            year: 2026,
            comparison: Some(ComparisonInput::FirstFiscalYear),
            assets: vec![AssetInput {
                asset_id: "kone-1".into(),
                asset_class: Some("koneet-ja-kalusto".into()),
                expense_account: Some(acct("6000")),
                accumulated_account: Some(acct("1160")),
                acquisition_cost: money("0.02"),
                book_value_start: money("0.02"),
                book_value_end: Some(money(book_value_end)),
            }],
            removed_assets: vec![],
            accruals: vec![],
            corrections: vec![],

            income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
            maturity: None,
        };
        if reverse {
            input.corrections = vec![correction("peru", "1160", "6000", "0.01")];
        }
        let preview = engine
            .preview_close_year(&input, &PolicySet::default())
            .unwrap();
        assert!(preview.would_start, "{:?}", preview.blockers);
        assert_eq!(preview.depreciation[0].amount, money("0.01"));
        assert_eq!(preview.asset_register.assets[0].asset_class, None);
        assert_eq!(
            preview.asset_register.assets[0].book_value_end,
            money(book_value_end)
        );
        let started = engine
            .start_close_year(&input, &PolicySet::default())
            .unwrap();
        assert_eq!(
            seal_corrections_and_approve_all(&engine, &started.run.run_id, &input).status,
            RunStatus::Completed
        );
        assert_eq!(
            ledger.fiscal_year_view(2026).unwrap().state,
            FiscalYearState::Sealed
        );
    }
}

#[test]
fn an_already_sealed_old_rounding_depreciation_is_replayed_unchanged() {
    // A run rejected before the rounding change sealed 703.13 (half up) for an
    // asset whose truncated amount is now 703.12. The new run must keep the sealed
    // voucher and plan the register from its amount, not refuse a changed value.
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(&ledger, "2026-01-10", "1150", "1910", "2812.50", "machine");
    seal_quarters(&ledger, 2026);
    let draft = VoucherDraft::new(
        Date::parse("2026-12-31").unwrap(),
        Date::parse("2027-01-01").unwrap(),
        "Poisto kone-1 (koneet-ja-kalusto)".into(),
        vec![
            posting("6000", "703.13", Side::Debit),
            posting("1160", "703.13", Side::Credit),
        ],
        None,
    )
    .unwrap();
    seal_attributed_draft(
        &ledger,
        &draft,
        "closeyear:2026:dep:kone-1",
        2026,
        "old-run",
    );
    let engine = open_engine(home.path());
    let input = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![machine("kone-1", "10000.00", "2812.50")],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(started.depreciation[0].amount, money("703.13"));
    assert_eq!(
        started.asset_register.assets[0].book_value_end,
        money("2109.37")
    );
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Sealed
    );
}

#[test]
fn an_old_rounding_depreciation_that_now_truncates_to_zero_is_replayed() {
    // 25 % of 0.02 is 0.005: the old half-up rule sealed 0.01, while truncation
    // now yields 0.00 (no depreciation line). The sealed voucher is still replayed.
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(&ledger, "2026-01-10", "1150", "1910", "0.02", "machine");
    seal_quarters(&ledger, 2026);
    let draft = VoucherDraft::new(
        Date::parse("2026-12-31").unwrap(),
        Date::parse("2027-01-01").unwrap(),
        "Poisto kone-1 (koneet-ja-kalusto)".into(),
        vec![
            posting("6000", "0.01", Side::Debit),
            posting("1160", "0.01", Side::Credit),
        ],
        None,
    )
    .unwrap();
    seal_attributed_draft(
        &ledger,
        &draft,
        "closeyear:2026:dep:kone-1",
        2026,
        "old-run",
    );
    let engine = open_engine(home.path());
    let input = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![machine("kone-1", "0.02", "0.02")],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(started.depreciation.len(), 1);
    assert_eq!(started.depreciation[0].amount, money("0.01"));
    assert_eq!(
        started.asset_register.assets[0].book_value_end,
        money("0.01")
    );
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    assert_eq!(
        ledger.fiscal_year_view(2026).unwrap().state,
        FiscalYearState::Sealed
    );
}

// --- assets whose depreciation the user books themselves ---------------------

/// The machine of these tests, bought for 10 000.00, given without a class: the
/// user books its depreciation and states its book value at the end of the year.
fn hand_kept(book_value_start: &str, book_value_end: &str) -> AssetInput {
    AssetInput {
        asset_id: "kone-1".into(),
        asset_class: None,
        expense_account: Some(acct("6000")),
        accumulated_account: Some(acct("1160")),
        acquisition_cost: money("10000.00"),
        book_value_start: money(book_value_start),
        book_value_end: Some(money(book_value_end)),
    }
}

fn correction(id: &str, debit: &str, credit: &str, amount: &str) -> CorrectionInput {
    CorrectionInput {
        correction_id: id.into(),
        description: format!("oikaisu {id}"),
        debit_account: acct(debit),
        credit_account: acct(credit),
        amount: money(amount),
    }
}

/// A home whose only entries are equity paid in and a machine of 10 000.00 on
/// `1150`, both in `year`.
fn home_with_a_machine(ledger: &Ledger, date: &str) {
    seal_voucher(ledger, date, "1910", "2000", "20000.00", "cap");
    seal_voucher(ledger, date, "1150", "1910", "10000.00", "machine");
}

/// The balance of `account` in the statements of `year` (debit positive).
fn year_balance(ledger: &Ledger, year: i32, account: &str) -> rust_decimal::Decimal {
    let data = ledger.fiscal_year_data(year).unwrap();
    data.opening_balance
        .iter()
        .flat_map(|opening| opening.postings())
        .chain(data.vouchers.iter().flat_map(|voucher| voucher.postings()))
        .filter(|posting| posting.account.as_str() == account)
        .map(|posting| posting.signed_amount())
        .sum()
}

/// The dry run and the real start of `input` agree: no blockers, and the same
/// register and depreciation. Returns the started run.
fn start_as_previewed(
    engine: &ProcessEngine,
    input: &CloseYearInput,
) -> aggountant_process::CloseYearStart {
    let preview = engine
        .preview_close_year(input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let started = engine
        .start_close_year(input, &PolicySet::default())
        .unwrap();
    assert_eq!(started.asset_register, preview.asset_register);
    assert_eq!(started.depreciation, preview.depreciation);
    started
}

/// The dry run and the real start refuse `input` with the same register blocker.
fn refused_as_previewed(engine: &ProcessEngine, input: &CloseYearInput) -> String {
    let preview = engine
        .preview_close_year(input, &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    let blocker = preview
        .blockers
        .iter()
        .find(|b| b.starts_with("asset-register-mismatch"))
        .unwrap_or_else(|| panic!("no register blocker in {:?}", preview.blockers))
        .clone();
    let err = engine
        .start_close_year(input, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    assert!(err.to_string().contains(&blocker), "{err}");
    blocker
}

fn seal_corrections_and_approve_all(
    engine: &ProcessEngine,
    run_id: &str,
    input: &CloseYearInput,
) -> RunView {
    for correction in &input.corrections {
        engine
            .seal_close_year_correction(run_id, &correction.correction_id)
            .unwrap();
    }
    approve_all(engine, run_id)
}

#[test]
fn depreciation_booked_by_hand_closes_with_the_asset_at_its_stated_book_value() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    home_with_a_machine(&ledger, "2026-01-02");
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());

    // The depreciation alone, as a correction: the register would hold nothing
    // while the books hold 9 000.00.
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.corrections = vec![correction("poisto-2026", "6000", "1160", "1000.00")];
    let blocker = refused_as_previewed(&engine, &input);
    assert!(
        blocker.contains("ledger balance 9000.00, register value 0.00"),
        "{blocker}"
    );
    assert!(blocker.contains("book_value_end"), "{blocker}");

    // A stated value the books do not show is still refused, to the cent.
    input.assets = vec![hand_kept("10000.00", "8999.99")];
    let blocker = refused_as_previewed(&engine, &input);
    assert!(blocker.contains("difference 0.01"), "{blocker}");

    // The asset at the value the correction leaves it at.
    input.assets = vec![hand_kept("10000.00", "9000.00")];
    let started = start_as_previewed(&engine, &input);
    assert!(started.depreciation.is_empty());
    let line = &started.asset_register.assets[0];
    assert_eq!(line.asset_class, None);
    assert_eq!(line.depreciation, money("1000.00"));
    assert_eq!(line.book_value_end, money("9000.00"));
    assert_eq!(
        seal_corrections_and_approve_all(&engine, &started.run.run_id, &input).status,
        RunStatus::Completed
    );
    assert_eq!(
        ledger.asset_register(2026).unwrap().unwrap(),
        started.asset_register
    );
    assert_eq!(
        year_balance(&ledger, 2026, "1160"),
        "-1000.00".parse().unwrap()
    );
    assert_eq!(
        year_balance(&ledger, 2026, "6000"),
        "1000.00".parse().unwrap()
    );
}

/// The shape the statement tests had before they registered their equipment:
/// equipment in the books and no asset in the input.
#[test]
fn equipment_in_the_books_with_an_empty_register_is_refused_until_it_is_given() {
    let home = init_home();
    setup_sealed_year(home.path(), 2025);
    let engine = open_engine(home.path());
    let mut input = base_input(2025);
    input.assets.clear();
    let blocker = refused_as_previewed(&engine, &input);
    assert!(blocker.contains("1150"), "{blocker}");
    assert!(
        blocker.contains("ledger balance 8000.00, register value 0.00"),
        "{blocker}"
    );

    // Given at an unchanged value (nothing depreciated this year), it closes, and
    // the dry run shows the statements with the equipment at 8 000.00.
    input.assets = vec![AssetInput {
        acquisition_cost: money("8000.00"),
        ..hand_kept("8000.00", "8000.00")
    }];
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.statements.is_some());
    let started = start_as_previewed(&engine, &input);
    assert!(started.depreciation.is_empty());
    assert_eq!(started.asset_register.assets[0].depreciation, money("0.00"));
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
}

#[test]
fn a_first_year_that_is_not_twelve_months_closes_with_its_asset_and_the_next_year_computes_again() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    ledger
        .define_fiscal_year(
            Date::parse("2026-03-01").unwrap(),
            Date::parse("2026-12-31").unwrap(),
            "test",
        )
        .unwrap();
    home_with_a_machine(&ledger, "2026-03-02");
    for period in ledger.year_close_periods(2026).unwrap() {
        let auth = ledger
            .begin_close(&period, &format!("cp-{period}"), "test")
            .unwrap();
        ledger.seal_period(&period, &auth, "test").unwrap();
    }
    let engine = open_engine(home.path());
    let machine_with_class = AssetInput {
        asset_class: Some("koneet-ja-kalusto".into()),
        book_value_end: None,
        ..hand_kept("10000.00", "0.00")
    };

    // A computed depreciation is refused in both, and the refusal names the way.
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.assets = vec![machine_with_class.clone()];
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
        assert!(message.contains("10 months"), "{message}");
        assert!(message.contains("without asset_class"), "{message}");
        assert!(message.contains("book_value_end"), "{message}");
    }

    // The way it names: ten months' depreciation as a correction, the asset at
    // the value that leaves.
    input.assets = vec![hand_kept("10000.00", "8000.00")];
    input.corrections = vec![correction("poisto-2026", "6000", "1160", "2000.00")];
    let started = start_as_previewed(&engine, &input);
    assert!(started.depreciation.is_empty());
    assert_eq!(
        seal_corrections_and_approve_all(&engine, &started.run.run_id, &input).status,
        RunStatus::Completed
    );

    // 2027 is twelve months. The asset is carried without a class; removing it and
    // giving it again with one has the run compute from the stored 8 000.00.
    seal_months(&ledger, 2027);
    let mut next = no_assets_input(2027);
    next.removed_assets = vec!["kone-1".into()];
    next.assets = vec![AssetInput {
        book_value_start: money("8000.00"),
        ..machine_with_class
    }];
    let started = start_as_previewed(&engine, &next);
    assert_eq!(started.depreciation[0].amount, money("2000.00"));
    assert_eq!(
        started.asset_register.assets[0].book_value_end,
        money("6000.00")
    );
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    assert_eq!(
        year_balance(&ledger, 2027, "1160"),
        "-4000.00".parse().unwrap()
    );
}

#[test]
fn a_wrong_depreciation_sealed_by_a_rejected_run_is_reversed_and_the_year_closes() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    home_with_a_machine(&ledger, "2026-01-02");
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());
    let machine = AssetInput {
        asset_class: Some("koneet-ja-kalusto".into()),
        book_value_end: None,
        ..hand_kept("10000.00", "0.00")
    };

    // The first run seals 2 500.00 of depreciation and is rejected afterwards.
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.assets = vec![machine.clone()];
    let a = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &a, "ApproveAdjustments");
    engine
        .answer_close_year(&a, "ApproveTaseErittelyt", "reject")
        .unwrap();
    let attributed = ledger.adjustment_attributions_for_year(2026).unwrap();
    assert_eq!(attributed.len(), 1);
    let sealed_number = attributed[0].voucher_number;
    let sealed_before = serde_json::to_string(&ledger.voucher(sealed_number).unwrap()).unwrap();

    // The company's plan gives 1 000.00. Another class is another voucher...
    let mut changed = input.clone();
    changed.assets[0].asset_class = Some("rakennukset".into());
    let err = engine
        .start_close_year(&changed, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_ADJUSTMENT_CHANGED", "{err}");
    // ...and leaving the asset out leaves the sealed voucher outside the plan. That
    // refusal advises the remedy below.
    let mut left_out = no_assets_input(2026);
    left_out.comparison = Some(ComparisonInput::FirstFiscalYear);
    left_out.assets = vec![hand_kept("10000.00", "7500.00")];
    let err = engine
        .start_close_year(&left_out, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED");
    let advice = err.to_string();
    assert!(advice.contains("closeyear:2026:dep:kone-1"), "{advice}");
    assert!(advice.contains("reverse it with a correction"), "{advice}");
    assert!(advice.contains("book_value_end"), "{advice}");

    // The reversal without the stated value: the register still says 7 500.00.
    input.corrections = vec![
        correction("peru-poisto", "1160", "6000", "2500.00"),
        correction("poisto-2026", "6000", "1160", "1000.00"),
    ];
    let blocker = refused_as_previewed(&engine, &input);
    assert!(
        blocker.contains("ledger balance 9000.00, register value 7500.00"),
        "{blocker}"
    );

    // The remedy: the same asset, so its voucher is reused, the reversal and the
    // right depreciation as corrections, and the book value they leave.
    input.assets[0].book_value_end = Some(money("9000.00"));
    let started = start_as_previewed(&engine, &input);
    assert_eq!(started.depreciation.len(), 1);
    assert_eq!(started.depreciation[0].amount, money("2500.00"));
    let line = &started.asset_register.assets[0];
    assert_eq!(line.asset_class, None);
    assert_eq!(line.depreciation, money("1000.00"));
    assert_eq!(line.book_value_end, money("9000.00"));
    assert_eq!(
        seal_corrections_and_approve_all(&engine, &started.run.run_id, &input).status,
        RunStatus::Completed
    );

    // The sealed voucher is the same voucher, booked once; the year shows the
    // right depreciation and the register the right book value.
    assert_eq!(
        serde_json::to_string(&ledger.voucher(sealed_number).unwrap()).unwrap(),
        sealed_before
    );
    assert_eq!(
        ledger.adjustment_attributions_for_year(2026).unwrap().len(),
        3
    );
    assert_eq!(
        year_balance(&ledger, 2026, "1160"),
        "-1000.00".parse().unwrap()
    );
    assert_eq!(
        year_balance(&ledger, 2026, "6000"),
        "1000.00".parse().unwrap()
    );
    let sealed = ledger.asset_register(2026).unwrap().unwrap();
    assert_eq!(sealed.assets[0].book_value_end, money("9000.00"));
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        archive["liitetiedot"]["depreciation_notes"],
        serde_json::json!([])
    );
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn an_asset_kept_by_hand_opens_the_next_year_at_its_stored_book_value() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    home_with_a_machine(&ledger, "2026-01-02");
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.assets = vec![hand_kept("10000.00", "9000.00")];
    input.corrections = vec![correction("poisto-2026", "6000", "1160", "1000.00")];
    let started = start_as_previewed(&engine, &input);
    assert_eq!(
        seal_corrections_and_approve_all(&engine, &started.run.run_id, &input).status,
        RunStatus::Completed
    );
    seal_quarters(&ledger, 2027);

    // 2027 with no input: the asset is carried at 9 000.00, nothing is computed
    // for it, and the books agree as long as nothing was booked.
    let preview = engine
        .preview_close_year(&no_assets_input(2027), &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    assert_eq!(preview.opening_register_year, Some(2026));
    assert!(preview.depreciation.is_empty());
    let warning = preview
        .warnings
        .iter()
        .find(|w| w.code == WARNING_ASSET_NOT_DEPRECIATED)
        .unwrap_or_else(|| panic!("no carried-asset warning: {:?}", preview.warnings));
    assert!(warning.message.contains("kone-1"), "{}", warning.message);
    assert!(warning.message.contains("9000.00"), "{}", warning.message);
    let started_no_dep = engine
        .start_close_year(&no_assets_input(2027), &PolicySet::default())
        .unwrap();
    assert_eq!(started_no_dep.warnings, preview.warnings);
    let shown = engine.show_close_year(&started_no_dep.run.run_id).unwrap();
    assert_eq!(shown.open_gate.unwrap().warnings, preview.warnings);
    assert_eq!(
        engine
            .answer_close_year(&started_no_dep.run.run_id, "ApproveAdjustments", "reject")
            .unwrap()
            .status,
        RunStatus::Rejected
    );
    let carried = &preview.asset_register.assets[0];
    assert_eq!(carried.source, AssetSource::Carried);
    assert_eq!(carried.asset_class, None);
    assert_eq!(carried.book_value_start, money("9000.00"));
    assert_eq!(carried.book_value_end, money("9000.00"));

    // This year's depreciation by hand, without telling the register: refused.
    let mut next = no_assets_input(2027);
    next.corrections = vec![correction("poisto-2027", "6000", "1160", "1000.00")];
    let blocker = refused_as_previewed(&engine, &next);
    assert!(
        blocker.contains("ledger balance 8000.00, register value 9000.00"),
        "{blocker}"
    );

    // A typed opening value that disagrees with the sealed year is refused as for
    // any carried asset.
    next.assets = vec![hand_kept("9500.00", "8000.00")];
    let err = engine
        .start_close_year(&next, &PolicySet::default())
        .unwrap_err();
    assert!(
        err.to_string().contains("book_value_start 9000.00"),
        "{err}"
    );

    // The carried asset restated with this year's closing value.
    next.assets = vec![hand_kept("9000.00", "8000.00")];
    let restated_preview = engine
        .preview_close_year(&next, &PolicySet::default())
        .unwrap();
    assert!(
        !restated_preview
            .warnings
            .iter()
            .any(|w| w.code == WARNING_ASSET_NOT_DEPRECIATED),
        "{:?}",
        restated_preview.warnings
    );
    let started = start_as_previewed(&engine, &next);
    let line = &started.asset_register.assets[0];
    assert_eq!(line.source, AssetSource::Carried);
    assert_eq!(line.book_value_start, money("9000.00"));
    assert_eq!(line.depreciation, money("1000.00"));
    assert_eq!(
        seal_corrections_and_approve_all(&engine, &started.run.run_id, &next).status,
        RunStatus::Completed
    );
    let sealed = ledger.asset_register(2027).unwrap().unwrap();
    assert_eq!(sealed.assets[0].book_value_end, money("8000.00"));
    assert_eq!(
        year_balance(&ledger, 2027, "1160"),
        "-2000.00".parse().unwrap()
    );
}

#[test]
fn a_missing_or_impossible_stated_book_value_is_refused_with_its_own_code() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    home_with_a_machine(&ledger, "2026-01-02");
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());
    let refused = |asset: AssetInput| {
        let mut input = no_assets_input(2026);
        input.comparison = Some(ComparisonInput::FirstFiscalYear);
        input.assets = vec![asset];
        let preview = engine
            .preview_close_year(&input, &PolicySet::default())
            .unwrap_err();
        let start = engine
            .start_close_year(&input, &PolicySet::default())
            .unwrap_err();
        assert_eq!(preview.error_code(), start.error_code());
        assert!(start.to_string().contains("kone-1"), "{start}");
        start.error_code()
    };
    assert_eq!(
        refused(AssetInput {
            book_value_end: None,
            ..hand_kept("10000.00", "0.00")
        }),
        "ASSET_BOOK_VALUE_END_REQUIRED"
    );
    assert_eq!(
        refused(hand_kept("10000.00", "10000.01")),
        "ASSET_BOOK_VALUE_END_INVALID"
    );
    assert_eq!(
        refused(hand_kept("10000.00", "-1.00")),
        "ASSET_BOOK_VALUE_END_INVALID"
    );
    assert_eq!(
        refused(hand_kept("10000.00", "9000.005")),
        "ASSET_BOOK_VALUE_END_INVALID"
    );
}

#[test]
fn a_long_first_fiscal_year_closes_with_its_asset_and_the_next_year_computes_again() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    ledger
        .define_fiscal_year(
            Date::parse("2025-07-01").unwrap(),
            Date::parse("2026-12-31").unwrap(),
            "test",
        )
        .unwrap();
    home_with_a_machine(&ledger, "2025-07-02");
    for period in ledger.year_close_periods(2026).unwrap() {
        let auth = ledger
            .begin_close(&period, &format!("cp-{period}"), "test")
            .unwrap();
        ledger.seal_period(&period, &auth, "test").unwrap();
    }
    let engine = open_engine(home.path());
    let machine_with_class = AssetInput {
        asset_class: Some("koneet-ja-kalusto".into()),
        book_value_end: None,
        ..hand_kept("10000.00", "0.00")
    };
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.assets = vec![machine_with_class.clone()];
    for err in [
        engine
            .preview_close_year(&input, &PolicySet::default())
            .unwrap_err(),
        engine
            .start_close_year(&input, &PolicySet::default())
            .unwrap_err(),
    ] {
        assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
        let message = err.to_string();
        assert!(message.contains("18 months"), "{message}");
        assert!(message.contains("without asset_class"), "{message}");
        assert!(message.contains("book_value_end"), "{message}");
    }

    // The way the refusal names: eighteen months' depreciation as a correction,
    // the asset at the value that leaves.
    input.assets = vec![hand_kept("10000.00", "6000.00")];
    input.corrections = vec![correction("poisto-2026", "6000", "1160", "4000.00")];
    let started = start_as_previewed(&engine, &input);
    assert!(started.depreciation.is_empty());
    assert_eq!(
        seal_corrections_and_approve_all(&engine, &started.run.run_id, &input).status,
        RunStatus::Completed
    );

    seal_months(&ledger, 2027);
    let mut next = no_assets_input(2027);
    next.removed_assets = vec!["kone-1".into()];
    next.assets = vec![AssetInput {
        book_value_start: money("6000.00"),
        ..machine_with_class
    }];
    let started = start_as_previewed(&engine, &next);
    assert_eq!(started.depreciation[0].amount, money("1500.00"));
    assert_eq!(
        started.asset_register.assets[0].book_value_end,
        money("4500.00")
    );
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
}

#[test]
fn the_non_twelve_month_refusal_carried_asset_remedy_works_literally() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    // 2025 is the calendar year; the next year is an 18-month transition year
    // ending in 2027, defined before the 2025 close posts its adjustment into it.
    ledger
        .define_fiscal_year(
            Date::parse("2026-01-01").unwrap(),
            Date::parse("2027-06-30").unwrap(),
            "test",
        )
        .unwrap();
    home_with_a_machine(&ledger, "2025-01-02");
    seal_quarters(&ledger, 2025);
    let engine = open_engine(home.path());
    let mut first = no_assets_input(2025);
    first.comparison = Some(ComparisonInput::FirstFiscalYear);
    first.assets = vec![AssetInput {
        book_value_start: money("10000.00"),
        ..asset()
    }];
    let started = start_as_previewed(&engine, &first);
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );

    // The 18-month 2027 is refused for the carried classed asset; the message
    // names removed_assets plus giving it again without asset_class/book_value_end.
    for period in ledger.year_close_periods(2027).unwrap() {
        let auth = ledger
            .begin_close(&period, &format!("cp-{period}"), "test")
            .unwrap();
        ledger.seal_period(&period, &auth, "test").unwrap();
    }
    let mut second = no_assets_input(2027);
    let err = engine
        .start_close_year(&second, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    let message = err.to_string();
    assert!(message.contains("18 months"), "{message}");
    assert!(
        message.contains("removed_assets")
            && message.contains("without asset_class")
            && message.contains("book_value_end"),
        "{message}"
    );
    // Follow it literally: remove the carried asset and give it again at the
    // value the ten-month plan leaves.
    second.removed_assets = vec!["kone-1".into()];
    second.assets = vec![AssetInput {
        book_value_start: money("7500.00"),
        ..hand_kept("7500.00", "6500.00")
    }];
    second.corrections = vec![correction("poisto-2027", "6000", "1160", "1000.00")];
    let started = start_as_previewed(&engine, &second);
    assert_eq!(started.asset_register.assets[0].source, AssetSource::Input);
    assert_eq!(
        started.asset_register.assets[0].book_value_end,
        money("6500.00")
    );
    assert_eq!(
        seal_corrections_and_approve_all(&engine, &started.run.run_id, &second).status,
        RunStatus::Completed
    );
}

#[test]
fn an_already_sealed_old_rounding_adjustment_has_a_way_through() {
    // A rejected run sealed the half-up 703.13 where truncation gives 703.12.
    // Following the guide: same asset with the same figures, the reversal and
    // the right depreciation as corrections, and the value they leave.
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(&ledger, "2026-01-10", "1150", "1910", "2812.50", "machine");
    seal_quarters(&ledger, 2026);
    let draft = VoucherDraft::new(
        Date::parse("2026-12-31").unwrap(),
        Date::parse("2027-01-01").unwrap(),
        "Poisto kone-1 (koneet-ja-kalusto)".into(),
        vec![
            posting("6000", "703.13", Side::Debit),
            posting("1160", "703.13", Side::Credit),
        ],
        None,
    )
    .unwrap();
    seal_attributed_draft(
        &ledger,
        &draft,
        "closeyear:2026:dep:kone-1",
        2026,
        "old-run",
    );
    let sealed_number = ledger.adjustment_attributions_for_year(2026).unwrap()[0].voucher_number;
    let sealed_before = serde_json::to_string(&ledger.voucher(sealed_number).unwrap()).unwrap();
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.assets = vec![AssetInput {
        book_value_start: money("2812.50"),
        book_value_end: Some(money("2109.38")),
        ..machine("kone-1", "10000.00", "2812.50")
    }];
    input.corrections = vec![
        correction("peru-poisto", "1160", "6000", "703.13"),
        correction("poisto-2026", "6000", "1160", "703.12"),
    ];
    let started = start_as_previewed(&engine, &input);
    assert_eq!(started.depreciation[0].amount, money("703.13"));
    assert_eq!(started.asset_register.assets[0].asset_class, None);
    assert_eq!(
        started.asset_register.assets[0].book_value_end,
        money("2109.38")
    );
    assert_eq!(
        seal_corrections_and_approve_all(&engine, &started.run.run_id, &input).status,
        RunStatus::Completed
    );
    assert_eq!(
        serde_json::to_string(&ledger.voucher(sealed_number).unwrap()).unwrap(),
        sealed_before
    );
    assert_eq!(
        year_balance(&ledger, 2026, "1160"),
        "-703.12".parse().unwrap()
    );
    assert_eq!(
        ledger.asset_register(2026).unwrap().unwrap().assets[0].book_value_end,
        money("2109.38")
    );
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        archive["liitetiedot"]["depreciation_notes"],
        serde_json::json!([])
    );
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn an_asset_not_depreciated_at_all_need_not_name_depreciation_accounts() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(&ledger, "2026-03-01", "1150", "1910", "8000.00", "machine");
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.assets = vec![AssetInput {
        asset_id: "kone-1".into(),
        asset_class: None,
        expense_account: None,
        accumulated_account: None,
        acquisition_cost: money("8000.00"),
        book_value_start: money("8000.00"),
        book_value_end: Some(money("8000.00")),
    }];
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    assert_eq!(preview.asset_register.assets[0].expense_account, None);
    let started = start_as_previewed(&engine, &input);
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    assert_eq!(
        ledger.asset_register(2026).unwrap().unwrap().assets[0].expense_account,
        None
    );
}

#[test]
fn a_computed_depreciation_without_accounts_is_refused_with_its_code_and_remedy() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    home_with_a_machine(&ledger, "2026-01-02");
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.assets = vec![AssetInput {
        expense_account: None,
        ..AssetInput {
            book_value_start: money("10000.00"),
            ..asset()
        }
    }];
    for err in [
        engine
            .preview_close_year(&input, &PolicySet::default())
            .unwrap_err(),
        engine
            .start_close_year(&input, &PolicySet::default())
            .unwrap_err(),
    ] {
        assert_eq!(err.error_code(), "ASSET_DEPRECIATION_ACCOUNTS_REQUIRED");
        assert!(err.to_string().contains("expense_account"), "{err}");
        assert!(err.to_string().contains("book_value_end"), "{err}");
    }
    // The remedy it names: give both accounts.
    input.assets[0].expense_account = Some(acct("6000"));
    input.assets[0].accumulated_account = Some(acct("1160"));
    let started = start_as_previewed(&engine, &input);
    assert_eq!(started.depreciation[0].amount, money("2500.00"));
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
}

#[test]
fn a_mistyped_opening_value_sealed_by_a_legacy_run_has_a_way_through() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(&ledger, "2026-01-10", "1150", "1910", "10000.00", "machine");
    seal_quarters(&ledger, 2026);
    let draft = VoucherDraft::new(
        Date::parse("2026-12-31").unwrap(),
        Date::parse("2027-01-01").unwrap(),
        "Poisto kone-old (koneet-ja-kalusto)".into(),
        vec![
            posting("6000", "2000.00", Side::Debit),
            posting("1160", "2000.00", Side::Credit),
        ],
        None,
    )
    .unwrap();
    seal_attributed_draft(
        &ledger,
        &draft,
        "closeyear:2026:dep:kone-old",
        2026,
        "old-run",
    );
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.assets = vec![
        AssetInput {
            asset_id: "kone-old".into(),
            asset_class: Some("koneet-ja-kalusto".into()),
            expense_account: Some(acct("6000")),
            accumulated_account: Some(acct("1160")),
            acquisition_cost: money("10000.00"),
            book_value_start: money("8000.00"),
            book_value_end: Some(money("0.00")),
        },
        AssetInput {
            asset_id: "kone-1".into(),
            asset_class: None,
            expense_account: None,
            accumulated_account: None,
            acquisition_cost: money("10000.00"),
            book_value_start: money("10000.00"),
            book_value_end: Some(money("9000.00")),
        },
    ];
    input.corrections = vec![
        correction("peru-poisto", "1160", "6000", "2000.00"),
        correction("poisto-2026", "6000", "1160", "1000.00"),
    ];
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    assert_eq!(preview.depreciation.len(), 1);
    assert_eq!(preview.depreciation[0].amount, money("2000.00"));
    let total: rust_decimal::Decimal = preview
        .asset_register
        .assets
        .iter()
        .map(|a| a.book_value_end.amount())
        .sum();
    assert_eq!(total, "9000.00".parse().unwrap());
    let started = start_as_previewed(&engine, &input);
    assert_eq!(
        seal_corrections_and_approve_all(&engine, &started.run.run_id, &input).status,
        RunStatus::Completed
    );
    assert_eq!(
        year_balance(&ledger, 2026, "1160"),
        "-1000.00".parse().unwrap()
    );
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        archive["liitetiedot"]["depreciation_notes"],
        serde_json::json!([])
    );
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn a_fully_depreciated_carried_asset_gives_no_depreciation_warning() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    home_with_a_machine(&ledger, "2026-01-02");
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.assets = vec![hand_kept("10000.00", "0.00")];
    input.corrections = vec![correction("poisto-2026", "6000", "1160", "10000.00")];
    let started = start_as_previewed(&engine, &input);
    assert_eq!(
        seal_corrections_and_approve_all(&engine, &started.run.run_id, &input).status,
        RunStatus::Completed
    );
    seal_quarters(&ledger, 2027);
    let preview = engine
        .preview_close_year(&no_assets_input(2027), &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    assert_eq!(
        preview.asset_register.assets[0].book_value_start,
        money("0.00")
    );
    assert!(
        !preview
            .warnings
            .iter()
            .any(|w| w.code == WARNING_ASSET_NOT_DEPRECIATED),
        "{:?}",
        preview.warnings
    );
    let started = engine
        .start_close_year(&no_assets_input(2027), &PolicySet::default())
        .unwrap();
    assert!(
        !started
            .warnings
            .iter()
            .any(|w| w.code == WARNING_ASSET_NOT_DEPRECIATED),
        "{:?}",
        started.warnings
    );
}

// --- year-end comparatives -------------------------------------------------

fn comparison_row(row_id: &str, amount: &str) -> ComparisonRowInput {
    ComparisonRowInput {
        row_id: row_id.to_string(),
        amount: money(amount),
    }
}

fn entered_2025_rows() -> Vec<ComparisonRowInput> {
    vec![
        comparison_row("IS-1", "5000.00"),
        comparison_row("IS-8", "2000.00"),
        comparison_row("IS-9", "3000.00"),
        comparison_row("IS-11", "3000.00"),
        comparison_row("IS-15", "3000.00"),
        comparison_row("BS-A", "10000.00"),
        comparison_row("BS-A-B", "10000.00"),
        comparison_row("BS-A-BIV", "10000.00"),
        comparison_row("BS-L", "10000.00"),
        comparison_row("BS-LA", "10000.00"),
        comparison_row("BS-LAI", "2500.00"),
        comparison_row("BS-LAV", "4500.00"),
        comparison_row("BS-LAVI", "3000.00"),
    ]
}

fn entered_input(rows: Vec<ComparisonRowInput>) -> CloseYearInput {
    CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::Entered {
            fiscal_year: 2025,
            start: None,
            end: None,
            rows,
        }),
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    }
}

fn opening_2025_home() -> tempfile::TempDir {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    // The old system's closing balance sheet at 31.12.2025: bank 10 000.00,
    // share capital 2 500.00, retained earnings 7 500.00 (4 500.00 earlier years
    // plus the 3 000.00 result of 2025 carried into equity).
    seal_voucher(
        &ledger,
        "2025-12-31",
        "1910",
        "2250",
        "7500.00",
        "opening-retained",
    );
    seal_voucher(
        &ledger,
        "2025-12-31",
        "1910",
        "2000",
        "2500.00",
        "opening-capital",
    );
    seal_quarters(&ledger, 2026);
    home
}

fn midyear_opening_home() -> tempfile::TempDir {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let day = Date::parse("2026-01-01").unwrap();
    let draft = VoucherDraft::new(
        day,
        day,
        "mid-year opening balances".into(),
        vec![
            posting("1910", "7500.00", Side::Debit),
            posting("1910", "2500.00", Side::Debit),
            posting("2250", "4500.00", Side::Credit),
            posting("2250", "3000.00", Side::Credit),
            posting("2000", "2500.00", Side::Credit),
        ],
        None,
    )
    .unwrap();
    ledger
        .seal(
            &draft,
            &SealRequest {
                natural_key: "midyear-opening".into(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap();
    seal_quarters(&ledger, 2026);
    home
}

#[test]
fn second_year_comparison_equals_first_year_statements_row_by_row() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let first_run = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    assert_eq!(
        approve_all(&engine, &first_run).status,
        RunStatus::Completed
    );
    let first: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        first["statements"]["comparison"]["kind"],
        "first_fiscal_year"
    );

    let ledger = Ledger::open(home.path()).unwrap();
    seal_quarters(&ledger, 2027);
    let second_input = no_assets_input(2027);
    let preview = engine
        .preview_close_year(&second_input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let comparison = &preview.statements.as_ref().unwrap();
    let comparison = serde_json::to_value(comparison).unwrap()["comparison"].clone();
    assert_eq!(comparison["kind"], "sealed");
    assert_eq!(comparison["fiscal_year"], 2026);
    // Every row of the first year's statements keeps its exact figure and
    // presentation in the comparison; any row only the second year shows has an
    // explicit zero previous-year counterpart.
    for statement in ["income", "balance"] {
        let first_rows = first["statements"][statement].as_array().unwrap();
        let comparison_rows = comparison[statement].as_array().unwrap();
        for row in first_rows {
            let row_id = row["row_id"].as_str().unwrap();
            let matched = comparison_rows
                .iter()
                .find(|candidate| candidate["row_id"] == row_id)
                .unwrap_or_else(|| panic!("{statement} row {row_id} missing from comparison"));
            assert_eq!(matched, row, "{statement} row {row_id}");
        }
        let first_ids: std::collections::BTreeSet<&str> = first_rows
            .iter()
            .map(|row| row["row_id"].as_str().unwrap())
            .collect();
        for row in comparison_rows {
            if !first_ids.contains(row["row_id"].as_str().unwrap()) {
                assert_eq!(row["amount"], "0.00", "{statement} {}", row["row_id"]);
            }
        }
    }
    assert_eq!(comparison["result"], first["statements"]["result"]);
    assert_eq!(
        comparison["assets_total"],
        first["statements"]["assets_total"]
    );
    assert_eq!(
        comparison["equity_liabilities_total"],
        first["statements"]["equity_liabilities_total"]
    );
    assert!(comparison.get("period").is_none());

    let started = engine
        .start_close_year(&second_input, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    let second: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2027/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(second["statements"]["comparison"], comparison);
}

#[test]
fn comparison_rows_have_explicit_zero_counterparts_in_both_directions_and_splits() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    // 2026 carries a long-term other liability (2560 -> BS-LD10), repaid in 2027.
    seal_voucher(
        &ledger,
        "2026-01-02",
        "1150",
        "1910",
        "8000.00",
        "asset-opening",
    );
    seal_voucher(&ledger, "2026-01-05", "1910", "2000", "5000.00", "cap");
    seal_voucher(&ledger, "2026-03-31", "1910", "3000", "10000.00", "sale");
    seal_voucher(&ledger, "2026-06-30", "7690", "1910", "2000.00", "exp");
    seal_voucher(
        &ledger,
        "2026-07-01",
        "1910",
        "2560",
        "700.00",
        "other-long-loan-2026",
    );
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());
    let first = engine
        .start_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &first.run.run_id).status,
        RunStatus::Completed
    );
    let first_archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();

    let ledger = Ledger::open(home.path()).unwrap();
    // 2027 has wages (IS-6a current-only), repays the prior-only BS-LD10, and
    // takes a long-term bank loan (BS-LD3 current-only).
    seal_voucher(
        &ledger,
        "2027-02-01",
        "2560",
        "1910",
        "700.00",
        "repay-other-long-loan",
    );
    seal_voucher(&ledger, "2027-03-01", "5000", "1910", "400.00", "wage-2027");
    seal_voucher(
        &ledger,
        "2027-04-01",
        "1910",
        "2500",
        "1200.00",
        "loan-2027",
    );
    seal_quarters(&ledger, 2027);
    let preview = engine
        .preview_close_year(&no_assets_input(2027), &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let statements = serde_json::to_value(preview.statements.as_ref().unwrap()).unwrap();
    for statement in ["income", "balance"] {
        let current: std::collections::BTreeSet<String> = statements[statement]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["row_id"].as_str().unwrap().to_string())
            .collect();
        let previous: std::collections::BTreeSet<String> = statements["comparison"][statement]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["row_id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(current, previous, "{statement} rows must have counterparts");
    }
    let current_row = |statement: &str, id: &str| -> serde_json::Value {
        statements[statement]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["row_id"] == id)
            .unwrap_or_else(|| panic!("current {statement} missing {id}"))
            .clone()
    };
    let previous_row = |statement: &str, id: &str| -> serde_json::Value {
        statements["comparison"][statement]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["row_id"] == id)
            .unwrap_or_else(|| panic!("comparison {statement} missing {id}"))
            .clone()
    };

    assert_eq!(previous_row("income", "IS-6a")["amount"], "0.00");
    assert_eq!(current_row("income", "IS-6a")["amount"], "400.00");
    assert_eq!(current_row("income", "IS-8")["amount"], "0.00");
    let first_is8 = first_archive["statements"]["income"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["row_id"] == "IS-8")
        .unwrap()["amount"]
        .clone();
    assert_eq!(previous_row("income", "IS-8")["amount"], first_is8);
    assert_ne!(first_is8, "0.00");

    // A long-term split on a current-only row has no split on its zero counterpart.
    let current_loan = current_row("balance", "BS-LD3");
    assert_eq!(current_loan["amount"], "1200.00");
    assert_eq!(current_loan["presentation"]["long_term"], "1200.00");
    let previous_loan = previous_row("balance", "BS-LD3");
    assert_eq!(previous_loan["amount"], "0.00");
    assert_eq!(previous_loan["presentation"]["parent"], "BS-LD");
    assert!(previous_loan["presentation"].get("long_term").is_none());
    assert!(previous_loan["presentation"].get("short_term").is_none());

    // A split on a prior-only row is kept there and cleared on its current zero.
    let previous_other = previous_row("balance", "BS-LD10");
    assert_eq!(previous_other["amount"], "700.00");
    assert_eq!(previous_other["presentation"]["long_term"], "700.00");
    let current_other = current_row("balance", "BS-LD10");
    assert_eq!(current_other["amount"], "0.00");
    assert!(current_other["presentation"].get("long_term").is_none());
    assert!(current_other["presentation"].get("short_term").is_none());

    // Adding the non-subtotal rows of each balance-sheet column gives its totals,
    // with the explicit zero counterparts present on both sides.
    for (rows, assets_total, equity_total) in [
        (
            statements["balance"].as_array().unwrap(),
            statements["assets_total"].as_str().unwrap(),
            statements["equity_liabilities_total"].as_str().unwrap(),
        ),
        (
            statements["comparison"]["balance"].as_array().unwrap(),
            statements["comparison"]["assets_total"].as_str().unwrap(),
            statements["comparison"]["equity_liabilities_total"]
                .as_str()
                .unwrap(),
        ),
    ] {
        let mut assets = rust_decimal::Decimal::ZERO;
        let mut funding = rust_decimal::Decimal::ZERO;
        for row in rows {
            if row["presentation"]["subtotal"].as_bool() == Some(true) {
                continue;
            }
            let amount: rust_decimal::Decimal = row["amount"].as_str().unwrap().parse().unwrap();
            match row["nature"].as_str().unwrap() {
                "assets" => assets += amount,
                "equity_liabilities" => funding += amount,
                _ => {}
            }
        }
        assert_eq!(
            aggountant_domain::statement_amount_str(assets),
            assets_total
        );
        assert_eq!(
            aggountant_domain::statement_amount_str(funding),
            equity_total
        );
    }

    // A row present in both years keeps its existing maturity split unchanged.
    let current_debt = current_row("balance", "BS-LD");
    assert_eq!(current_debt["presentation"]["long_term"], "1200.00");
    assert_eq!(current_debt["presentation"]["short_term"], "300.00");
    let previous_debt = previous_row("balance", "BS-LD");
    assert_eq!(previous_debt["presentation"]["long_term"], "700.00");
    assert_eq!(previous_debt["presentation"]["short_term"], "300.00");
}

#[test]
fn entered_comparison_accepts_a_memo_disclosure_row() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(
        &ledger,
        "2025-12-31",
        "1100",
        "2000",
        "1000.00",
        "opening-land",
    );
    seal_voucher(
        &ledger,
        "2025-12-31",
        "1910",
        "2000",
        "1500.00",
        "opening-capital",
    );
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());
    let input = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::Entered {
            fiscal_year: 2025,
            start: None,
            end: None,
            rows: vec![
                comparison_row("IS-15", "0.00"),
                comparison_row("BS-A", "2500.00"),
                comparison_row("BS-A-A", "1000.00"),
                comparison_row("BS-A-AII", "1000.00"),
                comparison_row("BS-A-AII1", "1000.00"),
                comparison_row("BS-A-AII1-lease", "500.00"),
                comparison_row("BS-A-B", "1500.00"),
                comparison_row("BS-A-BIV", "1500.00"),
                comparison_row("BS-L", "2500.00"),
                comparison_row("BS-LA", "2500.00"),
                comparison_row("BS-LAI", "2500.00"),
                comparison_row("BS-LAVI", "0.00"),
            ],
        }),
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let comparison = serde_json::to_value(
        preview
            .statements
            .as_ref()
            .unwrap()
            .comparison
            .as_ref()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(comparison["kind"], "entered");
    let lease = comparison["balance"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["row_id"] == "BS-A-AII1-lease")
        .expect("memo disclosure row");
    assert_eq!(lease["amount"], "500.00");
    assert_eq!(lease["presentation"]["subtotal"], true);
    let sum_non_subtotal = |rows: &[aggountant_domain::StatementRow]| {
        let mut assets = rust_decimal::Decimal::ZERO;
        let mut funding = rust_decimal::Decimal::ZERO;
        for row in rows {
            if row.presentation.as_ref().is_some_and(|p| p.subtotal) {
                continue;
            }
            let amount: rust_decimal::Decimal = row.amount.parse().unwrap();
            match row.nature {
                aggountant_domain::RowNature::Assets => assets += amount,
                aggountant_domain::RowNature::EquityLiabilities => funding += amount,
                _ => {}
            }
        }
        (assets, funding)
    };
    let statements = preview.statements.as_ref().unwrap();
    let (assets, funding) = sum_non_subtotal(&statements.balance);
    assert_eq!(
        aggountant_domain::statement_amount_str(assets),
        statements.assets_total
    );
    assert_eq!(
        aggountant_domain::statement_amount_str(funding),
        statements.equity_liabilities_total
    );
    let figures = statements.comparison.as_ref().unwrap().figures().unwrap();
    let (assets, funding) = sum_non_subtotal(&figures.balance);
    assert_eq!(
        aggountant_domain::statement_amount_str(assets),
        figures.assets_total
    );
    assert_eq!(
        aggountant_domain::statement_amount_str(funding),
        figures.equity_liabilities_total
    );
}

#[test]
fn first_year_with_entered_adopted_statements_is_accepted_and_archived() {
    let home = opening_2025_home();
    let engine = open_engine(home.path());
    let input = entered_input(entered_2025_rows());
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let projected = preview.statements.as_ref().unwrap();
    let comparison = projected.comparison.as_ref().expect("comparison");
    assert_eq!(serde_json::to_value(comparison).unwrap()["kind"], "entered");
    let first = comparison.figures().unwrap();
    assert_eq!(first.fiscal_year, 2025);
    assert_eq!(first.result, "3000.00");
    assert_eq!(first.assets_total, "10000.00");
    assert!(first.balanced);

    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let shown_statements = {
        let run_id = &started.run.run_id;
        approve(&engine, run_id, "ApproveAdjustments");
        approve(&engine, run_id, "ApproveTaseErittelyt");
        approve(&engine, run_id, "ApproveLiitetiedot");
        let gate = engine.show_close_year(run_id).unwrap().open_gate.unwrap();
        let GateContent::Statements(statements) = gate.content else {
            panic!("expected statements gate");
        };
        *statements
    };
    assert_eq!(
        shown_statements.comparison.as_ref(),
        projected.comparison.as_ref()
    );
    assert_eq!(
        approve(&engine, &started.run.run_id, "ApproveStatements").status,
        RunStatus::Completed
    );
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archive["statements"]["comparison"]["kind"], "entered");
    assert_eq!(archive["statements"]["comparison"]["result"], "3000.00");

    // The next year's comparison keeps every row the approved 2026 archive
    // showed, including the zero counterparts added from the entered 2025 rows.
    let ledger = Ledger::open(home.path()).unwrap();
    seal_quarters(&ledger, 2027);
    let preview_2027 = engine
        .preview_close_year(&no_assets_input(2027), &PolicySet::default())
        .unwrap();
    assert!(preview_2027.would_start, "{:?}", preview_2027.blockers);
    let next = serde_json::to_value(preview_2027.statements.as_ref().unwrap()).unwrap();
    let comparison_2027 = &next["comparison"];
    assert_eq!(comparison_2027["kind"], "sealed");
    for statement in ["income", "balance"] {
        let archived_rows = archive["statements"][statement].as_array().unwrap();
        let compared_rows = comparison_2027[statement].as_array().unwrap();
        for row in archived_rows {
            let id = row["row_id"].as_str().unwrap();
            let matched = compared_rows
                .iter()
                .find(|candidate| candidate["row_id"] == id)
                .unwrap_or_else(|| panic!("{statement} row {id} missing from 2027 comparison"));
            assert_eq!(matched, row, "{statement} row {id}");
        }
    }
    let zero_is8 = comparison_2027["income"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["row_id"] == "IS-8")
        .unwrap();
    assert_eq!(zero_is8["amount"], "0.00");
}

#[test]
fn entered_comparison_refuses_by_row_when_it_disagrees() {
    let home = opening_2025_home();
    let engine = open_engine(home.path());

    // A balance-sheet item differs from the opening balances (all subtotals
    // adjusted consistently, and the other side adjusted to stay balanced only
    // in the opening, so the leaf itself is named).
    let mut wrong_item = entered_2025_rows();
    // Shift 1 000.00 from bank to another asset row and matching equity, keeping
    // the sheet balanced but not agreeing with the opening voucher.
    for row in &mut wrong_item {
        if row.row_id == "BS-A-BIV" {
            row.amount = money("9000.00");
        }
    }
    let wrong_item_input = entered_input(wrong_item);
    for err in [
        engine
            .preview_close_year(&wrong_item_input, &PolicySet::default())
            .unwrap_err(),
        engine
            .start_close_year(&wrong_item_input, &PolicySet::default())
            .unwrap_err(),
    ] {
        assert_eq!(err.error_code(), "STATEMENTS", "{err}");
        assert!(err.to_string().contains("BS-A-BIV"), "{err}");
    }

    // A subtotal that does not equal the rows below it is refused naming it.
    let mut wrong_subtotal = entered_2025_rows();
    for row in &mut wrong_subtotal {
        if row.row_id == "IS-9" {
            row.amount = money("2500.00");
        }
    }
    let wrong_subtotal_input = entered_input(wrong_subtotal);
    for err in [
        engine
            .preview_close_year(&wrong_subtotal_input, &PolicySet::default())
            .unwrap_err(),
        engine
            .start_close_year(&wrong_subtotal_input, &PolicySet::default())
            .unwrap_err(),
    ] {
        assert_eq!(err.error_code(), "STATEMENTS", "{err}");
        assert!(err.to_string().contains("IS-9"), "{err}");
    }

    // A result row that disagrees with the balance-sheet result is refused.
    let mut wrong_result = entered_2025_rows();
    for row in &mut wrong_result {
        if row.row_id == "BS-LAVI" {
            row.amount = money("2500.00");
        }
    }
    let wrong_result_input = entered_input(wrong_result);
    for err in [
        engine
            .preview_close_year(&wrong_result_input, &PolicySet::default())
            .unwrap_err(),
        engine
            .start_close_year(&wrong_result_input, &PolicySet::default())
            .unwrap_err(),
    ] {
        assert_eq!(err.error_code(), "STATEMENTS", "{err}");
        assert!(err.to_string().contains("BS-LAVI"), "{err}");
    }

    // A result that does not agree with the opening balance's equity is refused.
    let mut result_not_in_equity = entered_2025_rows();
    for row in &mut result_not_in_equity {
        if row.row_id == "BS-LAV" {
            row.amount = money("5000.00");
        }
        if row.row_id == "BS-LA" {
            row.amount = money("10500.00");
        }
        if row.row_id == "BS-L" {
            row.amount = money("10500.00");
        }
        if row.row_id == "BS-A" {
            row.amount = money("10500.00");
        }
        if row.row_id == "BS-A-B" {
            row.amount = money("10500.00");
        }
        if row.row_id == "BS-A-BIV" {
            row.amount = money("10500.00");
        }
    }
    let result_not_in_equity_input = entered_input(result_not_in_equity);
    for err in [
        engine
            .preview_close_year(&result_not_in_equity_input, &PolicySet::default())
            .unwrap_err(),
        engine
            .start_close_year(&result_not_in_equity_input, &PolicySet::default())
            .unwrap_err(),
    ] {
        assert_eq!(err.error_code(), "STATEMENTS", "{err}");
        assert!(err.to_string().contains("BS-LAV"), "{err}");
    }

    // Dates that disagree with the previous fiscal year in the calendar are
    // refused, even when the year label and the closing-year boundary match.
    let wrong_dates = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::Entered {
            fiscal_year: 2025,
            start: Some(Date::parse("2025-01-01").unwrap()),
            end: Some(Date::parse("2025-06-30").unwrap()),
            rows: entered_2025_rows(),
        }),
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    for err in [
        engine
            .preview_close_year(&wrong_dates, &PolicySet::default())
            .unwrap_err(),
        engine
            .start_close_year(&wrong_dates, &PolicySet::default())
            .unwrap_err(),
    ] {
        assert_eq!(err.error_code(), "STATEMENTS", "{err}");
        assert!(err.to_string().contains("disagree"), "{err}");
    }

    // The right dates for the same calendar previous year are accepted.
    let right_dates = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::Entered {
            fiscal_year: 2025,
            start: Some(Date::parse("2025-01-01").unwrap()),
            end: Some(Date::parse("2025-12-31").unwrap()),
            rows: entered_2025_rows(),
        }),
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    assert!(
        engine
            .preview_close_year(&right_dates, &PolicySet::default())
            .unwrap()
            .would_start
    );

    // The home was not changed by any refused input.
    assert!(Ledger::open(home.path())
        .unwrap()
        .fiscal_year_view(2026)
        .unwrap()
        .statements_hash
        .is_none());
}

#[test]
fn missing_comparison_is_not_taken_as_a_first_fiscal_year() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let input = CloseYearInput {
        year: 2026,
        comparison: None,
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    // The dry run shows every blocker, the warnings and the current year's draft
    // statements without the comparison column, marked as missing it.
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    assert!(preview.comparison_missing);
    assert!(
        preview
            .blockers
            .iter()
            .any(|b| b.starts_with("comparison-required:")
                && b.contains("entered")
                && b.contains("first_fiscal_year")),
        "{:?}",
        preview.blockers
    );
    assert!(
        preview
            .blockers
            .iter()
            .any(|b| b.starts_with("asset-register-mismatch")),
        "{:?}",
        preview.blockers
    );
    assert!(
        preview
            .warnings
            .iter()
            .any(|w| w.code == WARNING_VAT_UNFILED),
        "{:?}",
        preview.warnings
    );
    let draft = preview.statements.as_ref().expect("draft statements");
    assert!(draft.comparison.is_none());
    assert!(!draft.income.is_empty());
    assert_eq!(draft.result, "8000.00");

    // The real start still refuses before creating a run.
    let err = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "STATEMENTS", "{err}");
    assert!(err.to_string().contains("comparison is required"), "{err}");
    assert_eq!(
        std::fs::read_dir(home.path().join("process/runs")).map_or(0, |d| d.count()),
        0
    );

    let preview = engine
        .preview_close_year(&base_input(2026), &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    assert!(!preview.comparison_missing);
    let comparison = preview
        .statements
        .as_ref()
        .unwrap()
        .comparison
        .as_ref()
        .unwrap();
    assert_eq!(
        serde_json::to_value(comparison).unwrap()["kind"],
        "first_fiscal_year"
    );
}

#[test]
fn a_previous_year_sealed_with_the_earlier_layout_is_reclassified_and_still_verifies() {
    let home = init_home();
    setup_sealed_year(home.path(), 2025);
    let ledger = Ledger::open(home.path()).unwrap();
    let data = ledger.fiscal_year_data(2025).unwrap();
    let chart = ledger.chart_list(None).unwrap();
    let legacy_provenance = aggountant_domain::StatementProvenance {
        chart_version: ledger.chart_version().unwrap(),
        policy_set: PolicySet::default().id,
        kpa_policy_version: aggountant_domain::kpa_policy_version().to_string(),
    };
    let legacy = aggountant_domain::compute_statements(
        &data.fiscal_year,
        data.opening_balance.as_ref(),
        &data.vouchers,
        &chart,
        aggountant_domain::kpa_policy(),
        legacy_provenance,
    )
    .unwrap();
    ledger
        .seal_year(
            2025,
            &legacy.statements_hash(),
            &AssetRegister::default(),
            "old-run",
            "test",
        )
        .unwrap();
    let old_archive_path = home.path().join("archive/2025/tilinpaatos.json");
    fs::create_dir_all(old_archive_path.parent().unwrap()).unwrap();
    let old_archive = serde_json::json!({"statements": legacy});
    let old_bytes = serde_json::to_vec_pretty(&old_archive).unwrap();
    fs::write(&old_archive_path, &old_bytes).unwrap();

    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());
    let input = CloseYearInput {
        year: 2026,
        comparison: None,
        assets: vec![asset()],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    let comparison = &preview.statements.as_ref().unwrap().comparison;
    let comparison = serde_json::to_value(comparison).unwrap();
    assert_eq!(comparison["kind"], "reclassified");
    assert!(
        comparison["message"]
            .as_str()
            .unwrap()
            .contains("reclassified"),
        "{comparison}"
    );
    assert_eq!(comparison["fiscal_year"], 2025);

    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    assert_eq!(fs::read(&old_archive_path).unwrap(), old_bytes);
    assert!(ledger.verify().unwrap().ok);
    let new_archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        new_archive["statements"]["comparison"]["kind"],
        "reclassified"
    );
}

#[test]
fn a_previous_year_of_another_length_keeps_its_dates_in_the_comparison() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    ledger
        .define_fiscal_year(
            Date::parse("2025-07-01").unwrap(),
            Date::parse("2025-12-31").unwrap(),
            "test",
        )
        .unwrap();
    seal_voucher(&ledger, "2025-08-01", "1910", "2000", "1000.00", "cap");
    seal_voucher(&ledger, "2025-09-01", "1910", "3000", "500.00", "sale");
    for period in ledger.year_close_periods(2025).unwrap() {
        let auth = ledger
            .begin_close(&period, &format!("cp-{period}"), "test")
            .unwrap();
        ledger.seal_period(&period, &auth, "test").unwrap();
    }
    let engine = open_engine(home.path());
    let first_input = CloseYearInput {
        year: 2025,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let first = engine
        .start_close_year(&first_input, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &first.run.run_id).status,
        RunStatus::Completed
    );
    for month in 1..=12 {
        let period = PeriodId::new_month(2026, month).unwrap();
        let auth = ledger
            .begin_close(&period, &format!("cp-2026-{month:02}"), "test")
            .unwrap();
        ledger.seal_period(&period, &auth, "test").unwrap();
    }
    let second_input = CloseYearInput {
        year: 2026,
        comparison: None,
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let preview = engine
        .preview_close_year(&second_input, &PolicySet::default())
        .unwrap();
    let comparison = serde_json::to_value(
        preview
            .statements
            .as_ref()
            .unwrap()
            .comparison
            .as_ref()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(comparison["kind"], "sealed");
    assert_eq!(comparison["fiscal_year"], 2025);
    assert_eq!(comparison["period"]["start"], "2025-07-01");
    assert_eq!(comparison["period"]["end"], "2025-12-31");
}

#[test]
fn entered_comparison_dates_must_match_the_defined_previous_year() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    ledger
        .define_fiscal_year(
            Date::parse("2025-07-01").unwrap(),
            Date::parse("2025-12-31").unwrap(),
            "test",
        )
        .unwrap();
    seal_voucher(
        &ledger,
        "2025-12-31",
        "1910",
        "2250",
        "7500.00",
        "opening-retained",
    );
    seal_voucher(
        &ledger,
        "2025-12-31",
        "1910",
        "2000",
        "2500.00",
        "opening-capital",
    );
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());

    let wrong = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::Entered {
            fiscal_year: 2025,
            start: Some(Date::parse("2025-01-01").unwrap()),
            end: Some(Date::parse("2025-12-31").unwrap()),
            rows: entered_2025_rows(),
        }),
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let err = engine
        .preview_close_year(&wrong, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "STATEMENTS", "{err}");
    assert!(err.to_string().contains("2025-07-01"), "{err}");
    assert!(err.to_string().contains("2025-12-31"), "{err}");

    let right = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::Entered {
            fiscal_year: 2025,
            start: Some(Date::parse("2025-07-01").unwrap()),
            end: Some(Date::parse("2025-12-31").unwrap()),
            rows: entered_2025_rows(),
        }),
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let preview = engine
        .preview_close_year(&right, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let comparison = serde_json::to_value(
        preview
            .statements
            .as_ref()
            .unwrap()
            .comparison
            .as_ref()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(comparison["kind"], "entered");
    assert_eq!(comparison["period"]["start"], "2025-07-01");
    assert_eq!(comparison["period"]["end"], "2025-12-31");
}

#[test]
fn a_changed_entered_comparison_in_the_run_state_cannot_seal_on_the_old_approval() {
    let home = opening_2025_home();
    let engine = open_engine(home.path());
    let input = entered_input(entered_2025_rows());
    let run_id = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");
    let path = state_path(home.path(), &run_id);
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let replacement = serde_json::json!([
        comparison_row("IS-1", "2000.00"),
        comparison_row("IS-8", "2000.00"),
        comparison_row("IS-9", "0.00"),
        comparison_row("IS-11", "0.00"),
        comparison_row("IS-15", "0.00"),
        comparison_row("BS-A", "10000.00"),
        comparison_row("BS-A-B", "10000.00"),
        comparison_row("BS-A-BIV", "10000.00"),
        comparison_row("BS-L", "10000.00"),
        comparison_row("BS-LA", "10000.00"),
        comparison_row("BS-LAI", "2500.00"),
        comparison_row("BS-LAV", "7500.00"),
        comparison_row("BS-LAVI", "0.00"),
    ]);
    state["input"]["comparison"]["rows"] = replacement;
    fs::write(&path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();
    let err = engine
        .answer_close_year(&run_id, "ApproveStatements", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "JOURNAL_CORRUPT", "{err}");
    assert_eq!(
        Ledger::open(home.path())
            .unwrap()
            .fiscal_year_view(2026)
            .unwrap()
            .state,
        FiscalYearState::Open
    );
}

const EDITION_A: &str =
    "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b";
const EDITION_B: &str =
    "fi-general-2026@a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06";

fn write_edition_schedule(home: &Path, changes: &[(i32, &str, &str)]) {
    let changes: Vec<serde_json::Value> = changes
        .iter()
        .map(|(year, start, version)| {
            serde_json::json!({"year": year, "start": start, "version": version})
        })
        .collect();
    std::fs::write(
        home.join("masterdata/reference/chart_version"),
        serde_json::to_string(&serde_json::json!({
            "schema_version": 2,
            "base": EDITION_A,
            "changes": changes
        }))
        .unwrap(),
    )
    .unwrap();
}

fn seal_year_quarters(ledger: &Ledger, year: i32) {
    for q in 1..=4 {
        let p = PeriodId::new(year, q).unwrap();
        let authority = ledger
            .begin_close(&p, &format!("setup-{year}-{q}"), "test")
            .unwrap();
        ledger.seal_period(&p, &authority, "test").unwrap();
    }
}

fn simple_close_input(year: i32, comparison: Option<ComparisonInput>) -> CloseYearInput {
    CloseYearInput {
        year,
        comparison,
        assets: vec![],
        accruals: vec![],
        removed_assets: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    }
}

#[test]
fn a_previous_year_comparison_uses_the_previous_years_own_chart_selection() {
    let home = init_legacy_a_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-05", "1910", "2000", "5000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3000", "1000.00", "sale");
        seal_voucher(&ledger, "2026-06-30", "7690", "1910", "100.00", "exp");
        seal_year_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let started = engine
        .start_close_year(
            &simple_close_input(2026, Some(ComparisonInput::FirstFiscalYear)),
            &PolicySet::default(),
        )
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    let archive_2026 = home.path().join("archive/2026/tilinpaatos.json");
    let before_2026 = fs::read(&archive_2026).unwrap();
    let archived: serde_json::Value = serde_json::from_slice(&before_2026).unwrap();
    assert_eq!(
        archived["statements"]["provenance"]["chart_version"],
        EDITION_A
    );

    write_edition_schedule(home.path(), &[(2027, "2027-01-01", EDITION_B)]);
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2027-03-15", "1910", "8020", "500.00", "income-b");
        seal_voucher(&ledger, "2027-06-15", "8310", "1910", "50.00", "interest-b");
        seal_year_quarters(&ledger, 2027);
    }
    let engine = open_engine(home.path());
    let started = engine
        .start_close_year(&simple_close_input(2027, None), &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );

    let after_2026 = fs::read(&archive_2026).unwrap();
    assert_eq!(
        after_2026, before_2026,
        "the earlier year's archive is unchanged"
    );
    let archived: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2027/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        archived["statements"]["provenance"]["chart_version"],
        EDITION_B
    );
    assert_eq!(archived["statements"]["result"], "450.00");
    let comparison = &archived["statements"]["comparison"];
    assert_eq!(comparison["kind"], "sealed");
    assert_eq!(comparison["fiscal_year"], 2026);
    assert_eq!(comparison["result"], "900.00");
    assert!(comparison.get("message").is_none());
}

#[test]
fn a_shared_account_adjustment_may_post_in_b_and_attribute_to_a() {
    let home = init_legacy_a_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-05", "1910", "2000", "5000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3000", "1000.00", "sale");
        seal_year_quarters(&ledger, 2026);
    }
    write_edition_schedule(home.path(), &[(2027, "2027-01-01", EDITION_B)]);
    let engine = open_engine(home.path());
    let mut input = simple_close_input(2026, Some(ComparisonInput::FirstFiscalYear));
    input.accruals.push(AccrualInput {
        accrual_id: "shared".into(),
        description: "shared account accrual".into(),
        debit_account: acct("7010"),
        credit_account: acct("2760"),
        amount: money("10.00"),
    });
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    let ledger = Ledger::open(home.path()).unwrap();
    let adjustment = ledger
        .voucher_by_natural_key("closeyear:2026:acc:shared")
        .unwrap()
        .unwrap();
    assert_eq!(adjustment.body.chart_version(), EDITION_B);
    assert_eq!(
        adjustment.body.posting_date(),
        Date::parse("2027-01-01").unwrap()
    );
    assert_eq!(
        ledger
            .adjustment_attribution(adjustment.number)
            .unwrap()
            .unwrap()
            .effective_year,
        2026
    );
    let archived: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        archived["statements"]["provenance"]["chart_version"],
        EDITION_A
    );
    assert_eq!(archived["statements"]["result"], "990.00");
}

#[test]
fn a_b_only_account_adjustment_or_correction_is_refused_before_sealing_into_a() {
    // A correction whose account exists only in B is refused by name when the
    // closing year is A.
    let home = init_legacy_a_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_year_quarters(&ledger, 2026);
    }
    write_edition_schedule(home.path(), &[(2027, "2027-01-01", EDITION_B)]);
    let engine = open_engine(home.path());
    let mut input = simple_close_input(2026, Some(ComparisonInput::FirstFiscalYear));
    input.corrections.push(CorrectionInput {
        correction_id: "b-only".into(),
        description: "B-only correction".into(),
        debit_account: acct("8910"),
        credit_account: acct("1910"),
        amount: money("10.00"),
    });
    let run_id = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let err = engine
        .seal_close_year_correction(&run_id, "b-only")
        .unwrap_err();
    assert_eq!(err.error_code(), "ACCOUNT_NOT_FOUND", "{err}");
    assert!(err.to_string().contains("8910"), "{err}");
    assert!(err.to_string().contains("2026"), "{err}");
    assert_eq!(
        Ledger::open(home.path())
            .unwrap()
            .verify()
            .unwrap()
            .voucher_count,
        0
    );

    // A depreciation/accrual adjustment through the same settlement path is
    // refused too.
    let home = init_legacy_a_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_year_quarters(&ledger, 2026);
    }
    write_edition_schedule(home.path(), &[(2027, "2027-01-01", EDITION_B)]);
    let engine = open_engine(home.path());
    let mut input = simple_close_input(2026, Some(ComparisonInput::FirstFiscalYear));
    input.accruals.push(AccrualInput {
        accrual_id: "b-only".into(),
        description: "B-only accrual".into(),
        debit_account: acct("8910"),
        credit_account: acct("2761"),
        amount: money("10.00"),
    });
    let run_id = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let err = engine
        .answer_close_year(&run_id, "ApproveAdjustments", "approve")
        .unwrap_err();
    assert!(
        matches!(err.error_code(), "ACCOUNT_NOT_FOUND" | "STATEMENTS"),
        "{err}"
    );
    assert!(
        err.to_string().contains("8910") || err.to_string().contains("2761"),
        "{err}"
    );
    assert_eq!(
        Ledger::open(home.path())
            .unwrap()
            .verify()
            .unwrap()
            .voucher_count,
        0
    );
}

#[test]
fn extending_b_into_the_open_prior_year_after_january_use_closes_under_b() {
    let home = init_legacy_a_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-05", "1910", "2000", "5000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3000", "1000.00", "sale");
        seal_voucher(&ledger, "2026-06-30", "7690", "1910", "100.00", "exp");
    }
    write_edition_schedule(home.path(), &[(2027, "2027-01-01", EDITION_B)]);
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2027-01-10", "1910", "8020", "50.00", "january-b");
        assert_eq!(
            ledger
                .voucher_by_natural_key("january-b")
                .unwrap()
                .unwrap()
                .body
                .chart_version(),
            EDITION_B
        );
    }
    // Extend the last selection earlier into the still-open prior year after
    // January already used B.
    write_edition_schedule(home.path(), &[(2026, "2026-01-01", EDITION_B)]);
    {
        let ledger = Ledger::open(home.path()).unwrap();
        assert_eq!(ledger.chart_for_year(2026).unwrap().0, EDITION_B);
        assert_eq!(
            ledger
                .voucher_by_natural_key("january-b")
                .unwrap()
                .unwrap()
                .body
                .chart_version(),
            EDITION_B
        );
        seal_year_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let mut input = simple_close_input(2026, Some(ComparisonInput::FirstFiscalYear));
    input.corrections.push(CorrectionInput {
        correction_id: "tax-accrual".into(),
        description: "prior-year tax accrual".into(),
        debit_account: acct("8910"),
        credit_account: acct("2761"),
        amount: money("10.00"),
    });
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    engine
        .seal_close_year_correction(&run_id, "tax-accrual")
        .unwrap();
    assert_eq!(approve_all(&engine, &run_id).status, RunStatus::Completed);
    let ledger = Ledger::open(home.path()).unwrap();
    let adjustment = ledger
        .voucher_by_natural_key("closeyear:2026:corr:tax-accrual")
        .unwrap()
        .unwrap();
    assert_eq!(adjustment.body.chart_version(), EDITION_B);
    assert_eq!(
        ledger
            .adjustment_attribution(adjustment.number)
            .unwrap()
            .unwrap()
            .effective_year,
        2026
    );
    let archived: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        archived["statements"]["provenance"]["chart_version"],
        EDITION_B
    );
    assert_eq!(archived["statements"]["result"], "890.00");
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn first_fiscal_year_with_an_opening_only_prior_year_warns_and_non_opening_activity_is_refused() {
    // The review's opening at 2024-12-31 with no retained earnings is the
    // documented way to start at the turn of the year: it passes with a warning.
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(
            &ledger,
            "2024-12-31",
            "1910",
            "2000",
            "2500.00",
            "open-capital",
        );
        seal_voucher(
            &ledger,
            "2024-12-31",
            "1910",
            "2400",
            "1000.00",
            "open-loan",
        );
        seal_voucher(&ledger, "2025-03-01", "1910", "3000", "500.00", "sale-2025");
        seal_quarters(&ledger, 2025);
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2025);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let warning = preview
        .warnings
        .iter()
        .find(|w| w.code == WARNING_FIRST_YEAR_PRIOR_ACTIVITY)
        .unwrap_or_else(|| panic!("no prior-activity warning: {:?}", preview.warnings));
    assert!(warning.message.contains("2024"), "{}", warning.message);
    assert!(
        warning.message.contains("2024-12-31"),
        "{}",
        warning.message
    );
    assert!(!preview
        .warnings
        .iter()
        .any(|w| w.code == WARNING_FIRST_YEAR_PRIOR_RESULT));

    // A voucher dated in an earlier fiscal year that is not merely the opening
    // balance at the start proves the first-year declaration false and is refused.
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2024-06-30", "1910", "3000", "100.00", "sale-2024");
        seal_quarters(&ledger, 2025);
    }
    let engine = open_engine(home.path());
    for err in [
        engine
            .preview_close_year(&input, &PolicySet::default())
            .unwrap_err(),
        engine
            .start_close_year(&input, &PolicySet::default())
            .unwrap_err(),
    ] {
        assert_eq!(err.error_code(), "STATEMENTS", "{err}");
        let text = err.to_string();
        assert!(text.contains("first fiscal year"), "{text}");
        assert!(text.contains("2024"), "{text}");
    }
}

#[test]
fn entered_comparison_ignores_same_day_transactions_after_the_opening_voucher() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        let day = Date::parse("2026-01-01").unwrap();
        let draft = VoucherDraft::new(
            day,
            day,
            "opening balances".into(),
            vec![
                posting("1910", "7500.00", Side::Debit),
                posting("1910", "2500.00", Side::Debit),
                posting("2250", "4500.00", Side::Credit),
                posting("2250", "3000.00", Side::Credit),
                posting("2000", "2500.00", Side::Credit),
            ],
            None,
        )
        .unwrap();
        ledger
            .seal(
                &draft,
                &SealRequest {
                    natural_key: "first-day-opening".into(),
                    actor: "test".into(),
                    policy_set: PolicySet::default(),
                },
            )
            .unwrap();
        // Ordinary balance-sheet transaction later the same day, after the opening.
        seal_voucher(
            &ledger,
            "2026-01-01",
            "1800",
            "1910",
            "2000.00",
            "same-day-investment",
        );
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let preview = engine
        .preview_close_year(&entered_input(entered_2025_rows()), &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let comparison = preview
        .statements
        .as_ref()
        .unwrap()
        .comparison
        .as_ref()
        .unwrap();
    assert!(comparison.figures().unwrap().message.is_none());
}

#[test]
fn entered_comparison_refuses_a_memo_row_without_or_larger_than_its_parent() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2025-12-31", "1100", "2000", "1000.00", "land");
        seal_voucher(&ledger, "2025-12-31", "1910", "2000", "1500.00", "capital");
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let rows = || {
        vec![
            comparison_row("IS-15", "0.00"),
            comparison_row("BS-A", "2500.00"),
            comparison_row("BS-A-A", "1000.00"),
            comparison_row("BS-A-AII", "1000.00"),
            comparison_row("BS-A-AII1", "1000.00"),
            comparison_row("BS-A-AII1-lease", "500.00"),
            comparison_row("BS-A-B", "1500.00"),
            comparison_row("BS-A-BIV", "1500.00"),
            comparison_row("BS-L", "2500.00"),
            comparison_row("BS-LA", "2500.00"),
            comparison_row("BS-LAI", "2500.00"),
            comparison_row("BS-LAVI", "0.00"),
        ]
    };
    let input = |rows| CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::Entered {
            fiscal_year: 2025,
            start: None,
            end: None,
            rows,
        }),
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],
        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    // Larger than its parent.
    let mut larger = rows();
    larger
        .iter_mut()
        .find(|row| row.row_id == "BS-A-AII1-lease")
        .unwrap()
        .amount = money("1500.00");
    let err = engine
        .preview_close_year(&input(larger), &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "STATEMENTS", "{err}");
    assert!(err.to_string().contains("BS-A-AII1-lease"), "{err}");
    assert!(err.to_string().contains("BS-A-AII1"), "{err}");
    // Without its parent row.
    let mut orphan = rows();
    orphan.retain(|row| row.row_id != "BS-A-AII1");
    let err = engine
        .preview_close_year(&input(orphan), &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "STATEMENTS", "{err}");
    assert!(err.to_string().contains("BS-A-AII1-lease"), "{err}");
    assert!(err.to_string().contains("BS-A-AII1"), "{err}");
    // With its parent and within it: accepted.
    let preview = engine
        .preview_close_year(&input(rows()), &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
}

#[test]
fn first_fiscal_year_with_earlier_retained_earnings_warns_without_blocking() {
    // Opening balances at the prior year's end carry retained earnings from an
    // earlier system (external cut-over), and the user declares the first year.
    let home = opening_2025_home();
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let warning = preview
        .warnings
        .iter()
        .find(|w| w.code == WARNING_FIRST_YEAR_PRIOR_RESULT)
        .unwrap_or_else(|| panic!("no first-year warning: {:?}", preview.warnings));
    assert!(warning.message.contains("2250"), "{}", warning.message);
    assert!(warning.message.contains("7500.00"), "{}", warning.message);
    assert_eq!(
        serde_json::to_value(
            preview
                .statements
                .as_ref()
                .unwrap()
                .comparison
                .as_ref()
                .unwrap()
        )
        .unwrap()["kind"],
        "first_fiscal_year"
    );

    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(started
        .warnings
        .iter()
        .any(|w| w.code == WARNING_FIRST_YEAR_PRIOR_RESULT));
    let run_id = started.run.run_id;
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");
    let shown = engine.show_close_year(&run_id).unwrap();
    let gate = shown.open_gate.unwrap();
    assert_eq!(gate.gate_id, "ApproveStatements");
    let gate_warning = gate
        .warnings
        .iter()
        .find(|w| w.code == WARNING_FIRST_YEAR_PRIOR_RESULT)
        .unwrap_or_else(|| panic!("no first-year warning at gate: {:?}", gate.warnings));
    assert!(
        gate_warning.message.contains("2250"),
        "{}",
        gate_warning.message
    );
    assert_eq!(
        approve(&engine, &run_id, "ApproveStatements").status,
        RunStatus::Completed
    );

    // A mid-year change of system records its opening balances inside the first
    // fiscal year; a split posting to the same account is summed, not truncated.
    let midyear = midyear_opening_home();
    let engine = open_engine(midyear.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let warning = preview
        .warnings
        .iter()
        .find(|w| w.code == WARNING_FIRST_YEAR_PRIOR_RESULT)
        .unwrap_or_else(|| panic!("no mid-year warning: {:?}", preview.warnings));
    assert!(warning.message.contains("2250"), "{}", warning.message);
    assert!(warning.message.contains("7500.00"), "{}", warning.message);
    assert!(!warning.message.contains("4500.00"), "{}", warning.message);
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(started
        .warnings
        .iter()
        .any(|w| w.code == WARNING_FIRST_YEAR_PRIOR_RESULT && w.message.contains("2250")));

    // A later distribution from retained earnings does not erase the opening
    // evidence: the warning still names the account and the opening amount.
    let cancelled = init_home();
    let ledger = Ledger::open(cancelled.path()).unwrap();
    seal_voucher(
        &ledger,
        "2025-12-31",
        "1910",
        "2250",
        "7500.00",
        "opening-retained",
    );
    seal_voucher(
        &ledger,
        "2025-12-31",
        "1910",
        "2000",
        "2500.00",
        "opening-capital",
    );
    seal_voucher(
        &ledger,
        "2026-03-01",
        "2250",
        "2741",
        "7500.00",
        "distribution",
    );
    seal_quarters(&ledger, 2026);
    let engine = open_engine(cancelled.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    let warning = preview
        .warnings
        .iter()
        .find(|w| w.code == WARNING_FIRST_YEAR_PRIOR_RESULT)
        .unwrap_or_else(|| panic!("no warning after distribution: {:?}", preview.warnings));
    assert!(warning.message.contains("2250"), "{}", warning.message);
    assert!(warning.message.contains("7500.00"), "{}", warning.message);
    let owner = warning.owner_text.replace('\u{a0}', " ");
    assert!(owner.contains(" 7 500,00 €"), "{owner}");

    // A carried loss keeps its minus sign in the owner's text, as in equity.
    let loss = init_home();
    let ledger = Ledger::open(loss.path()).unwrap();
    seal_voucher(
        &ledger,
        "2025-12-31",
        "1910",
        "2000",
        "2500.00",
        "loss-capital",
    );
    seal_voucher(
        &ledger,
        "2025-12-31",
        "2250",
        "1910",
        "500.00",
        "loss-retained",
    );
    seal_quarters(&ledger, 2026);
    let preview = open_engine(loss.path())
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    let owner = preview
        .warnings
        .iter()
        .find(|w| w.code == WARNING_FIRST_YEAR_PRIOR_RESULT)
        .unwrap_or_else(|| panic!("no warning for a loss: {:?}", preview.warnings))
        .owner_text
        .replace('\u{a0}', " ");
    assert!(owner.contains("−500,00 €"), "{owner}");
}

#[test]
fn a_dividend_on_current_assets_uses_the_new_financial_income_account_on_the_second_edition() {
    const EDITION_B: &str =
        "fi-general-2026@a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06";
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(ledger.chart_for_year(2025).unwrap().0, EDITION_B);
    assert!(ledger
        .chart_for_year(2025)
        .unwrap()
        .1
        .iter()
        .any(|account| account.id.as_str() == "8001"
            && account.name == "Muut rahoitustuotot"
            && account.kind == aggountant_model::AccountKind::Income));
    // Previous year's closing position at the turn of 2025, as an external cut-over.
    seal_voucher(
        &ledger,
        "2024-12-31",
        "1910",
        "2000",
        "2500.00",
        "open-capital",
    );
    seal_voucher(
        &ledger,
        "2024-12-31",
        "1910",
        "2250",
        "7500.00",
        "open-retained",
    );
    // Current assets: listed shares (1800), then a dividend credited to 8001.
    seal_voucher(&ledger, "2025-02-10", "1800", "1910", "2000.00", "shares");
    seal_voucher(&ledger, "2025-05-15", "1910", "8001", "300.00", "dividend");
    seal_quarters(&ledger, 2025);
    let engine = open_engine(home.path());
    let input = CloseYearInput {
        year: 2025,
        comparison: Some(ComparisonInput::Entered {
            fiscal_year: 2024,
            start: None,
            end: None,
            rows: vec![
                comparison_row("IS-1", "5000.00"),
                comparison_row("IS-8", "2000.00"),
                comparison_row("IS-9", "3000.00"),
                comparison_row("IS-11", "3000.00"),
                comparison_row("IS-15", "3000.00"),
                comparison_row("BS-A", "10000.00"),
                comparison_row("BS-A-B", "10000.00"),
                comparison_row("BS-A-BIV", "10000.00"),
                comparison_row("BS-L", "10000.00"),
                comparison_row("BS-LA", "10000.00"),
                comparison_row("BS-LAI", "2500.00"),
                comparison_row("BS-LAV", "4500.00"),
                comparison_row("BS-LAVI", "3000.00"),
            ],
        }),
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],
        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let statements = preview.statements.as_ref().unwrap();
    let income: BTreeMap<_, _> = statements
        .income
        .iter()
        .map(|row| (row.row_id.as_str(), row.amount.as_str()))
        .collect();
    assert_eq!(income.get("IS-10d").copied(), Some("300.00"), "{income:?}");
    assert_eq!(income.get("IS-15").copied(), Some("300.00"), "{income:?}");
    let balance: BTreeMap<_, _> = statements
        .balance
        .iter()
        .map(|row| (row.row_id.as_str(), row.amount.as_str()))
        .collect();
    assert_eq!(
        balance.get("BS-A-BIII2").copied(),
        Some("2000.00"),
        "{balance:?}"
    );
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    let archived: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2025/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        archived["statements"]["provenance"]["chart_version"],
        EDITION_B
    );
    assert_eq!(archived["statements"]["comparison"]["kind"], "entered");
    let archived_is10d = archived["statements"]["income"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["row_id"] == "IS-10d")
        .unwrap();
    assert_eq!(archived_is10d["amount"], "300.00");
}

#[test]
fn a_hand_kept_asset_works_with_comparison_and_warnings_on_the_second_chart_edition() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let (version, chart) = ledger.chart_for_year(2026).unwrap();
    assert_eq!(version, EDITION_B);
    assert!(chart.iter().any(|account| account.id.as_str() == "1210"));
    assert!(chart.iter().any(|account| account.id.as_str() == "1220"));
    seal_voucher(&ledger, "2026-01-05", "1910", "2000", "13000.00", "cap");
    seal_voucher(&ledger, "2026-01-05", "1150", "1910", "10000.00", "machine");
    seal_voucher(
        &ledger,
        "2026-01-05",
        "1210",
        "1910",
        "2000.00",
        "associate",
    );
    seal_voucher(
        &ledger,
        "2026-01-05",
        "1220",
        "1910",
        "1000.00",
        "receivable",
    );
    seal_quarters(&ledger, 2026);
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.assets = vec![hand_kept("10000.00", "9000.00")];
    input.corrections = vec![correction("poisto-2026", "6000", "1160", "1000.00")];
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let outside = preview
        .warnings
        .iter()
        .find(|w| w.code == WARNING_ASSET_OUTSIDE_REGISTER)
        .unwrap_or_else(|| panic!("no outside-register warning: {:?}", preview.warnings));
    for needle in ["1210", "1220", "2000.00", "1000.00"] {
        assert!(outside.message.contains(needle), "{}", outside.message);
    }
    assert_eq!(
        serde_json::to_value(
            preview
                .statements
                .as_ref()
                .unwrap()
                .comparison
                .as_ref()
                .unwrap()
        )
        .unwrap()["kind"],
        "first_fiscal_year"
    );
    let started = start_as_previewed(&engine, &input);
    assert_eq!(
        started.asset_register.assets[0].book_value_end,
        money("9000.00")
    );
    assert_eq!(
        seal_corrections_and_approve_all(&engine, &started.run.run_id, &input).status,
        RunStatus::Completed
    );

    // The next year, also on B, carries the hand-kept asset and keeps the B-only
    // balances visible in the outside-register warning beside a real comparison.
    seal_quarters(&ledger, 2027);
    let preview = engine
        .preview_close_year(&no_assets_input(2027), &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let carried = preview
        .warnings
        .iter()
        .find(|w| w.code == WARNING_ASSET_NOT_DEPRECIATED)
        .unwrap_or_else(|| panic!("no carried-asset warning: {:?}", preview.warnings));
    assert!(carried.message.contains("kone-1"), "{}", carried.message);
    assert!(carried.message.contains("9000.00"), "{}", carried.message);
    let outside = preview
        .warnings
        .iter()
        .find(|w| w.code == WARNING_ASSET_OUTSIDE_REGISTER)
        .unwrap_or_else(|| panic!("no second-year outside warning: {:?}", preview.warnings));
    for needle in ["1210", "1220"] {
        assert!(outside.message.contains(needle), "{}", outside.message);
    }
    let comparison = preview
        .statements
        .as_ref()
        .unwrap()
        .comparison
        .as_ref()
        .unwrap();
    assert_eq!(comparison.figures().unwrap().fiscal_year, 2026);
    assert_eq!(serde_json::to_value(comparison).unwrap()["kind"], "sealed");
}

#[test]
fn replaying_an_older_depreciation_line_across_chart_editions_keeps_the_sealed_comparison() {
    let home = init_legacy_a_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2025-01-05", "1910", "2000", "5000.00", "cap-2025");
        seal_voucher(
            &ledger,
            "2025-03-31",
            "1910",
            "3000",
            "1000.00",
            "sale-2025",
        );
        seal_year_quarters(&ledger, 2025);
    }
    let engine = open_engine(home.path());
    let started = engine
        .start_close_year(
            &simple_close_input(2025, Some(ComparisonInput::FirstFiscalYear)),
            &PolicySet::default(),
        )
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    let archive_2025 = home.path().join("archive/2025/tilinpaatos.json");
    let bytes_2025 = fs::read(&archive_2025).unwrap();

    write_edition_schedule(home.path(), &[(2027, "2027-01-01", EDITION_B)]);
    {
        let ledger = Ledger::open(home.path()).unwrap();
        assert_eq!(ledger.chart_for_year(2025).unwrap().0, EDITION_A);
        assert_eq!(ledger.chart_for_year(2026).unwrap().0, EDITION_A);
        assert_eq!(ledger.chart_for_year(2027).unwrap().0, EDITION_B);
        seal_voucher(
            &ledger,
            "2026-01-10",
            "1150",
            "1910",
            "100.04",
            "machine-2026",
        );
        let draft = VoucherDraft::new(
            Date::parse("2026-12-31").unwrap(),
            Date::parse("2027-01-01").unwrap(),
            "Poisto kone-1 (aineettomat-oikeudet)".into(),
            vec![
                posting("6000", "100.00", Side::Debit),
                posting("1160", "100.00", Side::Credit),
            ],
            None,
        )
        .unwrap();
        let number = seal_attributed_draft(
            &ledger,
            &draft,
            "closeyear:2026:dep:kone-1",
            2026,
            "old-run",
        );
        assert_eq!(
            ledger.voucher(number).unwrap().body.chart_version(),
            EDITION_B
        );
        seal_year_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let mut input = simple_close_input(2026, None);
    input.assets = vec![AssetInput {
        asset_id: "kone-1".into(),
        asset_class: Some("aineettomat-oikeudet".into()),
        expense_account: Some(acct("6000")),
        accumulated_account: Some(acct("1160")),
        acquisition_cost: money("1000.04"),
        book_value_start: money("100.04"),
        book_value_end: None,
    }];
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    assert_eq!(preview.depreciation[0].amount, money("100.00"));
    assert_eq!(
        preview.asset_register.assets[0].book_value_end,
        money("0.04")
    );
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(started.depreciation[0].amount, money("100.00"));
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    assert_eq!(fs::read(&archive_2025).unwrap(), bytes_2025);
    let archive_2026 = home.path().join("archive/2026/tilinpaatos.json");
    let bytes_2026 = fs::read(&archive_2026).unwrap();
    let archived_2026: serde_json::Value = serde_json::from_slice(&bytes_2026).unwrap();
    assert_eq!(
        archived_2026["statements"]["provenance"]["chart_version"],
        EDITION_A
    );
    assert_eq!(archived_2026["statements"]["result"], "-100.00");
    assert_eq!(archived_2026["statements"]["comparison"]["kind"], "sealed");
    assert_eq!(
        archived_2026["statements"]["comparison"]["fiscal_year"],
        2025
    );

    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_year_quarters(&ledger, 2027);
    }
    let started = engine
        .start_close_year(&simple_close_input(2027, None), &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    assert_eq!(fs::read(&archive_2025).unwrap(), bytes_2025);
    assert_eq!(fs::read(&archive_2026).unwrap(), bytes_2026);
    let archived_2027: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2027/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        archived_2027["statements"]["provenance"]["chart_version"],
        EDITION_B
    );
    let comparison = &archived_2027["statements"]["comparison"];
    assert_eq!(comparison["kind"], "sealed");
    assert_eq!(comparison["fiscal_year"], 2026);
    assert_eq!(comparison["result"], archived_2026["statements"]["result"]);
    for statement in ["income", "balance"] {
        let sealed_rows = archived_2026["statements"][statement].as_array().unwrap();
        let compared_rows = comparison[statement].as_array().unwrap();
        for sealed_row in sealed_rows {
            let id = sealed_row["row_id"].as_str().unwrap();
            let compared = compared_rows
                .iter()
                .find(|row| row["row_id"] == id)
                .unwrap_or_else(|| panic!("{statement} row {id} missing from comparison"));
            assert_eq!(compared["amount"], sealed_row["amount"], "{statement} {id}");
        }
    }
}

#[test]
fn statements_without_a_comparison_cannot_be_approved() {
    let home = opening_2025_home();
    let engine = open_engine(home.path());
    let input = entered_input(entered_2025_rows());
    let run_id = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    approve(&engine, &run_id, "ApproveAdjustments");
    approve(&engine, &run_id, "ApproveTaseErittelyt");
    approve(&engine, &run_id, "ApproveLiitetiedot");
    let path = state_path(home.path(), &run_id);
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["statements"]
        .as_object_mut()
        .unwrap()
        .remove("comparison");
    fs::write(&path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();
    let err = engine
        .answer_close_year(&run_id, "ApproveStatements", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "JOURNAL_CORRUPT", "{err}");
    assert!(
        err.to_string().contains("no previous-year comparison"),
        "{err}"
    );
    assert_eq!(
        Ledger::open(home.path())
            .unwrap()
            .fiscal_year_view(2026)
            .unwrap()
            .state,
        FiscalYearState::Open
    );
}

#[test]
fn entered_comparison_checks_the_opening_voucher_inside_the_closing_year() {
    let home = midyear_opening_home();
    let engine = open_engine(home.path());
    let input = entered_input(entered_2025_rows());
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    assert!(!preview.comparison_missing);
    let statements = preview.statements.as_ref().unwrap();
    let comparison = statements.comparison.as_ref().unwrap();
    assert_eq!(serde_json::to_value(comparison).unwrap()["kind"], "entered");
    let figures = comparison.figures().unwrap();
    assert!(
        figures.message.is_none(),
        "the opening voucher inside the closing year was compared: {:?}",
        figures.message
    );

    // A balanced previous year that disagrees with the opening voucher on the
    // first day of the closing year is refused naming the row.
    let mut wrong_bank = entered_2025_rows();
    for row in &mut wrong_bank {
        match row.row_id.as_str() {
            "BS-A-BIV" | "BS-A-B" | "BS-A" | "BS-L" | "BS-LA" => {
                row.amount = money("9000.00");
            }
            "BS-LAV" => row.amount = money("3500.00"),
            _ => {}
        }
    }
    let err = engine
        .preview_close_year(&entered_input(wrong_bank), &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "STATEMENTS", "{err}");
    assert!(err.to_string().contains("BS-A-BIV"), "{err}");
    assert!(err.to_string().contains("opening balances"), "{err}");

    // The comparison's own result row is still checked too.
    let mut wrong_result = entered_2025_rows();
    for row in &mut wrong_result {
        if row.row_id == "BS-LAVI" {
            row.amount = money("2500.00");
        }
    }
    let err = engine
        .preview_close_year(&entered_input(wrong_result), &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "STATEMENTS", "{err}");
    assert!(err.to_string().contains("BS-LAVI"), "{err}");

    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    let archived: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archived["statements"]["comparison"]["kind"], "entered");
    assert!(archived["statements"]["comparison"]
        .get("message")
        .is_none());
}

#[test]
fn sealed_previous_year_with_unprojectable_layout_requires_entered_comparison() {
    let home = init_legacy_a_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2025-01-01", "1910", "2250", "4500.00", "retained");
        seal_voucher(&ledger, "2025-01-01", "1910", "2000", "2500.00", "capital");
        seal_voucher(&ledger, "2025-03-01", "1910", "3000", "5000.00", "sale");
        seal_voucher(&ledger, "2025-06-01", "1910", "8010", "2000.00", "dividend");
        seal_voucher(&ledger, "2025-09-01", "7690", "1910", "3000.00", "expense");
        seal_year_quarters(&ledger, 2025);
        let data = ledger.fiscal_year_data(2025).unwrap();
        let legacy_provenance = aggountant_domain::StatementProvenance {
            chart_version: ledger.chart_for_year(2025).unwrap().0,
            policy_set: PolicySet::default().id,
            kpa_policy_version: aggountant_domain::kpa_policy_version().to_string(),
        };
        let legacy = aggountant_domain::compute_statements(
            &data.fiscal_year,
            data.opening_balance.as_ref(),
            &data.vouchers,
            &data.chart,
            aggountant_domain::kpa_policy(),
            legacy_provenance,
        )
        .unwrap();
        ledger
            .seal_year(
                2025,
                &legacy.statements_hash(),
                &AssetRegister::default(),
                "old-run",
                "test",
            )
            .unwrap();
        seal_year_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let missing = simple_close_input(2026, None);
    let preview = engine
        .preview_close_year(&missing, &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    assert!(preview.comparison_missing);
    let blocker = preview
        .blockers
        .iter()
        .find(|b| b.starts_with("comparison-required:"))
        .unwrap_or_else(|| panic!("no comparison blocker: {:?}", preview.blockers));
    assert!(blocker.contains("8010"), "{blocker}");
    assert!(blocker.contains("entered"), "{blocker}");
    assert!(preview.statements.is_some());
    assert!(preview.statements.as_ref().unwrap().comparison.is_none());
    let err = engine
        .start_close_year(&missing, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "STATEMENTS", "{err}");
    assert!(err.to_string().contains("8010"), "{err}");
    assert!(err.to_string().contains("entered"), "{err}");

    let entered_rows = vec![
        comparison_row("IS-1", "5000.00"),
        comparison_row("IS-8", "3000.00"),
        comparison_row("IS-9", "2000.00"),
        comparison_row("IS-10d", "2000.00"),
        comparison_row("IS-11", "4000.00"),
        comparison_row("IS-15", "4000.00"),
        comparison_row("BS-A", "11000.00"),
        comparison_row("BS-A-B", "11000.00"),
        comparison_row("BS-A-BIV", "11000.00"),
        comparison_row("BS-L", "11000.00"),
        comparison_row("BS-LA", "11000.00"),
        comparison_row("BS-LAI", "2500.00"),
        comparison_row("BS-LAV", "4500.00"),
        comparison_row("BS-LAVI", "4000.00"),
    ];
    let input = entered_input(entered_rows);
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    assert_eq!(
        serde_json::to_value(
            preview
                .statements
                .as_ref()
                .unwrap()
                .comparison
                .as_ref()
                .unwrap()
        )
        .unwrap()["kind"],
        "entered"
    );
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    let archived: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archived["statements"]["comparison"]["kind"], "entered");
    assert_eq!(archived["statements"]["comparison"]["result"], "4000.00");
}

#[test]
fn income_tax_vector_t1_is_computed_bound_and_booked_on_edition_b_accounts() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-02", "1910", "2000", "100000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "80000.00", "sale");
        for (index, (account, amount)) in [
            ("4400", "8000.00"),
            ("7000", "6000.00"),
            ("7690", "1800.00"),
            ("7720", "2400.00"),
            ("7750", "1200.00"),
            ("7790", "240.00"),
            ("8900", "11400.00"),
        ]
        .into_iter()
        .enumerate()
        {
            seal_voucher(
                &ledger,
                "2026-12-20",
                account,
                "1910",
                amount,
                &format!("expense-{index}"),
            );
        }
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.income_tax = Some(IncomeTaxInput {
        differences: vec![IncomeTaxDifferenceInput {
            kind: IncomeTaxDifferenceKind::NonDeductible,
            amount: money("0.00"),
            account: Some(acct("7790")),
            reason: "Bank fees are deductible".into(),
        }],
        ..IncomeTaxInput::default()
    });
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let Some(StatementIncomeTax::Computed(computation)) = &preview.income_tax else {
        panic!("expected a computed income tax: {:?}", preview.income_tax);
    };
    assert_eq!(computation.tax, "12072.00");
    assert_eq!(computation.taxable_income, "60360.00");
    assert_eq!(computation.prepayments, "11400.00");
    let entry = computation.proposed_entry.clone().unwrap();
    assert_eq!(entry.amount, "672.00");
    assert_eq!(entry.debit_account, "8900");
    assert_eq!(entry.credit_account, "2761");
    let statements = preview.statements.as_ref().unwrap();
    assert_eq!(statements.result, "48288.00");
    assert_eq!(statements.income_tax, preview.income_tax);

    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    let gate = engine.show_close_year(&run_id).unwrap().open_gate.unwrap();
    let GateContent::Adjustments(adjustments) = gate.content else {
        panic!("expected adjustments gate");
    };
    assert_eq!(adjustments.income_tax, preview.income_tax);
    assert_eq!(approve_all(&engine, &run_id).status, RunStatus::Completed);

    let ledger = Ledger::open(home.path()).unwrap();
    let voucher = ledger
        .voucher_by_natural_key("closeyear:2026:tax")
        .unwrap()
        .expect("tax voucher sealed");
    let postings: Vec<(&str, String, Side)> = voucher
        .body
        .postings()
        .iter()
        .map(|p| {
            (
                p.account.as_str(),
                p.amount.amount_str().to_string(),
                p.side,
            )
        })
        .collect();
    assert_eq!(
        postings,
        vec![
            ("8900", "672.00".to_string(), Side::Debit),
            ("2761", "672.00".to_string(), Side::Credit)
        ]
    );
    assert_eq!(
        ledger
            .adjustment_attribution(voucher.number)
            .unwrap()
            .unwrap()
            .effective_year,
        2026
    );
    let archived: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archived["statements"]["result"], "48288.00");
    assert_eq!(archived["statements"]["income_tax"]["kind"], "computed");
    assert_eq!(archived["statements"]["income_tax"]["tax"], "12072.00");
    assert_eq!(
        archived["statements"]["income_tax"]["rounding"]["status"],
        "assumption"
    );
    assert_eq!(
        archived["statements"]["income_tax"]["proposed_entry"]["credit_account"],
        "2761"
    );
}

#[test]
fn income_tax_uses_balances_after_accrual_and_correction_in_preview_and_real_run() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-02", "1910", "2000", "100000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "10000.00", "sale");
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.income_tax = None;
    input.accruals = vec![AccrualInput {
        accrual_id: "rent".into(),
        description: "Rent accrual".into(),
        debit_account: acct("7000"),
        credit_account: acct("2760"),
        amount: money("1000.00"),
    }];
    input.corrections = vec![CorrectionInput {
        correction_id: "expense".into(),
        description: "Missing expense".into(),
        debit_account: acct("4400"),
        credit_account: acct("2760"),
        amount: money("1000.00"),
    }];
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let Some(StatementIncomeTax::Computed(computation)) = &preview.income_tax else {
        panic!("expected computed tax");
    };
    assert_eq!(computation.taxable_income, "8000.00");
    assert_eq!(computation.tax, "1600.00");
    assert_eq!(preview.statements.as_ref().unwrap().result, "6400.00");

    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    engine
        .seal_close_year_correction(&run_id, "expense")
        .unwrap();
    assert_eq!(approve_all(&engine, &run_id).status, RunStatus::Completed);
    let archived: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archived["statements"]["result"], "6400.00");
    assert_eq!(archived["statements"]["income_tax"]["tax"], "1600.00");
    let ledger = Ledger::open(home.path()).unwrap();
    let tax = ledger
        .voucher_by_natural_key("closeyear:2026:tax")
        .unwrap()
        .unwrap();
    assert_eq!(tax.body.postings()[0].amount.amount_str(), "1600.00");
}

#[test]
fn a_general_account_is_asked_about_by_name_in_the_dry_run_and_start_refuses() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-02", "1910", "2000", "10000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "1000.00", "sale");
        seal_voucher(&ledger, "2026-04-30", "7790", "1910", "240.00", "fees");
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.income_tax = None;
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    let asked: Vec<&String> = preview
        .blockers
        .iter()
        .filter(|blocker| blocker.contains("income-tax-input-required"))
        .collect();
    assert_eq!(asked.len(), 1, "{:?}", preview.blockers);
    assert!(asked[0].contains("7790"), "{}", asked[0]);
    assert!(asked[0].contains("Muut liikekulut"), "{}", asked[0]);
    let err = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    assert!(err.to_string().contains("7790"), "{err}");

    input.income_tax = Some(IncomeTaxInput {
        differences: vec![IncomeTaxDifferenceInput {
            kind: IncomeTaxDifferenceKind::NonDeductible,
            amount: money("100.00"),
            account: Some(acct("7790")),
            reason: "Non-deductible part of general expenses".into(),
        }],
        ..IncomeTaxInput::default()
    });
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let Some(StatementIncomeTax::Computed(computation)) = &preview.income_tax else {
        panic!("expected computed tax");
    };
    assert_eq!(computation.taxable_income, "860.00");
    assert_eq!(computation.tax, "172.00");
}

#[test]
fn a_loss_year_gives_no_tax_and_the_next_year_uses_the_loss_and_lower_rate() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-02", "1910", "2000", "50000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "30000.00", "sale");
        for (index, (account, amount)) in [
            ("4400", "20000.00"),
            ("7000", "6000.00"),
            ("7690", "4000.00"),
            ("7720", "2400.00"),
            ("7750", "1200.00"),
            ("7400", "400.00"),
        ]
        .into_iter()
        .enumerate()
        {
            seal_voucher(
                &ledger,
                "2026-12-20",
                account,
                "1910",
                amount,
                &format!("loss-expense-{index}"),
            );
        }
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.income_tax = None;
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let Some(StatementIncomeTax::Computed(computation)) = &preview.income_tax else {
        panic!("expected computed tax");
    };
    assert_eq!(computation.taxable_income, "-3800.00");
    assert_eq!(computation.tax, "0.00");
    assert_eq!(computation.new_loss_carryforward, "3800.00");
    assert_eq!(computation.loss_carryforward_expires_after_year, Some(2051));
    assert!(computation.proposed_entry.is_none());
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    let archived: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archived["statements"]["result"], "-4000.00");
    assert_eq!(
        archived["statements"]["income_tax"]["new_loss_carryforward"],
        "3800.00"
    );
    let ledger = Ledger::open(home.path()).unwrap();
    assert!(ledger
        .voucher_by_natural_key("closeyear:2026:tax")
        .unwrap()
        .is_none());

    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(
            &ledger,
            "2027-03-31",
            "1910",
            "3020",
            "60000.00",
            "sale-2027",
        );
        seal_quarters(&ledger, 2027);
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2027);
    input.comparison = None;
    input.income_tax = Some(IncomeTaxInput {
        losses: vec![IncomeTaxLossInput {
            year: 2026,
            amount: money("3800.00"),
            ownership_change: Some(OwnershipChange::None),
        }],
        ..IncomeTaxInput::default()
    });
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let Some(StatementIncomeTax::Computed(computation)) = &preview.income_tax else {
        panic!("expected computed tax");
    };
    assert_eq!(computation.rate_percent, "18");
    assert_eq!(computation.taxable_income_before_losses, "60000.00");
    assert_eq!(computation.losses_used, "3800.00");
    assert_eq!(computation.taxable_income, "56200.00");
    assert_eq!(computation.tax, "10116.00");
    assert_eq!(
        computation.proposed_entry.as_ref().unwrap().amount,
        "10116.00"
    );
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
}

#[test]
fn a_hand_booked_tax_entry_is_compared_and_no_second_tax_voucher_is_booked() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-02", "1910", "2000", "100000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "10000.00", "sale");
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.income_tax = None;
    input.corrections = vec![CorrectionInput {
        correction_id: "tax-hand".into(),
        description: "Hand-booked tax accrual".into(),
        debit_account: acct("8900"),
        credit_account: acct("2761"),
        amount: money("1500.00"),
    }];
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let Some(StatementIncomeTax::Computed(computation)) = &preview.income_tax else {
        panic!("expected computed comparison");
    };
    let hand = computation.hand_booked.clone().unwrap();
    assert_eq!(hand.booked_tax, "1500.00");
    assert_eq!(hand.difference, "500.00");
    assert!(computation.proposed_entry.is_none());
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    engine
        .seal_close_year_correction(&run_id, "tax-hand")
        .unwrap();
    assert_eq!(approve_all(&engine, &run_id).status, RunStatus::Completed);
    let ledger = Ledger::open(home.path()).unwrap();
    assert!(ledger
        .voucher_by_natural_key("closeyear:2026:tax")
        .unwrap()
        .is_none());
    let archived: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        archived["statements"]["income_tax"]["hand_booked"]["difference"],
        "500.00"
    );
    assert_eq!(archived["statements"]["result"], "8500.00");
}

#[test]
fn a_manual_tax_choice_and_the_first_chart_edition_say_the_program_did_not_compute_it() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-02", "1910", "2000", "10000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "1000.00", "sale");
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.income_tax = Some(IncomeTaxInput::not_computed());
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let Some(StatementIncomeTax::NotComputed { message }) = &preview.income_tax else {
        panic!("expected not computed: {:?}", preview.income_tax);
    };
    assert!(message.contains("did not compute"), "{message}");
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    let ledger = Ledger::open(home.path()).unwrap();
    assert!(ledger
        .voucher_by_natural_key("closeyear:2026:tax")
        .unwrap()
        .is_none());
    let archived: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archived["statements"]["income_tax"]["kind"], "not_computed");
    assert!(archived["statements"]["income_tax"]["message"]
        .as_str()
        .unwrap()
        .contains("did not compute"));

    let home_a = init_legacy_a_home();
    {
        let ledger = Ledger::open(home_a.path()).unwrap();
        seal_voucher(&ledger, "2026-01-02", "1910", "2000", "10000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "1000.00", "sale");
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home_a.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.income_tax = None;
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let Some(StatementIncomeTax::NotComputed { message }) = &preview.income_tax else {
        panic!("expected not computed on A: {:?}", preview.income_tax);
    };
    assert!(message.contains("did not compute"), "{message}");
    assert!(message.contains("chart edition"), "{message}");
    input.income_tax = Some(IncomeTaxInput::default());
    let err = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "INCOME_TAX_UNAVAILABLE");
    assert!(err.to_string().contains("correction"), "{err}");
    input.income_tax = None;
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
}

#[test]
fn a_year_without_a_confirmed_rate_is_refused_before_a_run_is_created() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2025-01-02", "1910", "2000", "10000.00", "cap");
        seal_voucher(&ledger, "2025-03-31", "1910", "3020", "1000.00", "sale");
        seal_quarters(&ledger, 2025);
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2025);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.income_tax = None;
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap_err();
    assert_eq!(preview.error_code(), "INCOME_TAX_RATE_UNCONFIRMED");
    let start = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap_err();
    assert_eq!(start.error_code(), "INCOME_TAX_RATE_UNCONFIRMED");
    let runs = home.path().join("process/runs");
    assert_eq!(std::fs::read_dir(runs).map_or(0, |d| d.count()), 0);
}

#[test]
fn a_rerun_after_a_rejected_run_reuses_the_same_tax_voucher_and_does_not_book_twice() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-02", "1910", "2000", "100000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "10000.00", "sale");
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let input = {
        let mut input = no_assets_input(2026);
        input.comparison = Some(ComparisonInput::FirstFiscalYear);
        input.income_tax = None;
        input
    };
    let first = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let first_id = first.run.run_id.clone();
    approve(&engine, &first_id, "ApproveAdjustments");
    engine
        .answer_close_year(&first_id, "ApproveTaseErittelyt", "reject")
        .unwrap();
    let second = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &second.run.run_id).status,
        RunStatus::Completed
    );
    let ledger = Ledger::open(home.path()).unwrap();
    let tax_vouchers = ledger
        .year_vouchers(2026)
        .unwrap()
        .into_iter()
        .filter(|v| {
            v.postings()
                .iter()
                .any(|p| p.account.as_str() == "2761" && p.amount.amount_str() == "2000.00")
        })
        .count();
    assert_eq!(
        tax_vouchers, 1,
        "the tax voucher is booked once across runs"
    );
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn a_short_fiscal_year_ending_in_2026_uses_tax_year_2026_even_started_in_2025() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        ledger
            .define_fiscal_year(
                Date::parse("2025-07-01").unwrap(),
                Date::parse("2026-06-30").unwrap(),
                "test",
            )
            .unwrap();
        seal_voucher(&ledger, "2025-08-02", "1910", "2000", "10000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "10000.00", "sale");
        for period in ledger.year_close_periods(2026).unwrap() {
            let authority = ledger
                .begin_close(&period, &format!("cp-{period}"), "test")
                .unwrap();
            ledger.seal_period(&period, &authority, "test").unwrap();
        }
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.income_tax = None;
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let Some(StatementIncomeTax::Computed(computation)) = &preview.income_tax else {
        panic!("expected computed tax");
    };
    assert_eq!(computation.tax_year, 2026);
    assert_eq!(computation.rate_percent, "20");
    assert_eq!(computation.tax, "2000.00");
    assert_eq!(
        preview
            .statements
            .as_ref()
            .unwrap()
            .period
            .as_ref()
            .unwrap()
            .start,
        Date::parse("2025-07-01").unwrap()
    );
}

#[test]
fn a_rejected_run_keeps_its_sealed_tax_entry_and_closes_with_a_tax_correction() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-02", "1910", "2000", "100000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "10000.00", "sale");
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let input = {
        let mut input = no_assets_input(2026);
        input.comparison = Some(ComparisonInput::FirstFiscalYear);
        input.income_tax = None;
        input
    };
    let first = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let first_id = first.run.run_id.clone();
    approve(&engine, &first_id, "ApproveAdjustments");
    engine
        .answer_close_year(&first_id, "ApproveTaseErittelyt", "reject")
        .unwrap();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        assert!(ledger
            .voucher_by_natural_key("closeyear:2026:tax")
            .unwrap()
            .is_some());
    }

    // The new run sees a missing expense (tax 1,800.00 instead of the sealed
    // 2,000.00) and gives the reversal as a correction; the sealed tax voucher
    // stays untouched and the computation reports a zero difference.
    let mut second = input.clone();
    second.corrections = vec![
        CorrectionInput {
            correction_id: "missing-expense".into(),
            description: "Missing deductible expense".into(),
            debit_account: acct("7000"),
            credit_account: acct("2760"),
            amount: money("1000.00"),
        },
        CorrectionInput {
            correction_id: "tax-reversal".into(),
            description: "Reverse overbooked tax".into(),
            debit_account: acct("2761"),
            credit_account: acct("8900"),
            amount: money("200.00"),
        },
    ];
    let preview = engine
        .preview_close_year(&second, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let Some(StatementIncomeTax::Computed(computation)) = &preview.income_tax else {
        panic!("expected computed comparison");
    };
    assert_eq!(computation.tax, "1800.00");
    assert_eq!(computation.prepayments, "0.00");
    let hand = computation.hand_booked.clone().unwrap();
    assert_eq!(hand.booked_tax, "1800.00");
    assert_eq!(hand.difference, "0.00");
    assert!(computation.proposed_entry.is_none());

    let second_started = engine
        .start_close_year(&second, &PolicySet::default())
        .unwrap();
    let run_id = second_started.run.run_id.clone();
    engine
        .seal_close_year_correction(&run_id, "missing-expense")
        .unwrap();
    engine
        .seal_close_year_correction(&run_id, "tax-reversal")
        .unwrap();
    assert_eq!(approve_all(&engine, &run_id).status, RunStatus::Completed);
    let ledger = Ledger::open(home.path()).unwrap();
    let tax_vouchers = ledger
        .year_vouchers(2026)
        .unwrap()
        .into_iter()
        .filter(|v| {
            v.postings()
                .iter()
                .any(|p| p.account.as_str() == "2761" && p.amount.amount_str() == "2000.00")
        })
        .count();
    assert_eq!(
        tax_vouchers, 1,
        "the original tax voucher stays the only one"
    );
    let archived: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(archived["statements"]["result"], "7200.00");
    assert_eq!(
        archived["statements"]["income_tax"]["hand_booked"]["difference"],
        "0.00"
    );
}

#[test]
fn books_changed_while_the_adjustments_gate_is_open_refuse_the_stale_tax() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-02", "1910", "2000", "100000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "10000.00", "sale");
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.income_tax = None;
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();

    {
        let ledger = Ledger::open(home.path()).unwrap();
        let q4 = PeriodId::new(2026, 4).unwrap();
        let authority = ledger.acquire_authority(&q4, "cp-2026-4").unwrap();
        ledger
            .reopen_period(
                &q4,
                &authority,
                aggountant_ledger::PeriodState::Open,
                "test",
            )
            .unwrap();
        seal_voucher(
            &ledger,
            "2026-11-15",
            "7000",
            "2760",
            "1000.00",
            "late-expense",
        );
        let authority = ledger.begin_close(&q4, "cp2-2026-4", "test").unwrap();
        ledger.seal_period(&q4, &authority, "test").unwrap();
    }

    let err = engine
        .answer_close_year(&run_id, "ApproveAdjustments", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    assert!(err.to_string().contains("income tax calculation"), "{err}");
    let ledger = Ledger::open(home.path()).unwrap();
    assert!(ledger
        .voucher_by_natural_key("closeyear:2026:tax")
        .unwrap()
        .is_none());
}

#[test]
fn a_mixed_prepayment_voucher_is_not_mistaken_for_a_hand_tax_entry() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-02", "1910", "2000", "100000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "10000.00", "sale");
        let date = Date::parse("2026-09-30").unwrap();
        let draft = VoucherDraft::new(
            date,
            date,
            "Mixed prepayment voucher with last year's residual tax".into(),
            vec![
                posting("2761", "500.00", Side::Debit),
                posting("8900", "1000.00", Side::Debit),
                posting("1910", "1500.00", Side::Credit),
            ],
            None,
        )
        .unwrap();
        ledger
            .seal(
                &draft,
                &SealRequest {
                    natural_key: "mixed-prepayment".into(),
                    actor: "test".into(),
                    policy_set: PolicySet::default(),
                },
            )
            .unwrap();
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.income_tax = None;
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let Some(StatementIncomeTax::Computed(computation)) = &preview.income_tax else {
        panic!("expected computed tax");
    };
    assert!(computation.hand_booked.is_none());
    assert_eq!(computation.prepayments, "1000.00");
    assert_eq!(computation.tax, "2000.00");
    let entry = computation.proposed_entry.clone().unwrap();
    assert_eq!(entry.amount, "1000.00");
    assert_eq!(entry.credit_account, "2761");
}

#[test]
fn negative_equity_warning_includes_the_proposed_income_tax() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        // Equity before tax is 500 (capital 1 000 and retained deficit 5 500 plus
        // the year's 5 000 result); the proposed 1 000 tax turns it to -500.
        seal_voucher(&ledger, "2026-01-02", "1910", "2000", "1000.00", "cap");
        seal_voucher(&ledger, "2026-01-02", "2250", "1910", "5500.00", "deficit");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "10000.00", "sale");
        seal_voucher(&ledger, "2026-04-30", "7000", "1910", "5000.00", "expense");
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.income_tax = None;
    let preview = engine
        .preview_close_year(&input, &PolicySet::default())
        .unwrap();
    assert!(preview.would_start, "{:?}", preview.blockers);
    let Some(StatementIncomeTax::Computed(computation)) = &preview.income_tax else {
        panic!("expected computed tax");
    };
    assert_eq!(computation.tax, "1000.00");
    let warning = preview
        .warnings
        .iter()
        .find(|warning| warning.code == WARNING_NEGATIVE_EQUITY)
        .unwrap_or_else(|| panic!("no negative-equity warning: {:?}", preview.warnings));
    assert!(warning.message.contains("-500.00"), "{}", warning.message);
}

#[test]
fn not_computed_after_a_rejected_run_does_not_accept_the_earlier_tax_voucher() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(&ledger, "2026-01-02", "1910", "2000", "100000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3020", "10000.00", "sale");
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    input.income_tax = None;
    let first = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let first_id = first.run.run_id.clone();
    approve(&engine, &first_id, "ApproveAdjustments");
    engine
        .answer_close_year(&first_id, "ApproveTaseErittelyt", "reject")
        .unwrap();

    let mut manual = input.clone();
    manual.income_tax = Some(IncomeTaxInput::not_computed());
    manual.corrections = vec![CorrectionInput {
        correction_id: "manual-tax".into(),
        description: "Manual tax given as a correction".into(),
        debit_account: acct("8900"),
        credit_account: acct("2761"),
        amount: money("1800.00"),
    }];
    let preview = engine
        .preview_close_year(&manual, &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    assert!(
        preview
            .blockers
            .iter()
            .any(|blocker| blocker.contains("closeyear:2026:tax")),
        "{:?}",
        preview.blockers
    );
    let err = engine
        .start_close_year(&manual, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_YEAR_BLOCKED", "{err}");
    assert!(err.to_string().contains("computed mode"), "{err}");
}

// --- year-end document draft (slice 1) -------------------------------------

fn seal_signed_table(ledger: &Ledger, date: &str, key: &str, entries: &[(&str, &str)]) {
    use rust_decimal::Decimal;
    let mut total = Decimal::ZERO;
    let mut postings = Vec::new();
    for (account, signed_text) in entries {
        let signed = signed_text.parse::<Decimal>().unwrap();
        total += signed;
        if signed > Decimal::ZERO {
            postings.push(posting(
                account,
                &aggountant_domain::statement_amount_str(signed),
                Side::Debit,
            ));
        } else if signed < Decimal::ZERO {
            postings.push(posting(
                account,
                &aggountant_domain::statement_amount_str(-signed),
                Side::Credit,
            ));
        }
    }
    assert_eq!(total, Decimal::ZERO, "fixture voucher {key} must balance");
    let d = Date::parse(date).unwrap();
    let draft = VoucherDraft::new(d, d, key.to_string(), postings, None).unwrap();
    ledger
        .seal(
            &draft,
            &SealRequest {
                natural_key: key.to_string(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap();
}

fn seal_signed_table_flag(
    ledger: &Ledger,
    date: &str,
    key: &str,
    entries: &[(&str, &str)],
    opening_balance: bool,
) {
    use rust_decimal::Decimal;
    let mut total = Decimal::ZERO;
    let mut postings = Vec::new();
    for (account, signed_text) in entries {
        let signed = signed_text.parse::<Decimal>().unwrap();
        total += signed;
        if signed > Decimal::ZERO {
            postings.push(posting(
                account,
                &aggountant_domain::statement_amount_str(signed),
                Side::Debit,
            ));
        } else if signed < Decimal::ZERO {
            postings.push(posting(
                account,
                &aggountant_domain::statement_amount_str(-signed),
                Side::Credit,
            ));
        }
    }
    assert_eq!(total, Decimal::ZERO, "fixture voucher {key} must balance");
    let d = Date::parse(date).unwrap();
    let draft = VoucherDraft::new(d, d, key.to_string(), postings, None)
        .unwrap()
        .with_opening_balance(opening_balance);
    ledger
        .seal(
            &draft,
            &SealRequest {
                natural_key: key.to_string(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap();
}

fn stated_asset(id: &str, cost: &str, start: &str, end: &str) -> AssetInput {
    AssetInput {
        asset_id: id.into(),
        asset_class: None,
        expense_account: None,
        accumulated_account: None,
        acquisition_cost: money(cost),
        book_value_start: money(start),
        book_value_end: Some(money(end)),
    }
}

/// What each company carried over from 2024, when its books were kept elsewhere.
const SHORT_OPENING: &[(&str, &str)] = &[
    ("1910", "12500.00"),
    ("2000", "-2500.00"),
    ("2250", "-10000.00"),
];

const LONG_OPENING: &[(&str, &str)] = &[
    ("1910", "56437.95"),
    ("2000", "-8000.00"),
    ("2050", "-30000.00"),
    ("2250", "-18437.95"),
];

fn opening_comparison(cash: &str, components: &[(&str, &str)]) -> ComparisonInput {
    let mut rows = vec![
        comparison_row("IS-15", "0.00"),
        comparison_row("BS-A", cash),
        comparison_row("BS-A-B", cash),
        comparison_row("BS-A-BIV", cash),
        comparison_row("BS-L", cash),
        comparison_row("BS-LA", cash),
    ];
    rows.extend(components.iter().map(|(row, v)| comparison_row(row, v)));
    ComparisonInput::Entered {
        fiscal_year: 2024,
        start: None,
        end: None,
        rows,
    }
}

/// The year's ordinary other expenses, one voucher a month from January.
fn seal_monthly_costs(ledger: &Ledger, amounts: &[&str]) {
    for (i, amount) in amounts.iter().enumerate() {
        let month = i + 1;
        seal_signed_table(
            ledger,
            &format!("2026-{month:02}-28"),
            &format!("Muut kulut {month}/2026"),
            &[("7690", amount), ("1910", &format!("-{amount}"))],
        );
    }
}

const SHORT_2025: &[(&str, &str)] = &[
    ("1700", "6275.00"),
    ("1910", "11500.00"),
    ("2761", "-3500.00"),
    ("2700", "-275.00"),
    ("3020", "-64000.00"),
    ("4400", "33000.00"),
    ("7690", "13500.00"),
    ("8900", "3500.00"),
];

const SHORT_2026: &[(&str, &str)] = &[
    ("1700", "3055.00"),
    ("1910", "56770.00"),
    ("2761", "500.00"),
    ("2700", "275.00"),
    ("3020", "-80000.00"),
    ("4400", "8000.00"),
    ("8900", "11400.00"),
];

const LONG_2025: &[(&str, &str)] = &[
    ("1030", "6300.00"),
    ("1100", "18400.00"),
    ("1120", "150000.00"),
    ("1130", "-43800.00"),
    ("1150", "200000.00"),
    ("1160", "-78075.47"),
    ("1230", "2000.00"),
    ("1500", "47695.10"),
    ("1510", "20980.00"),
    ("1520", "22046.80"),
    ("1700", "168236.18"),
    ("1710", "4000.00"),
    ("1711", "8000.00"),
    ("1750", "7902.75"),
    ("1910", "-7522.89"),
    ("2600", "-36000.00"),
    ("2500", "-178000.00"),
    ("2620", "-8600.00"),
    ("2700", "-171476.40"),
    ("2740", "-58902.13"),
    ("2760", "-83179.99"),
    ("3020", "-1318240.10"),
    ("4200", "-6512.40"),
    ("3900", "-3000.00"),
    ("4000", "441287.66"),
    ("4110", "-4105.25"),
    ("4400", "96402.75"),
    ("5000", "398204.00"),
    ("5400", "68491.09"),
    ("5500", "12650.87"),
    ("6000", "46214.80"),
    ("7690", "262881.32"),
    ("8000", "-84.90"),
    ("8300", "15806.21"),
];

const LONG_2026_VOUCHER: &[(&str, &str)] = &[
    ("1030", "-2100.00"),
    ("1130", "-6200.00"),
    ("1160", "-25606.13"),
    ("1500", "-9582.50"),
    ("1510", "-9640.00"),
    ("1520", "-4584.45"),
    ("1700", "-4064.24"),
    ("1711", "-4000.00"),
    ("1730", "3148.26"),
    ("1750", "-1661.25"),
    ("1910", "117650.05"),
    ("2500", "36000.00"),
    ("2620", "-3800.00"),
    ("2700", "12742.12"),
    ("2740", "-5416.64"),
    ("2760", "5672.78"),
    ("3020", "-1124612.75"),
    ("4200", "14224.45"),
    ("3900", "-8400.00"),
    ("4000", "402763.18"),
    ("4110", "9582.50"),
    ("4400", "118296.40"),
    ("5000", "361480.00"),
    ("5400", "62138.41"),
    ("5500", "11231.96"),
    ("6000", "38919.03"),
    ("8000", "-118.62"),
    ("8300", "15937.44"),
];

fn long_assets_2025() -> Vec<AssetInput> {
    vec![
        stated_asset("intangible-1", "6300.00", "6300.00", "6300.00"),
        stated_asset("building-1", "150000.00", "106200.00", "106200.00"),
        stated_asset("machinery-1", "200000.00", "121924.53", "121924.53"),
    ]
}

fn long_assets_2026() -> Vec<AssetInput> {
    vec![
        stated_asset("intangible-1", "6300.00", "6300.00", "4200.00"),
        stated_asset("building-1", "150000.00", "106200.00", "100000.00"),
        stated_asset("machinery-1", "200000.00", "121924.53", "96318.40"),
    ]
}

fn seed_short_example() -> (tempfile::TempDir, CloseYearInput) {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(&ledger, "2024-12-31", "Avaava tase", SHORT_OPENING);
        seal_signed_table(&ledger, "2025-12-31", "Vuosi 2025", SHORT_2025);
        seal_quarters(&ledger, 2025);
    }
    let engine = open_engine(home.path());
    let mut prior = no_assets_input(2025);
    prior.comparison = Some(opening_comparison(
        "12500.00",
        &[("BS-LAI", "2500.00"), ("BS-LAV", "10000.00")],
    ));
    prior.maturity = all_current_schedule(&["BS-LD11"]);
    let started = engine
        .start_close_year(&prior, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(
            &ledger,
            "2026-05-12",
            "Ohjelmiston vuosimaksu",
            &[("7690", "2150.00"), ("1910", "-2150.00")],
        );
        seal_monthly_costs(&ledger, &["1898.00"; 5]);
        seal_signed_table(&ledger, "2026-12-31", "Vuosi 2026", SHORT_2026);
        seal_quarters(&ledger, 2026);
    }
    let input = CloseYearInput {
        year: 2026,
        comparison: None,
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],
        income_tax: None,
        maturity: all_current_schedule(&["BS-LD11"]),
    };
    (home, input)
}

fn seed_long_example() -> (tempfile::TempDir, CloseYearInput) {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(&ledger, "2024-12-31", "Avaava tase", LONG_OPENING);
        seal_signed_table(&ledger, "2025-12-31", "Vuosi 2025", LONG_2025);
        seal_quarters(&ledger, 2025);
    }
    let engine = open_engine(home.path());
    let mut prior = no_assets_input(2025);
    prior.comparison = Some(opening_comparison(
        "56437.95",
        &[
            ("BS-LAI", "8000.00"),
            ("BS-LAIV", "30000.00"),
            ("BS-LAIV1", "30000.00"),
            ("BS-LAV", "18437.95"),
        ],
    ));
    prior.assets = long_assets_2025();
    prior.maturity = all_current_schedule(&["BS-A-BII7", "BS-LD11"]);
    let started = engine
        .start_close_year(&prior, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(
            &ledger,
            "2026-09-30",
            "Luottotappio, asiakkaan konkurssi",
            &[("7690", "21300.00"), ("1700", "-21300.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-11-02",
            "Pääomalaina",
            &[("1910", "20000.00"), ("2510", "-20000.00")],
        );
        let mut costs = ["13760.60"; 12];
        costs[11] = "13760.69";
        seal_monthly_costs(&ledger, &costs);
        seal_signed_table(&ledger, "2026-12-31", "Vuosi 2026", LONG_2026_VOUCHER);
        seal_quarters(&ledger, 2026);
    }
    let input = CloseYearInput {
        year: 2026,
        comparison: None,
        assets: long_assets_2026(),
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],
        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: all_current_schedule(&["BS-A-BII5", "BS-A-BII7", "BS-LD11"]),
    };
    (home, input)
}

fn document_row<'a>(
    document: &'a aggountant_domain::YearDocument,
    key: &str,
) -> &'a aggountant_domain::DocumentRow {
    document
        .income
        .iter()
        .chain(document.balance.iter())
        .find(|row| row.key == key)
        .unwrap_or_else(|| panic!("no draft row {key}"))
}

#[test]
fn document_show_short_matches_prototype_and_changes_nothing_before_start() {
    let (home, input) = seed_short_example();
    let engine = open_engine(home.path());
    let before = snapshot_tree(home.path());
    let shown = engine
        .document_show_from_input(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(snapshot_tree(home.path()), before);

    assert_eq!(shown.year, 2026);
    assert_eq!(shown.revision, 0);
    assert!(!shown.comparison_missing);
    assert!(shown.statements_available);
    assert!(!shown.notes_available);
    assert_eq!(
        shown.stable_keys,
        [
            "company",
            "people",
            "staff",
            "special_cases",
            "commitments",
            "after_period",
            "proposal",
            "place-and-date"
        ]
    );
    assert!(shown.next_action.contains("document update"));

    let doc = &shown.document;
    assert_eq!(
        doc.comparison.kind,
        aggountant_domain::DocumentComparisonKind::Sealed
    );
    assert_eq!(
        document_row(doc, "IS-1").current.as_deref(),
        Some("80\u{a0}000,00")
    );
    assert_eq!(
        document_row(doc, "IS-1").previous.as_deref(),
        Some("64\u{a0}000,00")
    );
    assert_eq!(
        document_row(doc, "IS-5").current.as_deref(),
        Some("−8\u{a0}000,00")
    );
    assert_eq!(
        document_row(doc, "IS-8").current.as_deref(),
        Some("−11\u{a0}640,00")
    );
    assert_eq!(
        document_row(doc, "IS-9").current.as_deref(),
        Some("60\u{a0}360,00")
    );
    assert_eq!(
        document_row(doc, "IS-13").current.as_deref(),
        Some("−12\u{a0}072,00")
    );
    assert_eq!(
        document_row(doc, "IS-15").current.as_deref(),
        Some("48\u{a0}288,00")
    );
    assert_eq!(
        document_row(doc, "IS-15").previous.as_deref(),
        Some("14\u{a0}000,00")
    );
    assert_eq!(
        document_row(doc, "BS-A").current.as_deref(),
        Some("78\u{a0}460,00")
    );
    assert_eq!(
        document_row(doc, "BS-A-BIV").current.as_deref(),
        Some("69\u{a0}130,00")
    );
    assert_eq!(
        document_row(doc, "BS-LA").current.as_deref(),
        Some("74\u{a0}788,00")
    );
    assert_eq!(
        document_row(doc, "BS-LD").current.as_deref(),
        Some("3\u{a0}672,00")
    );
    let summary = doc.summary.as_ref().unwrap();
    assert_eq!(summary.lead_word, "Tilikauden voitto");
    let lead = summary.lead_text.replace('\u{a0}', " ");
    assert!(
        lead.contains("80 000,00") && lead.contains("19 640,00") && lead.contains("12 072,00"),
        "{lead}"
    );
    let asema = summary.three[1].text.replace('\u{a0}', " ");
    assert!(
        asema.contains("78 460,00") && asema.contains("3 672,00") && asema.contains("74 788,00"),
        "{asema}"
    );

    assert!(shown.html.contains("Luonnos"));
    assert!(shown.html.contains("Ei vielä allekirjoitettavissa"));
    assert!(shown
        .html
        .contains("Avoimet kysymykset ovat luonnoksen alussa"));
    assert!(!shown.html.contains("<script"));
    assert!(!shown.html.contains("http://") && !shown.html.contains("https://"));
    assert!(doc.tax.is_some(), "tax status stays visible");
}

fn answer(key: &str, value: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"key": key, "value": value})
}

fn disclose(text: &str) -> serde_json::Value {
    serde_json::json!({"kind": "disclose", "text": text})
}

fn company_answer() -> serde_json::Value {
    answer(
        "company",
        serde_json::json!({"name":"Esimerkki Oy","business_id":"1234567-1","domicile":"Helsinki","private_oy":true}),
    )
}

fn people_answer(auditor: serde_json::Value) -> serde_json::Value {
    answer(
        "people",
        serde_json::json!({"board":[{"name":"Maija Malli"}],"deputies":[{"name":"Matti Meikäläinen"}],
            "managing_directors":[],"auditor":auditor,"articles_require_audit":false}),
    )
}

/// Every question of the example in the order the draft asks them.
fn interview_answers(long: bool) -> Vec<serde_json::Value> {
    use serde_json::json;
    let none = json!({"kind":"none"});
    if !long {
        return vec![
            company_answer(),
            people_answer(none.clone()),
            answer("staff", json!({"current":"0","previous":"0"})),
            answer("special_cases", json!({"apply":[]})),
            answer(
                "commitments",
                json!({"payments":[],"arrangements":none,"uninsured_pensions":none,"collateral_given":false}),
            ),
            answer(
                "after_period",
                json!({"through":"2027-03-22","events":none}),
            ),
            answer(
                "proposal",
                json!({"kind":"dividend","amount":"30000.00","shares":100,"restrictions":"0.00","solvent_after":true}),
            ),
        ];
    }
    vec![
        company_answer(),
        people_answer(json!({"kind":"firm","name":"Esimerkin Tilintarkastus Oy"})),
        answer("staff", json!({"current":"9","previous":"10"})),
        answer("special_cases", json!({"apply":["exceptional"]})),
        answer(
            "exceptional",
            json!({"text":"Liiketoiminnan muihin kuluihin sisältyy yhden asiakkaan konkurssista johtuva luottotappio 21 300,00 €."}),
        ),
        answer(
            "accounting",
            json!({"own_depreciation":disclose("Suunnitelman mukaiset poistot ovat tasapoistoja: rakennukset 25 vuotta, koneet ja kalusto 3–8 vuotta ja aineettomat oikeudet 5 vuotta."),"deviations":none}),
        ),
        answer(
            "management",
            json!({"loans":[{"body":"board","opening":"12000.00","increases":"0.00","repayments":"4000.00","closing":"8000.00",
                "terms":"Lainan korko on 4 %, ja laina maksetaan takaisin vuosina 2027 ja 2028."}],
                "other_borrowers":false,"guarantees_and_pensions":none}),
        ),
        answer(
            "interested_parties",
            disclose("Hallituksen jäsen antoi yhtiölle 20 000,00 euron korottoman ja vakuudettoman pääomalainan."),
        ),
        answer(
            "commitments",
            json!({"payments":[{"description":"Leasingsopimukset","remaining":"24000.00"}],"arrangements":none,
                "uninsured_pensions":none,"collateral_given":true}),
        ),
        answer(
            "collateral",
            json!({"items":[
                {"kind":"property_mortgage","value":"100000.00","obligation":"100000.00","basis":"Mortgage certificate and allocated bank debt","for_party":"own"},
                {"kind":"business_mortgage","value":"100000.00","obligation":"78000.00","basis":"Mortgage certificate and allocated bank debt","for_party":"own"}
            ]}),
        ),
        answer(
            "loans",
            json!({"repayments":[{"due":"2031-12-31","amount":"102000.00"},{"due":"2032-01-01","amount":"60000.00"}]}),
        ),
        answer("maturity", json!({"confirmed":true})),
        answer(
            "going_concern",
            json!({"continues":true,"grounds":"Oma pääoma on negatiivinen. Arvio toiminnan jatkumisesta perustuu uuteen tilaukseen, kulusäästöihin ja lyhennysvapaaseen."}),
        ),
        answer(
            "after_period",
            json!({"through":"2027-03-22","events":disclose("Yhtiö sai helmikuussa tilauksen, jonka arvo on noin 180 000,00 €. Rahoittajan myöntämä lyhennysvapaa siirtää lyhennyksiä 18 000,00 €.")}),
        ),
        answer(
            "capital_loss",
            json!({"qualifying_capital_loans":"20000.00","prudent_excess_value":"0.00",
                "explanation":"Recorded terms meet chapter 12; not already in book equity.","notice_date":"2027-03-15",
                "public_reason":"Material to understanding the going-concern assessment."}),
        ),
        answer("proposal", json!({"kind":"retain"})),
    ]
}

fn march_2027(home: &std::path::Path) -> ProcessEngine {
    ProcessEngine::open_at(
        home,
        FixedClock::on_date(Date::parse("2027-03-22").unwrap()),
    )
}

fn draft_of(
    engine: &ProcessEngine,
    input: &CloseYearInput,
) -> aggountant_process::CloseYearDocument {
    engine
        .document_show_from_input(input, &PolicySet::default())
        .unwrap()
}

/// Record the answer against a fresh draft, as an agent does.
fn try_answer(
    engine: &ProcessEngine,
    input: &CloseYearInput,
    answer: serde_json::Value,
) -> Result<aggountant_process::DocumentUpdated, aggountant_process::ProcessError> {
    let mut request = document_request(&draft_of(engine, input), input, answer);
    request["reason"] = serde_json::json!("Synthetic correction");
    engine.document_update(serde_json::from_value(request).unwrap(), false)
}

fn note_text(updated: &aggountant_process::DocumentUpdated) -> String {
    serde_json::to_string(&updated.notes)
        .unwrap()
        .replace('\u{a0}', " ")
}

fn document_request(
    shown: &aggountant_process::CloseYearDocument,
    close: &CloseYearInput,
    answer: serde_json::Value,
) -> serde_json::Value {
    serde_json::json!({"year":shown.year,"revision":shown.revision,"binding":shown.binding,
        "context":{"kind":"input","close":close},"answer":answer,"respondent":"Board chair",
        "source":"Synthetic signed source records","source_date":"2027-03-22","evidence":"Retained private source excerpt."})
}

#[test]
fn document_interview_both_examples_and_private_correction() {
    use std::os::unix::fs::PermissionsExt;
    for (long, (home, input)) in [(false, seed_short_example()), (true, seed_long_example())] {
        let engine = ProcessEngine::open_at(
            home.path(),
            FixedClock::on_date(Date::parse("2027-03-22").unwrap()),
        );
        let show = |input: &CloseYearInput| {
            engine
                .document_show_from_input(input, &PolicySet::default())
                .unwrap()
        };
        let mut shown = show(&input);
        assert_eq!(
            shown
                .points
                .iter()
                .filter(|p| p.interview.is_some())
                .count(),
            if long { 15 } else { 7 }
        );
        let before = fs::read(home.path().join("fiscal.sqlite")).unwrap();
        let year_file = home.path().join("archive/2026/document-input.json");
        let answers = interview_answers(long);
        for (index, answer) in answers.into_iter().enumerate() {
            let request = document_request(&shown, &input, answer);
            let decode = || serde_json::from_value(request.clone()).unwrap();
            let preview = engine.document_update(decode(), true).unwrap();
            assert_eq!(preview.revision, index as u64 + 1);
            if index == 0 {
                assert!(!year_file.exists());
            }
            let saved = engine.document_update(decode(), false).unwrap();
            assert_eq!(saved.notes, preview.notes);
            assert_eq!(
                engine.document_update(decode(), false).unwrap().revision,
                saved.revision
            );
            shown = show(&input);
            assert_eq!(shown.revision, saved.revision);
        }
        assert!(shown.notes_available, "pending: {:?}", shown.stable_keys);
        assert!(shown.points.iter().all(|p| p.interview.is_none()));
        assert!(!shown.html.contains("Retained private source excerpt"));
        assert_eq!(
            fs::metadata(&year_file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(fs::read(home.path().join("fiscal.sqlite")).unwrap(), before);
        let tomorrow = ProcessEngine::open_at(
            home.path(),
            FixedClock::on_date(Date::parse("2027-03-23").unwrap()),
        );
        let fresh = tomorrow
            .document_show_from_input(&input, &PolicySet::default())
            .unwrap();
        assert!(!fresh.notes_available);
        assert!(fresh
            .points
            .iter()
            .any(|p| p.key == "after_period" && p.detail.contains("viimeksi 22.3.2027")));
        let mut old = document_request(
            &fresh,
            &input,
            interview_answers(long)
                .into_iter()
                .find(|a| a["key"] == "after_period")
                .unwrap(),
        );
        old["reason"] = serde_json::json!("Confirmation from yesterday");
        assert_eq!(
            tomorrow
                .document_update(serde_json::from_value(old).unwrap(), true)
                .unwrap_err()
                .error_code(),
            "DOCUMENT_ANSWER"
        );
        let text = shown.html.replace('\u{a0}', " ");
        if long {
            let mut answer = interview_answers(true)
                .into_iter()
                .find(|a| a["key"] == "capital_loss")
                .unwrap();
            answer["value"]["prudent_excess_value"] = serde_json::json!("1000.00");
            let mut extra = document_request(&shown, &input, answer);
            extra["reason"] =
                serde_json::json!("Synthetic valuation report supports a 1,000-euro addition");
            let bridge = engine
                .document_update(serde_json::from_value(extra).unwrap(), true)
                .unwrap()
                .notes
                .iter()
                .map(|note| serde_json::to_string(note).unwrap().replace('\u{a0}', " "))
                .collect::<String>();
            assert!(bridge.contains("todennäköinen luovutushinta"));
            assert!(bridge.contains("1 000,00"));
            assert!(bridge.contains("−20 427,39"));
            for want in [
                "60 000,00",
                "178 000,00",
                "24 000,00",
                "8 000,00",
                "−21 427,39",
                "15.3.2027",
            ] {
                assert!(text.contains(want), "missing {want}");
            }
            assert!(!shown
                .stable_keys
                .iter()
                .any(|key| key.starts_with("maturity-split:")));
        } else {
            for want in [
                "72 288,00",
                "30 000,00",
                "42 288,00",
                "mikroyrityssäännösten",
                "Edellisten tilikausien voitto (tappio), tilikauden alussa",
                // 2026 opens with 2025's 10,000 + 14,000 as retained earnings.
                "24 000,00",
                "Lyhytaikainen vieras pääoma",
            ] {
                assert!(text.contains(want), "missing {want}");
            }
        }
        if !long {
            let mut repaid = input.clone();
            repaid.corrections = [
                ("loan-paid", "1710", "1910"),
                ("loan-repaid", "1910", "1710"),
            ]
            .map(|(key, debit, credit)| CorrectionInput {
                correction_id: key.into(),
                description: "Synthetic management loan movement".into(),
                debit_account: acct(debit),
                credit_account: acct(credit),
                amount: money("5000.00"),
            })
            .into();
            let refreshed = show(&repaid);
            assert!(refreshed.stable_keys.contains(&"management".into()));
            assert_ne!(shown.binding, refreshed.binding);
            let none = serde_json::json!({"key":"management","value":{"loans":[],"other_borrowers":false,
                "guarantees_and_pensions":{"kind":"none"}}});
            assert_eq!(
                engine
                    .document_update(
                        serde_json::from_value(document_request(&refreshed, &repaid, none))
                            .unwrap(),
                        true
                    )
                    .unwrap_err()
                    .error_code(),
                "DOCUMENT_ANSWER"
            );

            let mut changed = input.clone();
            // A 150-euro additional expense saves 30 euros of 20% corporate
            // tax, so result falls 120 euros. Staff does not depend on either.
            changed.accruals.push(AccrualInput {
                accrual_id: "example-cost".into(),
                description: "Synthetic year-end cost".into(),
                debit_account: acct("7690"),
                credit_account: acct("2760"),
                amount: money("150.00"),
            });
            let refreshed = show(&changed);
            let point = refreshed
                .points
                .iter()
                .find(|p| p.key == "proposal")
                .unwrap();
            assert!(point.detail.contains("Aiemman vastauksen peruste muuttui"));
            assert!(!refreshed.stable_keys.contains(&"staff".into()));
            assert_eq!(
                document_row(&refreshed.document, "IS-15")
                    .current
                    .as_deref(),
                Some("48\u{a0}168,00")
            );
            let stale = engine
                .document_update(
                    serde_json::from_value(document_request(
                        &shown,
                        &changed,
                        interview_answers(false)[0].clone(),
                    ))
                    .unwrap(),
                    false,
                )
                .unwrap_err();
            assert_eq!(stale.error_code(), "DOCUMENT_STALE");
        }
        let mut impossible = document_request(
            &shown,
            &input,
            serde_json::json!({"key":"staff","value":{"current":"-1","previous":"0"}}),
        );
        impossible["reason"] = serde_json::json!("Synthetic impossible answer");
        let rejected = engine
            .document_update(serde_json::from_value(impossible).unwrap(), false)
            .unwrap_err();
        assert_eq!(rejected.error_code(), "DOCUMENT_ANSWER");
        let mut correction = document_request(
            &shown,
            &input,
            serde_json::json!({"key":"staff","value":{"current":if long {"8"} else {"1"},"previous":if long {"10"} else {"0"}}}),
        );
        correction["reason"] =
            serde_json::json!("Count corrected after checking the synthetic register");
        let saved = engine
            .document_update(serde_json::from_value(correction).unwrap(), false)
            .unwrap();
        assert_eq!(saved.revision, shown.revision + 1);
        let history: serde_json::Value =
            serde_json::from_slice(&fs::read(year_file).unwrap()).unwrap();
        assert_eq!(
            history["answers"][2]["answer"]["value"]["current"],
            if long { "9" } else { "0" }
        );
        assert_eq!(
            history["answers"][saved.revision as usize - 1]["supersedes"],
            3
        );
    }
}

/// One accepted and one contradicting answer for every question that the two
/// examples do not already settle.
#[test]
fn document_interview_rare_cases_are_worded_or_refused() {
    use serde_json::json;
    let none = || json!({"kind":"none"});
    let (home, input) = seed_short_example();
    let engine = march_2027(home.path());
    let refused = |value: serde_json::Value, code: &str| {
        let error = try_answer(&engine, &input, value.clone()).unwrap_err();
        assert_eq!(error.error_code(), code, "{value}: {error}");
    };
    let accepted = |value: serde_json::Value| {
        note_text(
            &try_answer(&engine, &input, value.clone()).unwrap_or_else(|e| panic!("{value}: {e}")),
        )
    };
    let company = |field: &str, value: serde_json::Value| {
        let mut a = company_answer();
        a["value"][field] = value;
        a
    };
    refused(company("private_oy", json!(false)), "DOCUMENT_UNSUPPORTED");
    refused(
        company("business_id", json!("1234567-2")),
        "DOCUMENT_ANSWER",
    );
    let mut nobody = people_answer(none());
    nobody["value"]["board"] = json!([]);
    refused(nobody, "DOCUMENT_ANSWER");
    let mut articles = people_answer(none());
    articles["value"]["articles_require_audit"] = json!(true);
    refused(articles, "DOCUMENT_ANSWER");
    refused(
        answer("staff", json!({"current":"0","previous":null})),
        "DOCUMENT_ANSWER",
    );
    for case in ["derivatives", "due_after_year"] {
        refused(
            answer("special_cases", json!({"apply":[case]})),
            "DOCUMENT_UNSUPPORTED",
        );
    }
    // A micro company from its figures alone is not asked about these two.
    let listed = draft_of(&engine, &input);
    let keys: Vec<_> = listed
        .points
        .iter()
        .find(|p| p.key == "special_cases")
        .and_then(|p| p.interview.as_ref())
        .unwrap()
        .items
        .iter()
        .map(|i| i.key.clone())
        .collect();
    assert!(!keys.contains(&"other_framework".to_string()), "{keys:?}");

    // A named case opens exactly its own question.
    accepted(answer(
        "special_cases",
        json!({"apply":["exceptional","management","interested_parties","own_shares","group","unusual_method","continuity"]}),
    ));
    let opened = draft_of(&engine, &input).stable_keys;
    for key in [
        "exceptional",
        "management",
        "interested_parties",
        "own_shares",
        "group",
        "accounting",
        "going_concern",
    ] {
        assert!(
            opened.contains(&key.to_string()),
            "{key} missing: {opened:?}"
        );
    }
    for key in ["exceptional", "own_shares"] {
        refused(answer(key, json!({"text":""})), "DOCUMENT_ANSWER");
    }
    assert!(accepted(answer(
        "exceptional",
        json!({"text":"Vakuutuskorvaus 9 000,00 €."})
    ))
    .contains("Poikkeukselliset erät"));
    assert!(accepted(answer(
        "own_shares",
        json!({"text":"Yhtiö hankki 10 omaa osaketta 500,00 eurolla."})
    ))
    .contains("Omat osakkeet"));
    let management = |guarantees| {
        answer(
            "management",
            json!({"loans":[],"other_borrowers":false,"guarantees_and_pensions":guarantees}),
        )
    };
    refused(management(none()), "DOCUMENT_ANSWER");
    assert!(accepted(management(disclose(
        "Yhtiö on taannut hallituksen jäsenen lainan 10 000,00 €."
    )))
    .contains("10 000,00 €"));
    // Naming the case and then denying it is a contradiction.
    refused(answer("interested_parties", none()), "DOCUMENT_ANSWER");
    accepted(answer(
        "interested_parties",
        disclose("Omistaja vuokraa toimitilan yhtiölle ilman korvausta."),
    ));
    let group = |consolidated| {
        answer(
            "group",
            json!({"parent":{"name":"Esimerkkikonserni Oy","domicile":"Helsinki"},
            "consolidated_statements":consolidated,"securities_holding_company":false}),
        )
    };
    refused(group(true), "DOCUMENT_UNSUPPORTED");
    assert!(accepted(group(false)).contains("Esimerkkikonserni Oy"));
    let accounting = |own, deviations| {
        answer(
            "accounting",
            json!({"own_depreciation":own,"deviations":deviations}),
        )
    };
    refused(accounting(none(), none()), "DOCUMENT_ANSWER");
    // The short example has no depreciation at all.
    refused(
        accounting(disclose("Tasapoisto."), disclose("Tuloutus.")),
        "DOCUMENT_ANSWER",
    );
    assert!(accepted(accounting(
        none(),
        disclose("Pitkä urakka tuloutetaan valmiusasteen mukaan.")
    ))
    .contains("valmiusasteen"));
    let going = |continues| {
        answer(
            "going_concern",
            json!({"continues":continues,"grounds":"Uudet sopimukset kattavat kulut."}),
        )
    };
    refused(going(false), "DOCUMENT_UNSUPPORTED");
    accepted(going(true));

    let commitments = |remaining: &str, collateral| {
        answer(
            "commitments",
            json!({"payments":[{"description":"Leasingsopimukset","remaining":remaining}],
            "arrangements":none(),"uninsured_pensions":none(),"collateral_given":collateral}),
        )
    };
    refused(commitments("0.00", false), "DOCUMENT_ANSWER");
    assert!(accepted(commitments("480.00", true)).contains("480,00 €"));
    refused(answer("collateral", json!({"items":[]})), "DOCUMENT_ANSWER");
    // The collateral counts up to the obligation it covers: min(9,000, 5,000).
    assert!(accepted(answer(
        "collateral",
        json!({"items":[{"kind":"pledge","value":"9000.00",
        "obligation":"5000.00","basis":"Rental agreement","for_party":"own"}]})
    ))
    .contains("Pantit omasta puolesta: 5 000,00 €"));
    refused(
        answer(
            "after_period",
            json!({"through":"2027-03-21","events":none()}),
        ),
        "DOCUMENT_ANSWER",
    );
    let dividend = |amount: &str, solvent| {
        answer(
            "proposal",
            json!({"kind":"dividend","amount":amount,"restrictions":"0.00","solvent_after":solvent}),
        )
    };
    // Free equity is 24,000.00 + 48,288.00 = 72,288.00.
    refused(dividend("72288.01", true), "DOCUMENT_ANSWER");
    refused(dividend("30000.00", false), "DOCUMENT_ANSWER");
    assert!(accepted(dividend("72288.00", true)).contains("72 288,00 €"));
    // Nothing the short example's books hold raises these.
    for value in [
        answer("loans", json!({"repayments":[]})),
        answer("equity_movements", json!({"explanations":[]})),
        answer("revaluation", json!({"text":"Ei ole."})),
    ] {
        refused(value, "DOCUMENT_ANSWER");
    }
}

#[test]
fn document_interview_long_example_refuses_what_contradicts_the_books() {
    use serde_json::json;
    let (home, input) = seed_long_example();
    let engine = march_2027(home.path());
    let refused = |value: serde_json::Value, code: &str| {
        let error = try_answer(&engine, &input, value.clone()).unwrap_err();
        assert_eq!(error.error_code(), code, "{value}: {error}");
    };
    let changed = |key: &str, field: &str, value: serde_json::Value| {
        let mut a = interview_answers(true)
            .into_iter()
            .find(|a| a["key"] == key)
            .unwrap();
        a["value"][field] = value;
        a
    };
    // Turnover and assets each exceed the audit limits in both years.
    refused(people_answer(json!({"kind":"none"})), "DOCUMENT_ANSWER");
    refused(
        changed("accounting", "own_depreciation", json!({"kind":"none"})),
        "DOCUMENT_ANSWER",
    );
    refused(
        changed("management", "other_borrowers", json!(true)),
        "DOCUMENT_ANSWER",
    );
    refused(changed("management", "loans", json!([])), "DOCUMENT_ANSWER");
    // One cent less than the 162,000.00 of long-term liabilities.
    refused(
        changed(
            "loans",
            "repayments",
            json!([{"due":"2031-12-31","amount":"161999.99"}]),
        ),
        "DOCUMENT_ANSWER",
    );
    // −41,427.39 + 20,000.00 stays negative, so the register must be notified.
    refused(
        changed("capital_loss", "notice_date", json!(null)),
        "DOCUMENT_ANSWER",
    );
    refused(
        answer(
            "proposal",
            json!({"kind":"dividend","amount":"1.00","restrictions":"0.00","solvent_after":true}),
        ),
        "DOCUMENT_ANSWER",
    );
    refused(
        answer("special_cases", json!({"apply":["other_framework"]})),
        "DOCUMENT_UNSUPPORTED",
    );
    try_answer(
        &engine,
        &input,
        answer("special_cases", json!({"apply":["other_information"]})),
    )
    .unwrap();
    refused(
        answer("other_information", json!({"text":" "})),
        "DOCUMENT_ANSWER",
    );
    let saved = try_answer(
        &engine,
        &input,
        answer(
            "other_information",
            json!({"text":"Yhtiö siirtyi valmistuksesta maahantuontiin."}),
        ),
    )
    .unwrap();
    assert!(note_text(&saved).contains("maahantuontiin"));
}

/// A dividend, an investment and a revaluation: each movement is asked about by
/// date and amount, and the table leads from one balance sheet to the next.
#[test]
fn document_equity_table_follows_the_postings_by_component() {
    use serde_json::json;
    let (home, input) = seed_short_example();
    let engine = march_2027(home.path());
    let mut input = input;
    input.corrections = [
        ("osinko", "Osinko vuodelta 2025", "2250", "1910", "5000.00"),
        (
            "sijoitus",
            "Sijoitus SVOP-rahastoon",
            "1910",
            "2050",
            "3000.00",
        ),
        ("korotus", "Arvonkorotus", "1910", "2020", "1000.00"),
    ]
    .map(|(id, text, debit, credit, amount)| CorrectionInput {
        correction_id: id.into(),
        description: text.into(),
        debit_account: acct(debit),
        credit_account: acct(credit),
        amount: money(amount),
    })
    .into();
    let shown = draft_of(&engine, &input);
    let point = shown
        .points
        .iter()
        .find(|p| p.key == "equity_movements")
        .unwrap();
    let items = &point.interview.as_ref().unwrap().items;
    let id = |needle: &str| {
        items
            .iter()
            .find(|i| i.text.contains(needle))
            .unwrap_or_else(|| panic!("{needle} missing: {items:?}"))
            .key
            .clone()
    };
    assert_eq!(items.len(), 3);
    let first = items[0].text.replace('\u{a0}', " ");
    assert!(
        first.contains("31.12.2026") && first.contains("5 000,00 €"),
        "{first}"
    );
    assert!(
        !shown.html.contains("id=\"liite-equity\""),
        "no table before the reasons"
    );
    let explain = |dividend: &str| {
        answer(
            "equity_movements",
            json!({"explanations":[
                {"movement":id("Osinko"),"reason":{"kind":dividend}},
                {"movement":id("SVOP"),"reason":{"kind":"investment"}},
                {"movement":id("Arvonkorotus"),"reason":{"kind":"other","text":"Arvonkorotus."}},
            ]}),
        )
    };
    // A decrease cannot be an investment, and none may be left out.
    for wrong in [
        explain("investment"),
        answer("equity_movements", json!({"explanations":[]})),
    ] {
        assert_eq!(
            try_answer(&engine, &input, wrong).unwrap_err().error_code(),
            "DOCUMENT_ANSWER"
        );
    }
    let saved = try_answer(&engine, &input, explain("dividend")).unwrap();
    let table = saved.notes[0].table.as_ref().unwrap();
    let row = |label: &str| -> Vec<Option<String>> {
        table
            .rows
            .iter()
            .find(|r| r.label.starts_with(label))
            .unwrap_or_else(|| panic!("{label}: {:?}", table.rows))
            .values
            .iter()
            .map(|v| v.as_ref().map(|v| v.replace('\u{a0}', " ")))
            .collect()
    };
    let cells = |now: &str, before: &str| vec![Some(now.to_string()), Some(before.to_string())];
    // Share capital 2,500.00 did not move in either year.
    assert_eq!(row("Osake-, osuus-"), cells("2 500,00", "2 500,00"));
    // 10,000.00 + 2025's 14,000.00 = 24,000.00; less the 5,000.00 dividend.
    let retained: Vec<_> = table
        .rows
        .iter()
        .skip_while(|r| !r.label.starts_with("Edellisten tilikausien"))
        .take(3)
        .map(|r| r.values[0].clone().unwrap().replace('\u{a0}', " "))
        .collect();
    assert_eq!(retained, ["24 000,00", "−5 000,00", "19 000,00"]);
    assert_eq!(row("Tilikauden voitto"), cells("48 288,00", "14 000,00"));
    // 74,788.00 − 5,000.00 + 3,000.00 + 1,000.00; 2025: 2,500 + 10,000 + 14,000.
    assert_eq!(row("Oma pääoma yhteensä"), cells("73 788,00", "26 500,00"));

    let empty = try_answer(&engine, &input, answer("revaluation", json!({"text":""})));
    assert_eq!(empty.unwrap_err().error_code(), "DOCUMENT_ANSWER");
    let saved = try_answer(
        &engine,
        &input,
        answer(
            "revaluation",
            json!({"text":"Tontin arvoa korotettiin 1 000,00 €."}),
        ),
    )
    .unwrap();
    assert!(note_text(&saved).contains("Arvonkorotusrahasto"));
}

/// 10,000.00 paid into the invested-equity fund and returned in the same year:
/// the balance sheet never shows the fund, the table of changes does.
#[test]
fn document_equity_table_keeps_a_fund_that_opened_and_closed_at_zero() {
    use serde_json::json;
    let (home, mut input) = seed_short_example();
    let engine = march_2027(home.path());
    input.corrections = [
        ("sijoitus", "Sijoitus", "1910", "2050"),
        ("palautus", "Palautus", "2050", "1910"),
    ]
    .map(|(id, text, debit, credit)| CorrectionInput {
        correction_id: id.into(),
        description: text.into(),
        debit_account: acct(debit),
        credit_account: acct(credit),
        amount: money("10000.00"),
    })
    .into();
    let shown = draft_of(&engine, &input);
    let items = shown
        .points
        .iter()
        .find(|p| p.key == "equity_movements")
        .and_then(|p| p.interview.as_ref())
        .unwrap()
        .items
        .clone();
    let reason = |item: &aggountant_domain::year_document::InterviewItem| {
        let kind = if item.text.contains("Sijoitus") {
            "investment"
        } else {
            "capital_return"
        };
        json!({"movement":item.key,"reason":{"kind":kind}})
    };
    let explanations: Vec<_> = items.iter().map(reason).collect();
    let saved = try_answer(
        &engine,
        &input,
        answer("equity_movements", json!({ "explanations": explanations })),
    )
    .unwrap();
    let values: Vec<_> = saved.notes[0]
        .table
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .skip_while(|r| !r.label.starts_with("Sijoitetun vapaan"))
        .take(4)
        .map(|r| r.values[0].clone().unwrap().replace('\u{a0}', " "))
        .collect();
    assert_eq!(values, ["0,00", "10 000,00", "−10 000,00", "0,00"]);
}

/// Solvency is judged with what is known at signing, so a disclosed event asks
/// about the dividend again, and a daily "nothing happened" does not.
#[test]
fn document_interview_reopens_the_dividend_after_a_disclosed_event() {
    let (home, input) = seed_short_example();
    let engine = march_2027(home.path());
    for value in interview_answers(false) {
        try_answer(&engine, &input, value).unwrap();
    }
    let open = |engine: &ProcessEngine| {
        draft_of(engine, &input)
            .stable_keys
            .contains(&"proposal".to_string())
    };
    assert!(!open(&engine));
    let tomorrow = ProcessEngine::open_at(
        home.path(),
        FixedClock::on_date(Date::parse("2027-03-23").unwrap()),
    );
    assert!(!open(&tomorrow));
    let event = serde_json::json!({"through":"2027-03-22","events":disclose("Yhtiö menetti suurimman asiakkaansa.")});
    try_answer(&engine, &input, answer("after_period", event)).unwrap();
    assert!(open(&engine));
}

/// The books begin with a July–June year and the previous one is entered from
/// the adopted statements, so the ledger has no fiscal year for it.
#[test]
fn document_show_accepts_a_comparison_from_before_the_first_defined_year() {
    let home = init_home();
    setup_sealed_july_year(home.path());
    let engine = open_engine(home.path());
    let mut input = no_assets_input(2027);
    let ComparisonInput::Entered { rows, .. } =
        opening_comparison("2500.00", &[("BS-LAI", "2500.00")])
    else {
        unreachable!()
    };
    input.comparison = Some(ComparisonInput::Entered {
        fiscal_year: 2026,
        start: Some(Date::parse("2025-07-01").unwrap()),
        end: Some(Date::parse("2026-06-30").unwrap()),
        rows,
    });
    let shown = draft_of(&engine, &input);
    assert_eq!(
        shown.document.comparison.kind,
        aggountant_domain::DocumentComparisonKind::Entered
    );
}

/// A company's first year: no previous figures are asked for, the class comes
/// from one year, and no auditor is needed below the limits.
#[test]
fn document_interview_first_fiscal_year() {
    use serde_json::json;
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(
            &ledger,
            "2026-01-15",
            "Osakepääoma",
            &[("1910", "2500.00"), ("2000", "-2500.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-06-30",
            "Myynti",
            &[("1910", "10000.00"), ("3020", "-10000.00")],
        );
        seal_quarters(&ledger, 2026);
    }
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    let engine = march_2027(home.path());
    try_answer(
        &engine,
        &input,
        answer("opening_balances", json!({"vouchers":[]})),
    )
    .unwrap();
    let shown = draft_of(&engine, &input);
    assert!(shown.stable_keys.contains(&"equity_movements".to_string()));
    let refused = try_answer(
        &engine,
        &input,
        answer("staff", json!({"current":"0","previous":"0"})),
    );
    assert_eq!(refused.unwrap_err().error_code(), "DOCUMENT_ANSWER");
    let staff = try_answer(
        &engine,
        &input,
        answer("staff", json!({"current":"0","previous":null})),
    )
    .unwrap();
    assert!(note_text(&staff).contains("mikroyrityssäännösten"));
    try_answer(&engine, &input, people_answer(json!({"kind":"none"}))).unwrap();
    let movement = shown
        .points
        .iter()
        .find(|p| p.key == "equity_movements")
        .and_then(|p| p.interview.as_ref())
        .unwrap()
        .items[0]
        .key
        .clone();
    let explained = |kind: &str| {
        answer(
            "equity_movements",
            json!({"explanations":[{"movement":movement,"reason":{"kind":kind}}]}),
        )
    };
    // Books that begin with the company have no earlier balance to bring in.
    assert_eq!(
        try_answer(&engine, &input, explained("opening_balance"))
            .unwrap_err()
            .error_code(),
        "DOCUMENT_ANSWER"
    );
    let saved = try_answer(&engine, &input, explained("investment")).unwrap();
    let table = saved.notes[0].table.as_ref().unwrap();
    assert_eq!(table.columns.len(), 1);
    assert_eq!(
        table
            .rows
            .iter()
            .find(|r| r.label == "Lisäykset")
            .unwrap()
            .values,
        [Some("2\u{a0}500,00".to_string())]
    );
}

/// An 18-month first year with 1,000,000 of turnover: over the yearly limit as
/// such and under it when scaled to a year (about 666,000). The assets are over
/// theirs, so the headcount would leave the class to that comparison, and the
/// program says it cannot decide instead of choosing one.
#[test]
fn document_interview_does_not_guess_the_class_of_a_long_period() {
    let home = init_home();
    let period = (
        Date::parse("2025-07-01").unwrap(),
        Date::parse("2026-12-31").unwrap(),
    );
    {
        let ledger = Ledger::open(home.path()).unwrap();
        ledger
            .define_fiscal_year(period.0, period.1, "test")
            .unwrap();
        seal_signed_table(
            &ledger,
            "2025-07-15",
            "Osakepääoma",
            &[("1910", "2500.00"), ("2000", "-2500.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-06-30",
            "Myynti",
            &[("1910", "1000000.00"), ("3020", "-1000000.00")],
        );
        for period in ledger.year_close_periods(2026).unwrap() {
            let auth = ledger
                .begin_close(&period, &format!("cp-{period}"), "test")
                .unwrap();
            ledger.seal_period(&period, &auth, "test").unwrap();
        }
    }
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    let engine = march_2027(home.path());
    let shown = draft_of(&engine, &input);
    assert!(!shown.html.contains("id=\"liite-framework\""));
    let refused = try_answer(
        &engine,
        &input,
        answer("staff", serde_json::json!({"current":"0","previous":null})),
    )
    .unwrap_err();
    assert_eq!(refused.error_code(), "DOCUMENT_UNSUPPORTED");
    assert!(refused.to_string().contains("12 kuukautta"), "{refused}");
}

#[test]
fn document_interview_concurrent_answers_do_not_overwrite() {
    let (home, input) = seed_short_example();
    let shown = open_engine(home.path())
        .document_show_from_input(&input, &PolicySet::default())
        .unwrap();
    let answers = interview_answers(false);
    let first = document_request(&shown, &input, answers[0].clone());
    let mut second = first.clone();
    second["respondent"] = serde_json::json!("Deputy board member");
    let home_path = home.path();
    let (left, right) = std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            open_engine(home_path).document_update(serde_json::from_value(first).unwrap(), false)
        });
        let b = scope.spawn(|| {
            open_engine(home_path).document_update(serde_json::from_value(second).unwrap(), false)
        });
        (a.join().unwrap(), b.join().unwrap())
    });
    let rejected = match (left, right) {
        (Ok(applied), Err(refused)) | (Err(refused), Ok(applied)) => {
            assert_eq!(applied.revision, 1);
            refused
        }
        other => panic!("expected one winner and one stale request: {other:?}"),
    };
    assert_eq!(rejected.error_code(), "DOCUMENT_STALE");
    let shown = open_engine(home_path)
        .document_show_from_input(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(shown.revision, 1);
}

#[test]
fn document_show_long_matches_prototype_with_the_classified_loan_split() {
    let (home, input) = seed_long_example();
    let engine = open_engine(home.path());
    let before = snapshot_tree(home.path());
    let shown = engine
        .document_show_from_input(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(snapshot_tree(home.path()), before);
    assert!(shown.statements_available);
    let doc = &shown.document;
    assert_eq!(
        document_row(doc, "IS-1").current.as_deref(),
        Some("1\u{a0}124\u{a0}612,75")
    );
    assert_eq!(
        document_row(doc, "IS-1").previous.as_deref(),
        Some("1\u{a0}318\u{a0}240,10")
    );
    assert_eq!(
        document_row(doc, "IS-5aa").current.as_deref(),
        Some("−402\u{a0}763,18")
    );
    assert_eq!(
        document_row(doc, "IS-5ab").current.as_deref(),
        Some("−9\u{a0}582,50")
    );
    assert_eq!(
        document_row(doc, "IS-5ab").previous.as_deref(),
        Some("4\u{a0}105,25")
    );
    assert_eq!(
        document_row(doc, "IS-15").current.as_deref(),
        Some("−87\u{a0}869,29")
    );
    assert_eq!(
        document_row(doc, "IS-15").previous.as_deref(),
        Some("−9\u{a0}996,05")
    );
    assert_eq!(
        document_row(doc, "BS-A").current.as_deref(),
        Some("469\u{a0}532,87")
    );
    assert_eq!(
        document_row(doc, "BS-LA").current.as_deref(),
        Some("−41\u{a0}427,39")
    );
    assert_eq!(
        document_row(doc, "BS-LD3:long_term").current.as_deref(),
        Some("142\u{a0}000,00")
    );
    assert_eq!(
        document_row(doc, "BS-LD3:long_term").previous.as_deref(),
        Some("178\u{a0}000,00")
    );
    assert_eq!(
        document_row(doc, "BS-LD3:short_term").current.as_deref(),
        Some("36\u{a0}000,00")
    );
    assert_eq!(
        document_row(doc, "BS-LD3:short_term").previous.as_deref(),
        Some("36\u{a0}000,00")
    );
    assert_eq!(
        document_row(doc, "BS-A-BII4:long_term").current.as_deref(),
        Some("4\u{a0}000,00")
    );
    assert_eq!(
        document_row(doc, "BS-A-BII4:long_term").previous.as_deref(),
        Some("8\u{a0}000,00")
    );
    assert_eq!(
        document_row(doc, "BS-A-BII4:short_term").current.as_deref(),
        Some("4\u{a0}000,00")
    );
    assert_eq!(
        document_row(doc, "BS-A-BII4:short_term")
            .previous
            .as_deref(),
        Some("4\u{a0}000,00")
    );
    assert!(
        !shown
            .points
            .iter()
            .any(|point| point.key.starts_with("maturity-split:")),
        "{:?}",
        shown.points
    );
    let notice = doc
        .maturity_notice
        .as_ref()
        .expect("the draft keeps the maturity notice");
    assert!(notice
        .long_term_accounts
        .iter()
        .any(|a| a.account == "1711" && a.row_id == "BS-A-BII4" && a.amount == "4000.00"));
    assert!(notice
        .current_accounts
        .iter()
        .any(|a| a.account == "1710" && a.row_id == "BS-A-BII4" && a.amount == "4000.00"));
    // The management-loan disclosure reads both loan-receivable accounts.
    let management = shown
        .points
        .iter()
        .find(|point| point.key == "management")
        .expect("1711 is a loan receivable too");
    let known = management
        .interview
        .as_ref()
        .and_then(|card| card.known.as_deref())
        .unwrap_or("")
        .replace('\u{a0}', " ");
    assert!(known.contains("maksettiin takaisin 4 000,00 €"), "{known}");
    assert!(shown
        .warnings
        .iter()
        .any(|warning| warning.code == WARNING_NEGATIVE_EQUITY));
    let summary = doc.summary.as_ref().unwrap();
    assert_eq!(summary.lead_word, "Tilikauden tappio");
    let lead = summary.lead_text.replace('\u{a0}', " ");
    assert!(lead.contains("193 627,35"), "{lead}");
    assert!(lead.contains("Kulut olivat tuottoja suuremmat."), "{lead}");
    let asema = summary.three[1].text.replace('\u{a0}', " ");
    assert!(
        asema.contains("41 427,39") && asema.contains("miinuksella"),
        "{asema}"
    );
    // The owner reads names and Finnish amounts; codes stay in the agent's view.
    let owner = |code: &str| {
        doc.warnings
            .iter()
            .find(|warning| warning.code == code)
            .map(|warning| warning.text.replace('\u{a0}', " ").replace('\u{2060}', ""))
            .unwrap()
    };
    assert!(owner(WARNING_VAT_UNFILED)
        .starts_with("ALV-ilmoitus puuttuu kausilta 1–3/2026, 4–6/2026, 7–9/2026 ja 10–12/2026."));
    assert!(owner(WARNING_NEGATIVE_EQUITY).contains("−41 427,39 €"));
    let outside = owner("CLOSE_YEAR_ASSET_OUTSIDE_REGISTER");
    assert!(
        outside.contains("Maa- ja vesialueet 18 400,00 € ja Muut osakkeet ja osuudet 2 000,00 €"),
        "{outside}"
    );
}

#[test]
fn short_term_accounts_keep_the_draft_due_date_check_and_notice() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(
            &ledger,
            "2026-01-10",
            "pääoma",
            &[("1910", "100000.00"), ("2000", "-100000.00")],
        );
        // Whole balances on the short-term accounts whose rows now have their
        // own long-term accounts.
        seal_signed_table(
            &ledger,
            "2026-02-01",
            "lainasaaminen",
            &[("1710", "8000.00"), ("1910", "-8000.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-02-02",
            "ostovelka",
            &[("7690", "4000.00"), ("2700", "-4000.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-02-03",
            "saatu ennakko",
            &[("1910", "3000.00"), ("2620", "-3000.00")],
        );
        // Enough turnover and assets to stay on the full small-company layout;
        // one older long-term loan keeps the due-date list in the draft.
        seal_signed_table(
            &ledger,
            "2026-02-04",
            "pankkilaina",
            &[("1910", "50000.00"), ("2500", "-50000.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-03-31",
            "myynti",
            &[("1910", "1000000.00"), ("3020", "-1000000.00")],
        );
        seal_quarters(&ledger, 2026);
    }
    let engine = march_2027(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    let shown = draft_of(&engine, &input);
    assert!(!shown
        .stable_keys
        .iter()
        .any(|key| key.starts_with("maturity-split:")));
    for (key, amount) in [
        ("BS-A-BII4", "8\u{a0}000,00"),
        ("BS-LD6", "4\u{a0}000,00"),
        ("BS-LD5", "3\u{a0}000,00"),
    ] {
        assert_eq!(
            document_row(&shown.document, key).current.as_deref(),
            Some(amount),
            "{key}"
        );
    }
    let check = shown
        .points
        .iter()
        .find(|p| p.key == "maturity")
        .unwrap_or_else(|| panic!("no due-date check: {:?}", shown.stable_keys));
    let detail = check
        .interview
        .as_ref()
        .and_then(|card| card.known.as_deref())
        .unwrap_or("")
        .replace('\u{a0}', " ");
    for want in [
        "Vuoden sisällä erääntyvät:",
        "Lainasaamiset 8 000,00 €",
        "Ostovelat 4 000,00 €",
        "Saadut ennakot 3 000,00 €",
        "Myöhemmin erääntyvät: Lainat rahoituslaitoksilta 50 000,00 €",
        "kirjaa lyhytaikaisen erän yli vuoden päästä erääntyvä osuus saman luonteiselle pitkäaikaiselle tilille",
    ] {
        assert!(detail.contains(want), "missing {want}: {detail}");
    }
    let html = shown.html.replace('\u{a0}', " ");
    for want in [
        "Lainasaamiset 8 000,00 €",
        "Ostovelat 4 000,00 €",
        "Saadut ennakot 3 000,00 €",
        "kirjaa lyhytaikaisen erän yli vuoden päästä erääntyvä osuus saman luonteiselle pitkäaikaiselle tilille",
    ] {
        assert!(html.contains(want), "missing {want} in draft html");
    }
    let notice = shown
        .document
        .maturity_notice
        .as_ref()
        .expect("the draft keeps the maturity notice");
    for (account, row_id) in [
        ("1710", "BS-A-BII4"),
        ("2700", "BS-LD6"),
        ("2620", "BS-LD5"),
    ] {
        assert!(
            notice
                .current_accounts
                .iter()
                .any(|a| a.account == account && a.row_id == row_id),
            "{account} missing from {:?}",
            notice.current_accounts
        );
    }
    assert!(notice
        .long_term_accounts
        .iter()
        .any(|a| a.account == "2500" && a.row_id == "BS-LD3"));
    for account in ["1711", "2522", "2523"] {
        assert!(
            notice.message.contains(account),
            "{account} missing from {}",
            notice.message
        );
    }
    // A schedule cannot repeat a split these accounts already express.
    for row_id in ["BS-A-BII4", "BS-LD6", "BS-LD5"] {
        let mut scheduled = input.clone();
        scheduled.maturity = Some(Box::new(share_schedule(
            row_id,
            "1000.00",
            "Synthetic agreement",
        )));
        let preview = engine
            .preview_close_year(&scheduled, &PolicySet::default())
            .unwrap();
        assert!(!preview.would_start, "{row_id}");
        assert!(
            preview.blockers.iter().any(|b| {
                b.starts_with("statements-refused:")
                    && b.contains("can express its long-term portion")
            }),
            "{row_id}: {:?}",
            preview.blockers
        );
    }
}

#[test]
fn loan_reclassification_does_not_count_as_advances_or_repayments() {
    use serde_json::json;
    for pending_correction in [false, true] {
        let home = init_home();
        {
            let ledger = Ledger::open(home.path()).unwrap();
            seal_signed_table(
                &ledger,
                "2026-01-10",
                "pääoma",
                &[("1910", "10000.00"), ("2000", "-10000.00")],
            );
            seal_signed_table(
                &ledger,
                "2026-02-01",
                "lainasaaminen",
                &[("1710", "8000.00"), ("1910", "-8000.00")],
            );
            if !pending_correction {
                seal_signed_table(
                    &ledger,
                    "2026-03-01",
                    "uudelleenluokittelu",
                    &[("1711", "4000.00"), ("1710", "-4000.00")],
                );
            }
            seal_quarters(&ledger, 2026);
        }
        let engine = march_2027(home.path());
        let mut input = no_assets_input(2026);
        input.comparison = Some(ComparisonInput::FirstFiscalYear);
        if pending_correction {
            input.corrections.push(CorrectionInput {
                correction_id: "reclass".into(),
                description: "Synthetic maturity reclassification".into(),
                debit_account: acct("1711"),
                credit_account: acct("1710"),
                amount: money("4000.00"),
            });
        }
        try_answer(
            &engine,
            &input,
            answer("opening_balances", json!({"vouchers":[]})),
        )
        .unwrap();
        let shown = draft_of(&engine, &input);
        let management = shown
            .points
            .iter()
            .find(|p| p.key == "management")
            .expect("loan receivable opens management");
        let known = management
            .interview
            .as_ref()
            .and_then(|c| c.known.as_deref())
            .unwrap_or("")
            .replace('\u{a0}', " ");
        assert!(
            known.contains("lainaa annettiin 8 000,00 €"),
            "pending={pending_correction}: {known}"
        );
        assert!(
            known.contains("maksettiin takaisin 0,00 €"),
            "pending={pending_correction}: {known}"
        );
        let saved = try_answer(
            &engine,
            &input,
            answer(
                "management",
                json!({"loans":[{"body":"board","opening":"0.00","increases":"8000.00",
                    "repayments":"0.00","closing":"8000.00","terms":"Korkoton laina."}],
                    "other_borrowers":false,"guarantees_and_pensions":{"kind":"none"}}),
            ),
        )
        .unwrap();
        let note = note_text(&saved);
        assert!(note.contains("lisäykset 8 000,00 €"), "{note}");
        assert!(note.contains("vähennykset 0,00 €"), "{note}");
        assert!(note.contains("tilikauden lopussa 8 000,00 €"), "{note}");
    }
}

#[test]
fn all_current_short_term_accounts_keep_due_date_guidance_in_the_draft() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(
            &ledger,
            "2026-01-10",
            "pääoma",
            &[("1910", "100000.00"), ("2000", "-100000.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-02-01",
            "lainasaaminen",
            &[("1710", "8000.00"), ("1910", "-8000.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-02-02",
            "ostovelka",
            &[("7690", "4000.00"), ("2700", "-4000.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-02-03",
            "saatu ennakko",
            &[("1910", "3000.00"), ("2620", "-3000.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-03-31",
            "myynti",
            &[("1910", "1000000.00"), ("3020", "-1000000.00")],
        );
        seal_quarters(&ledger, 2026);
    }
    let engine = march_2027(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    let shown = draft_of(&engine, &input);
    assert!(!shown
        .stable_keys
        .iter()
        .any(|key| key.starts_with("maturity-split:")));
    assert!(!shown.stable_keys.contains(&"maturity".into()));
    let special = shown
        .points
        .iter()
        .find(|p| p.key == "special_cases")
        .expect("special cases");
    let known = special
        .interview
        .as_ref()
        .and_then(|card| card.known.as_deref())
        .unwrap_or("")
        .replace('\u{a0}', " ");
    for want in [
        "Vuoden sisällä erääntyvät:",
        "Lainasaamiset 8 000,00 €",
        "Ostovelat 4 000,00 €",
        "Saadut ennakot 3 000,00 €",
        "kirjaa lyhytaikaisen erän yli vuoden päästä erääntyvä osuus saman luonteiselle pitkäaikaiselle tilille",
    ] {
        assert!(known.contains(want), "missing {want}: {known}");
    }
    let html = shown.html.replace('\u{a0}', " ");
    for want in [
        "Lainasaamiset 8 000,00 €",
        "Ostovelat 4 000,00 €",
        "Saadut ennakot 3 000,00 €",
        "kirjaa lyhytaikaisen erän yli vuoden päästä erääntyvä osuus saman luonteiselle pitkäaikaiselle tilille",
    ] {
        assert!(html.contains(want), "missing {want} in draft html");
    }
    let notice = shown
        .document
        .maturity_notice
        .as_ref()
        .expect("the draft keeps the maturity notice");
    for (account, row_id) in [
        ("1710", "BS-A-BII4"),
        ("2700", "BS-LD6"),
        ("2620", "BS-LD5"),
    ] {
        assert!(notice
            .current_accounts
            .iter()
            .any(|a| a.account == account && a.row_id == row_id));
    }
}

#[test]
fn document_show_writes_nothing_at_a_gate_and_uses_the_saved_snapshot() {
    let (home, input) = seed_short_example();
    let engine = open_engine(home.path());
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();

    // At ApproveAdjustments the snapshot does not exist yet: the draft uses the
    // saved input and the same projection with pending adjustments.
    let before = snapshot_tree(home.path());
    let at_adjustments = engine.document_show_from_run(&run_id).unwrap();
    assert_eq!(snapshot_tree(home.path()), before);
    assert_eq!(at_adjustments.run_id.as_deref(), Some(run_id.as_str()));
    assert_eq!(
        document_row(&at_adjustments.document, "IS-15")
            .current
            .as_deref(),
        Some("48\u{a0}288,00")
    );

    approve(&engine, &run_id, "ApproveAdjustments");
    let before = snapshot_tree(home.path());
    let at_te = engine.document_show_from_run(&run_id).unwrap();
    assert_eq!(snapshot_tree(home.path()), before);
    assert_eq!(
        document_row(&at_te.document, "IS-13").current.as_deref(),
        Some("−12\u{a0}072,00")
    );
    assert_eq!(
        document_row(&at_te.document, "IS-15").current.as_deref(),
        Some("48\u{a0}288,00")
    );
    assert!(at_te.statements_available);
}

#[test]
fn document_show_missing_and_invalid_comparisons_are_named_not_zero_filled() {
    let home = init_home();
    setup_sealed_year(home.path(), 2026);
    let engine = open_engine(home.path());
    let input = generated_close_input(2026);
    let shown = engine
        .document_show_from_input(&input, &PolicySet::default())
        .unwrap();
    assert!(shown.comparison_missing);
    assert_eq!(
        shown.document.comparison.kind,
        aggountant_domain::DocumentComparisonKind::Missing
    );
    assert!(
        shown
            .points
            .iter()
            .any(|point| point.key == "comparison-required"),
        "{:?}",
        shown.points
    );
    let first_row = shown
        .document
        .income
        .iter()
        .find(|row| row.row_id == "IS-1")
        .unwrap();
    assert!(first_row.previous.is_none(), "no zero previous column");
    assert!(
        !shown.html.contains("31.12.2025"),
        "no previous column in HTML"
    );

    let mut invalid = generated_close_input(2026);
    invalid.comparison = Some(ComparisonInput::Entered {
        fiscal_year: 2025,
        start: None,
        end: None,
        rows: vec![
            comparison_row("IS-1", "5000.00"),
            comparison_row("IS-9", "9999.00"),
            comparison_row("IS-15", "9999.00"),
            comparison_row("BS-A", "9999.00"),
            comparison_row("BS-L", "9999.00"),
        ],
    });
    let err = engine
        .document_show_from_input(&invalid, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "STATEMENTS", "{err}");
    assert!(
        err.to_string().contains("IS-9") || err.to_string().contains("comparison"),
        "{err}"
    );
}

fn generated_close_input(year: i32) -> CloseYearInput {
    CloseYearInput {
        year,
        comparison: None,
        assets: vec![],
        removed_assets: vec![],
        accruals: vec![],
        corrections: vec![],
        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    }
}

#[test]
fn document_show_unavailable_statements_explain_the_missing_opening_position() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_voucher(
            &ledger,
            "2025-03-01",
            "1910",
            "3000",
            "1000.00",
            "2025-sale",
        );
        seal_quarters(&ledger, 2025);
        seal_voucher(
            &ledger,
            "2026-03-01",
            "1910",
            "3000",
            "1000.00",
            "2026-sale",
        );
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let input = generated_close_input(2026);
    let before = snapshot_tree(home.path());
    let shown = engine
        .document_show_from_input(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(snapshot_tree(home.path()), before);
    assert!(!shown.statements_available);
    assert!(shown.document.summary.is_none());
    assert!(
        shown
            .points
            .iter()
            .any(|point| point.key == "previous-year-not-sealed:2025"),
        "{:?}",
        shown.points
    );
    assert!(shown.html.contains("Lukuja ei voida vielä laskea"));
    assert!(shown.html.contains("2025"));
}

#[test]
fn document_show_survives_a_rejected_run_and_lists_prior_only_rows_with_zero() {
    let (home, input) = seed_short_example();
    let engine = open_engine(home.path());
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let first = started.run.run_id.clone();
    approve(&engine, &first, "ApproveAdjustments");
    engine
        .answer_close_year(&first, "ApproveTaseErittelyt", "reject")
        .unwrap();
    // A rejected run's successor reuses the already sealed adjustment checks,
    // and the draft still follows the books without changing them.
    let second = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let before = snapshot_tree(home.path());
    let shown = engine.document_show_from_run(&second.run.run_id).unwrap();
    assert_eq!(snapshot_tree(home.path()), before);
    assert_eq!(
        document_row(&shown.document, "IS-15").current.as_deref(),
        Some("48\u{a0}288,00")
    );
}

#[test]
fn document_show_prior_only_row_has_explicit_zero_current_value() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(
            &ledger,
            "2025-12-31",
            "prior-only-2025",
            &[
                ("1910", "10000.00"),
                ("2000", "-2500.00"),
                ("2250", "-7000.00"),
                ("5000", "500.00"),
                ("3020", "-1000.00"),
            ],
        );
        seal_quarters(&ledger, 2025);
    }
    let engine = open_engine(home.path());
    let mut prior = no_assets_input(2025);
    prior.comparison = Some(ComparisonInput::FirstFiscalYear);
    let started = engine
        .start_close_year(&prior, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(
            &ledger,
            "2026-12-31",
            "prior-only-2026",
            &[("1910", "1500.00"), ("3020", "-1500.00")],
        );
        seal_quarters(&ledger, 2026);
    }
    let input = generated_close_input(2026);
    let shown = engine
        .document_show_from_input(&input, &PolicySet::default())
        .unwrap();
    // The figures alone make this a micro company, whose layout shows personnel
    // costs as one row (PMA chapter 4).
    let wages = document_row(&shown.document, "IS-6");
    assert_eq!(wages.current.as_deref(), Some("0,00"));
    assert_eq!(wages.previous.as_deref(), Some("−500,00"));
    let sale = document_row(&shown.document, "IS-1");
    assert_eq!(sale.current.as_deref(), Some("1\u{a0}500,00"));
    assert_eq!(sale.previous.as_deref(), Some("1\u{a0}000,00"));
}

#[test]
fn document_show_from_run_names_a_pending_intake_that_arises_after_start() {
    let (home, input) = seed_short_example();
    let engine = open_engine(home.path());
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let candidate = aggountant_process::Intake::open(home.path())
        .upsert(
            "hunt-doc",
            "1910",
            "txn-doc",
            "Fictional supplier",
            "100.00",
            "2026-06-15",
            "email",
            "fictional-artifact",
        )
        .unwrap();
    let before = snapshot_tree(home.path());
    let shown = engine.document_show_from_run(&started.run.run_id).unwrap();
    assert_eq!(snapshot_tree(home.path()), before);
    let expected_key = format!("unresolved-intake:{}", candidate.id);
    assert!(
        shown.points.iter().any(|point| point.key == expected_key),
        "{:?}",
        shown.points
    );
    assert!(shown
        .blockers
        .iter()
        .any(|b| b.starts_with("unresolved-intake:")));
}

/// A company that used another program until 30 June recorded its opening
/// balances here, reversed the first attempt and recorded them again, then kept
/// its books through December. The draft asks only what the books cannot know,
/// and the same input goes on to a sealed year.
#[test]
fn midyear_move_draft_to_sealed_year_and_interview_uses_opening() {
    use serde_json::json;
    let home = init_home();
    let opening: &[(&str, &str)] = &[
        ("1910", "10050.00"),
        ("1710", "1550.00"),
        ("7690", "900.00"),
        ("2000", "-2500.00"),
        ("2250", "-7000.00"),
        ("3020", "-3000.00"),
    ];
    let reversal: &[(&str, &str)] = &[
        ("1910", "-10050.00"),
        ("1710", "-1550.00"),
        ("7690", "-900.00"),
        ("2000", "2500.00"),
        ("2250", "7000.00"),
        ("3020", "3000.00"),
    ];
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table_flag(&ledger, "2026-06-30", "avaus-1", opening, true);
        seal_signed_table_flag(&ledger, "2026-06-30", "avaus-1-peruutus", reversal, false);
        seal_signed_table_flag(&ledger, "2026-07-01", "avaus-2", opening, true);
        seal_signed_table_flag(
            &ledger,
            "2026-08-20",
            "myynti",
            &[("1910", "2000.00"), ("3020", "-2000.00")],
            false,
        );
        seal_signed_table_flag(
            &ledger,
            "2026-09-15",
            "vuokra",
            &[("7690", "300.00"), ("1910", "-300.00")],
            false,
        );
        // One closed month selects monthly periods for 2026 while the rest stay open.
        let june = PeriodId::new_month(2026, 6).unwrap();
        let authority = ledger.begin_close(&june, "cp-2026-06", "test").unwrap();
        ledger.seal_period(&june, &authority, "test").unwrap();
    }
    let rows = vec![
        comparison_row("IS-15", "0.00"),
        comparison_row("BS-A", "10000.00"),
        comparison_row("BS-A-B", "10000.00"),
        comparison_row("BS-A-BII", "1550.00"),
        comparison_row("BS-A-BII4", "1550.00"),
        comparison_row("BS-A-BIV", "8450.00"),
        comparison_row("BS-L", "10000.00"),
        comparison_row("BS-LA", "10000.00"),
        comparison_row("BS-LAI", "2500.00"),
        comparison_row("BS-LAV", "7500.00"),
    ];
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::Entered {
        fiscal_year: 2025,
        start: None,
        end: None,
        rows,
    });
    let engine = march_2027(home.path());

    // Before the months are closed: one point lists all open periods, the months
    // before the move only have to be closed, and VAT belongs to the old system.
    let shown = draft_of(&engine, &input);
    let open = shown
        .points
        .iter()
        .find(|p| p.key == "subperiod-not-sealed")
        .unwrap_or_else(|| panic!("no grouped open-period point: {:?}", shown.stable_keys));
    assert!(open.title.starts_with("Kaudet "), "{}", open.title);
    assert!(open
        .detail
        .contains("aggountant run start close-period --period"));
    assert!(
        open.detail.contains("Tyhjät kaudet 1–5/2026"),
        "{}",
        open.detail
    );
    assert!(!shown
        .points
        .iter()
        .any(|p| p.key.starts_with("subperiod-not-sealed:")));
    let warning = shown
        .warnings
        .iter()
        .find(|w| w.code == WARNING_VAT_UNFILED)
        .unwrap();
    assert!(
        warning.message.contains("earlier system"),
        "{}",
        warning.message
    );
    assert!(warning.owner_text.contains("aiempaan järjestelmään"));
    assert!(
        warning.owner_text.contains("1–6/2026"),
        "{}",
        warning.owner_text
    );
    // The three opening-related vouchers are not events of 2026.
    assert!(
        !shown.stable_keys.contains(&"opening_balances".to_string()),
        "{:?}",
        shown.stable_keys
    );
    let largest = shown
        .points
        .iter()
        .find(|p| p.key == "special_cases")
        .and_then(|p| p.interview.as_ref())
        .and_then(|c| c.known.as_deref())
        .unwrap_or("")
        .replace('\u{a0}', " ");
    assert!(largest.contains("300,00 €"), "{largest}");
    assert!(!largest.contains("900,00 €"), "{largest}");
    let equity = shown
        .points
        .iter()
        .find(|p| p.key == "equity_movements")
        .unwrap();
    assert!(
        equity.detail.contains("ennen kirjanpidon siirtoa"),
        "{}",
        equity.detail
    );
    let item = equity.interview.as_ref().unwrap().items[0].clone();
    assert!(
        item.text.contains("Ennen kirjanpidon siirtoa"),
        "{}",
        item.text
    );
    assert!(item.text.contains("500,00"), "{}", item.text);

    // Wrong answers are refused by name; true answers explain what happened
    // before the move and reconcile the management loan without inventing gross
    // changes from the opening vouchers.
    let before_equity = document_request(
        &shown,
        &input,
        answer(
            "equity_movements",
            json!({"explanations":[{"movement":item.key,"reason":{"kind":"investment"}}]}),
        ),
    );
    let bad_equity = engine
        .document_update(serde_json::from_value(before_equity).unwrap(), true)
        .unwrap_err();
    assert_eq!(bad_equity.error_code(), "DOCUMENT_ANSWER", "{bad_equity}");
    let wrong_management = answer(
        "management",
        json!({"loans":[{"body":"board","opening":"1550.00","increases":"100.00",
            "repayments":"0.00","closing":"1650.00","terms":"Korko 4 %."}],
            "other_borrowers":false,"guarantees_and_pensions":{"kind":"none"}}),
    );
    let bad_loan = engine
        .document_update(
            serde_json::from_value(document_request(&shown, &input, wrong_management)).unwrap(),
            true,
        )
        .unwrap_err();
    assert_eq!(bad_loan.error_code(), "DOCUMENT_ANSWER", "{bad_loan}");
    let good_equity = try_answer(
        &engine,
        &input,
        answer(
            "equity_movements",
            json!({"explanations":[],"before_move":[{"movement":item.key,
                "increases":"0.00","decreases":"500.00","reason":{"kind":"dividend"}}]}),
        ),
    )
    .unwrap();
    assert!(note_text(&good_equity).contains("Osinkoa on jaettu 500,00 €"));
    let good_management = try_answer(
        &engine,
        &input,
        answer(
            "management",
            json!({"loans":[{"body":"board","opening":"1550.00","increases":"0.00",
                "repayments":"0.00","closing":"1550.00","terms":"Korko 4 %."}],
                "other_borrowers":false,"guarantees_and_pensions":{"kind":"none"}}),
        ),
    )
    .unwrap();
    assert!(note_text(&good_management).contains("1 550,00 €"));
    let after_loans = draft_of(&engine, &input);
    assert!(!after_loans.stable_keys.contains(&"equity_movements".into()));
    assert!(!after_loans.stable_keys.contains(&"management".into()));

    // Follow the draft to a sealed year.
    {
        let ledger = Ledger::open(home.path()).unwrap();
        for month in (1..=12).filter(|month| *month != 6) {
            let period = PeriodId::new_month(2026, month).unwrap();
            let auth = ledger
                .begin_close(&period, &format!("cp-2026-{month}"), "test")
                .unwrap();
            ledger.seal_period(&period, &auth, "test").unwrap();
        }
    }
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    assert_eq!(started.warnings.len(), 1, "{:?}", started.warnings);
    assert_eq!(started.warnings[0].code, WARNING_VAT_UNFILED);
    assert!(started.warnings[0]
        .message
        .contains("belong to the earlier system"));
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    // 5,000.00 revenue − 1,200.00 expenses = 3,800.00 result; assets 13,300.00.
    assert_eq!(archive["statements"]["result"], "3800.00");
    assert_eq!(archive["statements"]["assets_total"], "13300.00");
    assert_eq!(
        archive["statements"]["equity_liabilities_total"],
        "13300.00"
    );
}

/// The first draft of a company that moved in at mid-year, before the previous
/// year's figures are given: an opening recorded, reversed and recorded again
/// must not be told as loans and equity changes of the year.
#[test]
fn unmarked_openings_are_asked_about_in_the_first_draft() {
    use serde_json::json;
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        let entries = [
            ("1910", "8450.00"),
            ("1710", "1550.00"),
            ("7690", "900.00"),
            ("2000", "-2500.00"),
            ("2250", "-8400.00"),
        ];
        let reversed = entries.map(|(account, amount)| {
            let amount = amount
                .strip_prefix('-')
                .map_or_else(|| format!("-{amount}"), str::to_string);
            (account, amount)
        });
        let reversed: Vec<(&str, &str)> = reversed.iter().map(|(a, b)| (*a, b.as_str())).collect();
        seal_signed_table(&ledger, "2026-07-01", "avaus-1", &entries);
        seal_signed_table(&ledger, "2026-07-01", "avaus-1-peruutus", &reversed);
        seal_signed_table(&ledger, "2026-06-30", "avaus-2", &entries);
        seal_signed_table(
            &ledger,
            "2026-08-10",
            "vuokra",
            &[("7690", "300.00"), ("1910", "-300.00")],
        );
    }
    let input = no_assets_input(2026);
    assert!(input.comparison.is_none());
    let engine = march_2027(home.path());
    let known = |doc: &aggountant_process::CloseYearDocument, key: &str| {
        doc.points
            .iter()
            .find(|p| p.key == key)
            .and_then(|p| p.interview.as_ref())
            .and_then(|i| i.known.clone())
            .unwrap_or_default()
    };
    let first = draft_of(&engine, &input);
    assert!(first.stable_keys.contains(&"opening_balances".into()));
    assert!(!first.stable_keys.contains(&"equity_movements".into()));
    assert_eq!(
        known(&first, "management"),
        "Lainasaamisia on 1\u{a0}550,00\u{a0}€."
    );
    assert!(!known(&first, "special_cases").contains("Suurin"));
    try_answer(
        &engine,
        &input,
        answer("opening_balances", json!({"vouchers":[1, 3]})),
    )
    .unwrap();
    let then = draft_of(&engine, &input);
    assert!(!then.stable_keys.contains(&"opening_balances".into()));
    // Without the previous year's figures an opening is not told as a change.
    assert_eq!(
        known(&then, "management"),
        "Lainasaamisia on 1\u{a0}550,00\u{a0}€."
    );
    assert!(!then.stable_keys.contains(&"equity_movements".into()));
    let too_early = try_answer(
        &engine,
        &input,
        answer(
            "management",
            json!({"loans":[{"body":"board","opening":"1550.00","increases":"0.00",
                "repayments":"0.00","closing":"1550.00","terms":"Korko 4 %."}],
                "other_borrowers":false,"guarantees_and_pensions":{"kind":"none"}}),
        ),
    )
    .unwrap_err();
    assert!(
        too_early.to_string().contains("edellisen tilikauden luvut"),
        "{too_early}"
    );
    assert!(known(&then, "special_cases").contains("300,00\u{a0}€"));
}

/// Words in a description never make a voucher an opening balance: the books do
/// not say it, so the draft asks once and stores the answer.
#[test]
fn opening_question_is_asked_once_and_description_words_are_not_evidence() {
    use serde_json::json;
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        let date = Date::parse("2026-01-15").unwrap();
        let draft = VoucherDraft::new(
            date,
            date,
            "Avaavat saldot".into(),
            vec![
                posting("1910", "10000.00", Side::Debit),
                posting("2000", "10000.00", Side::Credit),
            ],
            None,
        )
        .unwrap();
        ledger
            .seal(
                &draft,
                &SealRequest {
                    natural_key: "ordinary-capital".into(),
                    actor: "test".into(),
                    policy_set: PolicySet::default(),
                },
            )
            .unwrap();
    }
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    let engine = march_2027(home.path());
    let shown = draft_of(&engine, &input);
    assert!(shown.stable_keys.contains(&"opening_balances".into()));
    // Until it is known, no question presents the voucher as an event.
    assert!(!shown.stable_keys.contains(&"equity_movements".into()));
    let opening = shown
        .points
        .iter()
        .find(|p| p.key == "opening_balances")
        .unwrap();
    assert_eq!(
        opening.interview.as_ref().unwrap().items[0].text,
        "tosite 1, 15.1.2026: ”Avaavat saldot”"
    );
    let unknown_opening = shown;
    // A voucher number not in the year is refused.
    let unknown = engine
        .document_update(
            serde_json::from_value(document_request(
                &unknown_opening,
                &input,
                answer("opening_balances", json!({"vouchers":[99]})),
            ))
            .unwrap(),
            true,
        )
        .unwrap_err();
    assert_eq!(unknown.error_code(), "DOCUMENT_ANSWER", "{unknown}");
    try_answer(
        &engine,
        &input,
        answer("opening_balances", json!({"vouchers":[]})),
    )
    .unwrap();
    let after = draft_of(&engine, &input);
    assert!(!after.stable_keys.contains(&"opening_balances".into()));
    let equity = after
        .points
        .iter()
        .find(|p| p.key == "equity_movements")
        .unwrap();
    let item = equity.interview.as_ref().unwrap().items[0].clone();
    assert!(item.text.contains("Tositteella lukee"), "{}", item.text);
    assert!(!item.text.contains("Ennen kirjanpidon siirtoa"));

    // Before the year has ended the after-period question says so and refuses an
    // answer with that reason, not with a wrong date.
    let before_end = ProcessEngine::open_at(
        home.path(),
        FixedClock::on_date(Date::parse("2026-06-30").unwrap()),
    );
    let early = draft_of(&before_end, &input);
    let after_period = early
        .points
        .iter()
        .find(|p| p.key == "after_period")
        .unwrap();
    let known = after_period
        .interview
        .as_ref()
        .and_then(|c| c.known.as_deref())
        .unwrap_or("");
    assert!(known.contains("vasta, kun tilikausi on päättynyt 31.12.2026"));
    let mut request = document_request(
        &early,
        &input,
        answer(
            "after_period",
            json!({"through":"2026-06-30","events":{"kind":"none"}}),
        ),
    );
    request["source_date"] = json!("2026-06-30");
    let refused = before_end
        .document_update(serde_json::from_value(request).unwrap(), true)
        .unwrap_err();
    assert_eq!(refused.error_code(), "DOCUMENT_ANSWER", "{refused}");
    assert!(refused
        .to_string()
        .contains("tilikausi on päättynyt 31.12.2026"));
}

/// A loan paid out and an equal repayment are two ordinary events, not a voucher
/// and its reversal: the gross movements stay in the management question.
#[test]
fn equal_loan_advance_and_repayment_are_not_cancelled_as_a_reversal() {
    use serde_json::json;
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        for (date, key, entries) in [
            (
                "2026-01-10",
                "pääoma",
                vec![("1910", "10000.00"), ("2000", "-10000.00")],
            ),
            (
                "2026-02-01",
                "lainasaaminen",
                vec![("1710", "1000.00"), ("1910", "-1000.00")],
            ),
            (
                "2026-03-01",
                "takaisinmaksu",
                vec![("1910", "1000.00"), ("1710", "-1000.00")],
            ),
        ] {
            seal_signed_table(&ledger, date, key, &entries);
        }
    }
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    let engine = march_2027(home.path());
    try_answer(
        &engine,
        &input,
        answer("opening_balances", json!({"vouchers":[]})),
    )
    .unwrap();
    let shown = draft_of(&engine, &input);
    let management = shown.points.iter().find(|p| p.key == "management").unwrap();
    let known = management
        .interview
        .as_ref()
        .and_then(|c| c.known.as_deref())
        .unwrap_or("")
        .replace('\u{a0}', " ");
    assert!(known.contains("lainaa annettiin 1 000,00 €"), "{known}");
    assert!(known.contains("maksettiin takaisin 1 000,00 €"), "{known}");
    let saved = try_answer(
        &engine,
        &input,
        answer(
            "management",
            json!({"loans":[{"body":"board","opening":"0.00","increases":"1000.00",
                "repayments":"1000.00","closing":"0.00","terms":"Korkoton laina."}],
                "other_borrowers":false,"guarantees_and_pensions":{"kind":"none"}}),
        ),
    )
    .unwrap();
    assert!(note_text(&saved).contains("lisäykset 1 000,00 €"));
}

fn all_current_schedule(rows: &[&str]) -> Option<Box<aggountant_domain::MaturitySchedule>> {
    Some(Box::new(aggountant_domain::MaturitySchedule {
        version: aggountant_domain::MATURITY_SCHEDULE_VERSION,
        entries: rows
            .iter()
            .map(|row_id| aggountant_domain::MaturityScheduleEntry {
                period: aggountant_domain::MaturityPeriod::Current,
                row_id: (*row_id).to_string(),
                long_term: money("0.00"),
                source: "Synthetic agreement: the whole balance is due within one year".into(),
            })
            .collect(),
    }))
}

fn share_schedule(
    row_id: &str,
    long_term: &str,
    source: &str,
) -> aggountant_domain::MaturitySchedule {
    aggountant_domain::MaturitySchedule {
        version: aggountant_domain::MATURITY_SCHEDULE_VERSION,
        entries: vec![aggountant_domain::MaturityScheduleEntry {
            period: aggountant_domain::MaturityPeriod::Current,
            row_id: row_id.to_string(),
            long_term: money(long_term),
            source: source.to_string(),
        }],
    }
}

/// A closing balance whose accounts cannot establish maturity is split only by
/// the evidenced schedule; a changed balance invalidates a split that no longer
/// fits, confirming the derived classification closes the point with one answer,
/// and the next sealed year reads the verified supplement.
#[test]
fn maturity_schedule_splits_an_unresolved_balance_and_binds_the_year() {
    use serde_json::json;
    // The second edition has no long-term account for other receivables (BII5).
    // They are nearly always current, so the draft lists them in the due dates
    // the owner confirms once and does not ask for a split; the evidenced
    // schedule can still give one.
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(
            &ledger,
            "2026-01-10",
            "pääoma",
            &[("1910", "10000.00"), ("2000", "-10000.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-02-01",
            "muu saaminen",
            &[("1730", "8000.00"), ("1910", "-8000.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-03-01",
            "myynti",
            &[("1910", "1000000.00"), ("3020", "-1000000.00")],
        );
        seal_quarters(&ledger, 2026);
    }
    let engine = march_2027(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    let shown = draft_of(&engine, &input);
    assert!(!shown
        .stable_keys
        .iter()
        .any(|key| key.starts_with("maturity-split:")));
    assert!(shown
        .html
        .replace('\u{a0}', " ")
        .contains("Muut saamiset 8 000,00 €"));
    assert!(!shown
        .document
        .balance
        .iter()
        .any(|row| row.key.contains(":long_term")));

    // The schedule splits the display rows without changing the statement figure.
    let mut scheduled = input.clone();
    scheduled.maturity = Some(Box::new(share_schedule(
        "BS-A-BII5",
        "4000.00",
        "Lainasopimus 2026, erääntyy 2028",
    )));
    let shown = draft_of(&engine, &scheduled);
    assert!(!shown
        .stable_keys
        .contains(&"maturity-split:BS-A-BII5".into()));
    assert_eq!(
        document_row(&shown.document, "BS-A-BII5:long_term")
            .current
            .as_deref(),
        Some("4\u{a0}000,00")
    );
    assert_eq!(
        document_row(&shown.document, "BS-A-BII5:short_term")
            .current
            .as_deref(),
        Some("4\u{a0}000,00")
    );
    let preview = engine
        .preview_close_year(&scheduled, &PolicySet::default())
        .unwrap();
    let statements = preview
        .statements
        .as_ref()
        .unwrap()
        .balance
        .iter()
        .find(|row| row.row_id == "BS-A-BII5")
        .unwrap();
    assert_eq!(statements.amount, "8000.00");
    let base_hash = preview.statements.as_ref().unwrap().statements_hash();
    let mut other_split = scheduled.clone();
    other_split.maturity = Some(Box::new(share_schedule(
        "BS-A-BII5",
        "3000.00",
        "Lainasopimus 2026, erääntyy 2028",
    )));
    let other_preview = engine
        .preview_close_year(&other_split, &PolicySet::default())
        .unwrap();
    assert_ne!(
        base_hash,
        other_preview.statements.as_ref().unwrap().statements_hash(),
        "a changed schedule alone must change the bound statements hash"
    );
    // A projected adjustment that reduces the balance below the split refuses it.
    let mut reduced = scheduled.clone();
    reduced.corrections = vec![CorrectionInput {
        correction_id: "loan-writeoff".into(),
        description: "Synthetic loan write-off".into(),
        debit_account: acct("7690"),
        credit_account: acct("1730"),
        amount: money("5000.00"),
    }];
    let reduced_preview = engine
        .preview_close_year(&reduced, &PolicySet::default())
        .unwrap();
    assert!(!reduced_preview.would_start);
    assert!(
        reduced_preview
            .blockers
            .iter()
            .any(|b| b.starts_with("statements-refused:") && b.contains("outside the balance")),
        "{:?}",
        reduced_preview.blockers
    );

    // Confirming the derived classification closes the check with one answer.
    let check = shown
        .points
        .iter()
        .find(|p| p.key == "maturity")
        .unwrap_or_else(|| panic!("no maturity question: {:?}", shown.stable_keys));
    assert_eq!(
        check.status,
        aggountant_domain::DocumentPointStatus::Tarkista
    );
    let confirmed = try_answer(
        &engine,
        &scheduled,
        answer("maturity", json!({"confirmed":true})),
    )
    .unwrap();
    assert!(confirmed.notes.is_empty());
    let after_confirm = draft_of(&engine, &scheduled);
    assert!(!after_confirm.stable_keys.contains(&"maturity".into()));
    assert!(!after_confirm.stable_keys.contains(&"maturity-check".into()));
    // Confirming without a schedule leaves the unresolved split open.
    let refused_false = engine
        .document_update(
            serde_json::from_value(document_request(
                &after_confirm,
                &scheduled,
                answer("maturity", json!({"confirmed":false})),
            ))
            .unwrap(),
            true,
        )
        .unwrap_err();
    assert_eq!(refused_false.error_code(), "DOCUMENT_ANSWER");

    // Explicit zero confirms all current and also removes the split question.
    let mut all_current = input.clone();
    all_current.maturity = Some(Box::new(share_schedule(
        "BS-A-BII5",
        "0.00",
        "Lainasopimus 2026, koko laina erääntyy 2027",
    )));
    let zero = draft_of(&engine, &all_current);
    assert!(!zero
        .stable_keys
        .contains(&"maturity-split:BS-A-BII5".into()));
    assert!(!zero
        .document
        .balance
        .iter()
        .any(|row| row.key == "BS-A-BII5:long_term"));
    assert_eq!(
        document_row(&zero.document, "BS-A-BII5").current.as_deref(),
        Some("8\u{a0}000,00")
    );

    // A split larger than the balance, an unknown row and a duplicate are refused.
    let mut excessive = scheduled.clone();
    excessive.maturity = Some(Box::new(share_schedule(
        "BS-A-BII5",
        "9000.00",
        "Virheellinen",
    )));
    let preview = engine
        .preview_close_year(&excessive, &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    assert!(
        preview
            .blockers
            .iter()
            .any(|b| b.starts_with("statements-refused:") && b.contains("outside the balance")),
        "{:?}",
        preview.blockers
    );
    assert_eq!(
        engine
            .start_close_year(&excessive, &PolicySet::default())
            .unwrap_err()
            .error_code(),
        "STATEMENTS"
    );
    let mut blank_source = scheduled.clone();
    blank_source.maturity = Some(Box::new(share_schedule("BS-A-BII5", "4000.00", " ")));
    assert!(engine
        .preview_close_year(&blank_source, &PolicySet::default())
        .unwrap()
        .blockers
        .iter()
        .any(|b| b.starts_with("statements-refused:") && b.contains("evidence reference")));
    let mut duplicate = scheduled.clone();
    if let Some(schedule) = &mut duplicate.maturity {
        schedule.entries.push(schedule.entries[0].clone());
    }
    assert!(engine
        .preview_close_year(&duplicate, &PolicySet::default())
        .unwrap()
        .blockers
        .iter()
        .any(|b| b.starts_with("statements-refused:") && b.contains("twice")));

    // The approved run binds the schedule; changed schedule changes the statement hash.
    let started = engine
        .start_close_year(&scheduled, &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    assert_eq!(approve_all(&engine, &run_id).status, RunStatus::Completed);
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        archive["statements"]["maturity"]["rows"][0]["row_id"],
        "BS-A-BII5"
    );
    assert_eq!(
        archive["statements"]["maturity"]["rows"][0]["long_term"],
        "4000.00"
    );
    assert_eq!(
        archive["statements"]["balance"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["row_id"] == "BS-A-BII5")
            .unwrap()["amount"],
        "8000.00"
    );

    // Next year reads the verified prior supplement for its sealed comparison,
    // recovering it from the sealing run state if the archive copy is missing.
    fs::remove_file(home.path().join("archive/2026/tilinpaatos.json")).unwrap();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_quarters(&ledger, 2027);
    }
    let mut next = no_assets_input(2027);
    next.comparison = None;
    next.maturity = Some(Box::new(share_schedule(
        "BS-A-BII5",
        "4000.00",
        "Lainasopimus 2026, erääntyy 2028",
    )));
    let draft = draft_of(&engine, &next);
    assert!(!draft
        .stable_keys
        .contains(&"maturity-split:BS-A-BII5".into()));
    assert_eq!(
        document_row(&draft.document, "BS-A-BII5:long_term")
            .previous
            .as_deref(),
        Some("4\u{a0}000,00")
    );
    assert_eq!(
        document_row(&draft.document, "BS-A-BII5:short_term")
            .previous
            .as_deref(),
        Some("4\u{a0}000,00")
    );
    // A malformed archive is refused rather than trusted as no supplement.
    fs::create_dir_all(home.path().join("archive/2026")).unwrap();
    fs::write(
        home.path().join("archive/2026/tilinpaatos.json"),
        b"not json",
    )
    .unwrap();
    assert!(engine
        .preview_close_year(&next, &PolicySet::default())
        .is_err());
}

/// On the first chart edition the draft asks for the split of loan receivables,
/// which often run over a year and have no long-term account there. The evidenced
/// schedule takes it, and one for a row that is not asked about.
#[test]
fn first_edition_keeps_the_maturity_question_and_schedule() {
    let home = init_legacy_a_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(
            &ledger,
            "2026-01-10",
            "pääoma",
            &[("1910", "10000.00"), ("2000", "-10000.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-02-01",
            "lainasaaminen",
            &[("1710", "8000.00"), ("1910", "-8000.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-03-01",
            "ostovelka",
            &[("7690", "4000.00"), ("2700", "-4000.00")],
        );
        seal_signed_table(
            &ledger,
            "2026-03-31",
            "myynti",
            &[("1910", "1000000.00"), ("3020", "-1000000.00")],
        );
        seal_quarters(&ledger, 2026);
    }
    let engine = march_2027(home.path());
    let mut input = no_assets_input(2026);
    input.comparison = Some(ComparisonInput::FirstFiscalYear);
    let shown = draft_of(&engine, &input);
    let asked: Vec<_> = shown
        .stable_keys
        .iter()
        .filter(|key| key.starts_with("maturity-split:"))
        .collect();
    assert_eq!(asked, ["maturity-split:BS-A-BII4"]);
    let mut scheduled = input.clone();
    scheduled.maturity = Some(Box::new(aggountant_domain::MaturitySchedule {
        version: aggountant_domain::MATURITY_SCHEDULE_VERSION,
        entries: [("BS-A-BII4", "4000.00"), ("BS-LD6", "4000.00")]
            .map(
                |(row_id, long_term)| aggountant_domain::MaturityScheduleEntry {
                    period: aggountant_domain::MaturityPeriod::Current,
                    row_id: row_id.into(),
                    long_term: money(long_term),
                    source: "Synthetic agreement, due in two years".into(),
                },
            )
            .into(),
    }));
    let shown = draft_of(&engine, &scheduled);
    assert!(!shown
        .stable_keys
        .iter()
        .any(|key| key.starts_with("maturity-split:")));
    assert_eq!(
        document_row(&shown.document, "BS-A-BII4:long_term")
            .current
            .as_deref(),
        Some("4\u{a0}000,00")
    );
    assert_eq!(
        document_row(&shown.document, "BS-LD6:long_term")
            .current
            .as_deref(),
        Some("4\u{a0}000,00")
    );
}

/// A sealed prior year with no maturity supplement can still be answered for
/// a row its chart cannot express, without changing the sealed statements.
#[test]
fn sealed_prior_year_without_supplement_accepts_an_entered_schedule() {
    let home = init_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(
            &ledger,
            "2025-01-10",
            "pääoma",
            &[("1910", "10000.00"), ("2000", "-10000.00")],
        );
        seal_signed_table(
            &ledger,
            "2025-02-01",
            "myynti",
            &[("1700", "5000.00"), ("3020", "-5000.00")],
        );
        seal_signed_table(
            &ledger,
            "2025-03-01",
            "kulu",
            &[("7690", "2000.00"), ("2760", "-2000.00")],
        );
        seal_signed_table(
            &ledger,
            "2025-03-31",
            "myynti käteisellä",
            &[("1910", "1000000.00"), ("3020", "-1000000.00")],
        );
        seal_quarters(&ledger, 2025);
    }
    let engine = march_2027(home.path());
    let mut prior = no_assets_input(2025);
    prior.comparison = Some(ComparisonInput::FirstFiscalYear);
    let started = engine
        .start_close_year(&prior, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(
            &ledger,
            "2026-02-01",
            "siirtovelan maksu",
            &[("2760", "2000.00"), ("1910", "-2000.00")],
        );
        seal_quarters(&ledger, 2026);
    }
    let mut input = no_assets_input(2026);
    input.comparison = None;
    let shown = draft_of(&engine, &input);
    assert!(
        !shown
            .stable_keys
            .iter()
            .any(|key| key.starts_with("maturity-split:")),
        "{:?}",
        shown.stable_keys
    );
    let mut scheduled = input.clone();
    scheduled.maturity = Some(Box::new(aggountant_domain::MaturitySchedule {
        version: aggountant_domain::MATURITY_SCHEDULE_VERSION,
        entries: vec![aggountant_domain::MaturityScheduleEntry {
            period: aggountant_domain::MaturityPeriod::Entered,
            row_id: "BS-LD11".into(),
            long_term: money("500.00"),
            source: "Synthetic accrual ledger, a part due in two years".into(),
        }],
    }));
    let shown = draft_of(&engine, &scheduled);
    assert!(!shown
        .stable_keys
        .iter()
        .any(|key| key.starts_with("maturity-split:")));
    assert_eq!(
        document_row(&shown.document, "BS-LD11:long_term")
            .previous
            .as_deref(),
        Some("500,00")
    );
    // A sealed row whose own chart can express the split refuses an override.
    let mut bad = input.clone();
    bad.maturity = Some(Box::new(aggountant_domain::MaturitySchedule {
        version: aggountant_domain::MATURITY_SCHEDULE_VERSION,
        entries: vec![aggountant_domain::MaturityScheduleEntry {
            period: aggountant_domain::MaturityPeriod::Entered,
            row_id: "BS-A-BII1".into(),
            long_term: money("1000.00"),
            source: "Synthetic agreement".into(),
        }],
    }));
    let preview = engine
        .preview_close_year(&bad, &PolicySet::default())
        .unwrap();
    assert!(!preview.would_start);
    assert!(
        preview.blockers.iter().any(|b| {
            b.starts_with("statements-refused:") && b.contains("can express its long-term portion")
        }),
        "{:?}",
        preview.blockers
    );
}

/// An edition-A sealed year compared under edition B still asks the
/// previous-year split that edition A's chart cannot express.
#[test]
fn chart_upgrade_keeps_the_first_edition_maturity_question_for_the_comparison() {
    let home = init_legacy_a_home();
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(
            &ledger,
            "2025-01-10",
            "pääoma",
            &[("1910", "10000.00"), ("2000", "-10000.00")],
        );
        seal_signed_table(
            &ledger,
            "2025-02-01",
            "lainasaaminen",
            &[("1710", "8000.00"), ("1910", "-8000.00")],
        );
        seal_signed_table(
            &ledger,
            "2025-03-31",
            "myynti",
            &[("1910", "1000000.00"), ("3020", "-1000000.00")],
        );
        seal_quarters(&ledger, 2025);
    }
    let engine = march_2027(home.path());
    let mut prior = no_assets_input(2025);
    prior.comparison = Some(ComparisonInput::FirstFiscalYear);
    let started = engine
        .start_close_year(&prior, &PolicySet::default())
        .unwrap();
    assert_eq!(
        approve_all(&engine, &started.run.run_id).status,
        RunStatus::Completed
    );
    write_edition_schedule(home.path(), &[(2026, "2026-01-01", EDITION_B)]);
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal_signed_table(
            &ledger,
            "2026-02-01",
            "takaisinmaksu",
            &[("1910", "8000.00"), ("1710", "-8000.00")],
        );
        seal_quarters(&ledger, 2026);
    }
    let mut input = no_assets_input(2026);
    input.comparison = None;
    let shown = draft_of(&engine, &input);
    assert!(
        shown
            .stable_keys
            .contains(&"maturity-split:BS-A-BII4".into()),
        "{:?}",
        shown.stable_keys
    );
    let split = shown
        .points
        .iter()
        .find(|p| p.key == "maturity-split:BS-A-BII4")
        .unwrap();
    assert!(
        split.detail.contains("8\u{a0}000,00") && split.detail.contains("(31.12.2025)"),
        "{}",
        split.detail
    );
    assert!(!split.detail.contains("(31.12.2026)"), "{}", split.detail);
    let mut scheduled = input.clone();
    scheduled.maturity = Some(Box::new(aggountant_domain::MaturitySchedule {
        version: aggountant_domain::MATURITY_SCHEDULE_VERSION,
        entries: vec![aggountant_domain::MaturityScheduleEntry {
            period: aggountant_domain::MaturityPeriod::Entered,
            row_id: "BS-A-BII4".into(),
            long_term: money("4000.00"),
            source: "Synthetic edition-A loan agreement".into(),
        }],
    }));
    let shown = draft_of(&engine, &scheduled);
    assert!(!shown
        .stable_keys
        .iter()
        .any(|key| key.starts_with("maturity-split:")));
    assert_eq!(
        document_row(&shown.document, "BS-A-BII4:long_term")
            .previous
            .as_deref(),
        Some("4\u{a0}000,00")
    );
    assert_eq!(
        document_row(&shown.document, "BS-A-BII4:short_term")
            .previous
            .as_deref(),
        Some("4\u{a0}000,00")
    );
}

/// A scheduled long-term payable enters the loans question and its repayment
/// schedule, even though the chart classified no long-term debt.
#[test]
fn new_long_term_payable_and_advance_accounts_drive_the_loans_question() {
    use serde_json::json;
    for (account, row_id, label, first, second) in [
        (
            "2523",
            "BS-LD6",
            "Ostovelat",
            ("7690", "4000.00"),
            ("2523", "-4000.00"),
        ),
        (
            "2522",
            "BS-LD5",
            "Saadut ennakot",
            ("1910", "4000.00"),
            ("2522", "-4000.00"),
        ),
    ] {
        let home = init_home();
        {
            let ledger = Ledger::open(home.path()).unwrap();
            seal_signed_table(
                &ledger,
                "2026-01-10",
                "pääoma",
                &[("1910", "10000.00"), ("2000", "-10000.00")],
            );
            seal_signed_table(&ledger, "2026-02-01", "erä", &[first, second]);
            seal_quarters(&ledger, 2026);
        }
        let engine = march_2027(home.path());
        let mut input = no_assets_input(2026);
        input.comparison = Some(ComparisonInput::FirstFiscalYear);
        let shown = draft_of(&engine, &input);
        assert!(
            shown.stable_keys.contains(&"loans".into()),
            "{account}: {:?}",
            shown.stable_keys
        );
        let loans = shown.points.iter().find(|p| p.key == "loans").unwrap();
        let known = loans
            .interview
            .as_ref()
            .and_then(|c| c.known.as_deref())
            .unwrap_or("")
            .replace('\u{a0}', " ");
        assert!(
            known.contains("Yli vuoden kuluttua maksettavia velkoja on 4 000,00 €."),
            "{account}: {known}"
        );
        let check = shown
            .points
            .iter()
            .find(|p| p.key == "maturity")
            .unwrap_or_else(|| panic!("{account}: no maturity check: {:?}", shown.stable_keys));
        let detail = check
            .interview
            .as_ref()
            .and_then(|c| c.known.as_deref())
            .unwrap_or("")
            .replace('\u{a0}', " ");
        assert!(
            detail.contains(&format!("Myöhemmin erääntyvät: {label} 4 000,00 €")),
            "{account}: {detail}"
        );
        let notice = shown
            .document
            .maturity_notice
            .as_ref()
            .expect("the draft keeps the maturity notice");
        assert!(
            notice
                .long_term_accounts
                .iter()
                .any(|a| a.account == account && a.row_id == row_id && a.amount == "4000.00"),
            "{account}: {:?}",
            notice.long_term_accounts
        );
        let saved = try_answer(
            &engine,
            &input,
            answer(
                "loans",
                json!({"repayments":[{"due":"2035-12-31","amount":"4000.00"}]}),
            ),
        )
        .unwrap();
        assert!(note_text(&saved).contains("yli viiden vuoden kuluttua 4 000,00 €"));
    }
}
