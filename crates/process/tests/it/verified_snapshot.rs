use aggountant_domain::PolicySet;
use aggountant_ledger::{
    read_operation_counts, reset_read_operation_counts, Ledger, ReadOperationCounts, SealRequest,
};
use aggountant_model::{AccountId, Currency, Date, Money, PeriodId, Posting, Side, VoucherDraft};
use aggountant_process::{CloseYearInput, ProcessEngine, ProcessError};

fn eur() -> Currency {
    Currency::new("EUR").unwrap()
}

fn draft(number: u64) -> VoucherDraft {
    let date = Date::parse("2026-01-15").unwrap();
    let amount = Money::parse("10.00", eur()).unwrap();
    VoucherDraft::new(
        date,
        date,
        format!("Synthetic entry {number}"),
        vec![
            Posting {
                account: AccountId::new("7690").unwrap(),
                amount: amount.clone(),
                side: Side::Debit,
                vat_code: None,
            },
            Posting {
                account: AccountId::new("1910").unwrap(),
                amount,
                side: Side::Credit,
                vat_code: None,
            },
        ],
        None,
    )
    .unwrap()
}

fn seed(home: &std::path::Path, count: u64) -> Vec<u64> {
    let ledger = Ledger::init(home).unwrap();
    let policy = PolicySet::default();
    (1..=count)
        .map(|number| {
            ledger
                .seal(
                    &draft(number),
                    &SealRequest {
                        natural_key: format!("synthetic:{number}"),
                        actor: "test".into(),
                        policy_set: policy.clone(),
                    },
                )
                .unwrap()
                .number
        })
        .collect()
}

fn preview_counts(n: u64) -> ReadOperationCounts {
    let home = tempfile::tempdir().unwrap();
    seed(home.path(), n);
    let period = PeriodId::parse("2026-01").unwrap();
    reset_read_operation_counts();
    let preview = ProcessEngine::open(home.path())
        .preview_offline_vat(&period, &PolicySet::default())
        .unwrap();
    assert_eq!(preview.period, "2026-01");
    read_operation_counts()
}

#[test]
fn vat_preview_verifies_once_whatever_the_ledger_size() {
    let small = preview_counts(5);
    let large = preview_counts(25);

    for (label, counts, vouchers) in [("small preview", small, 5), ("large preview", large, 25)] {
        assert_eq!(counts.chain_verifications, 1, "{label}: {counts:?}");
        assert_eq!(counts.snapshot_reads, 1, "{label}: {counts:?}");
        assert_eq!(counts.voucher_decodes, vouchers, "{label}: {counts:?}");
    }
    assert_eq!(
        small.chain_verifications, large.chain_verifications,
        "full verifications must not grow with the ledger"
    );
}

#[test]
fn vat_preview_refuses_a_tampered_voucher_chain() {
    let home = tempfile::tempdir().unwrap();
    let number = seed(home.path(), 2)[0];
    {
        let connection = rusqlite::Connection::open(home.path().join("fiscal.sqlite")).unwrap();
        connection
            .execute(
                "UPDATE vouchers SET prev_hash = ?1 WHERE number = ?2",
                rusqlite::params![vec![7u8; 32], number],
            )
            .unwrap();
    }
    let period = PeriodId::parse("2026-01").unwrap();
    let error = ProcessEngine::open(home.path())
        .preview_offline_vat(&period, &PolicySet::default())
        .unwrap_err();
    assert_eq!(error.error_code(), "HASH_CHAIN_BROKEN", "{error}");
    assert!(matches!(error, ProcessError::Ledger(_)));
}

fn seal_year_quarters(home: &std::path::Path) {
    let ledger = Ledger::open(home).unwrap();
    for quarter in 1..=4 {
        let period = PeriodId::new(2026, quarter).unwrap();
        let authority = ledger
            .begin_close(&period, &format!("cp-2026-{quarter}"), "test")
            .unwrap();
        ledger.seal_period(&period, &authority, "test").unwrap();
    }
}

fn tamper_first_voucher(home: &std::path::Path, number: u64) {
    let connection = rusqlite::Connection::open(home.join("fiscal.sqlite")).unwrap();
    connection
        .execute(
            "UPDATE vouchers SET prev_hash = ?1 WHERE number = ?2",
            rusqlite::params![vec![7u8; 32], number],
        )
        .unwrap();
}

fn empty_close_year(year: i32) -> CloseYearInput {
    CloseYearInput {
        year,
        assets: vec![],
        accruals: vec![],
        removed_assets: vec![],
        corrections: vec![],
    }
}

fn close_period_counts(n: u64) -> (ReadOperationCounts, ReadOperationCounts) {
    let home = tempfile::tempdir().unwrap();
    seed(home.path(), n);
    let engine = ProcessEngine::open(home.path());
    let period = PeriodId::parse("2026-01").unwrap();

    reset_read_operation_counts();
    engine
        .preview_close_period(&period)
        .expect("preview succeeds");
    let preview = read_operation_counts();

    reset_read_operation_counts();
    engine
        .start_close_period(&period, &PolicySet::default())
        .expect("start succeeds");
    (preview, read_operation_counts())
}

fn close_year_counts(n: u64) -> (ReadOperationCounts, ReadOperationCounts) {
    let home = tempfile::tempdir().unwrap();
    seed(home.path(), n);
    seal_year_quarters(home.path());
    let engine = ProcessEngine::open(home.path());
    let input = empty_close_year(2026);

    reset_read_operation_counts();
    engine
        .preview_close_year(&input, &PolicySet::default())
        .expect("dry run succeeds");
    let preview = read_operation_counts();

    reset_read_operation_counts();
    engine
        .start_close_year(&input, &PolicySet::default())
        .expect("start succeeds");
    (preview, read_operation_counts())
}

#[test]
fn close_previews_and_starts_verify_once_whatever_the_ledger_size() {
    let (small_period_preview, small_period_start) = close_period_counts(5);
    let (large_period_preview, large_period_start) = close_period_counts(25);
    let (small_year_preview, small_year_start) = close_year_counts(5);
    let (large_year_preview, large_year_start) = close_year_counts(25);

    for (label, counts, vouchers) in [
        ("small close-period preview", small_period_preview, 5),
        ("large close-period preview", large_period_preview, 25),
        ("small close-period start", small_period_start, 5),
        ("large close-period start", large_period_start, 25),
        ("small close-year preview", small_year_preview, 5),
        ("large close-year preview", large_year_preview, 25),
        ("small close-year start", small_year_start, 5),
        ("large close-year start", large_year_start, 25),
    ] {
        assert_eq!(counts.chain_verifications, 1, "{label}: {counts:?}");
        assert_eq!(counts.snapshot_reads, 1, "{label}: {counts:?}");
        assert_eq!(counts.voucher_decodes, vouchers, "{label}: {counts:?}");
    }
}

#[test]
fn tampered_voucher_in_an_earlier_period_stops_both_closes_before_a_run_is_created() {
    // A month close whose earlier period holds the tampered voucher.
    let period_home = tempfile::tempdir().unwrap();
    let period_number = seed(period_home.path(), 1)[0];
    tamper_first_voucher(period_home.path(), period_number);
    let period_engine = ProcessEngine::open(period_home.path());
    let period_error = period_engine
        .start_close_period(&PeriodId::parse("2026-02").unwrap(), &PolicySet::default())
        .unwrap_err();
    assert_eq!(
        period_error.error_code(),
        "HASH_CHAIN_BROKEN",
        "{period_error}"
    );
    assert!(matches!(period_error, ProcessError::Ledger(_)));
    assert!(period_engine.list().unwrap().is_empty());

    // A year close whose earlier quarter holds the tampered voucher.
    let year_home = tempfile::tempdir().unwrap();
    let year_number = seed(year_home.path(), 1)[0];
    seal_year_quarters(year_home.path());
    tamper_first_voucher(year_home.path(), year_number);
    let year_engine = ProcessEngine::open(year_home.path());
    let year_error = year_engine
        .start_close_year(&empty_close_year(2026), &PolicySet::default())
        .unwrap_err();
    assert_eq!(year_error.error_code(), "HASH_CHAIN_BROKEN", "{year_error}");
    assert!(matches!(year_error, ProcessError::Ledger(_)));
    assert!(year_engine.list().unwrap().is_empty());
}
