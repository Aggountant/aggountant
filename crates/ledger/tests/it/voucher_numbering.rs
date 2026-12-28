//! Journal numbering (R4a): immutable posting numbers, close membership and
//! retirement explanations in the number register.

use aggountant_domain::PolicySet;
use aggountant_ledger::{
    CreateVoucherRequest, EditVoucherRequest, EditableVouchersGate, Ledger, VoidVoucherRequest,
    VoucherChangeActor, VoucherChangeMeta,
};
use aggountant_model::{
    AccountId, Currency, Date, Hash, Money, PeriodId, Posting, Side, VoucherDraft, VoucherId,
    VoucherSnapshot,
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

fn snapshot(
    ledger: &Ledger,
    id: &VoucherId,
) -> (aggountant_ledger::JournalVoucherView, VoucherSnapshot) {
    let view = ledger.journal_voucher(id).unwrap().unwrap();
    let snap = VoucherSnapshot::new(
        id.clone(),
        view.version,
        Hash::parse_hex(&view.content_hash).unwrap(),
    )
    .unwrap();
    (view, snap)
}

#[test]
fn close_binds_exact_ordered_period_members_and_keeps_numbers() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let jan = PeriodId::parse("2026-01").unwrap();
    let feb = PeriodId::parse("2026-02").unwrap();
    let jan1 = create_on(&ledger, "r1", "jan1", "2026-01-10", "10.00");
    let jan2 = create_on(&ledger, "r2", "jan2", "2026-01-20", "20.00");
    let feb1 = create_on(&ledger, "r3", "feb1", "2026-02-10", "30.00");
    for (id, expected) in [(&jan1, 1), (&jan2, 2), (&feb1, 3)] {
        assert_eq!(
            ledger.journal_voucher(id).unwrap().unwrap().number,
            Some(expected)
        );
    }

    let auth = ledger.begin_close(&jan, "run-jan", "closer").unwrap();
    let preview = ledger.period_close_preview(&jan).unwrap();
    assert_eq!(preview.members.len(), 2);
    assert_eq!(preview.members[0].entry_id, jan1.as_str());
    assert_eq!(preview.members[0].number, 1);
    assert_eq!(preview.members[1].entry_id, jan2.as_str());
    assert_eq!(preview.members[1].number, 2);
    assert_eq!(preview.approval.members.len(), 2);
    let approval = ledger.period_close_approval(&jan).unwrap();
    assert_eq!(approval, preview.approval);
    ledger
        .seal_period_with_approval(&jan, &auth, &approval, &meta("close-jan"))
        .unwrap();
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

    // Another period's close never changes numbers or membership order.
    let feb_auth = ledger.begin_close(&feb, "run-feb", "closer").unwrap();
    let feb_approval = ledger.period_close_approval(&feb).unwrap();
    assert_eq!(feb_approval.members.len(), 1);
    assert_eq!(feb_approval.members[0].entry_id, feb1.as_str());
    assert_eq!(feb_approval.members[0].number, 3);
    ledger
        .seal_period_with_approval(&feb, &feb_auth, &feb_approval, &meta("close-feb"))
        .unwrap();

    // Reopen then reclose keeps the same numbers and binds the same members.
    ledger
        .reopen_period(&jan, &auth, aggountant_ledger::PeriodState::Open, "closer")
        .unwrap();
    let auth2 = ledger.begin_close(&jan, "run-jan-2", "closer").unwrap();
    let approval2 = ledger.period_close_approval(&jan).unwrap();
    assert_eq!(
        approval2
            .members
            .iter()
            .map(|m| (m.entry_id.as_str(), m.number))
            .collect::<Vec<_>>(),
        vec![(jan1.as_str(), 1), (jan2.as_str(), 2)]
    );
    ledger
        .seal_period_with_approval(&jan, &auth2, &approval2, &meta("close-jan-2"))
        .unwrap();
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn stale_approval_refuses_without_changing_numbers() {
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
    assert_eq!(ledger.journal_voucher(&a).unwrap().unwrap().number, Some(1));
    let fresh = ledger.period_close_approval(&jan).unwrap();
    assert_eq!(fresh.members.len(), 2);
    assert_eq!(
        fresh.members.iter().map(|m| m.number).collect::<Vec<_>>(),
        vec![1, 2]
    );
    ledger
        .seal_period_with_approval(&jan, &auth, &fresh, &meta("close-fresh"))
        .unwrap();
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn edit_keeps_slot_and_number_and_retirement_register_explains_absence() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create_on(&ledger, "r1", "a", "2026-01-10", "10.00");
    let b = create_on(&ledger, "r2", "b", "2026-01-11", "20.00");
    let (a_view, a_snap) = snapshot(&ledger, &a);
    let a_slot = a_view.slot_id.unwrap();
    assert_eq!(a_view.number, Some(1));
    assert_eq!(ledger.journal_voucher(&b).unwrap().unwrap().number, Some(2));

    let edited = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("edit-a"),
            snapshot: a_snap,
            draft: draft("2026-01-10", "15.00"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let edit_id = edited.created[0].id.clone();
    let edit_view = ledger
        .journal_voucher(&VoucherId::parse(&edit_id).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(edit_view.slot_id.as_deref(), Some(a_slot.as_str()));
    assert_eq!(edit_view.number, Some(1));
    let history_one = ledger.journal_number_history(1).unwrap();
    assert!(history_one
        .iter()
        .any(|e| e.kind == "number.assign" && e.number == Some(1)));
    let retired = history_one
        .iter()
        .find(|e| e.kind == "voucher.retire" && e.entry_id.as_deref() == Some(a.as_str()))
        .expect("retire event for edited entry");
    assert_eq!(retired.replaced_by, vec![edit_id.clone()]);
    assert_eq!(retired.actor_id.as_deref(), Some("closer"));
    assert!(retired.time.is_some());
    assert!(retired.reason.is_some());

    // Voiding b retires its slot without releasing number 2.
    let (_, b_snap) = snapshot(&ledger, &b);
    ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("void-b"),
            snapshot: b_snap,
        })
        .unwrap();
    assert!(ledger.journal_voucher(&b).unwrap().is_some());
    assert_eq!(ledger.journal_voucher(&b).unwrap().unwrap().number, Some(2));
    let history_two = ledger.journal_number_history(2).unwrap();
    let retire_b = history_two
        .iter()
        .find(|e| e.kind == "voucher.retire" && e.entry_id.as_deref() == Some(b.as_str()))
        .expect("retire explanation for number 2");
    assert!(retire_b.replaced_by.is_empty());
    assert_eq!(retire_b.actor_id.as_deref(), Some("closer"));
    assert!(retire_b.time.is_some());
    assert!(retire_b.reason.is_some());

    // A new posting takes the next number, never the hole 2.
    let c = create_on(&ledger, "r3", "c", "2026-01-12", "30.00");
    assert_eq!(ledger.journal_voucher(&c).unwrap().unwrap().number, Some(3));
    let register = ledger.journal_number_series().unwrap();
    let two = register.iter().find(|e| e.number == 2).unwrap();
    assert!(!two.live);
    assert_eq!(two.current_entry_id, None);
    assert_eq!(two.holder_slot_id, Some(b_view_slot(&ledger, &b)));
    assert_eq!(
        two.history
            .iter()
            .filter(|e| e.kind == "number.assign")
            .count(),
        1
    );
    assert!(two.history.iter().any(|e| e.kind == "voucher.retire"));
    let live = ledger.list_journal_live().unwrap();
    let mut numbers: Vec<u64> = live.iter().map(|v| v.number.unwrap()).collect();
    numbers.sort();
    numbers.dedup();
    assert_eq!(numbers, vec![1, 3]);
    assert!(ledger.verify_journal().unwrap().ok);
}

fn b_view_slot(ledger: &Ledger, id: &VoucherId) -> String {
    ledger
        .journal_voucher(id)
        .unwrap()
        .unwrap()
        .slot_id
        .unwrap()
}
