//! Slice 2 of bundled chart-edition activation: per-year chart selection, dated
//! routing of readers and writers, mixed-edition VAT, attribution, prior closes,
//! boundary cut-overs, report traces and journal names. Homes are built by hand.

use std::fs;
use std::path::{Path, PathBuf};

use aggountant_domain::{vat_expand, PolicySet, VatExpandInput, VatTreatment};
use aggountant_ledger::{
    BankBatch, BankEntryFacts, BankEventBooking, BankEventEntry, BankEventOutcome, FiscalYearState,
    JournalRange, Ledger, MonthlyReportOptions, SealRequest,
};
use aggountant_model::{
    AccountId, Currency, Date, Money, OpeningBalanceSource, PeriodId, Posting, Side, VoucherDraft,
};
use sha2::{Digest, Sha256};

const A_VERSION: &str =
    "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b";
const B_VERSION: &str =
    "fi-general-2026@212addbd06cac86fc0f7600cd8d43de8317fa14aaf806e8a0544c6520e7e302e";
const B_DIGEST: &str = "212addbd06cac86fc0f7600cd8d43de8317fa14aaf806e8a0544c6520e7e302e";

fn reference(home: &Path) -> PathBuf {
    home.join("masterdata").join("reference")
}

fn eur() -> Currency {
    Currency::new("EUR").unwrap()
}

/// Write a strict v2 schedule into the home's `chart_version` file.
fn write_schedule(home: &Path, changes: &[(i32, &str, &str)]) {
    let changes: Vec<serde_json::Value> = changes
        .iter()
        .map(|(year, start, version)| {
            serde_json::json!({
                "year": year,
                "start": start,
                "version": version,
            })
        })
        .collect();
    let document = serde_json::json!({
        "schema_version": 2,
        "base": A_VERSION,
        "changes": changes,
    });
    fs::write(
        reference(home).join("chart_version"),
        serde_json::to_string(&document).unwrap(),
    )
    .unwrap();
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

fn seal_vat_purchase(ledger: &Ledger, key: &str, amount: &str, date: &str) -> u64 {
    let day = Date::parse(date).unwrap();
    let draft = vat_expand(&VatExpandInput {
        amount: Money::parse(amount, eur()).unwrap(),
        net_account: AccountId::new("7690").unwrap(),
        contra_account: AccountId::new("1910").unwrap(),
        treatment: VatTreatment::DomesticInput {
            rate_class: "domestic-standard".into(),
        },
        document_date: day,
        posting_date: day,
        description: format!("Synthetic VAT purchase {key}"),
        attachment_ref: None,
        source_vat: None,
    })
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

fn seal_calendar_year(ledger: &Ledger, year: i32) {
    for quarter in 1..=4 {
        let period = PeriodId::new(year, quarter).unwrap();
        let authority = ledger
            .begin_close(&period, &format!("close-{period}"), "test")
            .unwrap();
        ledger.seal_period(&period, &authority, "test").unwrap();
    }
    let view = ledger
        .seal_year(
            year,
            &format!("{year:064x}"),
            &Default::default(),
            &format!("close-year-{year}"),
            "test",
        )
        .unwrap();
    assert_eq!(view.state, FiscalYearState::Sealed);
}

fn report_bytes(ledger: &Ledger, month: &str) -> Vec<u8> {
    let period = PeriodId::parse(month).unwrap();
    let report = ledger
        .monthly_statements_report(&period, "Esimerkki Oy", MonthlyReportOptions::default())
        .unwrap();
    serde_json::to_vec(&report).unwrap()
}

#[test]
fn chart_selection_resolves_by_fiscal_start_and_bare_list_refuses_multiple_editions() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);

    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(ledger.chart_base_version().unwrap(), A_VERSION);
    assert_eq!(ledger.chart_for_year(2026).unwrap().0, A_VERSION);
    assert_eq!(ledger.chart_for_year(2027).unwrap().0, B_VERSION);
    assert_eq!(ledger.chart_for_year(2028).unwrap().0, B_VERSION);
    assert_eq!(
        ledger
            .chart_on(Date::parse("2026-12-31").unwrap())
            .unwrap()
            .0,
        A_VERSION
    );
    assert_eq!(
        ledger
            .chart_on(Date::parse("2027-01-01").unwrap())
            .unwrap()
            .0,
        B_VERSION
    );
    assert_eq!(ledger.chart_for_year(2026).unwrap().1.len(), 98);
    assert_eq!(ledger.chart_for_year(2027).unwrap().1.len(), 134);
    assert_eq!(ledger.chart_at_version(B_VERSION).unwrap().len(), 134);
    assert_eq!(
        ledger
            .chart_list(Some(Date::parse("2026-06-01").unwrap()))
            .unwrap()
            .len(),
        98
    );
    assert_eq!(
        ledger
            .chart_list(Some(Date::parse("2027-06-01").unwrap()))
            .unwrap()
            .len(),
        134
    );
    let err = ledger.chart_list(None).unwrap_err();
    assert_eq!(err.error_code(), "CHART_SELECTION_REQUIRED");
    assert!(err.to_string().contains("--at"), "{err}");
}

#[test]
fn backdated_seal_uses_the_postings_own_chart_and_a_fresh_approval_requires_it() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    let ledger = Ledger::open(home.path()).unwrap();

    // Posting date 2026 selects A even while the home also selects B in 2027.
    let old = seal(&ledger, "2026-12-31", "1910", "3000", "100.00", "backdated");
    let old_view = ledger.voucher(old).unwrap();
    assert_eq!(old_view.body.chart_version(), A_VERSION);
    assert_eq!(old_view.provenance.chart_version, A_VERSION);

    let new = seal(&ledger, "2027-01-02", "1910", "8020", "200.00", "new-year");
    let new_view = ledger.voucher(new).unwrap();
    assert_eq!(new_view.body.chart_version(), B_VERSION);

    // A fresh source-bound approval under the old edition is stale for a 2027
    // posting and is refused; the right edition succeeds.
    let day = Date::parse("2027-02-01").unwrap();
    let draft = VoucherDraft::new(
        day,
        day,
        "Synthetic approval".into(),
        vec![
            Posting {
                account: AccountId::new("1910").unwrap(),
                amount: Money::parse("10.00", eur()).unwrap(),
                side: Side::Debit,
                vat_code: None,
            },
            Posting {
                account: AccountId::new("8020").unwrap(),
                amount: Money::parse("10.00", eur()).unwrap(),
                side: Side::Credit,
                vat_code: None,
            },
        ],
        None,
    )
    .unwrap();
    let request = SealRequest {
        natural_key: "approved".into(),
        actor: "test".into(),
        policy_set: PolicySet::default(),
    };
    let err = ledger
        .seal_with_source_fingerprint_at_chart(&draft, &request, "fp", A_VERSION)
        .unwrap_err();
    assert_eq!(err.error_code(), "CHART_VERSION_CHANGED");
    let sealed = ledger
        .seal_with_source_fingerprint_at_chart(&draft, &request, "fp", B_VERSION)
        .unwrap();
    assert_eq!(sealed.chart_version, B_VERSION);

    // A committed natural key replays on its original pin before a fresh approval
    // is compared, even if the selection later moves that posting year's default.
    let replay = ledger
        .seal_with_source_fingerprint_at_chart(&draft, &request, "fp", A_VERSION)
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.number, sealed.number);
    assert_eq!(replay.chart_version, B_VERSION);

    // Changed source facts still conflict instead of replaying.
    let conflict = ledger
        .seal_with_source_fingerprint_at_chart(&draft, &request, "changed", B_VERSION)
        .unwrap_err();
    assert_eq!(conflict.error_code(), "IDEMPOTENCY_KEY_REUSE");
}

#[test]
fn extending_b_earlier_keeps_january_pinned_to_b_and_accepts_old_a_vouchers() {
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(home.path());
        seal(&ledger, "2026-12-15", "1910", "3000", "100.00", "a-2026");
    }
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    let ledger = Ledger::open(home.path()).unwrap();
    let january = seal(&ledger, "2027-01-10", "1910", "8020", "50.00", "b-jan");
    assert_eq!(
        ledger.voucher(january).unwrap().body.chart_version(),
        B_VERSION
    );
    drop(ledger);

    // Hand-extend the last boundary earlier into the still-open prior year after
    // January already used B. Old A pins stay valid predecessors.
    write_schedule(home.path(), &[(2026, "2026-01-01", B_VERSION)]);
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger
            .chart_on(Date::parse("2026-06-01").unwrap())
            .unwrap()
            .0,
        B_VERSION
    );
    assert_eq!(
        ledger.voucher(january).unwrap().body.chart_version(),
        B_VERSION
    );
    assert_eq!(ledger.voucher(1).unwrap().body.chart_version(), A_VERSION);

    let later = seal(&ledger, "2026-06-15", "1910", "8020", "75.00", "b-2026");
    assert_eq!(
        ledger.voucher(later).unwrap().body.chart_version(),
        B_VERSION
    );
    let data = ledger.fiscal_year_data(2026).unwrap();
    assert_eq!(data.chart_version, B_VERSION);
    assert_eq!(data.chart.len(), 134);
    assert_eq!(data.vouchers.len(), 2);
    assert!(ledger.verify().unwrap().ok);
    // The prior year now closes under B with the old A-pinned voucher accepted as
    // a predecessor, and 2027 still selects B.
    seal_calendar_year(&ledger, 2026);
    assert_eq!(
        ledger.fiscal_year_data(2027).unwrap().chart_version,
        B_VERSION
    );
}

#[test]
fn mixed_vat_resolves_each_sealed_pin_and_uses_the_combined_role_table() {
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(home.path());
        let first = seal_vat_purchase(&ledger, "a-vat", "125.50", "2026-02-10");
        assert_eq!(
            ledger.voucher(first).unwrap().body.chart_version(),
            A_VERSION
        );
    }
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    drop(Ledger::open(home.path()).unwrap());
    // Extend B into 2026 so a new 2026 voucher pins B in the same VAT month as
    // the old A-pinned one.
    write_schedule(home.path(), &[(2026, "2026-01-01", B_VERSION)]);
    let ledger = Ledger::open(home.path()).unwrap();
    let second = seal_vat_purchase(&ledger, "b-vat", "125.50", "2026-02-15");
    assert_eq!(
        ledger.voucher(second).unwrap().body.chart_version(),
        B_VERSION
    );

    let period = PeriodId::parse("2026-02").unwrap();
    let vouchers = ledger.vat_period_vouchers(&period).unwrap();
    assert_eq!(vouchers.len(), 2);
    assert_eq!(vouchers[0].chart_version(), A_VERSION);
    assert_eq!(vouchers[1].chart_version(), B_VERSION);
    let figures = ledger
        .derive_vat_filing_figures(&period, &vouchers)
        .unwrap();
    assert_eq!(figures.purchase_vat.amount_str(), "51.00");
}

#[test]
fn attribution_allows_shared_ids_from_b_into_a_and_refuses_b_only_accounts() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    let ledger = Ledger::open(home.path()).unwrap();

    let b_only = seal(
        &ledger,
        "2027-01-10",
        "8910",
        "1910",
        "40.00",
        "tax-expense",
    );
    assert_eq!(
        ledger.voucher(b_only).unwrap().body.chart_version(),
        B_VERSION
    );
    let err = ledger
        .attribute_adjustment(b_only, 2026, "close-2026", "test")
        .unwrap_err();
    assert_eq!(err.error_code(), "ACCOUNT_NOT_FOUND");
    let message = err.to_string();
    assert!(
        message.contains("8910") && message.contains("2026"),
        "{message}"
    );

    let shared = seal(
        &ledger,
        "2027-01-11",
        "7690",
        "1910",
        "20.00",
        "shared-adjustment",
    );
    assert_eq!(
        ledger.voucher(shared).unwrap().body.chart_version(),
        B_VERSION
    );
    let attributed = ledger
        .attribute_adjustment(shared, 2026, "close-2026", "test")
        .unwrap();
    assert_eq!(attributed.effective_year, 2026);

    let data = ledger.fiscal_year_data(2026).unwrap();
    assert_eq!(data.chart_version, A_VERSION);
    assert!(data
        .vouchers
        .iter()
        .any(|voucher| { voucher.number() == shared && voucher.chart_version() == B_VERSION }));
    let report = report_bytes(&ledger, "2026-12");
    assert!(!report.is_empty());
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn prior_close_opening_uses_target_edition_role_and_old_year_bytes_stay_unchanged() {
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(home.path());
        seal(&ledger, "2026-01-05", "1910", "2000", "5000.00", "cap");
        seal(&ledger, "2026-03-31", "1910", "3000", "10000.00", "sale");
        seal_calendar_year(&ledger, 2026);
    }
    let before_package = {
        let ledger = Ledger::open(home.path()).unwrap();
        let package = ledger
            .close_package_hash_for_year(2026, "synthetic-policy", &"a".repeat(64))
            .unwrap();
        let march = report_bytes(&ledger, "2026-03");
        (package, march)
    };
    let before_vouchers = fs::read(home.path().join("fiscal.sqlite")).unwrap();

    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    let ledger = Ledger::open(home.path()).unwrap();
    let current = Ledger::open(home.path()).unwrap();
    assert_eq!(
        current
            .close_package_hash_for_year(2026, "synthetic-policy", &"a".repeat(64))
            .unwrap(),
        before_package.0,
        "earlier year package hash is unchanged"
    );
    assert_eq!(
        report_bytes(&current, "2026-03"),
        before_package.1,
        "earlier year report bytes are unchanged"
    );
    assert_eq!(
        fs::read(home.path().join("fiscal.sqlite")).unwrap(),
        before_vouchers,
        "selector change writes no fiscal data"
    );

    let opening = ledger
        .fiscal_year_data(2027)
        .unwrap()
        .opening_balance
        .unwrap();
    let OpeningBalanceSource::PriorFiscalYear {
        role_policy_hash, ..
    } = opening.source()
    else {
        panic!("expected prior-year opening");
    };
    let projection = serde_json::json!({
        "schema_version": 1,
        "chart_version": B_VERSION,
        "retained_earnings_account": "2250"
    });
    let expected = hex::encode(Sha256::digest(
        aggountant_wire::canonical_bytes(&projection).unwrap(),
    ));
    assert_eq!(role_policy_hash.to_hex(), expected);
    assert!(opening
        .postings()
        .iter()
        .any(|posting| posting.account.as_str() == "2250"));
}

#[test]
fn cutover_reconstruction_uses_target_edition_and_refuses_a_split_source() {
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(home.path());
        seal(
            &ledger,
            "2026-12-31",
            "1910",
            "2000",
            "2500.00",
            "open-capital",
        );
        seal(&ledger, "2026-12-31", "1910", "2400", "400.00", "open-loan");
    }
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    let ledger = Ledger::open(home.path()).unwrap();
    let opening = ledger
        .fiscal_year_data(2027)
        .unwrap()
        .opening_balance
        .unwrap();
    let OpeningBalanceSource::ExternalCutover {
        source_chart_version,
        target_chart_version,
        live_period,
        ..
    } = opening.source()
    else {
        panic!("expected external cutover");
    };
    assert_eq!(source_chart_version, A_VERSION);
    assert_eq!(target_chart_version, B_VERSION);
    assert_eq!(live_period, &PeriodId::parse("2027-01").unwrap());

    // A split opening-only source across A and B is refused by name, never bridged
    // by equal numbers.
    let split = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(split.path());
        seal(
            &ledger,
            "2026-12-31",
            "1910",
            "2000",
            "2500.00",
            "open-capital",
        );
    }
    write_schedule(split.path(), &[(2026, "2026-01-01", B_VERSION)]);
    let ledger = Ledger::open(split.path()).unwrap();
    seal(
        &ledger,
        "2026-12-31",
        "1910",
        "2400",
        "400.00",
        "open-loan-b",
    );
    let err = ledger.fiscal_year_data(2027).unwrap_err();
    assert_eq!(err.error_code(), "PERIOD_NOT_SEALED");
    let message = err.to_string();
    assert!(
        message.contains("split") && message.contains(A_VERSION) && message.contains(B_VERSION),
        "{message}"
    );
}

#[test]
fn b_only_accounts_flow_through_report_traces_and_journal_export_names() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    let ledger = Ledger::open(home.path()).unwrap();
    seal(
        &ledger,
        "2027-03-02",
        "1910",
        "8020",
        "100.00",
        "income-8020",
    );
    seal(
        &ledger,
        "2027-03-03",
        "8310",
        "1910",
        "10.00",
        "late-interest",
    );
    seal(
        &ledger,
        "2027-03-04",
        "8360",
        "1910",
        "20.00",
        "impair-fixed",
    );
    seal(
        &ledger,
        "2027-03-05",
        "8370",
        "1910",
        "30.00",
        "impair-current",
    );
    seal(&ledger, "2027-03-06", "8910", "1910", "40.00", "prior-tax");

    let report = ledger
        .monthly_statements_report(
            &PeriodId::parse("2027-03").unwrap(),
            "Esimerkki Oy",
            MonthlyReportOptions::default(),
        )
        .unwrap();
    assert_eq!(report.provenance.chart_version, B_VERSION);
    assert_eq!(report.provenance.kpa_policy_version, "2026-02");
    let income = &report.sections.month_income;
    let row = |id: &str| {
        income
            .rows
            .iter()
            .find(|row| row.row_id == id)
            .unwrap_or_else(|| panic!("missing row {id}"))
    };
    assert_eq!(row("IS-RAHOITUS-TUOTOT").amount, "100.00");
    assert_eq!(row("IS-RAHOITUS-KULUT").amount, "60.00");
    assert_eq!(row("IS-TULOVEROT").amount, "40.00");
    for (row_id, account) in [
        ("IS-RAHOITUS-TUOTOT", "8020"),
        ("IS-RAHOITUS-KULUT", "8310"),
        ("IS-RAHOITUS-KULUT", "8360"),
        ("IS-RAHOITUS-KULUT", "8370"),
        ("IS-TULOVEROT", "8910"),
    ] {
        let account_row = row(row_id)
            .accounts
            .iter()
            .find(|trace| trace.account == account)
            .unwrap_or_else(|| panic!("missing account {account} on {row_id}"));
        assert!(
            !account_row.sources.is_empty(),
            "account {account} keeps its source trace"
        );
        assert!(account_row.sources.iter().all(|source| matches!(
            source,
            aggountant_ledger::ReportSourceRef::SealedVoucher { chart_version, .. }
                if chart_version == B_VERSION
        )));
    }

    let export = ledger
        .export_journal(&JournalRange::FiscalYear(2027))
        .unwrap();
    let names: std::collections::BTreeMap<String, (String, aggountant_model::AccountKind)> = ledger
        .chart_at_version(B_VERSION)
        .unwrap()
        .into_iter()
        .map(|account| {
            (
                account.id.as_str().to_string(),
                (account.name, account.kind),
            )
        })
        .collect();
    for account in ["8020", "8310", "8360", "8370", "8910"] {
        let exported = export
            .accounts
            .iter()
            .find(|entry| entry.id == account)
            .unwrap_or_else(|| panic!("journal export misses {account}"));
        let (name, kind) = &names[account];
        assert_eq!(&exported.name, name);
        assert_eq!(&exported.kind, kind);
    }
    // A bare list on this multi-edition home still refuses, and a 2026 draft
    // cannot post the B-only account: no latest-chart fallback.
    assert_eq!(
        ledger.chart_list(None).unwrap_err().error_code(),
        "CHART_SELECTION_REQUIRED"
    );
    let day = Date::parse("2026-06-01").unwrap();
    let draft = VoucherDraft::new(
        day,
        day,
        "Synthetic no fallback".into(),
        vec![
            Posting {
                account: AccountId::new("1910").unwrap(),
                amount: Money::parse("10.00", eur()).unwrap(),
                side: Side::Debit,
                vat_code: None,
            },
            Posting {
                account: AccountId::new("8020").unwrap(),
                amount: Money::parse("10.00", eur()).unwrap(),
                side: Side::Credit,
                vat_code: None,
            },
        ],
        None,
    )
    .unwrap();
    let err = ledger.validate(&draft).unwrap_err();
    assert_eq!(err.error_code(), "ACCOUNT_NOT_FOUND");
}

#[test]
fn non_calendar_short_extended_and_skipped_boundaries_follow_actual_starts() {
    // A short first year: its label is 2026 and it starts in July 2026.
    let short = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(short.path());
        ledger
            .define_fiscal_year(
                Date::parse("2026-07-01").unwrap(),
                Date::parse("2026-12-31").unwrap(),
                "test",
            )
            .unwrap();
    }
    write_schedule(short.path(), &[(2026, "2026-07-01", B_VERSION)]);
    let ledger = Ledger::open(short.path()).unwrap();
    assert_eq!(ledger.chart_for_year(2026).unwrap().0, B_VERSION);
    assert_eq!(
        ledger
            .chart_on(Date::parse("2026-07-01").unwrap())
            .unwrap()
            .0,
        B_VERSION
    );
    assert_eq!(
        ledger
            .chart_on(Date::parse("2026-06-30").unwrap())
            .unwrap_err()
            .error_code(),
        "FISCAL_YEAR_UNDEFINED"
    );

    // An 18-month year ending 2027 skips label 2026; a boundary naming 2026 is
    // refused, and a moved start for 2027 is refused.
    let extended = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(extended.path());
        ledger
            .define_fiscal_year(
                Date::parse("2026-07-01").unwrap(),
                Date::parse("2027-12-31").unwrap(),
                "test",
            )
            .unwrap();
    }
    write_schedule(extended.path(), &[(2026, "2026-01-01", B_VERSION)]);
    let err = Ledger::open(extended.path()).map(|_| ()).unwrap_err();
    assert_eq!(err.error_code(), "MASTERDATA_CORRUPT");
    assert!(err.to_string().contains("missing or skipped"), "{err}");
    write_schedule(extended.path(), &[(2027, "2027-01-01", B_VERSION)]);
    let err = Ledger::open(extended.path()).map(|_| ()).unwrap_err();
    assert_eq!(err.error_code(), "MASTERDATA_CORRUPT");
    assert!(err.to_string().contains("starts"), "{err}");
    write_schedule(extended.path(), &[(2027, "2026-07-01", B_VERSION)]);
    let ledger = Ledger::open(extended.path()).unwrap();
    assert_eq!(ledger.chart_for_year(2027).unwrap().0, B_VERSION);
    assert_eq!(
        ledger.fiscal_year(2026).unwrap_err().error_code(),
        "FISCAL_YEAR_UNDEFINED"
    );
}

#[test]
fn calendar_redefinition_that_moves_a_selection_boundary_is_refused_before_commit() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    let ledger = Ledger::open(home.path()).unwrap();
    let before = ledger.rejection_count().unwrap();
    let err = ledger
        .define_fiscal_year(
            Date::parse("2026-07-01").unwrap(),
            Date::parse("2027-06-30").unwrap(),
            "test",
        )
        .unwrap_err();
    assert_eq!(err.error_code(), "FISCAL_YEAR_CONFLICT");
    assert!(err.to_string().contains("2027"), "{err}");
    assert_eq!(ledger.rejection_count().unwrap(), before + 1);
    assert!(ledger.fiscal_calendar().unwrap().defined().is_empty());
    Ledger::open(home.path()).unwrap();
}

#[test]
fn broken_selector_missing_role_and_missing_snapshot_are_refused_and_upgrade_fills_only_missing() {
    let invalid_documents = [
        "{not json".to_string(),
        format!(r#"{{"schema_version":2,"base":"{A_VERSION}","base":"{A_VERSION}","changes":[]}}"#),
        format!(r#"{{"schema_version":2,"base":"{A_VERSION}","changes":[],"extra":true}}"#),
        format!(r#"{{"schema_version":1,"base":"{A_VERSION}","changes":[]}}"#),
        format!(r#"{{"schema_version":2,"base":"{B_VERSION}","changes":[]}}"#),
        serde_json::json!({
            "schema_version": 2,
            "base": A_VERSION,
            "changes": [{"year": 2027, "start": "2027-01-01", "version": "not-a-version"}]
        })
        .to_string(),
        serde_json::json!({
            "schema_version": 2,
            "base": A_VERSION,
            "changes": [{
                "year": 2027,
                "start": "2027-01-01",
                "version": format!("fi-general-2026@{}", "0".repeat(64))
            }]
        })
        .to_string(),
    ];
    for (index, document) in invalid_documents.iter().enumerate() {
        let home = tempfile::tempdir().unwrap();
        crate::legacy_a_home::init_a_home(home.path());
        fs::write(reference(home.path()).join("chart_version"), document).unwrap();
        let err = Ledger::open(home.path()).map(|_| ()).unwrap_err();
        assert_eq!(
            err.error_code(),
            "MASTERDATA_CORRUPT",
            "document {index}: {err}"
        );
        let upgrade = Ledger::upgrade_masterdata(home.path(), false).unwrap_err();
        assert_eq!(
            upgrade.error_code(),
            "MASTERDATA_CORRUPT",
            "upgrade document {index}: {upgrade}"
        );
    }

    // Missing role sidecar: open refuses by name, upgrade plans and fills it.
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    fs::remove_dir_all(reference(home.path()).join("chart-roles")).unwrap();
    let err = Ledger::open(home.path()).map(|_| ()).unwrap_err();
    assert_eq!(err.error_code(), "MASTERDATA_CORRUPT");
    assert!(err.to_string().contains("sidecar"), "{err}");
    let plan = Ledger::upgrade_masterdata(home.path(), false).unwrap();
    assert!(
        plan.masterdata_check.is_none(),
        "{:?}",
        plan.masterdata_check
    );
    Ledger::upgrade_masterdata(home.path(), true).unwrap();
    Ledger::open(home.path()).unwrap();

    // Missing changed snapshot: open refuses, upgrade restores it.
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    fs::remove_file(
        reference(home.path())
            .join("chart-snapshots")
            .join(format!("{B_DIGEST}.json")),
    )
    .unwrap();
    let err = Ledger::open(home.path()).map(|_| ()).unwrap_err();
    assert_eq!(err.error_code(), "MASTERDATA_CORRUPT");
    assert!(err.to_string().contains("snapshot"), "{err}");
    let plan = Ledger::upgrade_masterdata(home.path(), false).unwrap();
    assert!(
        plan.masterdata_check.is_none(),
        "{:?}",
        plan.masterdata_check
    );
    let applied = Ledger::upgrade_masterdata(home.path(), true).unwrap();
    assert_eq!(applied.base_chart_version, A_VERSION);
    assert_eq!(applied.chart_schedule.len(), 1);
    assert_eq!(applied.chart_schedule[0].version, B_VERSION);
    Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger_json(&home),
        serde_json::json!({
            "schema_version": 2,
            "base": A_VERSION,
            "changes": [{
                "year": 2027,
                "start": "2027-01-01",
                "version": B_VERSION
            }]
        })
    );
}

fn ledger_json(home: &tempfile::TempDir) -> serde_json::Value {
    let raw = fs::read_to_string(reference(home.path()).join("chart_version")).unwrap();
    serde_json::from_str(&raw).unwrap()
}

#[test]
fn pre_schedule_reader_fence_survives_changes_and_undo_empty_schedule() {
    // A pre-schedule reader compares the whole chart_version file with the base
    // version. Both the scheduled and an undone empty v2 document differ from it.
    for changes in [vec![(2027, "2027-01-01", B_VERSION)], Vec::new()] {
        let home = tempfile::tempdir().unwrap();
        crate::legacy_a_home::init_a_home(home.path());
        write_schedule(home.path(), &changes);
        let raw = fs::read_to_string(reference(home.path()).join("chart_version")).unwrap();
        assert_ne!(raw.trim(), A_VERSION);
        assert!(raw.trim().starts_with('{'));
        let ledger = Ledger::open(home.path()).unwrap();
        assert_eq!(ledger.chart_base_version().unwrap(), A_VERSION);
        let before = raw.as_bytes().to_vec();
        let applied = Ledger::upgrade_masterdata(home.path(), true).unwrap();
        assert_eq!(applied.base_chart_version, A_VERSION);
        assert_eq!(applied.chart_schedule.len(), changes.len());
        assert_eq!(
            fs::read(reference(home.path()).join("chart_version")).unwrap(),
            before,
            "upgrade never rewrites the selector"
        );
        assert!(ledger.verify().unwrap().ok);
    }
}

#[test]
fn one_statement_spanning_new_year_books_each_entry_on_its_selected_edition_and_replays() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    let ledger = Ledger::open(home.path()).unwrap();
    let statement = ledger
        .attach_artifact(b"<statement spanning New Year/>")
        .unwrap();

    let make_entry = |bank_ref: &str, date: &str, account: &str, amount: &str| {
        let day = Date::parse(date).unwrap();
        let posting = |id: &str, side, value: &str| Posting {
            account: AccountId::new(id).unwrap(),
            amount: Money::parse(value, eur()).unwrap(),
            side,
            vat_code: None,
        };
        let draft = VoucherDraft::new(
            day,
            day,
            format!("Synthetic {bank_ref}"),
            vec![
                posting(account, Side::Debit, amount),
                posting("1910", Side::Credit, amount),
            ],
            Some(statement),
        )
        .unwrap();
        BankEventEntry {
            event_key: format!("bank-import:holvi:FI2112345600000785:{bank_ref}"),
            source_fingerprint: format!("fp-{bank_ref}"),
            facts: BankEntryFacts {
                bank_ref: bank_ref.into(),
                bank_account: AccountId::new("1910").unwrap(),
                amount: Money::parse(amount, eur()).unwrap(),
                bank_side: Side::Credit,
                booking_date: day,
                value_date: None,
            },
            booking: BankEventBooking::New {
                draft,
                not_booked_by: Vec::new(),
                not_imported_bank_accounts: Vec::new(),
            },
        }
    };
    let entries = [
        make_entry("OLD-A", "2026-12-30", "7690", "10.00"),
        make_entry("NEW-B", "2027-01-02", "8910", "40.00"),
    ];
    let policy_set = PolicySet::default().id;
    let batch = BankBatch {
        artifact: statement,
        entries: &entries,
        unbooked: &[],
        backfill: &[],
        actor: "importer",
        policy_set: &policy_set,
        event_key_prefix: "bank-import:",
    };
    let preview = ledger.preview_bank_batch(&batch).unwrap();
    assert!(preview.conflicts.is_empty(), "{:?}", preview.conflicts);
    assert_eq!(preview.count(BankEventOutcome::NewVoucher), 2);
    let report = ledger.seal_bank_batch(&batch).unwrap();
    assert!(report.written);
    assert_eq!(report.count(BankEventOutcome::NewVoucher), 2);
    let first = report.results[0].voucher.as_ref().unwrap();
    let second = report.results[1].voucher.as_ref().unwrap();
    assert_eq!(first.chart_version, A_VERSION);
    assert_eq!(second.chart_version, B_VERSION);
    assert_eq!(
        ledger.voucher(first.number).unwrap().body.chart_version(),
        A_VERSION
    );
    assert_eq!(
        ledger.voucher(second.number).unwrap().body.chart_version(),
        B_VERSION
    );

    // Replaying the same overlapping statement records observations only.
    let replay = ledger.seal_bank_batch(&batch).unwrap();
    assert!(replay.written);
    assert_eq!(
        replay.count(BankEventOutcome::DuplicateSourceObservation),
        2
    );
    assert_eq!(replay.count(BankEventOutcome::NewVoucher), 0);
    assert_eq!(ledger.verify().unwrap().voucher_count, 2);
}

#[test]
fn a_selected_successor_is_proved_against_the_homes_own_role_overrides() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let roles_path = reference(home.path()).join("settlement-account-roles.json");
    let mut roles: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&roles_path).unwrap()).unwrap();
    roles["charts"][0]["accounts"] = serde_json::json!(["1910", "2740"]);
    fs::write(&roles_path, serde_json::to_vec_pretty(&roles).unwrap()).unwrap();
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    let err = Ledger::open(home.path()).map(|_| ()).unwrap_err();
    assert_eq!(err.error_code(), "MASTERDATA_CORRUPT");
    let message = err.to_string();
    assert!(
        message.contains("installed chart selection edge") && message.contains("settlement roles"),
        "{message}"
    );
    let plan = Ledger::upgrade_masterdata(home.path(), false).unwrap();
    assert!(plan.masterdata_check.is_some());

    // A different spelling of the same roles is compatible and opens.
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let roles_path = reference(home.path()).join("settlement-account-roles.json");
    let roles: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&roles_path).unwrap()).unwrap();
    fs::write(&roles_path, serde_json::to_vec(&roles).unwrap()).unwrap();
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(ledger.chart_for_year(2027).unwrap().0, B_VERSION);
}

#[test]
fn legacy_single_version_keeps_reads_available_while_a_v2_schedule_checks_pins() {
    // A legacy single-version home keeps opening and verifying even when an old
    // voucher pins another installed snapshot; conversion is where unexplained
    // pins are refused.
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    {
        let ledger = Ledger::open(home.path()).unwrap();
        seal(&ledger, "2026-03-01", "1910", "3000", "100.00", "old-a");
    }
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    {
        let ledger = Ledger::open(home.path()).unwrap();
        let b = seal(&ledger, "2027-01-05", "1910", "3000", "200.00", "old-b");
        assert_eq!(ledger.voucher(b).unwrap().body.chart_version(), B_VERSION);
    }
    fs::write(
        reference(home.path()).join("chart_version"),
        format!("{A_VERSION}\n"),
    )
    .unwrap();
    let ledger = Ledger::open(home.path()).unwrap();
    assert!(ledger.verify().unwrap().ok);
    assert_eq!(ledger.voucher(2).unwrap().body.chart_version(), B_VERSION);
    assert_eq!(ledger.year_vouchers(2027).unwrap().len(), 1);

    // A v2 schedule does check that every pin is the posting year's selection or
    // a proven predecessor, naming the voucher and version.
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    write_schedule(home.path(), &[(2027, "2027-01-01", B_VERSION)]);
    {
        let ledger = Ledger::open(home.path()).unwrap();
        let b = seal(&ledger, "2027-01-05", "1910", "3000", "200.00", "late-b");
        assert_eq!(ledger.voucher(b).unwrap().body.chart_version(), B_VERSION);
    }
    write_schedule(home.path(), &[(2028, "2028-01-01", B_VERSION)]);
    let err = Ledger::open(home.path()).map(|_| ()).unwrap_err();
    assert_eq!(err.error_code(), "MASTERDATA_CORRUPT");
    let message = err.to_string();
    assert!(
        message.contains("voucher 1") && message.contains(B_VERSION),
        "{message}"
    );
}
