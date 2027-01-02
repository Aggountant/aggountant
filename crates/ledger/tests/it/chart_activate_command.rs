//! Slice 3 of bundled chart-edition activation: reviewed activation and
//! rollback plans, rollback evidence, stale approvals and injected publication
//! stops.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use aggountant_domain::PolicySet;
use aggountant_ledger::{ChartChangeAction, ChartPublishSeam, Ledger, SealRequest};
use aggountant_model::{AccountId, Currency, Date, Money, PeriodId, Posting, Side, VoucherDraft};

const A_VERSION: &str =
    "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b";
const B_VERSION: &str =
    "fi-general-2026@a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06";

fn reference(home: &Path) -> PathBuf {
    home.join("masterdata").join("reference")
}

fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.insert(
                    path.strip_prefix(dir).unwrap().to_path_buf(),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    files
}

fn eur() -> Currency {
    Currency::new("EUR").unwrap()
}

fn seal(ledger: &Ledger, date: &str, debit: &str, credit: &str, amount: &str, key: &str) -> u64 {
    let day = Date::parse(date).unwrap();
    let posting = |account: &str, side| Posting {
        account: AccountId::new(account).unwrap(),
        amount: Money::parse(amount, eur()).unwrap(),
        side,
        vat_code: None,
    };
    let draft = VoucherDraft::new(
        day,
        day,
        format!("Synthetic {key}"),
        vec![posting(debit, Side::Debit), posting(credit, Side::Credit)],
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
        .unwrap()
        .number
}

fn close_period(ledger: &Ledger, period: &str) {
    let period = PeriodId::parse(period).unwrap();
    let authority = ledger
        .begin_close(&period, &format!("close-{period}"), "test")
        .unwrap();
    ledger.seal_period(&period, &authority, "test").unwrap();
}

fn selector_json(home: &Path) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(reference(home).join("chart_version")).unwrap())
        .unwrap()
}

#[test]
fn activation_plans_applies_republishes_and_rolls_back_before_use() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(ledger.chart_for_year(2027).unwrap().0, A_VERSION);

    let before_tree = tree(home.path());
    let plan = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2027, B_VERSION)
        .unwrap();
    assert_eq!(plan.kind, "append");
    assert!(!plan.already_achieved);
    assert!(plan.changed);
    assert_eq!(plan.old_schedule.base, A_VERSION);
    assert_eq!(plan.new_schedule.changes.len(), 1);
    assert_eq!(plan.new_schedule.changes[0].year, 2027);
    assert_eq!(
        plan.new_schedule.changes[0].start,
        Date::parse("2027-01-01").unwrap()
    );
    assert_eq!(plan.new_schedule.changes[0].version, B_VERSION);
    assert_eq!(plan.account_diff.added.len(), 40);
    assert!(plan.account_diff.removed.is_empty());
    assert_eq!(plan.proof.status, "verified");
    assert_eq!(plan.proof.added, 40);
    assert_eq!(
        plan.resolved_dates.start,
        Date::parse("2027-01-01").unwrap()
    );
    assert_eq!(tree(home.path()), before_tree, "planning writes nothing");

    drop(ledger);
    let published = Ledger::publish_chart_change(home.path(), &plan).unwrap();
    assert_eq!(published.new_schedule, plan.new_schedule);
    let doc = selector_json(home.path());
    assert_eq!(doc["schema_version"], 2);
    assert_eq!(doc["base"], A_VERSION);
    assert_eq!(doc["changes"][0]["year"], 2027);
    assert_eq!(doc["changes"][0]["start"], "2027-01-01");
    assert_eq!(doc["changes"][0]["version"], B_VERSION);

    // A fresh open sees the new selection; exact retry is a successful no-op.
    let reopened = Ledger::open(home.path()).unwrap();
    assert_eq!(reopened.chart_for_year(2026).unwrap().0, A_VERSION);
    assert_eq!(reopened.chart_for_year(2027).unwrap().0, B_VERSION);
    assert_eq!(reopened.chart_for_year(2027).unwrap().1.len(), 138);
    let retry = reopened
        .plan_chart_change(ChartChangeAction::Activate, 2027, B_VERSION)
        .unwrap();
    assert!(retry.already_achieved);
    assert!(!retry.changed);
    let raw_before = fs::read(reference(home.path()).join("chart_version")).unwrap();
    Ledger::publish_chart_change(home.path(), &retry).unwrap();
    assert_eq!(
        fs::read(reference(home.path()).join("chart_version")).unwrap(),
        raw_before,
        "no-op apply does not rewrite the selector"
    );

    // Rollback removes only the boundary and keeps the v2 fence (empty changes).
    let rollback = reopened
        .plan_chart_change(ChartChangeAction::Rollback, 2027, B_VERSION)
        .unwrap();
    assert_eq!(rollback.kind, "rollback");
    assert!(!rollback.already_achieved);
    assert_eq!(rollback.new_schedule.changes.len(), 0);
    assert_eq!(rollback.selected_version, A_VERSION);
    assert!(rollback.downgrade_warning.is_some());
    assert!(!rollback
        .downgrade_warning
        .as_deref()
        .unwrap()
        .contains("git checkout"));
    drop(reopened);
    Ledger::publish_chart_change(home.path(), &rollback).unwrap();
    let doc = selector_json(home.path());
    assert_eq!(doc["schema_version"], 2);
    assert_eq!(doc["base"], A_VERSION);
    assert_eq!(doc["changes"], serde_json::json!([]));
    assert!(
        fs::read_to_string(reference(home.path()).join("chart_version"))
            .unwrap()
            .starts_with('{')
    );

    // Retrying the same rollback recognizes the removed edge as the next
    // allowed edge and succeeds without rewriting.
    let after_rollback = Ledger::open(home.path()).unwrap();
    let retry_rollback = after_rollback
        .plan_chart_change(ChartChangeAction::Rollback, 2027, B_VERSION)
        .unwrap();
    assert!(retry_rollback.already_achieved);
    assert!(!retry_rollback.changed);
    let raw = fs::read(reference(home.path()).join("chart_version")).unwrap();
    Ledger::publish_chart_change(home.path(), &retry_rollback).unwrap();
    assert_eq!(
        fs::read(reference(home.path()).join("chart_version")).unwrap(),
        raw
    );
}

#[test]
fn activation_refuses_wrong_target_sealed_year_and_stale_approval() {
    let home = tempfile::tempdir().unwrap();
    let ledger = crate::legacy_a_home::init_a_home(home.path());
    // A is not a forward successor; a random/unregistered version is refused.
    let err = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2027, A_VERSION)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_TARGET_NOT_ALLOWED");
    let fake = format!("fi-general-2026@{}", "0".repeat(64));
    let err = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2027, &fake)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_TARGET_NOT_ALLOWED");
    let err = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2027, "not-a-version")
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_TARGET_NOT_ALLOWED");

    // Replacing the boundary at the same year is refused.
    let plan = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2027, B_VERSION)
        .unwrap();
    drop(ledger);
    Ledger::publish_chart_change(home.path(), &plan).unwrap();
    let reopened = Ledger::open(home.path()).unwrap();
    // Moving the same selection to a later year is a repeat, not a successor.
    let err = reopened
        .plan_chart_change(ChartChangeAction::Activate, 2028, B_VERSION)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_TARGET_NOT_ALLOWED");

    // A seeded fiscal year in the affected suffix blocks activation.
    let sealed = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(sealed.path());
    {
        let ledger = Ledger::open(sealed.path()).unwrap();
        for quarter in 1..=4 {
            close_period(&ledger, &format!("2026-Q{quarter}"));
        }
        ledger
            .seal_year(
                2026,
                &format!("{:064x}", 2026),
                &Default::default(),
                "cy",
                "test",
            )
            .unwrap();
    }
    let sealed_ledger = Ledger::open(sealed.path()).unwrap();
    let err = sealed_ledger
        .plan_chart_change(ChartChangeAction::Activate, 2026, B_VERSION)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_CHANGE_BLOCKED");
    assert!(err.to_string().contains("2026"), "{err}");
    // A later open year is still schedulable even while an earlier year is open
    // or sealed; only the affected suffix is checked.
    let plan = sealed_ledger
        .plan_chart_change(ChartChangeAction::Activate, 2027, B_VERSION)
        .unwrap();
    assert_eq!(plan.new_schedule.changes[0].year, 2027);

    // A stale approval is refused by publication when the home changed after plan.
    let stale_home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(stale_home.path());
    let ledger = Ledger::open(stale_home.path()).unwrap();
    let plan = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2027, B_VERSION)
        .unwrap();
    seal(
        &ledger,
        "2026-10-01",
        "1910",
        "3000",
        "10.00",
        "moved-evidence",
    );
    drop(ledger);
    let err = Ledger::publish_chart_change(stale_home.path(), &plan).unwrap_err();
    assert_eq!(err.error_code(), "CHART_APPROVAL_STALE");
    assert_eq!(
        fs::read_to_string(reference(stale_home.path()).join("chart_version")).unwrap(),
        format!("{A_VERSION}\n"),
        "old legacy selector stays"
    );
}

#[test]
fn activate_after_a_legacy_unexplained_pin_refuses_by_voucher_and_keeps_reads() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    // Build a scheduled home and seal a B voucher, then restore the legacy
    // single-version selector: this is the unexplained legacy pin case.
    let ledger = Ledger::open(home.path()).unwrap();
    let plan = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2027, B_VERSION)
        .unwrap();
    drop(ledger);
    Ledger::publish_chart_change(home.path(), &plan).unwrap();
    let scheduled = Ledger::open(home.path()).unwrap();
    let b = seal(
        &scheduled,
        "2027-01-05",
        "1910",
        "8020",
        "50.00",
        "legacy-b",
    );
    assert_eq!(
        scheduled.voucher(b).unwrap().body.chart_version(),
        B_VERSION
    );
    fs::write(
        reference(home.path()).join("chart_version"),
        format!("{A_VERSION}\n"),
    )
    .unwrap();
    let legacy = Ledger::open(home.path()).unwrap();
    // Legacy reads remain available, but conversion for a year whose chain
    // does not include B refuses and names the voucher and version.
    assert!(legacy.verify().unwrap().ok);
    let err = legacy
        .plan_chart_change(ChartChangeAction::Activate, 2028, B_VERSION)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_CHANGE_BLOCKED");
    let message = err.to_string();
    assert!(
        message.contains("voucher 1") && message.contains(B_VERSION),
        "{message}"
    );
}

#[test]
fn activation_extension_keeps_january_pins_and_preserves_rollback_baseline() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    // Close a 2026 period on A before any activation, then activate B for 2027,
    // seal January on B, and extend B earlier into 2026.
    {
        let ledger = Ledger::open(home.path()).unwrap();
        close_period(&ledger, "2026-Q1");
    }
    let ledger = Ledger::open(home.path()).unwrap();
    let plan = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2027, B_VERSION)
        .unwrap();
    drop(ledger);
    Ledger::publish_chart_change(home.path(), &plan).unwrap();
    let scheduled = Ledger::open(home.path()).unwrap();
    let january = seal(&scheduled, "2027-01-10", "1910", "8020", "50.00", "b-jan");
    assert_eq!(
        scheduled.voucher(january).unwrap().body.chart_version(),
        B_VERSION
    );

    let ext = scheduled
        .plan_chart_change(ChartChangeAction::Activate, 2026, B_VERSION)
        .unwrap();
    assert_eq!(ext.kind, "extend");
    assert_eq!(ext.resolved_dates.old_boundary.as_ref().unwrap().year, 2027);
    assert_eq!(ext.resolved_dates.new_boundary.as_ref().unwrap().year, 2026);
    let preserved = ext.new_schedule.changes[0]
        .period_heads
        .get("2026-Q1")
        .cloned();
    assert!(
        preserved.is_some(),
        "old interval baseline preserved on extension"
    );
    drop(scheduled);
    Ledger::publish_chart_change(home.path(), &ext).unwrap();
    let reopened = Ledger::open(home.path()).unwrap();
    assert_eq!(
        reopened.voucher(january).unwrap().body.chart_version(),
        B_VERSION
    );
    assert_eq!(reopened.chart_for_year(2026).unwrap().0, B_VERSION);
    // Rollback is refused because B is in use.
    let err = reopened
        .plan_chart_change(ChartChangeAction::Rollback, 2026, B_VERSION)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_CHANGE_BLOCKED");
    assert!(err.to_string().contains("voucher 1"), "{err}");
}

#[test]
fn rollback_refuses_changed_period_filing_evidence_and_sealed_year() {
    // Period evidence changed after activation blocks rollback even without a
    // voucher pinned to B.
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    {
        let ledger = Ledger::open(home.path()).unwrap();
        close_period(&ledger, "2026-Q1");
    }
    let ledger = Ledger::open(home.path()).unwrap();
    let plan = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2026, B_VERSION)
        .unwrap();
    drop(ledger);
    assert_eq!(
        plan.new_schedule.changes[0]
            .period_heads
            .get("2026-Q1")
            .unwrap()
            .seq,
        2
    );
    Ledger::publish_chart_change(home.path(), &plan).unwrap();
    let reopened = Ledger::open(home.path()).unwrap();
    // Unchanged evidence: rollback is allowed.
    let rollback = reopened
        .plan_chart_change(ChartChangeAction::Rollback, 2026, B_VERSION)
        .unwrap();
    assert_eq!(rollback.kind, "rollback");
    // Close another affected period after activation: evidence changed.
    close_period(&reopened, "2026-Q2");
    let err = reopened
        .plan_chart_change(ChartChangeAction::Rollback, 2026, B_VERSION)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_CHANGE_BLOCKED");
    let message = err.to_string();
    assert!(
        message.contains("2026-Q2") && message.contains("transition evidence"),
        "{message}"
    );

    // Filing after activation also changes the affected filed-period baseline.
    let filed = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(filed.path());
    {
        let ledger = Ledger::open(filed.path()).unwrap();
        close_period(&ledger, "2026-Q1");
        let period = PeriodId::parse("2026-Q1").unwrap();
        let authority = ledger.acquire_filing_authority(&period, "fv-1").unwrap();
        ledger
            .file_vat_manually(&period, &authority, "omavero", "receipt-1", None, "test")
            .unwrap();
    }
    let ledger = Ledger::open(filed.path()).unwrap();
    let plan = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2026, B_VERSION)
        .unwrap();
    assert_eq!(plan.new_schedule.changes[0].filed_periods, vec!["2026-Q1"]);
    drop(ledger);
    Ledger::publish_chart_change(filed.path(), &plan).unwrap();
    let reopened = Ledger::open(filed.path()).unwrap();
    // Unchanged filed evidence allows rollback.
    let rollback = reopened
        .plan_chart_change(ChartChangeAction::Rollback, 2026, B_VERSION)
        .unwrap();
    assert_eq!(rollback.kind, "rollback");
    // Removing the filed-period baseline while the transition head still matches
    // is caught by the separate filed-period comparison.
    let raw = fs::read_to_string(reference(filed.path()).join("chart_version")).unwrap();
    let mut edited: serde_json::Value = serde_json::from_str(&raw).unwrap();
    edited["changes"][0]["filed_periods"] = serde_json::json!([]);
    fs::write(
        reference(filed.path()).join("chart_version"),
        serde_json::to_string(&edited).unwrap(),
    )
    .unwrap();
    let edited_ledger = Ledger::open(filed.path()).unwrap();
    let err = edited_ledger
        .plan_chart_change(ChartChangeAction::Rollback, 2026, B_VERSION)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_CHANGE_BLOCKED");
    let message = err.to_string();
    assert!(
        message.contains("2026-Q1") && message.contains("filed"),
        "{message}"
    );
    fs::write(reference(filed.path()).join("chart_version"), raw).unwrap();
    let reopened = Ledger::open(filed.path()).unwrap();
    // File another affected period after activation: changed period evidence
    // (and the filed set) blocks rollback.
    close_period(&reopened, "2026-Q2");
    let period = PeriodId::parse("2026-Q2").unwrap();
    let authority = reopened.acquire_filing_authority(&period, "fv-2").unwrap();
    reopened
        .file_vat_manually(&period, &authority, "omavero", "receipt-2", None, "test")
        .unwrap();
    let err = reopened
        .plan_chart_change(ChartChangeAction::Rollback, 2026, B_VERSION)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_CHANGE_BLOCKED");
    assert!(err.to_string().contains("2026-Q2"), "{err}");

    // A sealed affected year blocks rollback too (and never names git checkout).
    let sealed = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(sealed.path());
    let ledger = Ledger::open(sealed.path()).unwrap();
    let plan = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2027, B_VERSION)
        .unwrap();
    drop(ledger);
    Ledger::publish_chart_change(sealed.path(), &plan).unwrap();
    let reopened = Ledger::open(sealed.path()).unwrap();
    for quarter in 1..=4 {
        close_period(&reopened, &format!("2027-Q{quarter}"));
    }
    reopened
        .seal_year(
            2027,
            &format!("{:064x}", 2027),
            &Default::default(),
            "cy",
            "test",
        )
        .unwrap();
    let err = reopened
        .plan_chart_change(ChartChangeAction::Rollback, 2027, B_VERSION)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_CHANGE_BLOCKED");
    assert!(err.to_string().contains("sealed"), "{err}");
    assert!(!err.to_string().contains("git checkout"));
}

#[test]
fn rollback_never_pops_a_different_edge() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let ledger = Ledger::open(home.path()).unwrap();
    let plan = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2026, B_VERSION)
        .unwrap();
    drop(ledger);
    Ledger::publish_chart_change(home.path(), &plan).unwrap();
    let reopened = Ledger::open(home.path()).unwrap();
    // Requesting rollback at a later year than the actual boundary is not the
    // next allowed edge and must not pop 2026.
    let err = reopened
        .plan_chart_change(ChartChangeAction::Rollback, 2027, B_VERSION)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_TARGET_NOT_ALLOWED");
    assert_eq!(selector_json(home.path())["changes"][0]["year"], 2026);
}

#[test]
fn activation_does_not_reselect_an_opening_only_source_year_but_can_target_the_next_year() {
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(home.path());
        // Opening-only source on 2026-12-31 under A (company starts in 2027).
        seal(&ledger, "2026-12-31", "1910", "2000", "2500.00", "opening");
    }
    let ledger = Ledger::open(home.path()).unwrap();
    // Selecting B from 2026 would change the opening-source year itself and let a
    // later opening voucher split the source across editions: refused.
    let err = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2026, B_VERSION)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_CHANGE_BLOCKED");
    let message = err.to_string();
    assert!(
        message.contains("opening-only") && message.contains("split"),
        "{message}"
    );

    // Selecting B from the following year keeps the source year on A and derives
    // the cut-over target B with the identity mapping proof.
    let plan = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2027, B_VERSION)
        .unwrap();
    assert_eq!(plan.new_schedule.changes[0].year, 2027);
    drop(ledger);
    Ledger::publish_chart_change(home.path(), &plan).unwrap();
    let reopened = Ledger::open(home.path()).unwrap();
    let opening = reopened
        .fiscal_year_data(2027)
        .unwrap()
        .opening_balance
        .unwrap();
    match opening.source() {
        aggountant_model::OpeningBalanceSource::ExternalCutover {
            source_chart_version,
            target_chart_version,
            ..
        } => {
            assert_eq!(source_chart_version, A_VERSION);
            assert_eq!(target_chart_version, B_VERSION);
        }
        other => panic!("expected external cutover, got {other:?}"),
    }
}

#[test]
fn an_earlier_year_with_ordinary_activity_is_not_an_opening_only_source() {
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(home.path());
        // Ordinary 2025 activity means the later 2026-12-31 balance-only entry
        // is not a company cut-over; activating 2026 must not be blocked.
        seal(&ledger, "2025-03-31", "1910", "3000", "100.00", "sale-2025");
        seal(
            &ledger,
            "2026-12-31",
            "1910",
            "2000",
            "2500.00",
            "capital-2026",
        );
    }
    let ledger = Ledger::open(home.path()).unwrap();
    let plan = ledger
        .plan_chart_change(ChartChangeAction::Activate, 2026, B_VERSION)
        .unwrap();
    assert_eq!(plan.new_schedule.changes[0].year, 2026);
}

#[test]
fn injected_publication_stops_leave_only_old_or_new_and_retry_converges() {
    let seams = [
        (ChartPublishSeam::BeforeTempWrite, false),
        (ChartPublishSeam::AfterTempWriteBeforeSync, false),
        (ChartPublishSeam::AfterTempSyncBeforeValidation, false),
        (ChartPublishSeam::AfterTempValidationBeforeRename, false),
        (ChartPublishSeam::AfterRenameBeforeDirSync, true),
        (ChartPublishSeam::AfterDirSyncBeforeReopen, true),
        (ChartPublishSeam::AfterReopen, true),
    ];
    for (seam, new_visible) in seams {
        let home = tempfile::tempdir().unwrap();
        crate::legacy_a_home::init_a_home(home.path());
        let ledger = Ledger::open(home.path()).unwrap();
        let plan = ledger
            .plan_chart_change(ChartChangeAction::Activate, 2027, B_VERSION)
            .unwrap();
        let old_raw = fs::read(reference(home.path()).join("chart_version")).unwrap();
        drop(ledger);
        let stopped = Ledger::publish_chart_change_seam(home.path(), &plan, seam);
        assert!(stopped.is_err(), "{seam:?} should stop");

        // A fresh process sees either the complete old selector or the complete
        // new selector, never a half-written one; orphan temps are ignored.
        let raw = fs::read(reference(home.path()).join("chart_version")).unwrap();
        if new_visible {
            assert_ne!(raw, old_raw, "{seam:?}: new selector expected");
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&raw).unwrap()["schema_version"],
                2,
                "{seam:?}"
            );
            let fresh = Ledger::open(home.path()).unwrap();
            assert_eq!(fresh.chart_for_year(2027).unwrap().0, B_VERSION, "{seam:?}");
        } else {
            assert_eq!(raw, old_raw, "{seam:?}: old selector expected");
            let fresh = Ledger::open(home.path()).unwrap();
            assert_eq!(fresh.chart_for_year(2027).unwrap().0, A_VERSION, "{seam:?}");
        }
        // Orphan temp files, if any, are outside snapshot discovery and ignored.
        let orphans: Vec<_> = fs::read_dir(reference(home.path()))
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".chart_version.tmp.")
            })
            .collect();
        assert!(
            orphans.is_empty() || !new_visible,
            "{seam:?}: unexpected orphan set {orphans:?}"
        );

        // Retrying the same plan converges: the fresh home either publishes the
        // edge or recognizes it as already achieved; the original plan is stale
        // after a successful rename, so recompute it from the fresh state.
        let fresh_ledger = Ledger::open(home.path()).unwrap();
        let retry_plan = fresh_ledger
            .plan_chart_change(ChartChangeAction::Activate, 2027, B_VERSION)
            .unwrap();
        if new_visible {
            assert!(retry_plan.already_achieved, "{seam:?}");
        }
        drop(fresh_ledger);
        Ledger::publish_chart_change(home.path(), &retry_plan).unwrap();
        let final_ledger = Ledger::open(home.path()).unwrap();
        assert_eq!(final_ledger.chart_for_year(2027).unwrap().0, B_VERSION);
        assert!(final_ledger.verify().unwrap().ok);
    }
}
