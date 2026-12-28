//! R4 bank facts, links and human exceptions on the editable-voucher journal.

use aggountant_domain::PolicySet;
use aggountant_ledger::{
    BankBatch, BankEntryFacts, BankEventBooking, BankEventConflictCode, BankEventEntry,
    BankEventOutcome, BankExceptionRequest, CreateVoucherRequest, EditableVouchersGate, Ledger,
    RestoreVoucherRequest, ReviseVoucherRequest, VoidVoucherRequest, VoucherChangeActor,
    VoucherChangeMeta,
};
use aggountant_model::{
    AccountId, Currency, Date, Hash, Money, Posting, Side, VoucherDraft, VoucherId, VoucherSnapshot,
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
    VoucherId::parse(&result.vouchers[0].id).unwrap()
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
    assert_eq!(report.count(BankEventOutcome::NewVoucher), 1);
    let voucher = report.results[0].voucher.as_ref().unwrap();
    let voucher_id = voucher.voucher_id.clone().unwrap();
    assert_eq!(voucher.voucher_version, Some(1));
    let report_verify = ledger.verify_journal().unwrap();
    assert!(report_verify.ok);
    assert_eq!(report_verify.bank_event_count, 1);
    assert_eq!(report_verify.bank_link_count, 1);
    assert_eq!(report_verify.bank_observation_count, 1);
    let after_first = report_verify.changeset_count;

    // The same statement again, with a fresh request id: nothing changes and
    // the current owner is reported.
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

    // An exact retry of the first request replays the recorded result.
    let replay = ledger
        .seal_bank_batch(&batch(statement, &entries, &change))
        .unwrap();
    assert_eq!(replay.count(BankEventOutcome::NewVoucher), 1);
    assert!(replay.results[0].voucher.as_ref().unwrap().replayed);
    assert_eq!(
        ledger.verify_journal().unwrap().changeset_count,
        after_first
    );
}

#[test]
fn two_equal_legs_require_distinct_matches() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let date = Date::parse("2026-01-15").unwrap();
    // One manual voucher with two equal bank legs of 20.00, and another with
    // only one.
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
    let change = meta("bank-two-1");
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &change))
        .unwrap();
    assert!(report.written, "{:?}", report.conflicts);
    assert_eq!(report.count(BankEventOutcome::BoundExistingVoucher), 2);
    assert!(ledger.verify_journal().unwrap().ok);

    // A third 20.00 event cannot reuse the same voucher's two already used legs.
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

    // A voucher with one matching leg can own one event but not a second equal one.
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
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn matching_distinguishes_two_bank_accounts() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let date = Date::parse("2026-01-15").unwrap();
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
    let statement = ledger
        .attach_artifact(b"<statement two accounts/>")
        .unwrap();
    let entries = [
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
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-accounts-1")))
        .unwrap();
    assert!(report.written, "{:?}", report.conflicts);
    assert_eq!(report.count(BankEventOutcome::BoundExistingVoucher), 2);
    assert!(ledger.verify_journal().unwrap().ok);

    // A third leg on the wrong side of a bank account is not a match.
    let statement2 = ledger.attach_artifact(b"<statement wrong side/>").unwrap();
    let wrong = [bound_entry(
        "REF-WRONG",
        "fp-wrong",
        facts("REF-WRONG", "1920", Side::Credit, "2026-01-15", "500.00"),
        snapshot,
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement2, &wrong, &meta("bank-accounts-2")))
        .unwrap();
    assert!(!report.written);
    assert_eq!(
        report.conflicts[0].code,
        BankEventConflictCode::BankVoucherMismatch
    );
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn a_stale_negative_match_is_refused_under_the_lock() {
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
    ledger
        .revise_voucher(&ReviseVoucherRequest {
            change: meta("req-manual-revise"),
            id: manual,
            base_version: stale.version(),
            draft: revised,
            policy_set: PolicySet::default(),
        })
        .unwrap();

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
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn a_different_booking_date_still_matches_the_leg() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement0 = ledger.attach_artifact(b"<statement manual date/>").unwrap();
    let manual = manual_voucher(
        &ledger,
        "req-date",
        "manual:date",
        draft_at("2026-01-15", "20.00", statement0),
    );
    let snapshot = snapshot_of(&ledger, &manual);
    let statement = ledger.attach_artifact(b"<statement later date/>").unwrap();
    let entries = [bound_entry(
        "REF-DATE",
        "fp-date",
        facts("REF-DATE", "1910", Side::Credit, "2026-03-20", "20.00"),
        snapshot,
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-date")))
        .unwrap();
    assert!(report.written, "{:?}", report.conflicts);
    assert_eq!(report.count(BankEventOutcome::BoundExistingVoucher), 1);
    let event = ledger
        .journal_bank_event(&key("REF-DATE"))
        .unwrap()
        .unwrap();
    assert_eq!(event.booking_date, Date::parse("2026-03-20").unwrap());
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn an_absent_fact_for_a_held_key_is_source_identity_unknown() {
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
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn dismissed_reimport_reports_dismissal_and_never_auto_rebinds() {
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
        &report.results[0]
            .voucher
            .as_ref()
            .unwrap()
            .voucher_id
            .clone()
            .unwrap(),
    )
    .unwrap();
    let snapshot = snapshot_of(&ledger, &voucher_id);
    let dismissed = ledger
        .dismiss_bank_event(&BankExceptionRequest {
            change: human_meta("bank-d-dismiss", "customer says this is not our payment"),
            event_key: key("REF-D"),
            voucher: snapshot,
        })
        .unwrap();
    assert_eq!(dismissed.event.voucher_id, None);
    assert_eq!(dismissed.voucher.unwrap().state, "void");
    let verify = ledger.verify_journal().unwrap();
    assert_eq!(verify.dismissed_count, 1);
    let changesets = verify.changeset_count;
    let observations = verify.bank_observation_count;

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

    // An overlapping statement is still an observation of the dismissed entry.
    let overlap = ledger
        .attach_artifact(b"<statement overlap dismissed/>")
        .unwrap();
    let overlap_entries = [entry(
        "REF-D",
        "fp-d",
        draft_at("2026-01-15", "20.00", overlap),
        Vec::new(),
    )];
    let overlap_report = ledger
        .seal_bank_batch(&batch(overlap, &overlap_entries, &meta("bank-d-3")))
        .unwrap();
    assert_eq!(
        overlap_report.results[0].outcome,
        BankEventOutcome::Dismissed
    );
    let verify = ledger.verify_journal().unwrap();
    assert_eq!(verify.bank_observation_count, observations + 1);
    assert!(verify.ok);
}

#[test]
fn unauthorized_relinks_are_refused_and_reinstatement_needs_a_human_binding() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement = ledger.attach_artifact(b"<statement relink/>").unwrap();
    let entries = [entry(
        "REF-R",
        "fp-r",
        draft_at("2026-01-15", "20.00", statement),
        Vec::new(),
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-r-1")))
        .unwrap();
    let voucher_id = VoucherId::parse(
        &report.results[0]
            .voucher
            .as_ref()
            .unwrap()
            .voucher_id
            .clone()
            .unwrap(),
    )
    .unwrap();
    let live_snapshot = snapshot_of(&ledger, &voucher_id);

    // An agent cannot dismiss, and the refusal is audited.
    let rejections = ledger.rejection_count().unwrap();
    let err = ledger
        .dismiss_bank_event(&BankExceptionRequest {
            change: meta("bank-r-agent-dismiss"),
            event_key: key("REF-R"),
            voucher: live_snapshot.clone(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "BANK_HUMAN_ACTION_REQUIRED", "{err}");
    assert_eq!(ledger.rejection_count().unwrap(), rejections + 1);
    let changesets = ledger.verify_journal().unwrap().changeset_count;
    assert_eq!(changesets, 1);

    // Human dismissal voids the sole owner.
    ledger
        .dismiss_bank_event(&BankExceptionRequest {
            change: human_meta("bank-r-dismiss", "duplicate of another entry"),
            event_key: key("REF-R"),
            voucher: live_snapshot,
        })
        .unwrap();
    let void_snapshot = snapshot_of(&ledger, &voucher_id);

    // An import binding must not reverse a dismissal; it reports the dismissal.
    let attempt = [bound_entry(
        "REF-R",
        "fp-r",
        facts("REF-R", "1910", Side::Credit, "2026-01-15", "20.00"),
        void_snapshot.clone(),
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement, &attempt, &meta("bank-r-rebind")))
        .unwrap();
    assert!(report.written, "{:?}", report.conflicts);
    assert_eq!(report.results[0].outcome, BankEventOutcome::Dismissed);
    assert_eq!(
        ledger
            .journal_bank_event(&key("REF-R"))
            .unwrap()
            .unwrap()
            .voucher_id,
        None
    );

    // Reinstatement by a non-human is refused.
    let err = ledger
        .reinstate_bank_event(&BankExceptionRequest {
            change: meta("bank-r-agent-reinstate"),
            event_key: key("REF-R"),
            voucher: void_snapshot.clone(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "BANK_HUMAN_ACTION_REQUIRED", "{err}");

    // Human reinstatement with the void snapshot restores the dismissed owner
    // and links it in the same changeset.
    let reinstated = ledger
        .reinstate_bank_event(&BankExceptionRequest {
            change: human_meta("bank-r-reinstate", "payment was ours after all"),
            event_key: key("REF-R"),
            voucher: void_snapshot,
        })
        .unwrap();
    assert_eq!(
        reinstated.event.voucher_id.as_deref(),
        Some(voucher_id.as_str())
    );
    let view = ledger.journal_voucher(&voucher_id).unwrap().unwrap();
    assert_eq!(view.state, "live");
    assert_eq!(view.version, 3);
    let verify = ledger.verify_journal().unwrap();
    assert_eq!(verify.dismissed_count, 0);
    assert!(verify.ok);
}

#[test]
fn a_failed_batch_writes_nothing_but_appends_rejections() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement0 = ledger
        .attach_artifact(b"<statement manual candidate/>")
        .unwrap();
    let manual = manual_voucher(
        &ledger,
        "req-manual-candidate",
        "receipt-45",
        draft_at("2026-01-15", "45.00", statement0),
    );
    let statement = ledger
        .attach_artifact(b"<statement failed batch/>")
        .unwrap();
    let entries = [
        entry(
            "REF-NEW",
            "fp-new",
            draft_at("2026-01-15", "12.00", statement),
            Vec::new(),
        ),
        entry(
            "REF-OLD",
            "fp-old",
            draft_at("2026-01-15", "45.00", statement),
            Vec::new(),
        ),
    ];
    let changesets = ledger.verify_journal().unwrap().changeset_count;
    let vouchers = ledger.list_journal_history().unwrap().len();
    let rejections = ledger.rejection_count().unwrap();
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-failed")))
        .unwrap();
    assert!(!report.written);
    assert!(report.conflicts.iter().any(|c| {
        c.code == BankEventConflictCode::BankEntryPossiblyBooked
            && c.voucher_id.as_deref() == Some(manual.as_str())
    }));
    assert!(report
        .results
        .iter()
        .find(|r| r.event_key == key("REF-NEW"))
        .unwrap()
        .voucher
        .is_none());
    let verify = ledger.verify_journal().unwrap();
    assert_eq!(verify.changeset_count, changesets);
    assert_eq!(ledger.list_journal_history().unwrap().len(), vouchers);
    assert_eq!(verify.bank_event_count, 0);
    assert_eq!(verify.bank_observation_count, 0);
    assert_eq!(ledger.rejection_count().unwrap(), rejections + 1);
    assert!(verify.ok);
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
                     UPDATE bank_event SET source_fingerprint = 'tampered' WHERE event_key = (SELECT event_key FROM bank_event LIMIT 1);",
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
fn ordinary_voucher_edits_respect_bank_ownership() {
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
    let snapshot = snapshot_of(&ledger, &manual);
    let statement = ledger.attach_artifact(b"<statement owner bound/>").unwrap();
    let entries = [bound_entry(
        "REF-OWN",
        "fp-own",
        facts("REF-OWN", "1910", Side::Credit, "2026-01-15", "20.00"),
        snapshot,
    )];
    assert!(
        ledger
            .seal_bank_batch(&batch(statement, &entries, &meta("bank-own")))
            .unwrap()
            .written
    );

    // Revising away the linked leg would orphan the event: refused, not committed.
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
        .revise_voucher(&ReviseVoucherRequest {
            change: meta("req-bad-revise"),
            id: manual.clone(),
            base_version: 1,
            draft: bad,
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "BANK_LINK_CONFLICT", "{err}");

    // A revision that preserves the matching leg is allowed.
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
    ledger
        .revise_voucher(&ReviseVoucherRequest {
            change: meta("req-good-revise"),
            id: manual.clone(),
            base_version: 1,
            draft: good,
            policy_set: PolicySet::default(),
        })
        .unwrap();

    // Reimporting the same binding after the allowed revision reports the
    // current owner at version 2, not a stale-snapshot conflict.
    let reimport = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-own-reimport")))
        .unwrap();
    assert!(reimport.written, "{:?}", reimport.conflicts);
    assert_eq!(
        reimport.results[0].outcome,
        BankEventOutcome::DuplicateSourceObservation
    );
    assert_eq!(
        reimport.results[0]
            .voucher
            .as_ref()
            .unwrap()
            .voucher_version,
        Some(2)
    );

    // Voiding the linked owner outside dismissal is refused.
    let err = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("req-bad-void"),
            id: manual,
            base_version: 2,
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "BANK_LINK_CONFLICT", "{err}");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn generic_restore_cannot_bypass_human_reinstatement() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement = ledger
        .attach_artifact(b"<statement restore guard/>")
        .unwrap();
    let entries = [entry(
        "REF-RST",
        "fp-rst",
        draft_at("2026-01-15", "20.00", statement),
        Vec::new(),
    )];
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-rst")))
        .unwrap();
    let id = VoucherId::parse(
        &report.results[0]
            .voucher
            .as_ref()
            .unwrap()
            .voucher_id
            .clone()
            .unwrap(),
    )
    .unwrap();
    let snapshot = snapshot_of(&ledger, &id);
    ledger
        .dismiss_bank_event(&BankExceptionRequest {
            change: human_meta("bank-rst-dismiss", "dismissed by person"),
            event_key: key("REF-RST"),
            voucher: snapshot,
        })
        .unwrap();
    let changesets = ledger.verify_journal().unwrap().changeset_count;
    let err = ledger
        .restore_voucher(&RestoreVoucherRequest {
            change: meta("bank-rst-generic-restore"),
            id: id.clone(),
            base_version: 2,
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "BANK_LINK_CONFLICT", "{err}");
    assert_eq!(ledger.verify_journal().unwrap().changeset_count, changesets);
    let event = ledger.journal_bank_event(&key("REF-RST")).unwrap().unwrap();
    assert_eq!(event.voucher_id, None);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn differently_scaled_equal_amounts_match_and_allocate_consistently() {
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
}

#[test]
fn unbooked_entry_for_a_booked_event_stops_the_whole_journal_batch() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement = ledger.attach_artifact(b"<statement booked/>").unwrap();
    let entries = [entry(
        "REF-U",
        "fp-u",
        draft_at("2026-01-15", "20.00", statement),
        Vec::new(),
    )];
    assert!(
        ledger
            .seal_bank_batch(&batch(statement, &entries, &meta("bank-u-1")))
            .unwrap()
            .written
    );
    let changesets = ledger.verify_journal().unwrap().changeset_count;
    let observations = ledger.verify_journal().unwrap().bank_observation_count;
    let statement2 = ledger.attach_artifact(b"<statement pending/>").unwrap();
    let new_entries = [entry(
        "REF-NEW-U",
        "fp-new-u",
        draft_at("2026-01-15", "12.00", statement2),
        Vec::new(),
    )];
    let unbooked = aggountant_ledger::UnbookedBankEvent {
        event_key: key("REF-U"),
        status: "PDNG".into(),
    };
    let change = meta("bank-u-2");
    let batch_req = BankBatch {
        artifact: statement2,
        entries: &new_entries,
        unbooked: std::slice::from_ref(&unbooked),
        backfill: &[],
        actor: &change.actor.id,
        policy_set: "fi.core.2026-01@stub",
        event_key_prefix: KEY_PREFIX,
        change: Some(&change),
    };
    let report = ledger.seal_bank_batch(&batch_req).unwrap();
    assert!(!report.written);
    assert_eq!(
        report.conflicts[0].code,
        BankEventConflictCode::SourceFactsChanged
    );
    assert_eq!(
        report.conflicts[0].voucher_id.as_deref(),
        ledger
            .journal_bank_event(&key("REF-U"))
            .unwrap()
            .unwrap()
            .voucher_id
            .as_deref()
    );
    let verify = ledger.verify_journal().unwrap();
    assert_eq!(verify.changeset_count, changesets);
    assert_eq!(verify.bank_observation_count, observations);
    assert_eq!(verify.bank_event_count, 1);
    assert!(verify.ok);
}

#[test]
fn exact_retries_return_recorded_snapshots_after_later_changes() {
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
        snapshot.clone(),
    )];
    let bind_change = meta("bank-replay-bind");
    let first = ledger
        .seal_bank_batch(&batch(statement, &entries, &bind_change))
        .unwrap();
    assert_eq!(
        first.results[0].voucher.as_ref().unwrap().voucher_version,
        Some(1)
    );

    // Valid revision preserving the bank leg moves the voucher to version 2.
    let revised = VoucherDraft::new(
        Date::parse("2026-01-15").unwrap(),
        Date::parse("2026-01-15").unwrap(),
        "Reclassified contra".into(),
        vec![
            posting("7600", "20.00", Side::Debit),
            posting("1910", "20.00", Side::Credit),
        ],
        Some(statement0),
    )
    .unwrap();
    ledger
        .revise_voucher(&ReviseVoucherRequest {
            change: meta("req-replay-revise"),
            id: manual.clone(),
            base_version: 1,
            draft: revised,
            policy_set: PolicySet::default(),
        })
        .unwrap();

    // Exact retry of the binding returns the recorded version-1 snapshot, not
    // the current version and not a stale-snapshot refusal.
    let replay = ledger
        .seal_bank_batch(&batch(statement, &entries, &bind_change))
        .unwrap();
    assert_eq!(
        replay.results[0].voucher.as_ref().unwrap().voucher_version,
        Some(1)
    );
    assert!(replay.results[0].voucher.as_ref().unwrap().replayed);

    // Dismiss, reinstate, then retry the dismissal: it must report the recorded
    // dismissal (void owner), not the now-live state.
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
fn preview_with_a_reused_request_id_writes_no_rejection() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement = ledger
        .attach_artifact(b"<statement preview reuse/>")
        .unwrap();
    let entries = [entry(
        "REF-P",
        "fp-p",
        draft_at("2026-01-15", "20.00", statement),
        Vec::new(),
    )];
    let change = meta("bank-preview-reuse");
    assert!(
        ledger
            .seal_bank_batch(&batch(statement, &entries, &change))
            .unwrap()
            .written
    );
    let before = ledger.verify_journal().unwrap();
    let changed_entries = [entry(
        "REF-P",
        "fp-p",
        draft_at("2026-01-15", "21.00", statement),
        Vec::new(),
    )];
    let err = ledger
        .preview_bank_batch(&batch(statement, &changed_entries, &change))
        .unwrap_err();
    assert_eq!(err.error_code(), "IDEMPOTENCY_KEY_REUSE", "{err}");
    let after = ledger.verify_journal().unwrap();
    assert_eq!(after.changeset_count, before.changeset_count);
    assert_eq!(after.rejection_count, before.rejection_count);
    assert_eq!(after.rejection_head, before.rejection_head);
    assert!(after.ok);
}

#[test]
fn revising_an_imported_transfer_keeps_its_imported_bank_account_mark() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let date = Date::parse("2026-01-15").unwrap();
    let statement = ledger
        .attach_artifact(b"<statement direct transfer/>")
        .unwrap();
    let transfer = VoucherDraft::new(
        date,
        date,
        "Direct transfer booked from statement".into(),
        vec![
            posting("1910", "1000.00", Side::Credit),
            posting("1920", "1000.00", Side::Debit),
        ],
        Some(statement),
    )
    .unwrap();
    let entries = [BankEventEntry {
        event_key: key("REF-TRANSFER-OUT"),
        source_fingerprint: "fp-transfer-out".into(),
        facts: facts(
            "REF-TRANSFER-OUT",
            "1910",
            Side::Credit,
            "2026-01-15",
            "1000.00",
        ),
        booking: BankEventBooking::New {
            draft: transfer,
            not_booked_by: Vec::new(),
            not_booked_by_snapshots: Vec::new(),
            not_imported_bank_accounts: Vec::new(),
        },
    }];
    let report = ledger
        .seal_bank_batch(&batch(statement, &entries, &meta("bank-transfer-out")))
        .unwrap();
    assert!(report.written, "{:?}", report.conflicts);
    let voucher = VoucherId::parse(
        report.results[0]
            .voucher
            .as_ref()
            .unwrap()
            .voucher_id
            .as_ref()
            .unwrap(),
    )
    .unwrap();

    // Reorder the postings with a valid revision: the 1910 leg still matches.
    let revised = VoucherDraft::new(
        date,
        date,
        "Direct transfer described again".into(),
        vec![
            posting("1920", "1000.00", Side::Debit),
            posting("1910", "1000.00", Side::Credit),
        ],
        Some(statement),
    )
    .unwrap();
    ledger
        .revise_voucher(&ReviseVoucherRequest {
            change: meta("bank-transfer-revise"),
            id: voucher.clone(),
            base_version: 1,
            draft: revised,
            policy_set: PolicySet::default(),
        })
        .unwrap();

    // The savings statement must still see the 1910 voucher as possibly
    // booking its leg; revising the posting order cannot clear the mark.
    let savings = ledger.attach_artifact(b"<statement savings/>").unwrap();
    let incoming = VoucherDraft::new(
        date,
        date,
        "Transfer received into savings".into(),
        vec![
            posting("1920", "1000.00", Side::Debit),
            posting("1730", "1000.00", Side::Credit),
        ],
        Some(savings),
    )
    .unwrap();
    let savings_entries = [BankEventEntry {
        event_key: key("REF-TRANSFER-IN"),
        source_fingerprint: "fp-transfer-in".into(),
        facts: facts(
            "REF-TRANSFER-IN",
            "1920",
            Side::Debit,
            "2026-01-15",
            "1000.00",
        ),
        booking: BankEventBooking::New {
            draft: incoming,
            not_booked_by: Vec::new(),
            not_booked_by_snapshots: Vec::new(),
            not_imported_bank_accounts: Vec::new(),
        },
    }];
    let report = ledger
        .seal_bank_batch(&batch(savings, &savings_entries, &meta("bank-transfer-in")))
        .unwrap();
    assert!(!report.written);
    assert_eq!(
        report.conflicts[0].code,
        BankEventConflictCode::BankEntryPossiblyBooked
    );
    assert_eq!(
        report.conflicts[0].voucher_id.as_deref(),
        Some(voucher.as_str())
    );
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn gate_off_refuses_snapshot_decisions_instead_of_ignoring_them() {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init(home.path()).unwrap();
    let statement = ledger.attach_artifact(b"<statement gate off/>").unwrap();
    let snapshot =
        VoucherSnapshot::new(VoucherId::legacy(1).unwrap(), 1, Hash::from_bytes([1; 32])).unwrap();
    let entries = [entry(
        "REF-GATE-OFF",
        "fp-gate-off",
        draft_at("2026-01-15", "20.00", statement),
        vec![snapshot],
    )];
    let change = meta("gate-off-snapshot");
    let err = ledger
        .preview_bank_batch(&batch(statement, &entries, &change))
        .unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CHANGE_REQUEST", "{err}");
}
