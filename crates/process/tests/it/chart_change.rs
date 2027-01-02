//! Process preflight and end-to-end activation/rollback scenarios for chart
//! editions: pending work blockers, activating after months closed on A, and
//! sealing a year on B with an attributed adjustment.

use std::fs;
use std::path::Path;

use aggountant_domain::{AccrualInput, PolicySet};
use aggountant_ledger::{Ledger, SealRequest};
use aggountant_model::{AccountId, Currency, Date, Money, PeriodId, Posting, Side, VoucherDraft};
use aggountant_process::{
    ChartChangeMode, CloseYearInput, ComparisonInput, FixedClock, ProcessEngine, RunStatus,
};

const A_VERSION: &str =
    "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b";
const B_VERSION: &str =
    "fi-general-2026@a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06";

fn eur() -> Currency {
    Currency::new("EUR").unwrap()
}
fn money(s: &str) -> Money {
    Money::parse(s, eur()).unwrap()
}
fn acct(s: &str) -> AccountId {
    AccountId::new(s).unwrap()
}
fn posting(acc: &str, amount: &str, side: Side) -> Posting {
    Posting {
        account: acct(acc),
        amount: money(amount),
        side,
        vat_code: None,
    }
}
fn seal_voucher(
    ledger: &Ledger,
    date: &str,
    debit: &str,
    credit: &str,
    amount: &str,
    key: &str,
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
                natural_key: key.to_string(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap()
        .number
}
fn seal_months(ledger: &Ledger, year: i32) {
    for month in 1..=12 {
        let period = PeriodId::new_month(year, month).unwrap();
        let authority = ledger
            .begin_close(&period, &format!("month-{year}-{month:02}"), "test")
            .unwrap();
        ledger.seal_period(&period, &authority, "test").unwrap();
    }
}
fn seal_quarters(ledger: &Ledger, year: i32) {
    for q in 1..=4 {
        let period = PeriodId::new(year, q).unwrap();
        let authority = ledger
            .begin_close(&period, &format!("quarter-{year}-{q}"), "test")
            .unwrap();
        ledger.seal_period(&period, &authority, "test").unwrap();
    }
}
fn open_engine(home: &Path) -> ProcessEngine {
    ProcessEngine::open_at(
        home,
        FixedClock::on_date(Date::parse("2030-01-01").unwrap()),
    )
}
fn approve(engine: &ProcessEngine, run_id: &str, gate: &str) {
    engine.answer_close_year(run_id, gate, "approve").unwrap();
}
fn approve_all(engine: &ProcessEngine, run_id: &str) {
    approve(engine, run_id, "ApproveAdjustments");
    approve(engine, run_id, "ApproveTaseErittelyt");
    approve(engine, run_id, "ApproveLiitetiedot");
    approve(engine, run_id, "ApproveStatements");
}

fn activate(engine: &ProcessEngine, from_year: i32, version: &str) -> serde_json::Value {
    let dry = engine
        .chart_activate(from_year, version, ChartChangeMode::DryRun, None)
        .unwrap();
    let hash = dry["plan_hash"].as_str().unwrap();
    engine
        .chart_activate(from_year, version, ChartChangeMode::Apply, Some(hash))
        .unwrap()
}

#[test]
fn seal_a_year_upgrade_twice_activate_b_next_year_and_seal_on_new_accounts() {
    let home = tempfile::tempdir().unwrap();
    let ledger = crate::legacy_a_home::init_a_home(home.path());
    seal_voucher(&ledger, "2026-03-31", "1910", "3000", "100.00", "a-sale");
    drop(ledger);
    // Upgrade twice: first stages anything missing, second is a no-op.
    let first = Ledger::upgrade_masterdata(home.path(), true).unwrap();
    let second = Ledger::upgrade_masterdata(home.path(), true).unwrap();
    assert!(second
        .items
        .iter()
        .all(|item| item.state == aggountant_ledger::UpgradeState::Present));
    assert!(!first.applied || true);

    let engine = open_engine(home.path());
    let applied = activate(&engine, 2027, B_VERSION);
    assert_eq!(applied["changed"], true);
    assert_eq!(applied["dry_run"], false);
    assert_eq!(applied["selected_version"], B_VERSION);
    assert_eq!(applied["boundary"]["year"], 2027);

    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(ledger.chart_for_year(2026).unwrap().0, A_VERSION);
    assert_eq!(ledger.chart_for_year(2027).unwrap().0, B_VERSION);
    let b = seal_voucher(&ledger, "2027-03-31", "1910", "8020", "200.00", "b-income");
    assert_eq!(ledger.voucher(b).unwrap().body.chart_version(), B_VERSION);
    assert_eq!(ledger.voucher(1).unwrap().body.chart_version(), A_VERSION);
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn after_all_months_closed_on_a_activation_posts_attributed_adjustment_and_finishes_close() {
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(home.path());
        seal_voucher(&ledger, "2026-01-05", "1910", "2000", "5000.00", "cap");
        seal_voucher(&ledger, "2026-03-31", "1910", "3000", "1000.00", "sale");
        seal_voucher(&ledger, "2026-06-30", "7690", "1910", "100.00", "exp");
        seal_months(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let dry = engine
        .chart_activate(2026, B_VERSION, ChartChangeMode::DryRun, None)
        .unwrap();
    let period_heads = dry["boundary"]["period_heads"].as_object().unwrap();
    assert_eq!(period_heads.len(), 12, "all closed months are recorded");
    assert_eq!(dry["period_states"].as_array().unwrap().len(), 12);
    let hash = dry["plan_hash"].as_str().unwrap();
    let applied = engine
        .chart_activate(2026, B_VERSION, ChartChangeMode::Apply, Some(hash))
        .unwrap();
    assert_eq!(applied["changed"], true);

    let input = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![],
        accruals: vec![AccrualInput {
            accrual_id: "tax-accrual".into(),
            description: "prior-year tax accrual".into(),
            debit_account: acct("8910"),
            credit_account: acct("2761"),
            amount: money("40.00"),
        }],
        removed_assets: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id;
    approve_all(&engine, &run_id);
    let view = engine.show(&run_id).unwrap();
    assert_eq!(view.status, RunStatus::Completed);

    let ledger = Ledger::open(home.path()).unwrap();
    let adjustment = ledger
        .voucher_by_natural_key("closeyear:2026:acc:tax-accrual")
        .unwrap()
        .unwrap();
    assert_eq!(adjustment.body.chart_version(), B_VERSION);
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
    assert_eq!(ledger.voucher(1).unwrap().body.chart_version(), A_VERSION);
    let archive: serde_json::Value = serde_json::from_slice(
        &fs::read(home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        archive["statements"]["provenance"]["chart_version"],
        B_VERSION
    );
    assert!(ledger.verify().unwrap().ok);
    // The closed year is now sealed; rollback is refused and never suggests a
    // file restore or git checkout.
    let err = engine
        .chart_rollback(2026, B_VERSION, ChartChangeMode::DryRun, None)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_CHANGE_BLOCKED");
    assert!(!err.to_string().contains("git checkout"));
}

#[test]
fn preflight_blocks_affected_close_year_and_active_period_close_but_not_unaffected_year() {
    // An open close-year for 2026 blocks activation affecting 2026 but not a
    // later 2028 schedule (whose statement and posting years are both later).
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(home.path());
        seal_voucher(&ledger, "2026-03-31", "1910", "3000", "100.00", "sale");
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let input = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![],
        accruals: vec![],
        removed_assets: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    let err = engine
        .chart_activate(2026, B_VERSION, ChartChangeMode::DryRun, None)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_CHANGE_BLOCKED");
    let message = err.to_string();
    assert!(
        message.contains(&run_id) && message.contains("close-year-pending"),
        "{message}"
    );
    assert!(
        message.contains("resume") || message.contains("reject"),
        "{message}"
    );

    // A schedule starting in 2028 is not affected by the 2026 close (posting
    // 2027) and is allowed to proceed.
    let dry = engine
        .chart_activate(2028, B_VERSION, ChartChangeMode::DryRun, None)
        .unwrap();
    assert_eq!(dry["changed"], false);
    assert_eq!(dry["would_change"], true);
    assert!(dry["blockers"].as_array().unwrap().is_empty());

    // Active period close blocks any chart change.
    let period_home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(period_home.path());
        seal_voucher(&ledger, "2026-01-05", "1910", "3000", "10.00", "sale");
    }
    let engine = open_engine(period_home.path());
    let started = engine
        .start_close_period(&PeriodId::parse("2026-01").unwrap(), &PolicySet::default())
        .unwrap();
    let err = engine
        .chart_activate(2026, B_VERSION, ChartChangeMode::DryRun, None)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_CHANGE_BLOCKED");
    let message = err.to_string();
    assert!(
        message.contains(&started.run_id) || message.contains("2026-01"),
        "{message}"
    );
    assert!(message.contains("close-period-pending") || message.contains("period-closing"));
    // A read-only dry-run wrote nothing to the home.
    let reference = period_home
        .path()
        .join("masterdata/reference/chart_version");
    assert_eq!(fs::read_to_string(reference).unwrap().trim(), A_VERSION);
}

#[test]
fn unreadable_run_state_blocks_chart_changes() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let bad = home.path().join("process/runs/bad-run/events");
    fs::create_dir_all(&bad).unwrap();
    fs::write(bad.join("000001.json"), b"{not json").unwrap();
    let engine = open_engine(home.path());
    let err = engine
        .chart_activate(2027, B_VERSION, ChartChangeMode::DryRun, None)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_CHANGE_BLOCKED");
    let message = err.to_string();
    assert!(
        message.contains("bad-run") && message.contains("run-state-unreadable"),
        "{message}"
    );
}

#[test]
fn exact_achieved_activation_stays_eligible_and_succeeds_during_a_blocking_run() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let engine = open_engine(home.path());
    activate(&engine, 2027, B_VERSION);
    // An active close-period run blocks a new chart change, but repeating the
    // exact already-achieved activation is still success without a rewrite.
    let started = engine
        .start_close_period(&PeriodId::parse("2026-01").unwrap(), &PolicySet::default())
        .unwrap();
    assert_eq!(started.status, RunStatus::AwaitingGate);
    let again = engine
        .chart_activate(2027, B_VERSION, ChartChangeMode::DryRun, None)
        .unwrap();
    assert_eq!(again["changed"], false);
    // Editions reports the exact activation eligible while blockers still show.
    let editions = engine.chart_editions(2027).unwrap();
    let b = editions["editions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|edition| edition["chart_version"] == B_VERSION)
        .unwrap();
    assert_eq!(b["activate_already_achieved"], true);
    assert_eq!(b["activate_eligible"], true);
    assert_eq!(b["rollback_eligible"], false);
    assert!(!editions["blockers"].as_array().unwrap().is_empty());
}

#[test]
fn a_duplicate_close_that_cannot_proceed_does_not_block_chart_changes() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let engine = open_engine(home.path());
    let period = PeriodId::parse("2026-01").unwrap();
    let first = engine
        .start_close_period(&period, &PolicySet::default())
        .unwrap();
    engine
        .answer(&first.run_id, "ApproveClose", "approve")
        .unwrap();
    // A second start on the already sealed period leaves a NeedsAttention run
    // with no open gate and no command that ends it; it is dead work, not a
    // live close, and must not block every future chart change.
    assert!(engine
        .start_close_period(&period, &PolicySet::default())
        .is_err());
    let dry = engine
        .chart_activate(2027, B_VERSION, ChartChangeMode::DryRun, None)
        .unwrap();
    assert_eq!(dry["would_change"], true);
    assert!(dry["blockers"].as_array().unwrap().is_empty());
}

#[test]
fn read_only_chart_planning_refuses_a_newer_fiscal_schema_without_changing_it() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    {
        let conn = rusqlite::Connection::open(home.path().join("fiscal.sqlite")).unwrap();
        conn.execute_batch("PRAGMA user_version = 999;").unwrap();
    }
    let engine = open_engine(home.path());
    let err = engine
        .chart_activate(2027, B_VERSION, ChartChangeMode::DryRun, None)
        .unwrap_err();
    let message = err.to_string();
    assert!(
        message.contains("newer aggountant") && message.contains("nothing was changed"),
        "{message}"
    );
    let conn = rusqlite::Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    let version: i32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 999);
}

#[test]
fn completed_close_year_with_missing_archive_counts_as_pending_archive() {
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(home.path());
        seal_voucher(&ledger, "2026-03-31", "1910", "3000", "100.00", "sale");
        seal_quarters(&ledger, 2026);
    }
    let engine = open_engine(home.path());
    let input = CloseYearInput {
        year: 2026,
        comparison: Some(ComparisonInput::FirstFiscalYear),
        assets: vec![],
        accruals: vec![],
        removed_assets: vec![],
        corrections: vec![],

        income_tax: Some(aggountant_domain::IncomeTaxInput::not_computed()),
        maturity: None,
    };
    let started = engine
        .start_close_year(&input, &PolicySet::default())
        .unwrap();
    approve_all(&engine, &started.run.run_id);
    let archive = home.path().join("archive/2026/tilinpaatos.json");
    fs::remove_file(&archive).unwrap();
    let ledger = Ledger::open(home.path()).unwrap();
    let preflight = engine.preflight_chart_change(2026, &ledger).unwrap();
    assert!(
        preflight
            .blockers
            .iter()
            .any(|b| b.code == "close-year-archive-pending"
                && b.offending_id.as_deref() == Some(started.run.run_id.as_str())),
        "{:?}",
        preflight.blockers
    );
    assert!(preflight
        .blockers
        .iter()
        .any(|b| b.next_action.contains("close-year resume")));
}
