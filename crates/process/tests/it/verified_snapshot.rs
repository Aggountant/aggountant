use aggountant_domain::PolicySet;
use aggountant_ledger::{
    read_operation_counts, reset_read_operation_counts, Ledger, ReadOperationCounts, SealRequest,
};
use aggountant_model::{AccountId, Currency, Date, Money, PeriodId, Posting, Side, VoucherDraft};
use aggountant_process::{ProcessEngine, ProcessError};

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

fn seed(home: &std::path::Path, count: u64) {
    let ledger = Ledger::init(home).unwrap();
    let policy = PolicySet::default();
    for number in 1..=count {
        ledger
            .seal(
                &draft(number),
                &SealRequest {
                    natural_key: format!("synthetic:{number}"),
                    actor: "test".into(),
                    policy_set: policy.clone(),
                },
            )
            .unwrap();
    }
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
    seed(home.path(), 2);
    {
        let connection = rusqlite::Connection::open(home.path().join("fiscal.sqlite")).unwrap();
        connection
            .execute(
                "UPDATE vouchers SET prev_hash = ?1 WHERE number = 1",
                rusqlite::params![vec![7u8; 32]],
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
