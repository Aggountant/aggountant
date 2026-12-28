use aggountant_domain::PolicySet;
use aggountant_ledger::{
    read_operation_counts, reset_read_operation_counts, JournalRange, Ledger, MonthlyReportOptions,
    ReadOperationCounts, SealRequest,
};
use aggountant_model::{AccountId, Currency, Date, Money, PeriodId, Posting, Side, VoucherDraft};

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

fn seed(ledger: &Ledger, count: u64) -> Vec<u64> {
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

fn measure(n: u64) -> (ReadOperationCounts, ReadOperationCounts) {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init(home.path()).unwrap();
    seed(&ledger, n);
    let period = PeriodId::parse("2026-01").unwrap();

    reset_read_operation_counts();
    let report = ledger
        .monthly_statements_report(&period, "Synthetic Oy", MonthlyReportOptions::default())
        .unwrap();
    assert_eq!(report.sources.len() as u64, n);
    let report_counts = read_operation_counts();

    reset_read_operation_counts();
    let export = ledger
        .export_journal(&JournalRange::FiscalYear(2026))
        .unwrap();
    assert_eq!(export.transactions.len() as u64, n);
    let export_counts = read_operation_counts();

    (report_counts, export_counts)
}

#[test]
fn report_and_export_verify_once_whatever_the_ledger_size() {
    let (small_report, small_export) = measure(5);
    let (large_report, large_export) = measure(25);

    for (label, counts, vouchers) in [
        ("small report", small_report, 5),
        ("large report", large_report, 25),
        ("small export", small_export, 5),
        ("large export", large_export, 25),
    ] {
        assert_eq!(counts.chain_verifications, 1, "{label}: {counts:?}");
        assert_eq!(counts.snapshot_reads, 1, "{label}: {counts:?}");
        assert_eq!(counts.voucher_decodes, vouchers, "{label}: {counts:?}");
    }
    assert_eq!(
        small_report.chain_verifications, large_report.chain_verifications,
        "full verifications must not grow with the ledger"
    );
    assert_eq!(
        small_export.chain_verifications, large_export.chain_verifications,
        "full verifications must not grow with the ledger"
    );
}

#[test]
fn single_voucher_reads_decode_only_that_voucher() {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init(home.path()).unwrap();
    let numbers = seed(&ledger, 20);
    let tenth = numbers[9];

    reset_read_operation_counts();
    let shown = ledger.voucher(tenth).unwrap();
    assert_eq!(shown.number, tenth);
    let by_number = read_operation_counts();
    assert_eq!(by_number.snapshot_reads, 0, "{by_number:?}");
    assert_eq!(by_number.chain_verifications, 0, "{by_number:?}");
    assert_eq!(by_number.voucher_decodes, 1, "{by_number:?}");

    let context = Ledger::voucher_proposal_context(home.path()).unwrap();
    reset_read_operation_counts();
    assert_eq!(context.sealed_number("synthetic:10").unwrap(), Some(tenth));
    let by_natural_key = read_operation_counts();
    assert_eq!(by_natural_key.snapshot_reads, 0, "{by_natural_key:?}");
    assert_eq!(by_natural_key.chain_verifications, 0, "{by_natural_key:?}");
    assert!(
        by_natural_key.voucher_decodes <= 1,
        "a natural-key lookup must not decode the ledger: {by_natural_key:?}"
    );
}

#[test]
fn close_year_keys_refuse_a_corrupt_attributed_voucher() {
    let home = tempfile::tempdir().unwrap();
    let number = {
        let ledger = Ledger::init(home.path()).unwrap();
        let number = seed(&ledger, 1)[0];
        ledger
            .attribute_adjustment(number, 2026, "close-year-2026", "test")
            .unwrap();
        number
    };
    let connection = rusqlite::Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    connection
        .execute(
            "UPDATE vouchers SET prev_hash = ?1 WHERE number = ?2",
            rusqlite::params![vec![7u8; 32], number],
        )
        .unwrap();
    drop(connection);

    let ledger = Ledger::open(home.path()).unwrap();
    let error = ledger
        .close_year_voucher_keys(2026, "synthetic:")
        .unwrap_err();
    assert_eq!(error.error_code(), "VOUCHER_READ_CORRUPT", "{error}");
}

#[test]
fn export_and_year_snapshot_refuse_a_tampered_voucher() {
    for tamper_prev_hash in [true, false] {
        let expected = if tamper_prev_hash {
            "HASH_CHAIN_BROKEN"
        } else {
            "NON_CANONICAL_WIRE"
        };
        let home = tempfile::tempdir().unwrap();
        let number = {
            let ledger = Ledger::init(home.path()).unwrap();
            seed(&ledger, 2)[0]
        };
        let connection = rusqlite::Connection::open(home.path().join("fiscal.sqlite")).unwrap();
        if tamper_prev_hash {
            connection
                .execute(
                    "UPDATE vouchers SET prev_hash = ?1 WHERE number = ?2",
                    rusqlite::params![vec![7u8; 32], number],
                )
                .unwrap();
        } else {
            connection
                .execute(
                    "UPDATE vouchers SET canonical_bytes = CAST('  ' || CAST(canonical_bytes AS TEXT) AS BLOB) WHERE number = ?1",
                    rusqlite::params![number],
                )
                .unwrap();
        }
        drop(connection);

        let ledger = Ledger::open(home.path()).unwrap();
        let export_error = ledger
            .export_journal(&JournalRange::FiscalYear(2026))
            .unwrap_err();
        assert_eq!(export_error.error_code(), expected, "{export_error}");
        let snapshot_error = ledger.verified_snapshot().err().unwrap();
        assert_eq!(snapshot_error.error_code(), expected, "{snapshot_error}");
    }
}
