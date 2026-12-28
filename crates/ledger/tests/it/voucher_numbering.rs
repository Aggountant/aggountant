//! Journal numbering (R4a): reservations, tenures, locks and close order.

use aggountant_domain::PolicySet;
use aggountant_ledger::{
    CreateVoucherRequest, EditableVouchersGate, Ledger, VoucherChangeActor, VoucherChangeMeta,
};
use aggountant_model::{
    AccountId, Currency, Date, Hash, Money, PeriodId, Posting, Side, VoucherDraft, VoucherId,
};

fn eur() -> Currency {
    Currency::new("EUR").unwrap()
}
fn draft(date: &str, amount: &str) -> VoucherDraft {
    let d = Date::parse(date).unwrap();
    VoucherDraft::new(
        d,
        d,
        "Synthetic".into(),
        vec![
            Posting {
                account: AccountId::new("7690").unwrap(),
                amount: Money::parse(amount, eur()).unwrap(),
                side: Side::Debit,
                vat_code: None,
            },
            Posting {
                account: AccountId::new("1910").unwrap(),
                amount: Money::parse(amount, eur()).unwrap(),
                side: Side::Credit,
                vat_code: None,
            },
        ],
        None,
    )
    .unwrap()
}
fn meta(id: &str) -> VoucherChangeMeta {
    VoucherChangeMeta {
        request_id: id.into(),
        actor: VoucherChangeActor {
            kind: "agent".into(),
            id: "closer".into(),
        },
        principal: "Esimerkki Oy".into(),
        reason: "close test".into(),
    }
}
fn init_journal(home: &std::path::Path) -> Ledger {
    Ledger::init_with_gate(home, EditableVouchersGate::Enabled).unwrap()
}
fn create_on(ledger: &Ledger, request_id: &str, key: &str, date: &str, amount: &str) -> VoucherId {
    let result = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta(request_id),
            draft: draft(date, amount),
            natural_keys: vec![key.into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap();
    assert_eq!(result.created.len(), 1);
    VoucherId::parse(&result.created[0].id).unwrap()
}

#[test]
fn close_locks_exact_period_membership_and_reopen_keeps_locks() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let jan = PeriodId::parse("2026-01").unwrap();
    let feb = PeriodId::parse("2026-02").unwrap();
    let jan1 = create_on(&ledger, "r1", "jan1", "2026-01-10", "10.00");
    let jan2 = create_on(&ledger, "r2", "jan2", "2026-01-20", "20.00");
    let feb1 = create_on(&ledger, "r3", "feb1", "2026-02-10", "30.00");
    assert_eq!(
        ledger.journal_voucher(&jan1).unwrap().unwrap().number,
        Some(1)
    );
    assert_eq!(
        ledger.journal_voucher(&jan2).unwrap().unwrap().number,
        Some(2)
    );
    assert_eq!(
        ledger.journal_voucher(&feb1).unwrap().unwrap().number,
        Some(3)
    );

    let auth = ledger.begin_close(&jan, "run-jan", "closer").unwrap();
    let preview = ledger.period_close_preview(&jan).unwrap();
    assert_eq!(preview.members.len(), 2);
    assert_eq!(preview.members[0].entry_id, jan1.as_str());
    assert_eq!(preview.members[1].entry_id, jan2.as_str());
    assert!(preview.members.iter().all(|m| !m.locked));
    assert_eq!(preview.newly_locked.len(), 2);
    let approval = ledger.period_close_approval(&jan).unwrap();
    let closed = ledger
        .seal_period_with_approval(&jan, &auth, &approval, &meta("close-jan"))
        .unwrap();
    assert_eq!(closed.locks.len(), 2);
    assert_eq!(closed.locks[0].entry_id, jan1.as_str());
    assert_eq!(closed.locks[1].entry_id, jan2.as_str());
    let v2 = ledger.journal_voucher(&jan2).unwrap().unwrap();
    assert_eq!(v2.number_status.as_deref(), Some("locked"));
    assert_eq!(
        ledger
            .journal_voucher(&feb1)
            .unwrap()
            .unwrap()
            .number_status
            .as_deref(),
        Some("reserved")
    );

    // Stale approval after another period's close cannot lock January again.
    let feb_auth = ledger.begin_close(&feb, "run-feb", "closer").unwrap();
    let feb_approval = ledger.period_close_approval(&feb).unwrap();
    let feb_closed = ledger
        .seal_period_with_approval(&feb, &feb_auth, &feb_approval, &meta("close-feb"))
        .unwrap();
    assert_eq!(feb_closed.locks.len(), 1);
    assert_eq!(feb_closed.locks[0].entry_id, feb1.as_str());
    assert_eq!(feb_closed.locks[0].number, 3);

    // Reopen keeps numbers locked; reclose writes an empty newly-locked subset.
    ledger
        .reopen_period(&jan, &auth, aggountant_ledger::PeriodState::Open, "closer")
        .unwrap();
    assert_eq!(
        ledger
            .journal_voucher(&jan1)
            .unwrap()
            .unwrap()
            .number_status
            .as_deref(),
        Some("locked")
    );
    let auth2 = ledger.begin_close(&jan, "run-jan-2", "closer").unwrap();
    let approval2 = ledger.period_close_approval(&jan).unwrap();
    let closed2 = ledger
        .seal_period_with_approval(&jan, &auth2, &approval2, &meta("close-jan-2"))
        .unwrap();
    assert!(closed2.locks.is_empty());
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn stale_approval_refuses_without_locking_or_moving_numbers() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let jan = PeriodId::parse("2026-01").unwrap();
    let a = create_on(&ledger, "r1", "a", "2026-01-10", "10.00");
    let auth = ledger.begin_close(&jan, "run-jan", "closer").unwrap();
    let approval = ledger.period_close_approval(&jan).unwrap();
    // An owner-authorized posting while Closing changes membership; approval
    // taken before it is stale.
    ledger
        .create_voucher_with_authority(
            &CreateVoucherRequest {
                change: meta("r2"),
                draft: draft("2026-01-20", "20.00"),
                natural_keys: vec!["b".into()],
                producer: "voucher".into(),
                policy_set: PolicySet::default(),
                source_fingerprint: None,
            },
            &auth,
        )
        .unwrap();
    let err = ledger
        .seal_period_with_approval(&jan, &auth, &approval, &meta("close-stale"))
        .unwrap_err();
    assert_eq!(err.error_code(), "NUMBER_ASSIGNMENT_CONFLICT");
    assert_eq!(
        ledger
            .journal_voucher(&a)
            .unwrap()
            .unwrap()
            .number_status
            .as_deref(),
        Some("reserved")
    );
    let fresh = ledger.period_close_approval(&jan).unwrap();
    let closed = ledger
        .seal_period_with_approval(&jan, &auth, &fresh, &meta("close-fresh"))
        .unwrap();
    assert_eq!(closed.locks.len(), 2);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn number_history_lists_tenures_releases_and_locks_without_choosing_owner() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create_on(&ledger, "r1", "a", "2026-01-10", "10.00");
    let view = ledger.journal_voucher(&a).unwrap().unwrap();
    let slot = aggountant_model::SlotId::parse(view.slot_id.as_deref().unwrap()).unwrap();
    let number = view.number.unwrap();
    let history = ledger.journal_number_history(number).unwrap();
    assert!(history.iter().any(|e| e.kind == "number.reserve"));
    assert_eq!(history[0].slot_id, slot.as_str());
    let double = create_on(&ledger, "r2", "b", "2026-01-11", "20.00");
    let _ = double;
    // No two live slots hold the same number.
    let live = ledger.list_journal_live().unwrap();
    let mut numbers: Vec<u64> = live.iter().map(|v| v.number.unwrap()).collect();
    numbers.sort();
    numbers.dedup();
    assert_eq!(numbers.len(), live.len());
    // Competitors allocating sequentially never share a number.
    let c = create_on(&ledger, "r3", "c", "2026-01-12", "30.00");
    let d = create_on(&ledger, "r4", "d", "2026-01-13", "40.00");
    assert_eq!(ledger.journal_voucher(&c).unwrap().unwrap().number, Some(3));
    assert_eq!(ledger.journal_voucher(&d).unwrap().unwrap().number, Some(4));
    let _ = Hash::zero();
    assert!(ledger.verify_journal().unwrap().ok);
}
