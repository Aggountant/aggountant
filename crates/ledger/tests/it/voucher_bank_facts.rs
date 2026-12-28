//! R4 bank facts, links and human exceptions on the R4a journal store.

use aggountant_domain::PolicySet;
use aggountant_ledger::{
    BankBatch, BankEntryFacts, BankEventBooking, BankEventConflictCode, BankEventEntry,
    BankEventOutcome, BankExceptionRequest, CreateVoucherRequest, EditVoucherRequest,
    EditableVouchersGate, Ledger, UndoChangesetRequest, VoidVoucherRequest, VoucherChangeActor,
    VoucherChangeMeta,
};
use aggountant_model::{
    AccountId, Currency, Date, Hash, Money, PeriodId, Posting, Side, SlotId, VoucherDraft,
    VoucherId, VoucherSnapshot,
};

const KEY_PREFIX: &str = "bank-import:test:";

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

fn draft_at(date: &str, amount: &str, statement: Hash) -> VoucherDraft {
    let d = Date::parse(date).unwrap();
    VoucherDraft::new(
        d,
        d,
        format!("Bank payment {amount}"),
        vec![
            posting("7690", amount, Side::Debit),
            posting("1910", amount, Side::Credit),
        ],
        Some(statement),
    )
    .unwrap()
}

fn meta(request_id: &str) -> VoucherChangeMeta {
    VoucherChangeMeta {
        request_id: request_id.into(),
        actor: VoucherChangeActor {
            kind: "agent".into(),
            id: "fictional-agent".into(),
        },
        principal: "Esimerkki Oy".into(),
        reason: "synthetic bank import".into(),
    }
}

fn human_meta(request_id: &str, reason: &str) -> VoucherChangeMeta {
    VoucherChangeMeta {
        request_id: request_id.into(),
        actor: VoucherChangeActor {
            kind: "human".into(),
            id: "fictional-person".into(),
        },
        principal: "Esimerkki Oy".into(),
        reason: reason.into(),
    }
}

fn key(bank_ref: &str) -> String {
    format!("{KEY_PREFIX}holvi:FI2112345600000785:{bank_ref}")
}

fn facts(bank_ref: &str, account: &str, side: Side, date: &str, amount: &str) -> BankEntryFacts {
    BankEntryFacts {
        bank_ref: bank_ref.to_string(),
        bank_account: AccountId::new(account).unwrap(),
        amount: Money::parse(amount, eur()).unwrap(),
        bank_side: side,
        booking_date: Date::parse(date).unwrap(),
        value_date: None,
    }
}

fn entry(
    bank_ref: &str,
    fingerprint: &str,
    draft: VoucherDraft,
    not_booked: Vec<VoucherSnapshot>,
) -> BankEventEntry {
    let leg = draft
        .postings()
        .iter()
        .find(|p| p.account.as_str() == "1910")
        .unwrap();
    BankEventEntry {
        event_key: key(bank_ref),
        source_fingerprint: fingerprint.to_string(),
        facts: facts(
            bank_ref,
            "1910",
            leg.side,
            &draft.posting_date().to_string(),
            &leg.amount.amount_str(),
        ),
        booking: BankEventBooking::New {
            draft,
            not_booked_by: Vec::new(),
            not_booked_by_snapshots: not_booked,
            not_imported_bank_accounts: Vec::new(),
        },
    }
}

fn bound_entry(
    bank_ref: &str,
    fingerprint: &str,
    facts: BankEntryFacts,
    snapshot: VoucherSnapshot,
) -> BankEventEntry {
    BankEventEntry {
        event_key: key(bank_ref),
        source_fingerprint: fingerprint.to_string(),
        facts,
        booking: BankEventBooking::ExistingSnapshot { snapshot },
    }
}

fn batch<'a>(
    statement: Hash,
    entries: &'a [BankEventEntry],
    change: &'a VoucherChangeMeta,
) -> BankBatch<'a> {
    BankBatch {
        artifact: statement,
        entries,
        unbooked: &[],
        backfill: &[],
        actor: &change.actor.id,
        policy_set: "fi.core.2026-01@stub",
        event_key_prefix: KEY_PREFIX,
        change: Some(change),
    }
}

fn init_journal(home: &std::path::Path) -> Ledger {
    Ledger::init_with_gate(home, EditableVouchersGate::Enabled).unwrap()
}

fn snapshot_of(ledger: &Ledger, id: &VoucherId) -> VoucherSnapshot {
    let view = ledger.journal_voucher(id).unwrap().unwrap();
    VoucherSnapshot::new(
        VoucherId::parse(&view.id).unwrap(),
        view.version,
        Hash::parse_hex(&view.content_hash).unwrap(),
    )
    .unwrap()
}

fn manual_voucher(
    ledger: &Ledger,
    request_id: &str,
    natural_key: &str,
    draft: VoucherDraft,
) -> VoucherId {
    let result = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta(request_id),
            draft,
            natural_keys: vec![natural_key.into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap();
    VoucherId::parse(&result.created[0].id).unwrap()
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn journal_bank_import_is_atomic_and_reimport_reports_the_current_owner() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement = ledger.attach_artifact(b"<statement one/>").unwrap();
    let entries = [entry(
        "REF-A",
        "fp-a",
        draft_at("2026-01-15", "20.00", statement),
        Vec::new(),
    )];
    let change = meta("bank-req-1");
    let preview = ledger
        .preview_bank_batch(&batch(statement, &entries, &change))
        .unwrap();
    assert!(!preview.written);
    assert_eq!(preview.count(BankEventOutcome::NewVoucher), 1);
    assert!(preview.results[0].voucher.is_none());
    assert_eq!(ledger.verify_journal().unwrap().bank_event_count, 0);

    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &change))
        .unwrap();
    assert!(report.written);
    let voucher = report.results[0].voucher.as_ref().unwrap();
    let voucher_id = voucher.voucher_id.clone().unwrap();
    assert_eq!(voucher.voucher_version, Some(1));
    let verify = ledger.verify_journal().unwrap();
    assert_eq!(verify.bank_event_count, 1);
    assert_eq!(verify.bank_link_count, 1);
    assert_eq!(verify.bank_observation_count, 1);
    let after_first = verify.changeset_count;

    let again = meta("bank-req-2");
    let reimport = ledger
        .seal_bank_batch(&batch(statement, &entries, &again))
        .unwrap();
    assert!(reimport.written);
    assert_eq!(
        reimport.count(BankEventOutcome::DuplicateSourceObservation),
        1
    );
    assert_eq!(
        reimport.results[0]
            .voucher
            .as_ref()
            .unwrap()
            .voucher_id
            .as_deref(),
        Some(voucher_id.as_str())
    );
    let verify = ledger.verify_journal().unwrap();
    assert_eq!(verify.changeset_count, after_first);
    assert_eq!(verify.bank_observation_count, 1);

    let replay = ledger
        .seal_bank_batch(&batch(statement, &entries, &change))
        .unwrap();
    assert_eq!(replay.count(BankEventOutcome::NewVoucher), 1);
    assert!(replay.results[0].voucher.as_ref().unwrap().replayed);
}

#[test]
fn two_equal_legs_require_distinct_matches_and_two_bank_accounts_match() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let date = Date::parse("2026-01-15").unwrap();
    let two_legs = VoucherDraft::new(
        date,
        date,
        "Two equal card payments".into(),
        vec![
            posting("7690", "40.00", Side::Debit),
            posting("1910", "20.00", Side::Credit),
            posting("1910", "20.00", Side::Credit),
        ],
        None,
    )
    .unwrap();
    let two = manual_voucher(&ledger, "req-two", "manual:two", two_legs);
    let two_snapshot = snapshot_of(&ledger, &two);
    let one_legs = VoucherDraft::new(
        date,
        date,
        "One card payment".into(),
        vec![
            posting("7690", "20.00", Side::Debit),
            posting("1910", "20.00", Side::Credit),
        ],
        None,
    )
    .unwrap();
    let one = manual_voucher(&ledger, "req-one", "manual:one", one_legs);
    let one_snapshot = snapshot_of(&ledger, &one);
    let statement = ledger.attach_artifact(b"<statement equal legs/>").unwrap();
    let entries = [
        bound_entry(
            "REF-A",
            "fp-a",
            facts("REF-A", "1910", Side::Credit, "2026-01-15", "20.00"),
            two_snapshot.clone(),
        ),
        bound_entry(
            "REF-B",
            "fp-b",
            facts("REF-B", "1910", Side::Credit, "2026-01-15", "20.00"),
            two_snapshot.clone(),
        ),
    ];
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-two-1")))
        .unwrap();
    assert!(report.written, "{:?}", report.conflicts);
    assert_eq!(report.count(BankEventOutcome::BoundExistingVoucher), 2);
    let statement2 = ledger.attach_artifact(b"<statement third/>").unwrap();
    let third = [bound_entry(
        "REF-C",
        "fp-c",
        facts("REF-C", "1910", Side::Credit, "2026-01-15", "20.00"),
        two_snapshot,
    )];
    let err = ledger
        .seal_bank_batch(&batch(statement2, &third, &meta("bank-two-2")))
        .unwrap_err();
    assert_eq!(err.error_code(), "BANK_LINK_CONFLICT", "{err}");
    let statement3 = ledger.attach_artifact(b"<statement single/>").unwrap();
    let first = [bound_entry(
        "REF-D",
        "fp-d",
        facts("REF-D", "1910", Side::Credit, "2026-01-15", "20.00"),
        one_snapshot.clone(),
    )];
    assert!(
        ledger
            .seal_bank_batch(&batch(statement3, &first, &meta("bank-one-1")))
            .unwrap()
            .written
    );
    let statement4 = ledger
        .attach_artifact(b"<statement second single/>")
        .unwrap();
    let second = [bound_entry(
        "REF-E",
        "fp-e",
        facts("REF-E", "1910", Side::Credit, "2026-01-15", "20.00"),
        one_snapshot,
    )];
    let err = ledger
        .seal_bank_batch(&batch(statement4, &second, &meta("bank-one-2")))
        .unwrap_err();
    assert_eq!(err.error_code(), "BANK_LINK_CONFLICT", "{err}");

    // Two bank accounts on one voucher.
    let transfer = VoucherDraft::new(
        date,
        date,
        "Transfer from current account to savings".into(),
        vec![
            posting("1920", "500.00", Side::Debit),
            posting("1910", "500.00", Side::Credit),
        ],
        None,
    )
    .unwrap();
    let transfer_id = manual_voucher(&ledger, "req-transfer", "manual:transfer", transfer);
    let snapshot = snapshot_of(&ledger, &transfer_id);
    let statement5 = ledger
        .attach_artifact(b"<statement two accounts/>")
        .unwrap();
    let both = [
        bound_entry(
            "REF-OUT",
            "fp-out",
            facts("REF-OUT", "1910", Side::Credit, "2026-01-15", "500.00"),
            snapshot.clone(),
        ),
        bound_entry(
            "REF-IN",
            "fp-in",
            facts("REF-IN", "1920", Side::Debit, "2026-01-15", "500.00"),
            snapshot.clone(),
        ),
    ];
    let report = ledger
        .seal_bank_batch(&batch(statement5, &both, &meta("bank-accounts-1")))
        .unwrap();
    assert!(report.written, "{:?}", report.conflicts);
    let statement6 = ledger.attach_artifact(b"<statement wrong side/>").unwrap();
    let wrong = [bound_entry(
        "REF-WRONG",
        "fp-wrong",
        facts("REF-WRONG", "1920", Side::Credit, "2026-01-15", "500.00"),
        snapshot,
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement6, &wrong, &meta("bank-accounts-2")))
        .unwrap();
    assert!(!report.written);
    assert_eq!(
        report.conflicts[0].code,
        BankEventConflictCode::BankVoucherMismatch
    );
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn stale_negative_match_and_different_booking_date() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement0 = ledger.attach_artifact(b"<statement manual/>").unwrap();
    let manual = manual_voucher(
        &ledger,
        "req-manual",
        "receipt-17",
        draft_at("2026-01-15", "45.00", statement0),
    );
    let stale = snapshot_of(&ledger, &manual);
    let revised = VoucherDraft::new(
        Date::parse("2026-01-15").unwrap(),
        Date::parse("2026-01-15").unwrap(),
        "Office chair corrected".into(),
        vec![
            posting("7690", "45.00", Side::Debit),
            posting("1910", "45.00", Side::Credit),
        ],
        Some(statement0),
    )
    .unwrap();
    let edited = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("req-manual-edit"),
            snapshot: stale.clone(),
            draft: revised,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let current = VoucherId::parse(&edited.created[0].id).unwrap();
    let statement = ledger.attach_artifact(b"<statement negative/>").unwrap();
    let entries = [entry(
        "REF-C",
        "fp-c",
        draft_at("2026-01-15", "45.00", statement),
        vec![stale],
    )];
    let changesets = ledger.verify_journal().unwrap().changeset_count;
    let rejections = ledger.rejection_count().unwrap();
    let err = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-stale")))
        .unwrap_err();
    assert_eq!(err.error_code(), "STALE_BANK_DECISION", "{err}");
    assert_eq!(ledger.verify_journal().unwrap().changeset_count, changesets);
    assert_eq!(ledger.rejection_count().unwrap(), rejections + 1);

    let statement2 = ledger.attach_artifact(b"<statement later date/>").unwrap();
    let bound = [bound_entry(
        "REF-DATE",
        "fp-date",
        facts("REF-DATE", "1910", Side::Credit, "2026-03-20", "45.00"),
        snapshot_of(&ledger, &current),
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement2, &bound, &meta("bank-date")))
        .unwrap();
    assert!(report.written, "{:?}", report.conflicts);
    let event = ledger
        .journal_bank_event(&key("REF-DATE"))
        .unwrap()
        .unwrap();
    assert_eq!(event.booking_date, Date::parse("2026-03-20").unwrap());
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn absent_fact_source_identity_unknown_and_failed_batch_writes_nothing() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement0 = ledger
        .attach_artifact(b"<statement manual absent/>")
        .unwrap();
    let manual = manual_voucher(
        &ledger,
        "req-absent",
        &key("REF-ABS"),
        draft_at("2026-01-15", "20.00", statement0),
    );
    let statement = ledger.attach_artifact(b"<statement absent/>").unwrap();
    let entries = [entry(
        "REF-ABS",
        "fp-abs",
        draft_at("2026-01-15", "20.00", statement),
        Vec::new(),
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-absent")))
        .unwrap();
    assert!(!report.written);
    assert_eq!(
        report.conflicts[0].code,
        BankEventConflictCode::SourceIdentityUnknown
    );
    assert_eq!(
        report.conflicts[0].voucher_id.as_deref(),
        Some(manual.as_str())
    );

    let manual2 = manual_voucher(
        &ledger,
        "req-manual-candidate",
        "receipt-45",
        draft_at("2026-01-15", "45.00", statement0),
    );
    let statement2 = ledger
        .attach_artifact(b"<statement failed batch/>")
        .unwrap();
    let entries2 = [
        entry(
            "REF-NEW",
            "fp-new",
            draft_at("2026-01-15", "12.00", statement2),
            Vec::new(),
        ),
        entry(
            "REF-OLD",
            "fp-old",
            draft_at("2026-01-15", "45.00", statement2),
            Vec::new(),
        ),
    ];
    let changesets = ledger.verify_journal().unwrap().changeset_count;
    let vouchers = ledger.list_journal_history().unwrap().len();
    let rejections = ledger.rejection_count().unwrap();
    let report = ledger
        .seal_bank_batch(&batch(statement2, &entries2, &meta("bank-failed")))
        .unwrap();
    assert!(!report.written);
    assert!(report.conflicts.iter().any(|c| {
        c.code == BankEventConflictCode::BankEntryPossiblyBooked
            && c.voucher_id.as_deref() == Some(manual2.as_str())
    }));
    let verify = ledger.verify_journal().unwrap();
    assert_eq!(verify.changeset_count, changesets);
    assert_eq!(ledger.list_journal_history().unwrap().len(), vouchers);
    assert_eq!(verify.bank_event_count, 0);
    assert_eq!(ledger.rejection_count().unwrap(), rejections + 1);
    assert!(verify.ok);
}

#[test]
fn dismissal_reverses_sole_owner_and_reinstatement_recreates_fresh_entry() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement = ledger.attach_artifact(b"<statement dismiss/>").unwrap();
    let entries = [entry(
        "REF-D",
        "fp-d",
        draft_at("2026-01-15", "20.00", statement),
        Vec::new(),
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-d-1")))
        .unwrap();
    let voucher_id = VoucherId::parse(
        report.results[0]
            .voucher
            .as_ref()
            .unwrap()
            .voucher_id
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    let live_snapshot = snapshot_of(&ledger, &voucher_id);
    let rejections = ledger.rejection_count().unwrap();
    let err = ledger
        .dismiss_bank_event(&BankExceptionRequest {
            change: meta("bank-d-agent"),
            event_key: key("REF-D"),
            voucher: live_snapshot.clone(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "BANK_HUMAN_ACTION_REQUIRED");
    assert_eq!(ledger.rejection_count().unwrap(), rejections + 1);

    let dismissed = ledger
        .dismiss_bank_event(&BankExceptionRequest {
            change: human_meta("bank-d-dismiss", "customer says not ours"),
            event_key: key("REF-D"),
            voucher: live_snapshot,
        })
        .unwrap();
    assert_eq!(dismissed.event.voucher_id, None);
    let old_view = ledger.journal_voucher(&voucher_id).unwrap().unwrap();
    assert_eq!(old_view.state, "void");
    assert_eq!(
        ledger
            .list_journal_history()
            .unwrap()
            .into_iter()
            .filter(|v| {
                v.state == "reversal"
                    && v.reversal_of
                        .as_ref()
                        .is_some_and(|r| r.target_id == voucher_id.as_str())
            })
            .count(),
        1
    );
    let verify = ledger.verify_journal().unwrap();
    assert_eq!(verify.dismissed_count, 1);
    let changesets = verify.changeset_count;
    let observations = verify.bank_observation_count;

    // Reimport reports dismissal and never auto-rebinds.
    let again = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-d-2")))
        .unwrap();
    assert!(again.written);
    assert_eq!(again.results[0].outcome, BankEventOutcome::Dismissed);
    let verify = ledger.verify_journal().unwrap();
    assert_eq!(verify.changeset_count, changesets);
    assert_eq!(verify.bank_observation_count, observations);
    assert_eq!(verify.dismissed_count, 1);
    assert_eq!(verify.live_count, 0);

    // Reinstatement with the void snapshot recreates the owner in its old slot
    // with a fresh entry ID, keeping the slot's number when free.
    let void_snapshot = snapshot_of(&ledger, &voucher_id);
    let reinstated = ledger
        .reinstate_bank_event(&BankExceptionRequest {
            change: human_meta("bank-d-reinstate", "payment was ours after all"),
            event_key: key("REF-D"),
            voucher: void_snapshot,
        })
        .unwrap();
    let new_id = reinstated.event.voucher_id.clone().unwrap();
    assert_ne!(new_id, voucher_id.as_str());
    let new_view = ledger
        .journal_voucher(&VoucherId::parse(&new_id).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(new_view.state, "live");
    assert_eq!(new_view.slot_id.as_deref(), Some(voucher_id.as_str()));
    assert_eq!(new_view.number, Some(1));
    assert_eq!(
        ledger.journal_voucher(&voucher_id).unwrap().unwrap().state,
        "void"
    );
    let verify = ledger.verify_journal().unwrap();
    assert_eq!(verify.dismissed_count, 0);
    assert!(verify.ok);
}

#[test]
fn reinstatement_can_bind_existing_live_or_report_reused_number_conflict() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement = ledger.attach_artifact(b"<statement conflict/>").unwrap();
    let entries = [entry(
        "REF-C",
        "fp-c",
        draft_at("2026-01-15", "20.00", statement),
        Vec::new(),
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-c-1")))
        .unwrap();
    let owner = VoucherId::parse(
        report.results[0]
            .voucher
            .as_ref()
            .unwrap()
            .voucher_id
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    ledger
        .dismiss_bank_event(&BankExceptionRequest {
            change: human_meta("bank-c-dismiss", "dismissed"),
            event_key: key("REF-C"),
            voucher: snapshot_of(&ledger, &owner),
        })
        .unwrap();
    // Another posting takes the released number 1.
    let manual = manual_voucher(
        &ledger,
        "req-take-1",
        "manual:take1",
        draft_at("2026-01-15", "30.00", statement),
    );
    assert_eq!(
        ledger.journal_voucher(&manual).unwrap().unwrap().number,
        Some(1)
    );
    // Recreating the dismissed owner restores it in its old slot but number 1
    // is occupied, so it gets 2 and reports the conflict.
    let reinstated = ledger
        .reinstate_bank_event(&BankExceptionRequest {
            change: human_meta("bank-c-reinstate", "ours after all"),
            event_key: key("REF-C"),
            voucher: snapshot_of(&ledger, &owner),
        })
        .unwrap();
    let new_id = VoucherId::parse(&reinstated.event.voucher_id.clone().unwrap()).unwrap();
    assert_eq!(
        ledger.journal_voucher(&new_id).unwrap().unwrap().number,
        Some(2)
    );
    let conflict = reinstated
        .number_changes
        .iter()
        .find(|c| c.old_number == Some(1) && c.new_number == Some(2))
        .expect("conflict reported");
    assert!(conflict.reason.contains("conflict"), "{conflict:?}");

    // Binding to an existing live matching voucher leaves the retired slot
    // untouched and never creates a new entry for that slot.
    let statement2 = ledger.attach_artifact(b"<statement bind-live/>").unwrap();
    let entries2 = [entry(
        "REF-L",
        "fp-l",
        draft_at("2026-01-15", "55.00", statement2),
        Vec::new(),
    )];
    let r2 = ledger
        .seal_bank_batch(&batch(statement2, &entries2, &meta("bank-l-1")))
        .unwrap();
    let owner2 = VoucherId::parse(
        r2.results[0]
            .voucher
            .as_ref()
            .unwrap()
            .voucher_id
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    ledger
        .dismiss_bank_event(&BankExceptionRequest {
            change: human_meta("bank-l-dismiss", "dismissed"),
            event_key: key("REF-L"),
            voucher: snapshot_of(&ledger, &owner2),
        })
        .unwrap();
    let target = manual_voucher(
        &ledger,
        "req-bind-live",
        "manual:bind-live",
        draft_at("2026-01-15", "55.00", statement2),
    );
    let bound = ledger
        .reinstate_bank_event(&BankExceptionRequest {
            change: human_meta("bank-l-reinstate", "bind to existing voucher"),
            event_key: key("REF-L"),
            voucher: snapshot_of(&ledger, &target),
        })
        .unwrap();
    assert_eq!(bound.event.voucher_id.as_deref(), Some(target.as_str()));
    let old_slot = SlotId::parse(
        ledger
            .journal_voucher(&owner2)
            .unwrap()
            .unwrap()
            .slot_id
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        ledger
            .journal_slot(&old_slot)
            .unwrap()
            .unwrap()
            .current_entry_id,
        None
    );
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn ordinary_edits_transfer_bank_links_and_failures_roll_back_everything() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement0 = ledger
        .attach_artifact(b"<statement owner manual/>")
        .unwrap();
    let manual = manual_voucher(
        &ledger,
        "req-owner",
        "manual:owner",
        draft_at("2026-01-15", "20.00", statement0),
    );
    let statement = ledger.attach_artifact(b"<statement owner bound/>").unwrap();
    let entries = [bound_entry(
        "REF-OWN",
        "fp-own",
        facts("REF-OWN", "1910", Side::Credit, "2026-01-15", "20.00"),
        snapshot_of(&ledger, &manual),
    )];
    assert!(
        ledger
            .seal_bank_batch(&batch(statement, &entries, &meta("bank-own")))
            .unwrap()
            .written
    );
    let changesets = ledger.verify_journal().unwrap().changeset_count;
    let rejections = ledger.rejection_count().unwrap();

    // Editing away the linked leg builds a reversal and replacement then fails
    // the link transfer: nothing of that changeset may remain.
    let bad = VoucherDraft::new(
        Date::parse("2026-01-15").unwrap(),
        Date::parse("2026-01-15").unwrap(),
        "Changed amount".into(),
        vec![
            posting("7690", "30.00", Side::Debit),
            posting("1910", "30.00", Side::Credit),
        ],
        Some(statement0),
    )
    .unwrap();
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("req-bad-edit"),
            snapshot: snapshot_of(&ledger, &manual),
            draft: bad,
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "BANK_LINK_CONFLICT", "{err}");
    assert_eq!(ledger.verify_journal().unwrap().changeset_count, changesets);
    assert_eq!(ledger.rejection_count().unwrap(), rejections + 1);
    assert_eq!(
        ledger.journal_voucher(&manual).unwrap().unwrap().state,
        "live"
    );
    assert_eq!(
        ledger
            .journal_bank_event(&key("REF-OWN"))
            .unwrap()
            .unwrap()
            .voucher_id
            .as_deref(),
        Some(manual.as_str())
    );

    // A good edit preserving the matching leg transfers the link to the fresh
    // entry in the same changeset; the old entry is retired by reversal.
    let good = VoucherDraft::new(
        Date::parse("2026-01-15").unwrap(),
        Date::parse("2026-01-15").unwrap(),
        "Reclassified contra account".into(),
        vec![
            posting("7600", "20.00", Side::Debit),
            posting("1910", "20.00", Side::Credit),
        ],
        Some(statement0),
    )
    .unwrap();
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("req-good-edit"),
            snapshot: snapshot_of(&ledger, &manual),
            draft: good,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let new_id = VoucherId::parse(&edit.created[0].id).unwrap();
    let event = ledger.journal_bank_event(&key("REF-OWN")).unwrap().unwrap();
    assert_eq!(event.voucher_id.as_deref(), Some(new_id.as_str()));
    assert_eq!(
        ledger.journal_voucher(&manual).unwrap().unwrap().state,
        "void"
    );
    assert_eq!(edit.created[0].number, Some(1));

    // Voiding a bank-owned owner outside dismissal is refused.
    let err = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("req-bad-void"),
            snapshot: snapshot_of(&ledger, &new_id),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "BANK_LINK_CONFLICT", "{err}");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn exact_retries_and_preview_reuse_write_no_extra_changesets() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement0 = ledger
        .attach_artifact(b"<statement replay manual/>")
        .unwrap();
    let manual = manual_voucher(
        &ledger,
        "req-replay-manual",
        "manual:replay",
        draft_at("2026-01-15", "20.00", statement0),
    );
    let snapshot = snapshot_of(&ledger, &manual);
    let statement = ledger.attach_artifact(b"<statement replay bind/>").unwrap();
    let entries = [bound_entry(
        "REF-REPLAY",
        "fp-replay",
        facts("REF-REPLAY", "1910", Side::Credit, "2026-01-15", "20.00"),
        snapshot,
    )];
    let bind_change = meta("bank-replay-bind");
    let first = ledger
        .seal_bank_batch(&batch(statement, &entries, &bind_change))
        .unwrap();
    assert_eq!(
        first.results[0].voucher.as_ref().unwrap().voucher_version,
        Some(1)
    );
    let replay = ledger
        .seal_bank_batch(&batch(statement, &entries, &bind_change))
        .unwrap();
    assert!(replay.results[0].voucher.as_ref().unwrap().replayed);
    let before = ledger.verify_journal().unwrap();
    let changed_entries = [entry(
        "REF-REPLAY",
        "fp-replay",
        draft_at("2026-01-15", "21.00", statement),
        Vec::new(),
    )];
    let err = ledger
        .preview_bank_batch(&batch(statement, &changed_entries, &bind_change))
        .unwrap_err();
    assert_eq!(err.error_code(), "IDEMPOTENCY_KEY_REUSE", "{err}");
    let after = ledger.verify_journal().unwrap();
    assert_eq!(after.changeset_count, before.changeset_count);
    assert_eq!(after.rejection_count, before.rejection_count);

    // Dismiss, reinstate, then retry the dismissal: recorded historical result.
    let live_snapshot = snapshot_of(&ledger, &manual);
    let dismiss_change = human_meta("bank-replay-dismiss", "dismissed for replay test");
    let dismissed = ledger
        .dismiss_bank_event(&BankExceptionRequest {
            change: dismiss_change.clone(),
            event_key: key("REF-REPLAY"),
            voucher: live_snapshot.clone(),
        })
        .unwrap();
    assert_eq!(dismissed.event.voucher_id, None);
    let void_snapshot = snapshot_of(&ledger, &manual);
    ledger
        .reinstate_bank_event(&BankExceptionRequest {
            change: human_meta("bank-replay-reinstate", "reinstated for replay test"),
            event_key: key("REF-REPLAY"),
            voucher: void_snapshot,
        })
        .unwrap();
    let replay_dismiss = ledger
        .dismiss_bank_event(&BankExceptionRequest {
            change: dismiss_change,
            event_key: key("REF-REPLAY"),
            voucher: live_snapshot,
        })
        .unwrap();
    assert!(replay_dismiss.replayed);
    assert_eq!(replay_dismiss.event.voucher_id, None);
    assert_eq!(replay_dismiss.voucher.unwrap().state, "void");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn verifier_reports_tampered_bank_link_fact_observation_and_missing_op() {
    let base = tempfile::tempdir().unwrap();
    let ledger = init_journal(base.path());
    let statement = ledger.attach_artifact(b"<statement verifier/>").unwrap();
    let entries = [entry(
        "REF-V",
        "fp-v",
        draft_at("2026-01-15", "20.00", statement),
        Vec::new(),
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-verify-1")))
        .unwrap();
    assert!(report.written);
    assert!(ledger.verify_journal().unwrap().ok);
    drop(ledger);
    type Mutation = Box<dyn Fn(&rusqlite::Connection)>;
    let cases: Vec<(&str, Mutation)> = vec![
        (
            "tampered link",
            Box::new(|conn| {
                conn.execute(
                    "UPDATE bank_link SET voucher_id = NULL WHERE event_key = ?1",
                    [key("REF-V")],
                )
                .unwrap();
            }),
        ),
        (
            "tampered fact",
            Box::new(|conn| {
                conn.execute_batch(
                    "DROP TRIGGER bank_event_no_update;
                     UPDATE bank_event SET source_fingerprint = 'tampered';",
                )
                .unwrap();
            }),
        ),
        (
            "missing observation",
            Box::new(|conn| {
                conn.execute_batch(
                    "DROP TRIGGER bank_observation_no_delete;
                     DELETE FROM bank_observation;",
                )
                .unwrap();
            }),
        ),
        (
            "missing bank operation",
            Box::new(|conn| {
                conn.execute_batch(
                    "DROP TRIGGER changeset_op_no_delete;
                     DELETE FROM changeset_op WHERE kind = 'bank.record';",
                )
                .unwrap();
            }),
        ),
    ];
    for (label, mutate) in cases {
        let dir = tempfile::tempdir().unwrap();
        copy_tree(base.path(), dir.path());
        let conn = rusqlite::Connection::open(dir.path().join("fiscal.sqlite")).unwrap();
        conn.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
        mutate(&conn);
        drop(conn);
        let opened = Ledger::open_with_gate(dir.path(), EditableVouchersGate::Enabled);
        match opened {
            Ok(ledger) => {
                let err = ledger.verify_journal().unwrap_err();
                assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN", "{label}: {err}");
            }
            Err(error) => assert_eq!(
                error.error_code(),
                "HASH_CHAIN_BROKEN",
                "{label}: open refusal {error}"
            ),
        }
    }
}

#[test]
fn differently_scaled_equal_amounts_match_and_gate_off_refuses_snapshots() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement0 = ledger.attach_artifact(b"<statement scale/>").unwrap();
    let manual = manual_voucher(
        &ledger,
        "req-scale",
        "manual:scale",
        draft_at("2026-01-15", "20.00", statement0),
    );
    let snapshot = snapshot_of(&ledger, &manual);
    let statement = ledger.attach_artifact(b"<statement scale event/>").unwrap();
    let entries = [bound_entry(
        "REF-SCALE",
        "fp-scale",
        BankEntryFacts {
            bank_ref: "REF-SCALE".into(),
            bank_account: AccountId::new("1910").unwrap(),
            amount: Money::parse("20.0", eur()).unwrap(),
            bank_side: Side::Credit,
            booking_date: Date::parse("2026-01-15").unwrap(),
            value_date: None,
        },
        snapshot,
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-scale")))
        .unwrap();
    assert!(report.written, "{:?}", report.conflicts);
    assert_eq!(report.count(BankEventOutcome::BoundExistingVoucher), 1);
    assert!(ledger.verify_journal().unwrap().ok);

    // Gate-off homes keep the legacy path and refuse snapshot decisions.
    let legacy_home = tempfile::tempdir().unwrap();
    let legacy = Ledger::init(legacy_home.path()).unwrap();
    let statement = legacy.attach_artifact(b"<statement gate off/>").unwrap();
    let snap =
        VoucherSnapshot::new(VoucherId::legacy(1).unwrap(), 1, Hash::from_bytes([1; 32])).unwrap();
    let entries = [entry(
        "REF-GATE-OFF",
        "fp-gate-off",
        draft_at("2026-01-15", "20.00", statement),
        vec![snap],
    )];
    let change = meta("gate-off-snapshot");
    let err = legacy
        .preview_bank_batch(&batch(statement, &entries, &change))
        .unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CHANGE_REQUEST", "{err}");
    let _ = UndoChangesetRequest {
        change: meta("x"),
        target_changeset_seq: 1,
        target_changeset_hash: String::new(),
    };
}

#[test]
fn undo_maps_bank_transfer_links_to_fresh_ids_and_refuses_later_imports() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement0 = ledger.attach_artifact(b"<bank undo manual/>").unwrap();
    let manual = manual_voucher(
        &ledger,
        "req-undo-owner",
        "manual:undo-owner",
        draft_at("2026-01-15", "20.00", statement0),
    );
    let statement = ledger.attach_artifact(b"<bank undo bind/>").unwrap();
    let entries = [bound_entry(
        "REF-UNDO",
        "fp-undo",
        facts("REF-UNDO", "1910", Side::Credit, "2026-01-15", "20.00"),
        snapshot_of(&ledger, &manual),
    )];
    ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-undo-bind")))
        .unwrap();
    // Edit the bank owner: the link transfers to the fresh entry.
    let good = VoucherDraft::new(
        Date::parse("2026-01-15").unwrap(),
        Date::parse("2026-01-15").unwrap(),
        "Reclassified contra account".into(),
        vec![
            posting("7600", "20.00", Side::Debit),
            posting("1910", "20.00", Side::Credit),
        ],
        Some(statement0),
    )
    .unwrap();
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("bank-undo-edit"),
            snapshot: snapshot_of(&ledger, &manual),
            draft: good,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let fresh = VoucherId::parse(&edit.created[0].id).unwrap();
    assert_eq!(
        ledger
            .journal_bank_event(&key("REF-UNDO"))
            .unwrap()
            .unwrap()
            .voucher_id
            .as_deref(),
        Some(fresh.as_str())
    );
    // Edit again, then undo both edits in nested order: each link maps to the
    // newly recreated prior entry and restores its previous logical origin.
    let second_draft = VoucherDraft::new(
        Date::parse("2026-01-15").unwrap(),
        Date::parse("2026-01-15").unwrap(),
        "Second reclassification".into(),
        vec![
            posting("7500", "20.00", Side::Debit),
            posting("1910", "20.00", Side::Credit),
        ],
        Some(statement0),
    )
    .unwrap();
    let edit_nested = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("bank-undo-edit-nested"),
            snapshot: snapshot_of(&ledger, &fresh),
            draft: second_draft,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let undo_nested = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("bank-undo-edit-nested-undo"),
            target_changeset_seq: edit_nested.changeset_seq,
            target_changeset_hash: edit_nested.changeset_hash.clone(),
        })
        .unwrap();
    let recreated_b = VoucherId::parse(&undo_nested.created[0].id).unwrap();
    assert_eq!(
        ledger
            .journal_bank_event(&key("REF-UNDO"))
            .unwrap()
            .unwrap()
            .voucher_id
            .as_deref(),
        Some(recreated_b.as_str())
    );
    let undo = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("bank-undo-edit-undo"),
            target_changeset_seq: edit.changeset_seq,
            target_changeset_hash: edit.changeset_hash.clone(),
        })
        .unwrap();
    let recreated = VoucherId::parse(&undo.created[0].id).unwrap();
    assert_ne!(recreated, manual);
    let event = ledger
        .journal_bank_event(&key("REF-UNDO"))
        .unwrap()
        .unwrap();
    assert_eq!(event.voucher_id.as_deref(), Some(recreated.as_str()));
    assert_eq!(
        ledger.journal_voucher(&recreated).unwrap().unwrap().state,
        "live"
    );
    assert!(ledger.verify_journal().unwrap().ok);

    // If the link is imported after the edit changeset, undoing that edit is
    // stale and refused before any reversal commits.
    let statement2 = ledger.attach_artifact(b"<bank undo second/>").unwrap();
    let manual2 = manual_voucher(
        &ledger,
        "req-undo-owner2",
        "manual:undo-owner2",
        draft_at("2026-01-15", "30.00", statement2),
    );
    let edit2 = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("bank-undo-edit2"),
            snapshot: snapshot_of(&ledger, &manual2),
            draft: draft_at("2026-01-15", "31.00", statement2),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let fresh2 = VoucherId::parse(&edit2.created[0].id).unwrap();
    let statement3 = ledger.attach_artifact(b"<bank undo bind2/>").unwrap();
    let entries2 = [bound_entry(
        "REF-UNDO-2",
        "fp-undo-2",
        facts("REF-UNDO-2", "1910", Side::Credit, "2026-01-15", "31.00"),
        snapshot_of(&ledger, &fresh2),
    )];
    ledger
        .seal_bank_batch(&batch(statement3, &entries2, &meta("bank-undo-bind2")))
        .unwrap();
    let changesets = ledger.verify_journal().unwrap().changeset_count;
    let err = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("bank-undo-stale"),
            target_changeset_seq: edit2.changeset_seq,
            target_changeset_hash: edit2.changeset_hash.clone(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "BANK_LINK_CONFLICT", "{err}");
    assert_eq!(ledger.verify_journal().unwrap().changeset_count, changesets);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn dismissal_refuses_split_owner_and_transfer_checks_booking_date_gate() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    // A bank owner split into two live parts cannot be dismissed by reversing
    // only the bank-owning part.
    let statement0 = ledger.attach_artifact(b"<bank split manual/>").unwrap();
    let manual = manual_voucher(
        &ledger,
        "req-split-bank",
        "manual:split-bank",
        draft_at("2026-01-15", "40.00", statement0),
    );
    let statement = ledger.attach_artifact(b"<bank split bind/>").unwrap();
    let entries = [bound_entry(
        "REF-SPLIT",
        "fp-split",
        facts("REF-SPLIT", "1910", Side::Credit, "2026-01-15", "40.00"),
        snapshot_of(&ledger, &manual),
    )];
    ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-split-bind")))
        .unwrap();
    let part_a = VoucherDraft::new(
        Date::parse("2026-01-15").unwrap(),
        Date::parse("2026-01-15").unwrap(),
        "bank part".into(),
        vec![
            posting("1910", "40.00", Side::Credit),
            posting("1730", "40.00", Side::Debit),
        ],
        Some(statement0),
    )
    .unwrap();
    let part_b = VoucherDraft::new(
        Date::parse("2026-01-15").unwrap(),
        Date::parse("2026-01-15").unwrap(),
        "expense part".into(),
        vec![
            posting("7690", "40.00", Side::Debit),
            posting("1730", "40.00", Side::Credit),
        ],
        Some(statement0),
    )
    .unwrap();
    let split = ledger
        .split_voucher(&aggountant_ledger::SplitVoucherRequest {
            change: meta("bank-split"),
            snapshot: snapshot_of(&ledger, &manual),
            drafts: vec![part_a, part_b],
            continuing_index: 1,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let bank_part = VoucherId::parse(&split.created[0].id).unwrap();
    let event = ledger
        .journal_bank_event(&key("REF-SPLIT"))
        .unwrap()
        .unwrap();
    assert_eq!(event.voucher_id.as_deref(), Some(bank_part.as_str()));
    let err = ledger
        .dismiss_bank_event(&BankExceptionRequest {
            change: human_meta("bank-split-dismiss", "dismiss split part"),
            event_key: key("REF-SPLIT"),
            voucher: snapshot_of(&ledger, &bank_part),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "BANK_LINK_CONFLICT", "{err}");
    assert!(ledger.verify_journal().unwrap().ok);

    // A date-crossing event (booked January, posted February) cannot be edited
    // after January is sealed even though February is open.
    let date_draft = draft_at("2026-02-01", "50.00", statement);
    let crossing = [BankEventEntry {
        event_key: key("REF-CROSS"),
        source_fingerprint: "fp-cross".into(),
        facts: facts("REF-CROSS", "1910", Side::Credit, "2026-01-31", "50.00"),
        booking: BankEventBooking::New {
            draft: date_draft,
            not_booked_by: Vec::new(),
            not_booked_by_snapshots: Vec::new(),
            not_imported_bank_accounts: Vec::new(),
        },
    }];
    let report = ledger
        .seal_bank_batch(&batch(statement, &crossing, &meta("bank-cross-1")))
        .unwrap();
    assert!(report.written, "{:?}", report.conflicts);
    let cross_id = VoucherId::parse(
        report.results[0]
            .voucher
            .as_ref()
            .unwrap()
            .voucher_id
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    let jan = PeriodId::parse("2026-01").unwrap();
    let jan_auth = ledger.begin_close(&jan, "jan-cross", "closer").unwrap();
    let jan_approval = ledger.period_close_approval(&jan).unwrap();
    ledger
        .seal_period_with_approval(&jan, &jan_auth, &jan_approval, &meta("jan-cross-close"))
        .unwrap();
    let edited = VoucherDraft::new(
        Date::parse("2026-02-01").unwrap(),
        Date::parse("2026-02-15").unwrap(),
        "February accounting still books January bank date".into(),
        vec![
            posting("7600", "50.00", Side::Debit),
            posting("1910", "50.00", Side::Credit),
        ],
        Some(statement),
    )
    .unwrap();
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("bank-cross-edit"),
            snapshot: snapshot_of(&ledger, &cross_id),
            draft: edited,
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "PERIOD_SEALED", "{err}");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn editing_a_hand_keyed_voucher_keeps_its_bank_reference_candidate() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement0 = ledger.attach_artifact(b"<keyed manual/>").unwrap();
    let keyed = manual_voucher(
        &ledger,
        "req-keyed",
        "manual:REF-123",
        draft_at("2026-01-15", "20.00", statement0),
    );
    let mut value = serde_json::to_value(body_of_test(&ledger, &keyed).draft()).unwrap();
    value["description"] = serde_json::json!("Keyed payment described again");
    let new_draft: VoucherDraft = serde_json::from_value(value).unwrap();
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("req-keyed-edit"),
            snapshot: snapshot_of(&ledger, &keyed),
            draft: new_draft,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    assert_ne!(edit.created[0].id, keyed.as_str());
    let statement = ledger.attach_artifact(b"<keyed incoming/>").unwrap();
    let entries = [entry(
        "REF-123",
        "fp-keyed",
        draft_at("2026-01-20", "99.00", statement),
        Vec::new(),
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-keyed")))
        .unwrap();
    assert!(!report.written);
    assert_eq!(
        report.conflicts[0].code,
        BankEventConflictCode::BankEntryPossiblyBooked
    );
    assert_eq!(
        report.conflicts[0].voucher_id.as_deref(),
        Some(edit.created[0].id.as_str())
    );
    assert!(ledger.verify_journal().unwrap().ok);
}

fn body_of_test(ledger: &Ledger, id: &VoucherId) -> aggountant_model::VoucherBodyV2 {
    match &ledger.journal_voucher(id).unwrap().unwrap().body {
        aggountant_ledger::VoucherEntryBodyView::Ordinary(body) => body.clone(),
        _ => panic!("expected ordinary"),
    }
}

#[test]
fn overlapping_reimport_after_close_and_authority_edit_in_closing_verify() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement = ledger.attach_artifact(b"<close reimport/>").unwrap();
    let entries = [entry(
        "REF-CLOSE-REIMPORT",
        "fp-close-reimport",
        draft_at("2026-01-15", "20.00", statement),
        Vec::new(),
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-close-import")))
        .unwrap();
    assert!(report.written);
    let jan = PeriodId::parse("2026-01").unwrap();
    let auth = ledger.begin_close(&jan, "run-jan", "closer").unwrap();
    let approval = ledger.period_close_approval(&jan).unwrap();
    ledger
        .seal_period_with_approval(&jan, &auth, &approval, &meta("close-jan"))
        .unwrap();
    // Reimporting an overlapping statement after the close is only an
    // observation; it must remain verifiable and not be gated as a link change.
    let overlap = ledger
        .attach_artifact(b"<close reimport overlap/>")
        .unwrap();
    let overlap_entries = [entry(
        "REF-CLOSE-REIMPORT",
        "fp-close-reimport",
        draft_at("2026-01-15", "20.00", overlap),
        Vec::new(),
    )];
    let again = ledger
        .seal_bank_batch(&batch(
            overlap,
            &overlap_entries,
            &meta("bank-close-reimport"),
        ))
        .unwrap();
    assert!(again.written);
    assert_eq!(
        again.results[0].outcome,
        BankEventOutcome::DuplicateSourceObservation
    );
    assert!(ledger.verify_journal().unwrap().ok);

    // An owner-authorized edit in a Closing period whose bank event is booked
    // in an open February must verify: replay of voucher.create carries the
    // closing authority, while bank.transfer only gates the booking date.
    let home2 = tempfile::tempdir().unwrap();
    let ledger = init_journal(home2.path());
    let statement0 = ledger.attach_artifact(b"<closing manual/>").unwrap();
    let owner = manual_voucher(
        &ledger,
        "closing-manual",
        "manual:closing",
        draft_at("2026-01-31", "30.00", statement0),
    );
    let statement2 = ledger.attach_artifact(b"<closing bind/>").unwrap();
    let bound = [bound_entry(
        "REF-CLOSING",
        "fp-closing",
        facts("REF-CLOSING", "1910", Side::Credit, "2026-02-02", "30.00"),
        snapshot_of(&ledger, &owner),
    )];
    assert!(
        ledger
            .seal_bank_batch(&batch(statement2, &bound, &meta("closing-bind")))
            .unwrap()
            .written
    );
    let jan2 = PeriodId::parse("2026-01").unwrap();
    let auth2 = ledger.begin_close(&jan2, "run-jan-2", "closer").unwrap();
    let edited_draft = VoucherDraft::new(
        Date::parse("2026-01-31").unwrap(),
        Date::parse("2026-01-31").unwrap(),
        "Corrected during closing".into(),
        vec![
            posting("7690", "30.00", Side::Debit),
            posting("1910", "30.00", Side::Credit),
        ],
        Some(statement0),
    )
    .unwrap();
    ledger
        .edit_voucher_with_authority(
            &EditVoucherRequest {
                change: meta("closing-edit"),
                snapshot: snapshot_of(&ledger, &owner),
                draft: edited_draft,
                policy_set: PolicySet::default(),
            },
            &auth2,
        )
        .unwrap();
    assert!(ledger.verify_journal().unwrap().ok);
}
