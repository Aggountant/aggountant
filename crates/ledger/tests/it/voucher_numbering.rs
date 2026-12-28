//! Editable-voucher journal R3: conditional number preview, transaction-bound
//! period close approval and permanent number assignment.

use aggountant_domain::PolicySet;
use aggountant_ledger::{
    CreateVoucherRequest, EditableVouchersGate, JournalRange, Ledger, MonthlyReportOptions,
    PeriodCloseApproval, PeriodState, ReviseVoucherRequest, VoucherChangeActor, VoucherChangeMeta,
};
use aggountant_model::{
    AccountId, Currency, Date, Money, PeriodId, Posting, Side, VoucherDraft, VoucherId,
};
use rusqlite::Connection;

fn eur() -> Currency {
    Currency::new("EUR").unwrap()
}

fn posting(account: &str, amount: &str, side: Side) -> Posting {
    Posting {
        account: AccountId::new(account).unwrap(),
        amount: Money::parse(amount, eur()).unwrap(),
        side,
        vat_code: None,
    }
}

fn draft(date: &str, amount: &str) -> VoucherDraft {
    let d = Date::parse(date).unwrap();
    VoucherDraft::new(
        d,
        d,
        "Synthetic journal item".into(),
        vec![
            posting("7690", amount, Side::Debit),
            posting("1910", amount, Side::Credit),
        ],
        None,
    )
    .unwrap()
}

fn meta(request_id: &str, reason: &str) -> VoucherChangeMeta {
    VoucherChangeMeta {
        request_id: request_id.into(),
        actor: VoucherChangeActor {
            kind: "agent".into(),
            id: "fictional-closer".into(),
        },
        principal: "Esimerkki Oy".into(),
        reason: reason.into(),
    }
}

fn init_journal(home: &std::path::Path) -> Ledger {
    Ledger::init_with_gate(home, EditableVouchersGate::Enabled).unwrap()
}

fn create_on(ledger: &Ledger, request_id: &str, key: &str, date: &str, amount: &str) -> VoucherId {
    let result = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta(request_id, "create synthetic voucher"),
            draft: draft(date, amount),
            natural_keys: vec![key.into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap();
    VoucherId::parse(&result.vouchers[0].id).unwrap()
}

fn seal_approved(
    ledger: &Ledger,
    period: &PeriodId,
    authority: &aggountant_ledger::ClosingAuthority,
    approval: &PeriodCloseApproval,
    request_id: &str,
) -> aggountant_ledger::JournalPeriodChangeResult {
    ledger
        .seal_period_with_approval(
            period,
            authority,
            approval,
            &meta(request_id, "approve close"),
        )
        .unwrap()
}

#[test]
fn preview_ranks_members_by_date_and_creation_order_and_never_leaks() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    // Same dates in different creation order prove creation order is the tie
    // breaker, and a later-created earlier date ranks first.
    let jan20 = create_on(&ledger, "r1", "k:jan20", "2026-01-20", "10.00");
    let jan15 = create_on(&ledger, "r2", "k:jan15", "2026-01-15", "20.00");
    let jan15b = create_on(&ledger, "r3", "k:jan15b", "2026-01-15", "30.00");
    let feb10 = create_on(&ledger, "r4", "k:feb10", "2026-02-10", "40.00");
    let jan = PeriodId::parse("2026-01").unwrap();
    let feb = PeriodId::parse("2026-02").unwrap();

    let preview = ledger.period_close_preview(&jan).unwrap();
    assert_eq!(preview.old_h, 0);
    assert_eq!(preview.snapshot_head.len(), 64);
    let labels: Vec<_> = preview
        .members
        .iter()
        .map(|m| (m.id.as_str(), m.preview.as_deref().unwrap()))
        .collect();
    assert_eq!(
        labels,
        vec![
            (jan15.as_str(), "~2026-01:1"),
            (jan15b.as_str(), "~2026-01:2"),
            (jan20.as_str(), "~2026-01:3"),
        ]
    );
    let feb_preview = ledger.period_close_preview(&feb).unwrap();
    assert_eq!(
        feb_preview.members[0].preview.as_deref(),
        Some("~2026-02:1")
    );
    assert_eq!(feb_preview.members[0].id, feb10.as_str());

    let view = ledger.journal_voucher(&jan15b).unwrap().unwrap();
    assert_eq!(view.final_number, None);
    let vp = view.preview.as_ref().unwrap();
    assert_eq!(vp.period, "2026-01");
    assert!(vp.label.starts_with("~2026-01:"));
    assert_eq!(vp.snapshot_head.len(), 64);
    // A preview is not a valid ID/reference and never appears in exports or
    // report output.
    assert!(VoucherId::parse(&vp.label).is_err());
    let export = ledger
        .export_journal(&JournalRange::FiscalYear(2026))
        .unwrap();
    let export_text = aggountant_ledger::JournalFormat::Hledger.render(&export);
    assert!(!export_text.contains('~'));
    assert!(!format!("{export:?}").contains('~'));
    let report = ledger
        .monthly_statements_report(&jan, "Esimerkki Oy", MonthlyReportOptions::default())
        .unwrap();
    let html = aggountant_ledger::render_monthly_report_html(&report);
    assert!(!html.contains('~'));
    let body = ledger.journal_voucher(&jan15b).unwrap().unwrap().body;
    assert!(!serde_json::to_string(&body).unwrap().contains('~'));

    // Close January: the three members receive 1..3, February starts at 4.
    let auth = ledger.begin_close(&jan, "close-jan", "closer").unwrap();
    let approval = ledger.period_close_approval(&jan).unwrap();
    assert_eq!(approval.old_h, 0);
    let closed = seal_approved(&ledger, &jan, &auth, &approval, "close-jan");
    assert_eq!(closed.assignments.len(), 3);
    assert_eq!(
        closed
            .assignments
            .iter()
            .map(|a| (a.id.as_str(), a.number))
            .collect::<Vec<_>>(),
        vec![
            (jan15.as_str(), 1),
            (jan15b.as_str(), 2),
            (jan20.as_str(), 3)
        ]
    );
    let view = ledger.journal_voucher(&jan15b).unwrap().unwrap();
    assert_eq!(view.final_number, Some(2));
    assert!(view.preview.is_none());
    let preview = ledger.period_close_preview(&feb).unwrap();
    assert_eq!(preview.old_h, 3);
    assert_eq!(preview.members[0].preview.as_deref(), Some("~2026-02:4"));
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn two_periods_compete_for_h_and_stale_approval_refuses_without_numbers() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let jan1 = create_on(&ledger, "r1", "k:jan1", "2026-01-10", "10.00");
    let jan2 = create_on(&ledger, "r2", "k:jan2", "2026-01-11", "20.00");
    let feb1 = create_on(&ledger, "r3", "k:feb1", "2026-02-10", "30.00");
    let feb2 = create_on(&ledger, "r4", "k:feb2", "2026-02-11", "40.00");
    let jan = PeriodId::parse("2026-01").unwrap();
    let feb = PeriodId::parse("2026-02").unwrap();

    let jan_auth = ledger.begin_close(&jan, "close-jan", "closer").unwrap();
    let jan_stale = ledger.period_close_approval(&jan).unwrap();
    let feb_auth = ledger.begin_close(&feb, "close-feb", "closer").unwrap();
    let feb_approval = ledger.period_close_approval(&feb).unwrap();

    // Closing February first takes 1 and 2, so January now starts at 3.
    let feb_result = seal_approved(&ledger, &feb, &feb_auth, &feb_approval, "close-feb");
    assert_eq!(
        feb_result
            .assignments
            .iter()
            .map(|a| (a.id.as_str(), a.number))
            .collect::<Vec<_>>(),
        vec![(feb1.as_str(), 1), (feb2.as_str(), 2)]
    );
    assert_eq!(
        ledger
            .period_close_preview(&jan)
            .unwrap()
            .members
            .iter()
            .map(|m| m.preview.as_deref().unwrap())
            .collect::<Vec<_>>(),
        vec!["~2026-01:3", "~2026-01:4"]
    );

    // The approval made while H was 0 is stale now: no transition, no numbers.
    let before = ledger.verify_journal().unwrap().changeset_count;
    let rejections = ledger.rejection_count().unwrap();
    let err = ledger
        .seal_period_with_approval(
            &jan,
            &jan_auth,
            &jan_stale,
            &meta("close-jan-stale", "stale approval"),
        )
        .unwrap_err();
    assert_eq!(err.error_code(), "NUMBER_ASSIGNMENT_CONFLICT");
    assert_eq!(ledger.verify_journal().unwrap().changeset_count, before);
    assert_eq!(ledger.rejection_count().unwrap(), rejections + 1);
    assert_eq!(
        ledger.period_view(&jan).unwrap().state,
        PeriodState::Closing
    );
    assert_eq!(
        ledger.journal_voucher(&jan1).unwrap().unwrap().final_number,
        None
    );
    assert_eq!(
        ledger.journal_voucher(&jan2).unwrap().unwrap().final_number,
        None
    );

    // Refreshing the approval assigns 3 and 4 and leaves February's intact.
    let jan_fresh = ledger.period_close_approval(&jan).unwrap();
    assert_eq!(jan_fresh.old_h, 2);
    let jan_result = seal_approved(&ledger, &jan, &jan_auth, &jan_fresh, "close-jan-fresh");
    assert_eq!(
        jan_result
            .assignments
            .iter()
            .map(|a| (a.id.as_str(), a.number))
            .collect::<Vec<_>>(),
        vec![(jan1.as_str(), 3), (jan2.as_str(), 4)]
    );
    assert_eq!(
        ledger.journal_voucher(&feb1).unwrap().unwrap().final_number,
        Some(1)
    );
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn void_restore_and_period_move_shift_only_unnumbered_preview_members() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let jan = PeriodId::parse("2026-01").unwrap();
    let feb = PeriodId::parse("2026-02").unwrap();
    let a = create_on(&ledger, "r1", "k:a", "2026-01-10", "10.00");
    let b = create_on(&ledger, "r2", "k:b", "2026-01-20", "20.00");
    let c = create_on(&ledger, "r3", "k:c", "2026-01-30", "30.00");

    assert_eq!(
        ledger
            .period_close_preview(&jan)
            .unwrap()
            .members
            .iter()
            .map(|m| m.preview.as_deref().unwrap())
            .collect::<Vec<_>>(),
        vec!["~2026-01:1", "~2026-01:2", "~2026-01:3"]
    );
    ledger
        .void_voucher(&aggountant_ledger::VoidVoucherRequest {
            change: meta("void-a", "duplicate"),
            id: a.clone(),
            base_version: 1,
        })
        .unwrap();
    assert_eq!(
        ledger
            .period_close_preview(&jan)
            .unwrap()
            .members
            .iter()
            .map(|m| m.preview.as_deref().unwrap())
            .collect::<Vec<_>>(),
        vec!["~2026-01:1", "~2026-01:2"]
    );
    ledger
        .restore_voucher(&aggountant_ledger::RestoreVoucherRequest {
            change: meta("restore-a", "keep invoice"),
            id: a.clone(),
            base_version: 2,
        })
        .unwrap();
    // Moving b to February removes it from January's ranking and shows it in
    // February independently.
    ledger
        .revise_voucher(&ReviseVoucherRequest {
            change: meta("move-b", "correct posting period"),
            id: b.clone(),
            base_version: 1,
            draft: draft("2026-02-05", "20.00"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let jan_preview = ledger.period_close_preview(&jan).unwrap();
    assert_eq!(
        jan_preview
            .members
            .iter()
            .map(|m| (m.id.as_str(), m.preview.as_deref().unwrap()))
            .collect::<Vec<_>>(),
        vec![(a.as_str(), "~2026-01:1"), (c.as_str(), "~2026-01:2")]
    );
    let feb_preview = ledger.period_close_preview(&feb).unwrap();
    assert_eq!(
        feb_preview
            .members
            .iter()
            .map(|m| (m.id.as_str(), m.preview.as_deref().unwrap()))
            .collect::<Vec<_>>(),
        vec![(b.as_str(), "~2026-02:1")]
    );

    let auth = ledger.begin_close(&jan, "close-jan", "closer").unwrap();
    let approval = ledger.period_close_approval(&jan).unwrap();
    let closed = seal_approved(&ledger, &jan, &auth, &approval, "close-jan");
    assert_eq!(
        closed
            .assignments
            .iter()
            .map(|a| (a.id.as_str(), a.number))
            .collect::<Vec<_>>(),
        vec![(a.as_str(), 1), (c.as_str(), 2)]
    );
    // b is still unnumbered in February, and closing February assigns 3.
    let feb_auth = ledger.begin_close(&feb, "close-feb", "closer").unwrap();
    let feb_approval = ledger.period_close_approval(&feb).unwrap();
    let feb_closed = seal_approved(&ledger, &feb, &feb_auth, &feb_approval, "close-feb");
    assert_eq!(feb_closed.assignments[0].id, b.as_str());
    assert_eq!(feb_closed.assignments[0].number, 3);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn empty_and_rejected_closes_record_their_changeset_boundaries() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let jan = PeriodId::parse("2026-01").unwrap();
    let initial = ledger.verify_journal().unwrap().changeset_count;
    let auth = ledger.begin_close(&jan, "close-1", "closer").unwrap();
    assert_eq!(
        ledger.verify_journal().unwrap().changeset_count,
        initial + 1
    );
    let rejected = ledger.reject_close(&jan, &auth, "closer").unwrap();
    assert_eq!(rejected.state, PeriodState::Open);
    assert_eq!(
        ledger.verify_journal().unwrap().changeset_count,
        initial + 2
    );

    let auth = ledger.begin_close(&jan, "close-2", "closer").unwrap();
    let approval = ledger.period_close_approval(&jan).unwrap();
    assert!(approval.members.is_empty());
    let closed = seal_approved(&ledger, &jan, &auth, &approval, "close-empty");
    assert!(closed.assignments.is_empty());
    assert_eq!(closed.period.state, PeriodState::Sealed);
    assert_eq!(
        ledger.verify_journal().unwrap().changeset_count,
        initial + 4
    );
    // Even an empty close changeset has a period.transition header/op.
    let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    let close_ops: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM changeset_op WHERE cs = ?1 AND kind = 'number.assigned'",
            [closed.changeset_seq as i64],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(close_ops, 0);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn owner_postings_into_closing_are_authorized_and_enter_the_approved_image() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let jan = PeriodId::parse("2026-01").unwrap();
    let early = create_on(&ledger, "r1", "k:early", "2026-01-10", "10.00");
    let auth = ledger.begin_close(&jan, "close-run", "closer").unwrap();
    let stale_approval = ledger.period_close_approval(&jan).unwrap();

    // A bare create into a Closing period is refused and logged.
    let rejections = ledger.rejection_count().unwrap();
    let err = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta("bare", "bare closing write"),
            draft: draft("2026-01-20", "20.00"),
            natural_keys: vec!["k:bare".into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "PERIOD_CLOSING");
    assert_eq!(ledger.rejection_count().unwrap(), rejections + 1);

    // The close owner's allowance writes into Closing and is part of approval.
    let owner = ledger
        .create_voucher_with_authority(
            &CreateVoucherRequest {
                change: meta("owner-post", "close owner posting"),
                draft: draft("2026-01-20", "20.00"),
                natural_keys: vec!["k:owner".into()],
                producer: "close-period".into(),
                policy_set: PolicySet::default(),
                source_fingerprint: None,
            },
            &auth,
        )
        .unwrap();
    let owner_id = VoucherId::parse(&owner.vouchers[0].id).unwrap();
    assert_eq!(
        owner.vouchers[0].preview.as_ref().unwrap().label,
        "~2026-01:2"
    );

    // The pre-posting approval is stale.
    let err = ledger
        .seal_period_with_approval(
            &jan,
            &auth,
            &stale_approval,
            &meta("stale-owner", "stale approval"),
        )
        .unwrap_err();
    assert_eq!(err.error_code(), "NUMBER_ASSIGNMENT_CONFLICT");
    let fresh = ledger.period_close_approval(&jan).unwrap();
    assert_eq!(fresh.members.len(), 2);
    let closed = seal_approved(&ledger, &jan, &auth, &fresh, "close-owner");
    assert_eq!(
        closed
            .assignments
            .iter()
            .map(|a| (a.id.as_str(), a.number))
            .collect::<Vec<_>>(),
        vec![(early.as_str(), 1), (owner_id.as_str(), 2)]
    );
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn legacy_quarter_close_numbers_once_and_reopen_retains_numbers() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let q1 = PeriodId::parse("2026-Q1").unwrap();
    let jan_v = create_on(&ledger, "r1", "k:jan", "2026-01-15", "10.00");
    let feb_v = create_on(&ledger, "r2", "k:feb", "2026-02-15", "20.00");
    let mar_v = create_on(&ledger, "r3", "k:mar", "2026-03-15", "30.00");
    let apr_v = create_on(&ledger, "r4", "k:apr", "2026-04-15", "40.00");

    let preview = ledger.period_close_preview(&q1).unwrap();
    assert_eq!(
        preview
            .members
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        vec![jan_v.as_str(), feb_v.as_str(), mar_v.as_str()]
    );
    let auth = ledger.begin_close(&q1, "close-q1", "closer").unwrap();
    let approval = ledger.period_close_approval(&q1).unwrap();
    let closed = seal_approved(&ledger, &q1, &auth, &approval, "close-q1");
    assert_eq!(
        closed
            .assignments
            .iter()
            .map(|a| (a.id.as_str(), a.number))
            .collect::<Vec<_>>(),
        vec![
            (jan_v.as_str(), 1),
            (feb_v.as_str(), 2),
            (mar_v.as_str(), 3)
        ]
    );
    assert_eq!(
        ledger
            .journal_voucher(&apr_v)
            .unwrap()
            .unwrap()
            .final_number,
        None
    );

    // Reopen the retained quarter before filing, then close January as a month:
    // January's member is already numbered and must not be numbered twice.
    ledger
        .reopen_period(&q1, &auth, PeriodState::Open, "closer")
        .unwrap();
    let jan = PeriodId::parse("2026-01").unwrap();
    let jan_preview = ledger.period_close_preview(&jan).unwrap();
    assert_eq!(jan_preview.members.len(), 1);
    assert_eq!(jan_preview.members[0].final_number, Some(1));
    assert!(jan_preview.members[0].preview.is_none());
    let jan_auth = ledger.begin_close(&jan, "close-jan", "closer").unwrap();
    let jan_approval = ledger.period_close_approval(&jan).unwrap();
    let jan_closed = seal_approved(&ledger, &jan, &jan_auth, &jan_approval, "close-jan");
    assert!(jan_closed.assignments.is_empty());
    assert_eq!(
        ledger
            .journal_voucher(&jan_v)
            .unwrap()
            .unwrap()
            .final_number,
        Some(1)
    );
    assert_eq!(
        ledger
            .journal_voucher(&feb_v)
            .unwrap()
            .unwrap()
            .final_number,
        Some(2)
    );
    assert_eq!(
        ledger
            .journal_voucher(&mar_v)
            .unwrap()
            .unwrap()
            .final_number,
        Some(3)
    );
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn vat_filing_self_edges_record_boundaries_without_assigning_numbers() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let jan = PeriodId::parse("2026-01").unwrap();
    let v = create_on(&ledger, "r1", "k:jan", "2026-01-15", "10.00");
    let auth = ledger.begin_close(&jan, "close-jan", "closer").unwrap();
    let approval = ledger.period_close_approval(&jan).unwrap();
    seal_approved(&ledger, &jan, &auth, &approval, "close-jan");
    let after_close = ledger.verify_journal().unwrap();
    assert_eq!(after_close.changeset_count, 3);

    let filing = ledger.acquire_filing_authority(&jan, "file-run").unwrap();
    ledger
        .file_vat(&jan, &filing, "sent-hash-1", "closer")
        .unwrap();
    let after_filing = ledger.verify_journal().unwrap();
    assert_eq!(
        after_filing.changeset_count,
        after_close.changeset_count + 1
    );
    assert_eq!(
        ledger.journal_voucher(&v).unwrap().unwrap().final_number,
        Some(1)
    );

    let replacement = ledger
        .acquire_replacement_authority(&jan, "replace-run", 1)
        .unwrap();
    ledger
        .replace_vat_filing(
            &jan,
            &replacement,
            aggountant_ledger::VatFilingEvidence::Receipt {
                sent_hash: "sent-hash-2",
                unique_identifier: "receipt-2",
                accepted_timestamp: "2026-02-01T00:00:00Z",
            },
            "closer",
        )
        .unwrap();
    let after_replacement = ledger.verify_journal().unwrap();
    assert_eq!(
        after_replacement.changeset_count,
        after_filing.changeset_count + 1
    );
    assert_eq!(
        ledger.journal_voucher(&v).unwrap().unwrap().final_number,
        Some(1)
    );
    let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    let assigned_after_close: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM changeset_op WHERE kind = 'number.assigned'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(assigned_after_close, 1);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn simulated_reclose_retains_old_numbers_and_assigns_only_new_members() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let jan = PeriodId::parse("2026-01").unwrap();
    let a = create_on(&ledger, "r1", "k:a", "2026-01-10", "10.00");
    let b = create_on(&ledger, "r2", "k:b", "2026-01-11", "20.00");
    let auth = ledger.begin_close(&jan, "close-1", "closer").unwrap();
    let approval = ledger.period_close_approval(&jan).unwrap();
    let first = seal_approved(&ledger, &jan, &auth, &approval, "close-1");
    assert_eq!(first.assignments.len(), 2);
    assert_eq!(
        ledger.journal_voucher(&a).unwrap().unwrap().final_number,
        Some(1)
    );
    assert_eq!(
        ledger.journal_voucher(&b).unwrap().unwrap().final_number,
        Some(2)
    );

    // Reopen before filing, void the already-numbered b (number stays), add c.
    ledger
        .reopen_period(&jan, &auth, PeriodState::Open, "closer")
        .unwrap();
    ledger
        .void_voucher(&aggountant_ledger::VoidVoucherRequest {
            change: meta("void-b", "duplicate after first close"),
            id: b.clone(),
            base_version: 1,
        })
        .unwrap();
    let c = create_on(&ledger, "r3", "k:c", "2026-01-12", "30.00");
    let auth2 = ledger.begin_close(&jan, "close-2", "closer").unwrap();
    let approval2 = ledger.period_close_approval(&jan).unwrap();
    // Approval includes the already numbered live a and the new c, not void b.
    assert_eq!(approval2.members.len(), 2);
    assert_eq!(approval2.members[0].final_number, Some(1));
    assert_eq!(approval2.members[1].final_number, None);
    let second = seal_approved(&ledger, &jan, &auth2, &approval2, "close-2");
    assert_eq!(
        second
            .assignments
            .iter()
            .map(|a| (a.id.as_str(), a.number))
            .collect::<Vec<_>>(),
        vec![(c.as_str(), 3)]
    );
    assert_eq!(
        ledger.journal_voucher(&a).unwrap().unwrap().final_number,
        Some(1)
    );
    assert_eq!(
        ledger.journal_voucher(&b).unwrap().unwrap().final_number,
        Some(2)
    );
    let history = ledger.journal_history(&c).unwrap();
    assert_eq!(history.last().unwrap().kind, "number.assigned");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn two_concurrent_closes_cannot_both_consume_the_same_next_number() {
    use std::sync::{Arc, Barrier};

    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let jan = PeriodId::parse("2026-01").unwrap();
    let feb = PeriodId::parse("2026-02").unwrap();
    let jan_id = create_on(&ledger, "r1", "k:jan", "2026-01-10", "10.00");
    let feb_id = create_on(&ledger, "r2", "k:feb", "2026-02-10", "20.00");
    let jan_auth = ledger.begin_close(&jan, "close-jan", "closer").unwrap();
    let jan_approval = ledger.period_close_approval(&jan).unwrap();
    let feb_auth = ledger.begin_close(&feb, "close-feb", "closer").unwrap();
    let feb_approval = ledger.period_close_approval(&feb).unwrap();
    drop(ledger);

    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for (period, auth, approval, req_id) in [
        (
            jan.clone(),
            jan_auth.clone(),
            jan_approval.clone(),
            "close-jan",
        ),
        (
            feb.clone(),
            feb_auth.clone(),
            feb_approval.clone(),
            "close-feb",
        ),
    ] {
        let home_path = home.path().to_path_buf();
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            let ledger = Ledger::open_with_gate(&home_path, EditableVouchersGate::Enabled).unwrap();
            barrier.wait();
            ledger
                .seal_period_with_approval(
                    &period,
                    &auth,
                    &approval,
                    &meta(req_id, "concurrent close"),
                )
                .map_err(|error| error.error_code().to_string())
        }));
    }
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(
        results.iter().filter(|r| r.is_ok()).count(),
        1,
        "{results:?}"
    );
    let failed = results.iter().find(|r| r.is_err()).unwrap();
    assert_eq!(failed.as_ref().unwrap_err(), "NUMBER_ASSIGNMENT_CONFLICT");

    let ledger = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    let jan_final = ledger
        .journal_voucher(&jan_id)
        .unwrap()
        .unwrap()
        .final_number;
    let feb_final = ledger
        .journal_voucher(&feb_id)
        .unwrap()
        .unwrap()
        .final_number;
    let first_number = if jan_final.is_some() {
        jan_final
    } else {
        feb_final
    };
    let (closed_period, waiting_period, waiting_auth, waiting_id) = if jan_final.is_some() {
        (jan.clone(), feb.clone(), feb_auth, feb_id)
    } else {
        (feb.clone(), jan.clone(), jan_auth, jan_id)
    };
    assert_eq!(
        ledger.period_view(&closed_period).unwrap().state,
        PeriodState::Sealed
    );
    assert_eq!(
        ledger.period_view(&waiting_period).unwrap().state,
        PeriodState::Closing
    );
    assert_eq!(
        ledger
            .journal_voucher(&waiting_id)
            .unwrap()
            .unwrap()
            .final_number,
        None
    );
    let refreshed = ledger.period_close_approval(&waiting_period).unwrap();
    assert_eq!(refreshed.old_h, 1);
    let closed = seal_approved(
        &ledger,
        &waiting_period,
        &waiting_auth,
        &refreshed,
        "close-waiting",
    );
    assert_eq!(closed.assignments[0].number, 2);
    assert_eq!(first_number, Some(1));
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn preview_uses_active_quarter_not_an_inactive_month_remnant() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let jan = PeriodId::parse("2026-01").unwrap();
    let q1 = PeriodId::parse("2026-Q1").unwrap();
    let jan_id = create_on(&ledger, "r1", "k:jan", "2026-01-10", "10.00");
    let feb_id = create_on(&ledger, "r2", "k:feb", "2026-02-10", "20.00");

    // Rejecting January's close leaves an Open month row behind. Starting Q1
    // makes the quarter the active coverage; per-voucher previews must rank in
    // the quarter, not in the inactive month remnant.
    let jan_auth = ledger.begin_close(&jan, "close-jan", "closer").unwrap();
    ledger.reject_close(&jan, &jan_auth, "closer").unwrap();
    let _q1_auth = ledger.begin_close(&q1, "close-q1", "closer").unwrap();

    let jan_preview = ledger
        .journal_voucher(&jan_id)
        .unwrap()
        .unwrap()
        .preview
        .unwrap();
    let feb_preview = ledger
        .journal_voucher(&feb_id)
        .unwrap()
        .unwrap()
        .preview
        .unwrap();
    assert_eq!(jan_preview.period, "2026-Q1");
    assert_eq!(jan_preview.label, "~2026-Q1:1");
    assert_eq!(feb_preview.period, "2026-Q1");
    assert_eq!(feb_preview.label, "~2026-Q1:2");
    let period_preview = ledger.period_close_preview(&q1).unwrap();
    assert_eq!(
        period_preview
            .members
            .iter()
            .map(|m| (m.id.as_str(), m.preview.as_deref().unwrap()))
            .collect::<Vec<_>>(),
        vec![
            (jan_id.as_str(), "~2026-Q1:1"),
            (feb_id.as_str(), "~2026-Q1:2")
        ]
    );
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn journal_seal_period_without_explicit_approval_refuses() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let jan = PeriodId::parse("2026-01").unwrap();
    let id = create_on(&ledger, "r1", "k:jan", "2026-01-10", "10.00");
    let auth = ledger.begin_close(&jan, "close-jan", "closer").unwrap();
    let err = ledger.seal_period(&jan, &auth, "closer").unwrap_err();
    assert_eq!(err.error_code(), "NUMBER_ASSIGNMENT_CONFLICT");
    assert_eq!(
        ledger.period_view(&jan).unwrap().state,
        PeriodState::Closing
    );
    assert_eq!(
        ledger.journal_voucher(&id).unwrap().unwrap().final_number,
        None
    );
    let approval = ledger.period_close_approval(&jan).unwrap();
    let closed = seal_approved(&ledger, &jan, &auth, &approval, "close-jan");
    assert_eq!(closed.assignments[0].number, 1);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn previews_follow_year_wide_active_coverage() {
    // Q1 active (Sealed): April and May belong to the Q2 quarter preview.
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let q1 = PeriodId::parse("2026-Q1").unwrap();
    let _jan = create_on(&ledger, "r1", "k:jan", "2026-01-10", "10.00");
    let apr = create_on(&ledger, "r2", "k:apr", "2026-04-10", "20.00");
    let may = create_on(&ledger, "r3", "k:may", "2026-05-10", "30.00");
    let auth = ledger.begin_close(&q1, "close-q1", "closer").unwrap();
    let approval = ledger.period_close_approval(&q1).unwrap();
    seal_approved(&ledger, &q1, &auth, &approval, "close-q1");
    let apr_preview = ledger
        .journal_voucher(&apr)
        .unwrap()
        .unwrap()
        .preview
        .unwrap();
    let may_preview = ledger
        .journal_voucher(&may)
        .unwrap()
        .unwrap()
        .preview
        .unwrap();
    assert_eq!(apr_preview.period, "2026-Q2");
    assert_eq!(apr_preview.label, "~2026-Q2:2");
    assert_eq!(may_preview.period, "2026-Q2");
    assert_eq!(may_preview.label, "~2026-Q2:3");

    // Q1 reopened (inactive) then January closed as a month: February previews
    // as the February month, not the inactive Q1 quarter row.
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let q1 = PeriodId::parse("2026-Q1").unwrap();
    let jan = PeriodId::parse("2026-01").unwrap();
    let _jan_id = create_on(&ledger, "r4", "k:jan2", "2026-01-10", "10.00");
    let q1_auth = ledger.begin_close(&q1, "close-q1-a", "closer").unwrap();
    ledger.reject_close(&q1, &q1_auth, "closer").unwrap();
    let jan_auth = ledger.begin_close(&jan, "close-jan", "closer").unwrap();
    let jan_approval = ledger.period_close_approval(&jan).unwrap();
    seal_approved(&ledger, &jan, &jan_auth, &jan_approval, "close-jan");
    let feb_id = create_on(&ledger, "r5", "k:feb2", "2026-02-10", "20.00");
    let feb_preview = ledger
        .journal_voucher(&feb_id)
        .unwrap()
        .unwrap()
        .preview
        .unwrap();
    assert_eq!(feb_preview.period, "2026-02");
    assert_eq!(feb_preview.label, "~2026-02:2");
    assert!(ledger.verify_journal().unwrap().ok);
}
