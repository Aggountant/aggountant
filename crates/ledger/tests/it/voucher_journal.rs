//! Editable-voucher journal (R4a): reversals, slots, reserved numbers,
//! document lineage, signed effects, verifier tampering and gate-off safety.

use aggountant_domain::PolicySet;
use aggountant_ledger::VoucherEntryBodyView;
use aggountant_ledger::{
    AttachEvidenceRequest, CreateVoucherRequest, EditVoucherRequest, EditableVouchersGate,
    JournalRange, Ledger, LockNumberForArtifactRequest, LockNumberRequest, MergeVoucherRequest,
    MonthlyReportOptions, RebookVoucherRequest, SplitVoucherRequest, UndoChangesetRequest,
    VoidVoucherRequest, VoucherChangeActor, VoucherChangeMeta,
};
use aggountant_model::{
    AccountId, Currency, Date, DocumentId, Hash, Money, PeriodId, Posting, Side, SlotId,
    VoucherDraft, VoucherId, VoucherSnapshot,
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

fn draft(amount: &str, date: &str) -> VoucherDraft {
    draft_desc("Synthetic office purchase", amount, date)
}

fn draft_desc(description: &str, amount: &str, date: &str) -> VoucherDraft {
    let d = Date::parse(date).unwrap();
    VoucherDraft::new(
        d,
        d,
        description.into(),
        vec![
            posting("7690", amount, Side::Debit),
            posting("1910", amount, Side::Credit),
        ],
        None,
    )
    .unwrap()
}

fn draft_doc_post(document: &str, posting_date: &str, amount: &str) -> VoucherDraft {
    let doc = Date::parse(document).unwrap();
    let post = Date::parse(posting_date).unwrap();
    VoucherDraft::new(
        doc,
        post,
        "Synthetic office purchase".into(),
        vec![
            posting("7690", amount, Side::Debit),
            posting("1910", amount, Side::Credit),
        ],
        None,
    )
    .unwrap()
}

fn draft_with_description(d: &VoucherDraft, description: &str) -> VoucherDraft {
    let mut value = serde_json::to_value(d).unwrap();
    value["description"] = serde_json::json!(description);
    serde_json::from_value(value).unwrap()
}

fn meta(request_id: &str, reason: &str) -> VoucherChangeMeta {
    VoucherChangeMeta {
        request_id: request_id.into(),
        actor: VoucherChangeActor {
            kind: "agent".into(),
            id: "fictional-agent".into(),
        },
        principal: "Esimerkki Oy".into(),
        reason: reason.into(),
    }
}

fn init_journal(home: &std::path::Path) -> Ledger {
    Ledger::init_with_gate(home, EditableVouchersGate::Enabled).unwrap()
}

fn create_with(ledger: &Ledger, request_id: &str, key: &str, d: VoucherDraft) -> VoucherId {
    let result = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta(request_id, "create synthetic voucher"),
            draft: d,
            natural_keys: vec![key.into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap();
    VoucherId::parse(&result.created[0].id).unwrap()
}

fn create(ledger: &Ledger, request_id: &str, key: &str, amount: &str) -> VoucherId {
    create_with(ledger, request_id, key, draft(amount, "2026-01-15"))
}

fn snapshot(ledger: &Ledger, id: &VoucherId) -> VoucherSnapshot {
    let view = ledger.journal_voucher(id).unwrap().unwrap();
    VoucherSnapshot::new(
        VoucherId::parse(&view.id).unwrap(),
        view.version,
        Hash::parse_hex(&view.content_hash).unwrap(),
    )
    .unwrap()
}

fn body_of(view: &aggountant_ledger::JournalVoucherView) -> &aggountant_model::VoucherBodyV2 {
    match &view.body {
        VoucherEntryBodyView::Ordinary(body) => body,
        VoucherEntryBodyView::Reversal(_) => panic!("expected ordinary entry"),
    }
}

fn reverse_id(ledger: &Ledger, id: &VoucherId) -> VoucherId {
    ledger
        .list_journal_history()
        .unwrap()
        .into_iter()
        .find(|v| {
            v.state == "reversal"
                && v.reversal_of
                    .as_ref()
                    .is_some_and(|r| r.target_id == id.as_str())
        })
        .map(|v| VoucherId::parse(&v.id).unwrap())
        .unwrap_or_else(|| panic!("no reversal for {id}"))
}

#[test]
fn lifecycle_reverses_retires_posts_fresh_and_document_lineage() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    assert_eq!(aggountant_ledger::EDITABLE_VOUCHERS_SCHEMA_VERSION, 11);
    let first = create(&ledger, "req-1", "synthetic:1", "100.00");
    let first_view = ledger.journal_voucher(&first).unwrap().unwrap();
    assert_eq!(first_view.state, "live");
    assert_eq!(first_view.version, 1);
    assert_eq!(first_view.number, Some(1));
    assert_eq!(first_view.number_status.as_deref(), Some("reserved"));
    assert_eq!(first_view.slot_id.as_deref(), Some(first.as_str()));
    assert_eq!(first_view.document_id.len(), 34);
    assert!(first_view.document_id.starts_with("d-"));
    let document = DocumentId::parse(&first_view.document_id).unwrap();
    assert_eq!(ledger.list_journal_live().unwrap().len(), 1);
    assert_eq!(ledger.verify_journal().unwrap().live_count, 1);

    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("req-2", "fix amount"),
            snapshot: snapshot(&ledger, &first),
            draft: draft("120.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    assert_eq!(edit.retired.len(), 1);
    assert_eq!(edit.reversals.len(), 1);
    assert_eq!(edit.created.len(), 1);
    let second = VoucherId::parse(&edit.created[0].id).unwrap();
    assert_ne!(second, first);
    assert_eq!(edit.created[0].number, Some(1));
    assert_eq!(edit.created[0].slot_id.as_deref(), Some(first.as_str()));
    assert_eq!(
        ledger.journal_voucher(&first).unwrap().unwrap().state,
        "void"
    );
    assert_eq!(ledger.journal_voucher(&first).unwrap().unwrap().version, 2);
    let reversal = reverse_id(&ledger, &first);
    let rv = ledger.journal_voucher(&reversal).unwrap().unwrap();
    assert_eq!(rv.state, "reversal");
    assert_eq!(rv.number, None);
    assert_eq!(rv.slot_id, None);
    assert_eq!(rv.reversal_of.as_ref().unwrap().target_id, first.as_str());
    assert_eq!(edit.created[0].document_id, first_view.document_id);

    // From an old entry: document, reason, and all current document entries.
    let old = ledger.journal_voucher(&first).unwrap().unwrap();
    assert_eq!(old.document_id, first_view.document_id);
    assert_eq!(old.retired_reason.as_deref(), Some("fix amount"));
    assert_eq!(old.document_live_entries, vec![second.to_string()]);
    let history = ledger.journal_history(&first).unwrap();
    assert!(history.iter().any(|e| e.reason == "fix amount"));
    let doc = ledger.journal_document(&document).unwrap().unwrap();
    assert_eq!(doc.live_entries.len(), 1);
    assert_eq!(doc.live_entries[0].id, second.to_string());
    assert_eq!(doc.all_entries.len(), 3); // first, reversal, second
    assert!(ledger.verify_journal().unwrap().ok);

    // Void and undo recreate a fresh entry, never reviving the old ID.
    let void = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("req-3", "cancel purchase"),
            snapshot: snapshot(&ledger, &second),
        })
        .unwrap();
    assert_eq!(void.created.len(), 0);
    assert_eq!(void.retired.len(), 1);
    assert_eq!(void.reversals.len(), 1);
    assert_eq!(void.number_changes[0].new_number, None);
    assert_eq!(ledger.list_journal_live().unwrap().len(), 0);
    let doc_empty = ledger.journal_document(&document).unwrap().unwrap();
    assert!(doc_empty.live_entries.is_empty());
    assert_eq!(doc_empty.all_entries.len(), 4);

    let undo = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("req-4", "undo cancellation"),
            target_changeset_seq: void.changeset_seq,
            target_changeset_hash: void.changeset_hash.clone(),
        })
        .unwrap();
    assert_eq!(undo.created.len(), 1);
    let restored = VoucherId::parse(&undo.created[0].id).unwrap();
    assert_ne!(restored, second);
    assert_eq!(undo.created[0].number, Some(1));
    assert_eq!(undo.created[0].state, "live");
    assert_eq!(undo.created[0].document_id, first_view.document_id);
    assert!(ledger.verify_journal().unwrap().ok);
    assert!(ledger.verify().unwrap().ok);

    // Reports read the live state only.
    let period = PeriodId::parse("2026-01").unwrap();
    let report = ledger
        .monthly_statements_report(&period, "Esimerkki Oy", MonthlyReportOptions::default())
        .unwrap();
    assert_eq!(report.sources.len(), 1);
    let export = ledger
        .export_journal(&JournalRange::FiscalYear(2026))
        .unwrap();
    assert_eq!(export.transactions.len(), 1);
}

#[test]
fn split_and_merge_conserve_net_and_nested_undo() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let v100 = create(&ledger, "r1", "k100", "100.00");
    let doc = ledger.journal_voucher(&v100).unwrap().unwrap().document_id;
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("r2", "edit to 100.00 confirmed"),
            snapshot: snapshot(&ledger, &v100),
            draft: draft_desc(
                "Synthetic office purchase confirmed",
                "100.00",
                "2026-01-15",
            ),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let current = VoucherId::parse(&edit.created[0].id).unwrap();
    // Split 100 -> 60 + 40, keeping the old slot on the 60 part.
    let split = ledger
        .split_voucher(&SplitVoucherRequest {
            change: meta("r3", "split into two parts"),
            snapshot: snapshot(&ledger, &current),
            drafts: vec![
                draft_desc("part 60", "60.00", "2026-01-15"),
                draft_desc("part 40", "40.00", "2026-01-15"),
            ],
            continuing_index: 0,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    assert_eq!(split.created.len(), 2);
    let _part60 = VoucherId::parse(&split.created[0].id).unwrap();
    let part40 = VoucherId::parse(&split.created[1].id).unwrap();
    assert_eq!(split.created[0].number, Some(1));
    assert_eq!(split.created[0].slot_id.as_deref(), Some(v100.as_str()));
    assert_eq!(split.created[1].number, Some(2));
    assert_eq!(split.created[1].slot_id.as_deref(), Some(part40.as_str()));
    assert!(ledger.verify_journal().unwrap().ok);

    // Nested undo: undo the split, then undo the edit that made `current`.
    let undo_split = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("r4", "undo split"),
            target_changeset_seq: split.changeset_seq,
            target_changeset_hash: split.changeset_hash.clone(),
        })
        .unwrap();
    assert_eq!(undo_split.created.len(), 1);
    let recreated = VoucherId::parse(&undo_split.created[0].id).unwrap();
    assert_eq!(undo_split.created[0].number, Some(1));
    // The split's new slot was retired and its number 2 released.
    let series = ledger.journal_number_series().unwrap();
    assert!(series
        .iter()
        .any(|e| e.number == 2 && e.holder_slot_id.is_none()));
    assert!(ledger.verify_journal().unwrap().ok);

    // Undoing the edit restores the original 100 entry in the slot; undo of
    // the undo changeset is refused, and a double undo of the split too.
    let err = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("r4b", "undo undo"),
            target_changeset_seq: undo_split.changeset_seq,
            target_changeset_hash: undo_split.changeset_hash.clone(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");
    let err = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("r4c", "double undo"),
            target_changeset_seq: split.changeset_seq,
            target_changeset_hash: split.changeset_hash.clone(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");

    let undo_edit = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("r5", "undo edit"),
            target_changeset_seq: edit.changeset_seq,
            target_changeset_hash: edit.changeset_hash.clone(),
        })
        .unwrap();
    assert_eq!(undo_edit.created.len(), 1);
    assert_eq!(undo_edit.created[0].number, Some(1));
    assert_eq!(undo_edit.created[0].document_id, doc);
    let _ = recreated;
    assert!(ledger.verify_journal().unwrap().ok);

    // Now build 60 + 40 again and merge them back into 100.
    let base = VoucherId::parse(&undo_edit.created[0].id).unwrap();
    let split2 = ledger
        .split_voucher(&SplitVoucherRequest {
            change: meta("r6", "split again"),
            snapshot: snapshot(&ledger, &base),
            drafts: vec![
                draft_desc("part 60", "60.00", "2026-01-15"),
                draft_desc("part 40", "40.00", "2026-01-15"),
            ],
            continuing_index: 0,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let p60 = VoucherId::parse(&split2.created[0].id).unwrap();
    let p40 = VoucherId::parse(&split2.created[1].id).unwrap();
    assert_eq!(split2.created[1].number, Some(2));
    let merge = ledger
        .merge_vouchers(&MergeVoucherRequest {
            change: meta("r7", "merge parts back"),
            snapshots: vec![snapshot(&ledger, &p60), snapshot(&ledger, &p40)],
            survivor_entry_id: p60.clone(),
            draft: draft_desc("merged 100", "100.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    assert_eq!(merge.created.len(), 1);
    assert_eq!(merge.created[0].number, Some(1));
    assert_eq!(merge.created[0].document_id, doc);
    assert_eq!(
        merge
            .number_changes
            .iter()
            .filter(|c| c.new_number.is_none())
            .count(),
        1
    );
    assert!(ledger.verify_journal().unwrap().ok);

    // Merge refuses non-conserving output.
    let base2 = VoucherId::parse(&merge.created[0].id).unwrap();
    let split3 = ledger
        .split_voucher(&SplitVoucherRequest {
            change: meta("r8", "split for bad merge"),
            snapshot: snapshot(&ledger, &base2),
            drafts: vec![
                draft_desc("a", "50.00", "2026-01-15"),
                draft_desc("b", "50.00", "2026-01-15"),
            ],
            continuing_index: 0,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let a = VoucherId::parse(&split3.created[0].id).unwrap();
    let b = VoucherId::parse(&split3.created[1].id).unwrap();
    let err = ledger
        .merge_vouchers(&MergeVoucherRequest {
            change: meta("r9", "bad merge amount"),
            snapshots: vec![snapshot(&ledger, &a), snapshot(&ledger, &b)],
            survivor_entry_id: a,
            draft: draft_desc("wrong", "99.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn numbers_survive_edits_date_moves_and_any_closing_order() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "10.00");
    let b = create(&ledger, "r2", "b", "20.00");
    let c = create(&ledger, "r3", "c", "30.00");
    let _ = c;
    // Edit a and move its posting date to another period: number stays 1.
    let edit_a = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("r4", "move a to February"),
            snapshot: snapshot(&ledger, &a),
            draft: draft("11.00", "2026-02-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let a2 = VoucherId::parse(&edit_a.created[0].id).unwrap();
    assert_eq!(edit_a.created[0].number, Some(1));
    // Void b; c keeps 3, a keeps 1, and number 2 is released.
    let void_b = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("r5", "void b"),
            snapshot: snapshot(&ledger, &b),
        })
        .unwrap();
    assert_eq!(void_b.number_changes[0].old_number, Some(2));
    assert_eq!(ledger.journal_voucher(&c).unwrap().unwrap().number, Some(3));
    assert_eq!(
        ledger.journal_voucher(&a2).unwrap().unwrap().number,
        Some(1)
    );
    // A new posting takes the smallest free number 2, not 4.
    let d = create(&ledger, "r6", "d", "40.00");
    assert_eq!(ledger.journal_voucher(&d).unwrap().unwrap().number, Some(2));
    // No two live slots share a number, and the series is complete.
    let live = ledger.list_journal_live().unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for v in &live {
        assert!(
            seen.insert(v.number.unwrap()),
            "number shared by live entries"
        );
    }

    // Close February first, then January: numbers never move.
    let feb = PeriodId::parse("2026-02").unwrap();
    let jan = PeriodId::parse("2026-01").unwrap();
    let feb_auth = ledger.begin_close(&feb, "feb-run", "closer").unwrap();
    let feb_approval = ledger.period_close_approval(&feb).unwrap();
    let feb_close = ledger
        .seal_period_with_approval(
            &feb,
            &feb_auth,
            &feb_approval,
            &meta("close-feb", "close feb"),
        )
        .unwrap();
    assert_eq!(feb_close.locks.len(), 1);
    assert_eq!(feb_close.locks[0].number, 1);
    assert_eq!(feb_close.locks[0].entry_id, a2.as_str());
    let jan_auth = ledger.begin_close(&jan, "jan-run", "closer").unwrap();
    let jan_approval = ledger.period_close_approval(&jan).unwrap();
    let jan_close = ledger
        .seal_period_with_approval(
            &jan,
            &jan_auth,
            &jan_approval,
            &meta("close-jan", "close jan"),
        )
        .unwrap();
    let mut lock_numbers: Vec<u64> = jan_close.locks.iter().map(|l| l.number).collect();
    lock_numbers.sort();
    assert_eq!(lock_numbers, vec![2, 3]);
    assert!(jan_close
        .locks
        .iter()
        .any(|l| l.slot_id == d.to_string() && l.number == 2));
    assert_eq!(
        ledger
            .journal_voucher(&d)
            .unwrap()
            .unwrap()
            .number_status
            .as_deref(),
        Some("locked")
    );
    // Reopen keeps locks; reclose writes an empty newly locked subset.
    ledger
        .reopen_period(
            &feb,
            &feb_auth,
            aggountant_ledger::PeriodState::Open,
            "closer",
        )
        .unwrap();
    assert_eq!(
        ledger
            .journal_voucher(&a2)
            .unwrap()
            .unwrap()
            .number_status
            .as_deref(),
        Some("locked")
    );
    let rec = ledger.begin_close(&feb, "feb-run-2", "closer").unwrap();
    let approval2 = ledger.period_close_approval(&feb).unwrap();
    let closed2 = ledger
        .seal_period_with_approval(&feb, &rec, &approval2, &meta("close-feb-2", "reclose feb"))
        .unwrap();
    assert!(closed2.locks.is_empty());
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn released_number_reuse_conflict_and_locked_retired_input() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let _ = create(&ledger, "r1", "a", "10.00");
    let b = create(&ledger, "r2", "b", "20.00");
    // Void b (number 2 released), then post c which takes 2.
    let void_b = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("r3", "void b"),
            snapshot: snapshot(&ledger, &b),
        })
        .unwrap();
    let c = create(&ledger, "r4", "c", "30.00");
    assert_eq!(ledger.journal_voucher(&c).unwrap().unwrap().number, Some(2));
    // Undo b's void: slot returns, former number 2 is occupied, so it gets 3
    // and reports old 2 -> new 3 with the conflict reason.
    let undo = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("r5", "undo void b"),
            target_changeset_seq: void_b.changeset_seq,
            target_changeset_hash: void_b.changeset_hash.clone(),
        })
        .unwrap();
    assert_eq!(undo.created.len(), 1);
    assert_eq!(undo.created[0].number, Some(3));
    let change = &undo.number_changes[0];
    assert_eq!(change.old_number, Some(2));
    assert_eq!(change.new_number, Some(3));
    assert!(change.reason.contains("conflict"), "{:?}", change);
    assert!(ledger.verify_journal().unwrap().ok);

    // Lock a slot by citation, void it: its number stays held.
    let locked_entry = create(&ledger, "r6", "locked", "40.00");
    let locked_view = ledger.journal_voucher(&locked_entry).unwrap().unwrap();
    let slot = SlotId::parse(locked_view.slot_id.as_deref().unwrap()).unwrap();
    let tenure = locked_view.tenure.clone().unwrap();
    let number = locked_view.number.unwrap();
    let artifact = Hash::parse_hex(&"ab".repeat(32)).unwrap();
    ledger
        .lock_number_for_artifact(&LockNumberForArtifactRequest {
            change: meta("r7", "export artifact"),
            slot_id: slot.clone(),
            snapshot: snapshot(&ledger, &locked_entry),
            expected_number: number,
            expected_tenure: tenure.clone(),
            artifact_digest: artifact,
            reference_id: "export:2026-01:1".into(),
            pending_delivery: "staged journal pdf".into(),
        })
        .unwrap();
    // Already locked citation adds evidence only, without moving the number.
    ledger
        .lock_number_for_artifact(&LockNumberForArtifactRequest {
            change: meta("r8", "second export artifact"),
            slot_id: slot.clone(),
            snapshot: snapshot(&ledger, &locked_entry),
            expected_number: number,
            expected_tenure: tenure.clone(),
            artifact_digest: artifact,
            reference_id: "export:2026-01:2".into(),
            pending_delivery: "second staged journal pdf".into(),
        })
        .unwrap();
    ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("r9", "void locked"),
            snapshot: snapshot(&ledger, &locked_entry),
        })
        .unwrap();
    let series = ledger.journal_number_series().unwrap();
    let held = series.iter().find(|e| e.number == number).unwrap();
    assert_eq!(held.holder_slot_id.as_deref(), Some(slot.as_str()));
    assert!(held.locked);
    assert!(held.current_entry_id.is_none());
    let history = ledger.journal_slot_number_history(&slot).unwrap();
    assert!(history.iter().any(|e| e.kind == "number.citation"));
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn manual_lock_late_lock_vs_reuse_and_citation_during_close_approval() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "10.00");
    let av = ledger.journal_voucher(&a).unwrap().unwrap();
    let slot_a = SlotId::parse(av.slot_id.as_deref().unwrap()).unwrap();
    let tenure_a = av.tenure.clone().unwrap();
    let number_a = av.number.unwrap();

    // Manual lock of the continuing live tenure.
    ledger
        .lock_number(&LockNumberRequest {
            change: meta("r2", "written on paper"),
            slot_id: slot_a.clone(),
            snapshot: snapshot(&ledger, &a),
            expected_number: number_a,
            expected_tenure: tenure_a.clone(),
            reference: "paper-book-2026".into(),
        })
        .unwrap();
    assert_eq!(
        ledger
            .journal_voucher(&a)
            .unwrap()
            .unwrap()
            .number_status
            .as_deref(),
        Some("locked")
    );

    // A released latest tenure can be late-locked while free.
    let b = create(&ledger, "r3", "b", "20.00");
    let bv = ledger.journal_voucher(&b).unwrap().unwrap();
    let slot_b = SlotId::parse(bv.slot_id.as_deref().unwrap()).unwrap();
    let tenure_b = bv.tenure.clone().unwrap();
    let number_b = bv.number.unwrap();
    ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("r4", "void b"),
            snapshot: snapshot(&ledger, &b),
        })
        .unwrap();
    ledger
        .lock_number(&LockNumberRequest {
            change: meta("r5", "late report for b"),
            slot_id: slot_b.clone(),
            snapshot: snapshot(&ledger, &b),
            expected_number: number_b,
            expected_tenure: tenure_b.clone(),
            reference: "late-report:2".into(),
        })
        .unwrap();
    let series = ledger.journal_number_series().unwrap();
    assert_eq!(
        series
            .iter()
            .find(|e| e.number == number_b)
            .unwrap()
            .holder_slot_id
            .as_deref(),
        Some(slot_b.as_str())
    );

    // If the released number was reused, a late lock refuses and shows no
    // fabricated owner: it cannot steal another slot's number.
    let c = create(&ledger, "r6", "c", "30.00");
    let cv = ledger.journal_voucher(&c).unwrap().unwrap();
    let slot_c = SlotId::parse(cv.slot_id.as_deref().unwrap()).unwrap();
    let tenure_c = cv.tenure.clone().unwrap();
    let number_c = cv.number.unwrap();
    let create_c = ledger
        .journal_history(&c)
        .unwrap()
        .into_iter()
        .find(|e| e.kind == "voucher.create")
        .unwrap();
    let undo_c = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("r7b", "undo c creation"),
            target_changeset_seq: create_c.changeset_seq,
            target_changeset_hash: create_c.changeset_hash.clone(),
        })
        .unwrap();
    assert_eq!(undo_c.created.len(), 0);
    let d = create(&ledger, "r8", "d", "40.00");
    assert_eq!(
        ledger.journal_voucher(&d).unwrap().unwrap().number,
        Some(number_c)
    );
    // Late lock of c's released number now refuses: the number belongs to d.
    let err = ledger
        .lock_number(&LockNumberRequest {
            change: meta("r9", "late lock reused number"),
            slot_id: slot_c,
            snapshot: snapshot(&ledger, &c),
            expected_number: number_c,
            expected_tenure: tenure_c,
            reference: "late-reused".into(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "NUMBER_ASSIGNMENT_CONFLICT");

    // Citation lock during a close approval does not change the approval; the
    // close skips the already locked member and locks the rest.
    let e = create(&ledger, "r10", "e", "50.00");
    let ev = ledger.journal_voucher(&e).unwrap().unwrap();
    let slot_e = SlotId::parse(ev.slot_id.as_deref().unwrap()).unwrap();
    let jan = PeriodId::parse("2026-01").unwrap();
    let auth = ledger.begin_close(&jan, "run-jan", "closer").unwrap();
    let approval = ledger.period_close_approval(&jan).unwrap();
    ledger
        .lock_number_for_artifact(&LockNumberForArtifactRequest {
            change: meta("r11", "artifact during approval"),
            slot_id: slot_e.clone(),
            snapshot: snapshot(&ledger, &e),
            expected_number: ev.number.unwrap(),
            expected_tenure: ev.tenure.clone().unwrap(),
            artifact_digest: Hash::parse_hex(&"cd".repeat(32)).unwrap(),
            reference_id: "artifact-during-approval".into(),
            pending_delivery: "staged".into(),
        })
        .unwrap();
    let closed = ledger
        .seal_period_with_approval(&jan, &auth, &approval, &meta("r12", "close with citation"))
        .unwrap();
    assert!(!closed.locks.iter().any(|l| l.slot_id == slot_e.as_str()));
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn reversal_cancels_every_account_and_vat_field_for_all_shapes() {
    use aggountant_domain::{
        vat_expand_with_role_table, VatAccountRoleTable, VatExpandInput, VatTreatment,
    };
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let treatments = [
        (
            "tagged-sales",
            None,
            "sales-domestic-standard",
            Side::Credit,
        ),
        (
            "tagged-purchase",
            None,
            "purchase-domestic-standard",
            Side::Debit,
        ),
        (
            "tagged-partial",
            None,
            "purchase-domestic-standard-deduct50",
            Side::Debit,
        ),
        ("tagged-zero", None, "sales-zero-rated", Side::Credit),
        (
            "tagged-margin",
            None,
            "sales-margin-used-goods",
            Side::Credit,
        ),
        (
            "tagged-credit",
            None,
            "sales-domestic-standard",
            Side::Debit,
        ),
        ("expand-novat", Some(VatTreatment::NoVat), "", Side::Debit),
        (
            "expand-domestic",
            Some(VatTreatment::DomesticInput {
                rate_class: "domestic-standard".into(),
            }),
            "",
            Side::Debit,
        ),
        (
            "expand-rc-eu",
            Some(VatTreatment::ReverseCharge {
                rate_class: "zero-rated".into(),
                scope: aggountant_domain::ReverseChargeScope::EuGoods,
            }),
            "",
            Side::Debit,
        ),
        (
            "expand-rc-non-eu",
            Some(VatTreatment::ReverseCharge {
                rate_class: "domestic-standard".into(),
                scope: aggountant_domain::ReverseChargeScope::NonEuServices,
            }),
            "",
            Side::Debit,
        ),
    ];
    for (name, treatment, code, side) in treatments {
        let d = Date::parse("2026-02-15").unwrap();
        let draft = if let Some(treatment) = treatment {
            let input = VatExpandInput {
                amount: Money::parse("125.50", eur()).unwrap(),
                net_account: AccountId::new("7690").unwrap(),
                contra_account: AccountId::new("1910").unwrap(),
                treatment,
                document_date: d,
                posting_date: d,
                description: format!("shape {name}"),
                attachment_ref: None,
                source_vat: None,
            };
            let roles = VatAccountRoleTable::bundled();
            let chart = roles
                .snapshots()
                .iter()
                .find(|c| c.is_active())
                .unwrap()
                .chart_version()
                .to_string();
            vat_expand_with_role_table(&input, &chart, roles).unwrap()
        } else {
            let tagged = Posting {
                account: AccountId::new("7690").unwrap(),
                amount: Money::parse("125.50", eur()).unwrap(),
                side,
                vat_code: Some(aggountant_model::VatCode::new(code).unwrap()),
            };
            let counter_posting = Posting {
                account: AccountId::new("1910").unwrap(),
                amount: Money::parse("125.50", eur()).unwrap(),
                side: match side {
                    Side::Debit => Side::Credit,
                    Side::Credit => Side::Debit,
                },
                vat_code: None,
            };
            VoucherDraft::new(
                d,
                d,
                format!("shape {name}"),
                vec![tagged, counter_posting],
                None,
            )
            .unwrap()
        };
        let v = create_with(
            &ledger,
            &format!("req-c-{name}"),
            &format!("shape-{name}"),
            draft,
        );
        let ordinary = aggountant_domain::derive_signed_effects(
            &[aggountant_domain::SignedEntryInput::Ordinary {
                id: &v,
                fields: body_of(&ledger.journal_voucher(&v).unwrap().unwrap()).fields(),
            }],
            VatAccountRoleTable::bundled(),
        )
        .unwrap();
        // Edit to the same shape creates a reversal; check the reversal is the
        // exact negation of the retired ordinary effect.
        let edit = ledger
            .edit_voucher(&EditVoucherRequest {
                change: meta(&format!("req-e-{name}"), "replacement"),
                snapshot: snapshot(&ledger, &v),
                draft: draft_with_description(
                    &body_of(&ledger.journal_voucher(&v).unwrap().unwrap()).draft(),
                    "replacement shape",
                ),
                policy_set: PolicySet::default(),
            })
            .unwrap();
        let reversal = VoucherId::parse(&edit.reversals[0].id).unwrap();
        let rv = ledger.journal_voucher(&reversal).unwrap().unwrap();
        let signed = ledger.journal_signed_effects().unwrap();
        let target_rows = signed
            .postings
            .iter()
            .filter(|p| p.entry_id == v)
            .collect::<Vec<_>>();
        let reversal_rows = signed
            .postings
            .iter()
            .filter(|p| p.entry_id == reversal)
            .collect::<Vec<_>>();
        assert_eq!(target_rows.len(), reversal_rows.len(), "{name}");
        for (t, r) in target_rows.iter().zip(reversal_rows.iter()) {
            assert_eq!(t.account, r.account, "{name}");
            assert_eq!(t.amount, r.amount, "{name}");
            assert_eq!(t.currency, r.currency, "{name}");
            assert_eq!(t.posting_date, r.posting_date, "{name}");
            assert_eq!(t.vat_code, r.vat_code, "{name}");
            assert_eq!(r.signed_amount, -t.signed_amount, "{name}");
        }
        let target_vat = signed
            .vat
            .iter()
            .find(|effect| effect.entry_id == v)
            .unwrap();
        let reversal_vat = signed
            .vat
            .iter()
            .find(|effect| effect.entry_id == reversal)
            .unwrap();
        assert_eq!(target_vat.period, reversal_vat.period, "{name}");
        assert_eq!(
            reversal_vat.sales_vat.amount(),
            -target_vat.sales_vat.amount(),
            "{name}"
        );
        assert_eq!(
            reversal_vat.purchase_vat.amount(),
            -target_vat.purchase_vat.amount(),
            "{name}"
        );
        let target_fields: Vec<_> = target_vat
            .fields
            .iter()
            .map(|f| (f.field, f.amount.amount()))
            .collect();
        let reversal_fields: Vec<_> = reversal_vat
            .fields
            .iter()
            .map(|f| (f.field, -f.amount.amount()))
            .collect();
        assert_eq!(target_fields, reversal_fields, "{name} field keys/values");
        // Reversal of the ordinary cancels to zero in every dimension.
        let mut net: std::collections::BTreeMap<(String, String), rust_decimal::Decimal> =
            std::collections::BTreeMap::new();
        for row in &signed.postings {
            if row.entry_id == v || row.entry_id == reversal {
                *net.entry((
                    row.account.as_str().to_string(),
                    row.currency.as_str().to_string(),
                ))
                .or_default() += row.signed_amount;
            }
        }
        assert!(
            net.values().all(|v| v.is_zero()),
            "{name} net not zero: {net:?}"
        );
        let _ = ordinary;
        assert!(ledger.verify_journal().unwrap().ok, "{name}");
        let _ = rv;
    }
}

#[test]
fn signed_rows_sum_to_live_totals_and_live_sources_from_live_only() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "100.00");
    let b = create(&ledger, "r2", "b", "30.00");
    ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("r3", "edit a"),
            snapshot: snapshot(&ledger, &a),
            draft: draft("120.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let all = ledger.journal_signed_effects().unwrap();
    let live = ledger.journal_live_signed_effects().unwrap();
    let sum_all: rust_decimal::Decimal = all.postings.iter().map(|p| p.signed_amount).sum();
    let sum_live: rust_decimal::Decimal = live.postings.iter().map(|p| p.signed_amount).sum();
    assert!(sum_all.is_zero() && sum_live.is_zero());
    let mut net: std::collections::BTreeMap<(String, String, String), rust_decimal::Decimal> =
        std::collections::BTreeMap::new();
    for row in &all.postings {
        *net.entry((
            row.account.as_str().to_string(),
            row.currency.as_str().to_string(),
            row.posting_date.to_string(),
        ))
        .or_default() += row.signed_amount;
    }
    let mut live_net: std::collections::BTreeMap<(String, String, String), rust_decimal::Decimal> =
        std::collections::BTreeMap::new();
    for row in &live.postings {
        *live_net
            .entry((
                row.account.as_str().to_string(),
                row.currency.as_str().to_string(),
                row.posting_date.to_string(),
            ))
            .or_default() += row.signed_amount;
    }
    assert_eq!(net, live_net);
    // Account 7690 has +120 debit and 1910 -120 credit live.
    let debit: rust_decimal::Decimal = net
        .iter()
        .filter(|((account, _, _), _)| account == "7690")
        .map(|(_, v)| *v)
        .sum();
    assert_eq!(debit, rust_decimal::Decimal::new(15000, 2));
    // VAT source lists only name live entries; voided a is absent.
    let live_ids: std::collections::BTreeSet<String> = ledger
        .list_journal_live()
        .unwrap()
        .into_iter()
        .map(|v| v.id)
        .collect();
    for effect in &live.vat {
        assert!(live_ids.contains(effect.entry_id.as_str()));
    }
    assert!(all.vat.iter().any(|e| e.target_entry_id.is_some()));
    let _ = b;
}

#[test]
fn verifier_rejects_tampered_reversal_numbers_and_lineage() {
    fn copy_home(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            let src = entry.path();
            let dst = to.join(&name);
            if src.is_dir() {
                copy_home(&src, &dst);
            } else {
                std::fs::copy(&src, &dst).unwrap();
            }
        }
    }
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "10.00");
    let b = create(&ledger, "r2", "b", "20.00");
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("r3", "edit a"),
            snapshot: snapshot(&ledger, &a),
            draft: draft("15.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let _ = edit;
    // Swap the two numbers in the projection: dense but wrong.
    let tampered = tempfile::tempdir().unwrap();
    copy_home(home.path(), tampered.path());
    let conn = Connection::open(tampered.path().join("fiscal.sqlite")).unwrap();
    conn.execute_batch(
        "DROP TRIGGER voucher_slot_immutable;
         UPDATE voucher_slot SET number = 999 WHERE number = 1;
         UPDATE voucher_slot SET number = 1 WHERE number = 2;
         UPDATE voucher_slot SET number = 2 WHERE number = 999;",
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(tampered.path(), EditableVouchersGate::Enabled).unwrap();
    let err = opened.verify_journal().unwrap_err();
    assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN");

    // Unlocking a locked number is refused.
    let tampered2 = tempfile::tempdir().unwrap();
    copy_home(home.path(), tampered2.path());
    let ledger2 = Ledger::open_with_gate(tampered2.path(), EditableVouchersGate::Enabled).unwrap();
    let view = ledger2.journal_voucher(&b).unwrap().unwrap();
    ledger2
        .lock_number(&LockNumberRequest {
            change: meta("r4", "lock b"),
            slot_id: SlotId::parse(view.slot_id.as_deref().unwrap()).unwrap(),
            snapshot: snapshot(&ledger2, &b),
            expected_number: view.number.unwrap(),
            expected_tenure: view.tenure.clone().unwrap(),
            reference: "manual".into(),
        })
        .unwrap();
    let conn = Connection::open(tampered2.path().join("fiscal.sqlite")).unwrap();
    conn.execute_batch("DROP TRIGGER voucher_slot_immutable; UPDATE voucher_slot SET locked = 0, lock_kind = NULL, lock_ref = NULL, lock_cs = NULL, lock_idx = NULL WHERE slot_id = (SELECT slot_id FROM voucher_slot WHERE number = 2);").unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(tampered2.path(), EditableVouchersGate::Enabled).unwrap();
    let err = opened.verify_journal().unwrap_err();
    assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN");

    // Tampering reversal_of target lineage is refused.
    let tampered3 = tempfile::tempdir().unwrap();
    copy_home(home.path(), tampered3.path());
    let conn = Connection::open(tampered3.path().join("fiscal.sqlite")).unwrap();
    conn.execute_batch(
        "DROP TRIGGER reversal_of_no_update;
         UPDATE reversal_of SET target_id = (SELECT id FROM voucher_registry WHERE state = 'reversal' LIMIT 1);",
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(tampered3.path(), EditableVouchersGate::Enabled).unwrap();
    let err = opened.verify_journal().unwrap_err();
    assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN");

    // Missing/extra operation is refused through the changeset hash.
    let tampered4 = tempfile::tempdir().unwrap();
    copy_home(home.path(), tampered4.path());
    let conn = Connection::open(tampered4.path().join("fiscal.sqlite")).unwrap();
    conn.execute_batch(
        "DROP TRIGGER changeset_op_no_delete;
         DELETE FROM changeset_op WHERE kind = 'voucher.reverse';",
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(tampered4.path(), EditableVouchersGate::Enabled).unwrap();
    let err = opened.verify_journal().unwrap_err();
    assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN");
}

#[test]
fn correction_targets_are_exact_permanent_and_protected() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let target = create(&ledger, "r1", "target", "100.00");
    let stale = snapshot(&ledger, &target);
    ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("r2", "edit target"),
            snapshot: snapshot(&ledger, &target),
            draft: draft("110.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let current_id = ledger.list_journal_live().unwrap()[0].id.clone();
    let err = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta("r3", "stale correction"),
            draft: draft("10.00", "2026-01-16").with_corrects(stale).unwrap(),
            natural_keys: vec!["correction".into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "STALE_CORRECTION_TARGET");
    let target_live = VoucherId::parse(&current_id).unwrap();
    let correction = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta("r4", "valid correction"),
            draft: draft("5.00", "2026-01-16")
                .with_corrects(snapshot(&ledger, &target_live))
                .unwrap(),
            natural_keys: vec!["correction-ok".into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap();
    let correction_id = VoucherId::parse(&correction.created[0].id).unwrap();
    // Target cannot retire while the live correction names it.
    let err = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("r5", "void target"),
            snapshot: snapshot(&ledger, &target_live),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "CORRECTION_TARGET_PROTECTED");
    // A correction is permanent: generic void/edit/undo cannot retire it.
    let err = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("r6", "void correction"),
            snapshot: snapshot(&ledger, &correction_id),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "CORRECTION_TARGET_PROTECTED");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn exact_retry_natural_key_replay_and_refusals() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let req = CreateVoucherRequest {
        change: meta("req-1", "create"),
        draft: draft("100.00", "2026-01-15"),
        natural_keys: vec!["synthetic:1".into()],
        producer: "voucher".into(),
        policy_set: PolicySet::default(),
        source_fingerprint: None,
    };
    let first = ledger.create_voucher(&req).unwrap();
    assert!(!first.replayed);
    let retry = ledger.create_voucher(&req).unwrap();
    assert!(retry.replayed);
    assert_eq!(retry.changeset_seq, first.changeset_seq);
    assert_eq!(retry.created[0].id, first.created[0].id);
    assert_eq!(retry.created[0].number, Some(1));
    // Same request id with another intent refuses and adds only a rejection.
    let mut changed = req.clone();
    changed.change.reason = "different reason".into();
    let rejections_before = ledger.rejection_count().unwrap();
    let err = ledger.create_voucher(&changed).unwrap_err();
    assert_eq!(err.error_code(), "IDEMPOTENCY_KEY_REUSE");
    assert_eq!(ledger.rejection_count().unwrap(), rejections_before + 1);
    // Same natural key with another request id refuses.
    let mut key_reuse = req.clone();
    key_reuse.change.request_id = "req-other".into();
    key_reuse.draft = draft("200.00", "2026-01-15");
    let err = ledger.create_voucher(&key_reuse).unwrap_err();
    assert_eq!(err.error_code(), "IDEMPOTENCY_KEY_REUSE");
    // After an edit and void, the original request-id retry replays its
    // recorded historical snapshot; a fresh request id on the same key reports
    // the original entry's current state and current document members.
    let id = VoucherId::parse(&first.created[0].id).unwrap();
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("req-2", "edit"),
            snapshot: snapshot(&ledger, &id),
            draft: draft("120.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let new_id = VoucherId::parse(&edit.created[0].id).unwrap();
    ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("req-3", "void new"),
            snapshot: snapshot(&ledger, &new_id),
        })
        .unwrap();
    let exact_retry = ledger.create_voucher(&req).unwrap();
    assert!(exact_retry.replayed);
    assert_eq!(exact_retry.created[0].state, "live");
    let mut natural_retry = req.clone();
    natural_retry.change.request_id = "req-natural".into();
    let replay = ledger.create_voucher(&natural_retry).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.created[0].id, first.created[0].id);
    assert_eq!(replay.created[0].state, "void");
    assert!(replay.created[0].document_live_entries.is_empty());
    // Stale snapshot edit refuses.
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("req-stale", "stale edit"),
            snapshot: snapshot(&ledger, &id),
            draft: draft("130.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn evidence_attachment_and_copy_on_replacement() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "10.00");
    let view = ledger.journal_voucher(&a).unwrap().unwrap();
    let doc = DocumentId::parse(&view.document_id).unwrap();
    let evidence = Hash::parse_hex(&"11".repeat(32)).unwrap();
    let attached = ledger
        .attach_evidence(&AttachEvidenceRequest {
            change: meta("r2", "later supporting evidence"),
            document_id: doc.clone(),
            entry: snapshot(&ledger, &a),
            evidence_hash: evidence,
            reference: "supplement-1".into(),
        })
        .unwrap();
    assert_eq!(attached.entries.len(), 0);
    let doc_view = ledger.journal_document(&doc).unwrap().unwrap();
    assert_eq!(doc_view.evidence.len(), 1);
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("r3", "replace with evidence copy"),
            snapshot: snapshot(&ledger, &a),
            draft: draft("12.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let new_id = VoucherId::parse(&edit.created[0].id).unwrap();
    let new_ev = ledger
        .journal_document(&doc)
        .unwrap()
        .unwrap()
        .evidence
        .into_iter()
        .filter(|e| e.entry_id == new_id.as_str())
        .count();
    assert_eq!(new_ev, 1);
    // Duplicate attachment is refused.
    let err = ledger
        .attach_evidence(&AttachEvidenceRequest {
            change: meta("r4", "duplicate evidence"),
            document_id: doc,
            entry: snapshot(&ledger, &a),
            evidence_hash: evidence,
            reference: "supplement-1".into(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn rebook_after_effective_void_and_stale_undo_prevented() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "40.00");
    let void = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("r2", "mistaken void"),
            snapshot: snapshot(&ledger, &a),
        })
        .unwrap();
    // Rebook with a different amount or wrong siblings is refused.
    let err = ledger
        .rebook_voucher(&RebookVoucherRequest {
            change: meta("r3", "bad rebook"),
            retired: snapshot(&ledger, &a),
            siblings: vec![],
            draft: draft("41.00", "2026-01-16"),
            missing_amount: Money::parse("40.00", eur()).unwrap(),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");
    let rebook = ledger
        .rebook_voucher(&RebookVoucherRequest {
            change: meta("r4", "rebook missing part"),
            retired: snapshot(&ledger, &a),
            siblings: vec![],
            draft: draft_doc_post("2026-01-15", "2026-01-16", "40.00"),
            missing_amount: Money::parse("40.00", eur()).unwrap(),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    assert_eq!(rebook.created.len(), 1);
    let new_id = VoucherId::parse(&rebook.created[0].id).unwrap();
    assert_ne!(new_id, a);
    assert_eq!(
        ledger
            .journal_voucher(&new_id)
            .unwrap()
            .unwrap()
            .document_id,
        ledger.journal_voucher(&a).unwrap().unwrap().document_id
    );
    // The void cannot be undone after rebooking (stale undo prevented).
    let err = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("r5", "stale undo"),
            target_changeset_seq: void.changeset_seq,
            target_changeset_hash: void.changeset_hash.clone(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");
    // A second rebook of the same void is refused too.
    let err = ledger
        .rebook_voucher(&RebookVoucherRequest {
            change: meta("r6", "second rebook"),
            retired: snapshot(&ledger, &a),
            siblings: vec![snapshot(&ledger, &new_id)],
            draft: draft_doc_post("2026-01-15", "2026-01-16", "40.00"),
            missing_amount: Money::parse("40.00", eur()).unwrap(),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn gate_off_keeps_v9_and_gate_on_refuses_v9_without_converting() {
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = Ledger::init(home.path()).unwrap();
        assert!(!ledger.journal_enabled());
    }
    let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    let version: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, aggountant_ledger::FISCAL_STORE_SCHEMA_VERSION);
    drop(conn);
    let err = match Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled) {
        Err(error) => error,
        Ok(_) => panic!("gate-on open must refuse a v9 home"),
    };
    assert_eq!(err.error_code(), "STORE_MIGRATION_REQUIRED");
    let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    let version: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 9);
}

#[test]
fn randomized_source_document_sequence_checks_net_reservations_locks_and_lineage() {
    #[derive(Clone)]
    struct ModelEntry {
        slot_id: String,
        document_id: String,
        cents: i64,
        date: String,
        number: u64,
        locked: bool,
        live: bool,
    }
    #[derive(Clone)]
    #[allow(dead_code)]
    struct PriorInput {
        cents: i64,
        date: String,
        slot_id: String,
        document_id: String,
        preferred_number: Option<u64>,
        locked: bool,
    }
    #[derive(Clone)]
    #[allow(dead_code)]
    struct ModelSlot {
        document_id: String,
        current: Option<String>,
        number: Option<u64>,
        locked: bool,
    }
    #[derive(Clone)]
    struct ChangeRecord {
        seq: u64,
        hash: String,
        touched_slots: Vec<String>,
        prior_inputs: Vec<PriorInput>,
        is_undo: bool,
        undone: bool,
    }
    fn amount(cents: i64) -> String {
        format!("{}.{:02}", cents / 100, cents % 100)
    }
    fn next(seed: &mut u64) -> u64 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*seed >> 33) & 0x7fff_ffff
    }
    fn order(slot: &ModelSlot) -> u64 {
        slot.number.unwrap_or(u64::MAX)
    }
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let mut seed = 0x5eed_c0de_u64;
    let mut entries: std::collections::BTreeMap<String, ModelEntry> =
        std::collections::BTreeMap::new();
    let mut slots: std::collections::BTreeMap<String, ModelSlot> =
        std::collections::BTreeMap::new();
    let mut records: Vec<ChangeRecord> = Vec::new();
    let mut locked_owner: std::collections::BTreeMap<u64, String> =
        std::collections::BTreeMap::new();
    let mut request_counter = 0u64;
    let jan = PeriodId::parse("2026-01").unwrap();
    let mut sealed = false;
    let mut auth: Option<aggountant_ledger::ClosingAuthority> = None;

    fn smallest_free(slots: &std::collections::BTreeMap<String, ModelSlot>) -> u64 {
        let used: std::collections::BTreeSet<u64> =
            slots.values().filter_map(|s| s.number).collect();
        let mut n = 1u64;
        while used.contains(&n) {
            n += 1;
        }
        n
    }
    let check = |ledger: &Ledger,
                 entries: &std::collections::BTreeMap<String, ModelEntry>,
                 slots: &std::collections::BTreeMap<String, ModelSlot>,
                 locked_owner: &std::collections::BTreeMap<u64, String>,
                 step: u64| {
        assert!(ledger.verify_journal().unwrap().ok, "step {step}: verify");
        let live = ledger.list_journal_live().unwrap();
        let live_ids: std::collections::BTreeSet<String> =
            live.iter().map(|v| v.id.clone()).collect();
        let model_live: std::collections::BTreeSet<String> = entries
            .iter()
            .filter(|(_, e)| e.live)
            .map(|(id, _)| id.clone())
            .collect();
        assert_eq!(live_ids, model_live, "step {step}: live set");
        for (id, entry) in entries.iter().filter(|(_, e)| e.live) {
            let view = ledger
                .journal_voucher(&id.parse().unwrap())
                .unwrap()
                .unwrap();
            assert_eq!(view.number, Some(entry.number), "step {step}: number");
            assert_eq!(view.document_id, entry.document_id, "step {step}: doc");
            match &view.body {
                VoucherEntryBodyView::Ordinary(body) => {
                    let debit = body
                        .postings()
                        .iter()
                        .find(|p| p.side == Side::Debit)
                        .unwrap();
                    assert_eq!(
                        debit.amount.amount_str(),
                        amount(entry.cents),
                        "step {step}"
                    );
                }
                _ => panic!("live entry is reversal"),
            }
            assert_eq!(
                view.number_status.as_deref() == Some("locked"),
                entry.locked,
                "step {step}: lock status"
            );
        }
        let held: Vec<u64> = slots.values().filter_map(|s| s.number).collect();
        let unique: std::collections::BTreeSet<u64> = held.iter().copied().collect();
        assert_eq!(held.len(), unique.len(), "step {step}: unique reservations");
        for (number, slot_id) in locked_owner {
            let slot = slots.get(slot_id).unwrap();
            assert_eq!(
                slot.number,
                Some(*number),
                "step {step}: locked number moved"
            );
            assert!(slot.locked, "step {step}: locked slot unlocked");
        }
        // Raw signed effect net equals the live source-document total.
        let raw = ledger.journal_signed_effects().unwrap();
        let live_eff = ledger.journal_live_signed_effects().unwrap();
        for account in ["7690", "1910"] {
            let raw_net: rust_decimal::Decimal = raw
                .postings
                .iter()
                .filter(|p| p.account.as_str() == account)
                .map(|p| p.signed_amount)
                .sum();
            let live_net: rust_decimal::Decimal = live_eff
                .postings
                .iter()
                .filter(|p| p.account.as_str() == account)
                .map(|p| p.signed_amount)
                .sum();
            assert_eq!(raw_net, live_net, "step {step}: raw net {account}");
            let model_net: i64 = entries
                .values()
                .filter(|e| e.live)
                .map(|e| if account == "7690" { e.cents } else { -e.cents })
                .sum();
            assert_eq!(
                live_net,
                rust_decimal::Decimal::new(model_net, 2),
                "step {step}: model net {account}"
            );
        }
        let report = ledger
            .monthly_statements_report(&jan, "Esimerkki Oy", MonthlyReportOptions::default())
            .unwrap();
        let expected_live_jan = entries
            .values()
            .filter(|e| e.live && e.date.starts_with("2026-01"))
            .count();
        assert_eq!(
            report.sources.len(),
            expected_live_jan,
            "step {step}: report sources"
        );
    };

    for step in 0..50u64 {
        if sealed {
            ledger
                .reopen_period(
                    &jan,
                    auth.as_ref().unwrap(),
                    aggountant_ledger::PeriodState::Open,
                    "rand",
                )
                .unwrap();
            sealed = false;
            auth = None;
            check(&ledger, &entries, &slots, &locked_owner, step);
            continue;
        }
        let live_ids: Vec<String> = entries
            .iter()
            .filter(|(_, e)| e.live)
            .map(|(id, _)| id.clone())
            .collect();
        let docs: std::collections::BTreeSet<String> = entries
            .values()
            .filter(|e| e.live)
            .map(|e| e.document_id.clone())
            .collect();
        let mut op = next(&mut seed) % 100;
        if live_ids.is_empty() || (docs.len() < 2 && (20..35).contains(&op)) {
            op = 0;
        }
        request_counter += 1;
        let rid = format!("rand-{request_counter}");
        if op < 20 {
            // create in January or February
            let date = if next(&mut seed) % 2 == 0 {
                "2026-01-15"
            } else {
                "2026-02-15"
            };
            let cents = 1000 + (next(&mut seed) % 20000) as i64;
            let result = ledger
                .create_voucher(&CreateVoucherRequest {
                    change: meta(&rid, "random create"),
                    draft: draft(&amount(cents), date),
                    natural_keys: vec![format!("rand-key-{request_counter}")],
                    producer: "voucher".into(),
                    policy_set: PolicySet::default(),
                    source_fingerprint: None,
                })
                .unwrap();
            let id = result.created[0].id.clone();
            let number = smallest_free(&slots);
            assert_eq!(result.created[0].number, Some(number), "step {step}");
            let doc = result.created[0].document_id.clone();
            slots.insert(
                id.clone(),
                ModelSlot {
                    document_id: doc.clone(),
                    current: Some(id.clone()),
                    number: Some(number),
                    locked: false,
                },
            );
            entries.insert(
                id.clone(),
                ModelEntry {
                    slot_id: id.clone(),
                    document_id: doc,
                    cents,
                    date: date.into(),
                    number,
                    locked: false,
                    live: true,
                },
            );
            records.push(ChangeRecord {
                seq: result.changeset_seq,
                hash: result.changeset_hash.clone(),
                touched_slots: vec![id],
                prior_inputs: vec![],
                is_undo: false,
                undone: false,
            });
        } else if op < 40 {
            // edit 1->1
            let pick = next(&mut seed) as usize % live_ids.len();
            let id = live_ids[pick].clone();
            let old = entries[&id].clone();
            let mut cents = 1000 + (next(&mut seed) % 20000) as i64;
            if cents == old.cents {
                cents += 1;
            }
            let date = if next(&mut seed) % 2 == 0 {
                "2026-01-15"
            } else {
                "2026-02-15"
            };
            let result = ledger
                .edit_voucher(&EditVoucherRequest {
                    change: meta(&rid, "random edit"),
                    snapshot: snapshot(&ledger, &id.parse().unwrap()),
                    draft: draft(&amount(cents), date),
                    policy_set: PolicySet::default(),
                })
                .unwrap();
            let new_id = result.created[0].id.clone();
            assert_eq!(result.created[0].number, Some(old.number), "step {step}");
            entries.get_mut(&id).unwrap().live = false;
            entries.insert(
                new_id.clone(),
                ModelEntry {
                    slot_id: old.slot_id.clone(),
                    document_id: old.document_id.clone(),
                    cents,
                    date: date.into(),
                    number: old.number,
                    locked: old.locked,
                    live: true,
                },
            );
            slots.get_mut(&old.slot_id).unwrap().current = Some(new_id.clone());
            records.push(ChangeRecord {
                seq: result.changeset_seq,
                hash: result.changeset_hash.clone(),
                touched_slots: vec![old.slot_id.clone()],
                prior_inputs: vec![PriorInput {
                    cents: old.cents,
                    date: old.date.clone(),
                    slot_id: old.slot_id,
                    document_id: old.document_id,
                    preferred_number: Some(old.number),
                    locked: old.locked,
                }],
                is_undo: false,
                undone: false,
            });
        } else if op < 55 {
            // split 1->2
            let pick = next(&mut seed) as usize % live_ids.len();
            let id = live_ids[pick].clone();
            let old = entries[&id].clone();
            if old.cents <= 100 {
                continue;
            }
            let first = 100 + (next(&mut seed) % (old.cents as u64 - 100)) as i64;
            let second = old.cents - first;
            let continuing = (next(&mut seed) % 2) as usize;
            let result = ledger
                .split_voucher(&SplitVoucherRequest {
                    change: meta(&rid, "random split"),
                    snapshot: snapshot(&ledger, &id.parse().unwrap()),
                    drafts: vec![
                        draft_desc("split a", &amount(first), &old.date),
                        draft_desc("split b", &amount(second), &old.date),
                    ],
                    continuing_index: continuing,
                    policy_set: PolicySet::default(),
                })
                .unwrap();
            let mut new_slot_expected = smallest_free(&slots);
            entries.get_mut(&id).unwrap().live = false;
            let mut prior_inputs = vec![PriorInput {
                cents: old.cents,
                date: old.date.clone(),
                slot_id: old.slot_id.clone(),
                document_id: old.document_id.clone(),
                preferred_number: Some(old.number),
                locked: old.locked,
            }];
            let mut touched = vec![old.slot_id.clone()];
            for (idx, cents) in [first, second].iter().enumerate() {
                let out = &result.created[idx];
                let out_id = out.id.clone();
                let (slot_id, number) = if idx == continuing {
                    (old.slot_id.clone(), old.number)
                } else {
                    let n = new_slot_expected;
                    new_slot_expected += 1;
                    (out_id.clone(), n)
                };
                assert_eq!(
                    out.slot_id.as_deref(),
                    Some(slot_id.as_str()),
                    "step {step}"
                );
                assert_eq!(out.number, Some(number), "step {step}");
                if idx != continuing {
                    slots.insert(
                        slot_id.clone(),
                        ModelSlot {
                            document_id: old.document_id.clone(),
                            current: Some(out_id.clone()),
                            number: Some(number),
                            locked: false,
                        },
                    );
                    touched.push(slot_id.clone());
                } else {
                    slots.get_mut(&slot_id).unwrap().current = Some(out_id.clone());
                }
                entries.insert(
                    out_id.clone(),
                    ModelEntry {
                        slot_id,
                        document_id: old.document_id.clone(),
                        cents: *cents,
                        date: old.date.clone(),
                        number,
                        locked: if idx == continuing { old.locked } else { false },
                        live: true,
                    },
                );
                prior_inputs[0].preferred_number = Some(old.number);
            }
            records.push(ChangeRecord {
                seq: result.changeset_seq,
                hash: result.changeset_hash.clone(),
                touched_slots: touched,
                prior_inputs,
                is_undo: false,
                undone: false,
            });
        } else if op < 68 {
            // merge two entries of one document
            let mut picked: Option<(String, String)> = None;
            for (i, a) in live_ids.iter().enumerate() {
                for b in live_ids.iter().skip(i + 1) {
                    if entries[a].document_id == entries[b].document_id {
                        picked = Some((a.clone(), b.clone()));
                        break;
                    }
                }
                if picked.is_some() {
                    break;
                }
            }
            let Some((a, b)) = picked else {
                continue;
            };
            let (ea, eb) = (entries[&a].clone(), entries[&b].clone());
            let survivor = if next(&mut seed) % 2 == 0 {
                a.clone()
            } else {
                b.clone()
            };
            let (surv, absorbed) = if survivor == a {
                (ea.clone(), eb.clone())
            } else {
                (eb.clone(), ea.clone())
            };
            let cents = ea.cents + eb.cents;
            let result = ledger
                .merge_vouchers(&MergeVoucherRequest {
                    change: meta(&rid, "random merge"),
                    snapshots: vec![
                        snapshot(&ledger, &a.parse().unwrap()),
                        snapshot(&ledger, &b.parse().unwrap()),
                    ],
                    survivor_entry_id: survivor.parse().unwrap(),
                    draft: draft_desc("merged", &amount(cents), &surv.date),
                    policy_set: PolicySet::default(),
                })
                .unwrap();
            let out_id = result.created[0].id.clone();
            assert_eq!(result.created[0].number, Some(surv.number), "step {step}");
            entries.get_mut(&a).unwrap().live = false;
            entries.get_mut(&b).unwrap().live = false;
            entries.insert(
                out_id.clone(),
                ModelEntry {
                    slot_id: surv.slot_id.clone(),
                    document_id: surv.document_id.clone(),
                    cents,
                    date: surv.date.clone(),
                    number: surv.number,
                    locked: surv.locked,
                    live: true,
                },
            );
            slots.get_mut(&surv.slot_id).unwrap().current = Some(out_id);
            slots.get_mut(&absorbed.slot_id).unwrap().current = None;
            if !absorbed.locked {
                slots.get_mut(&absorbed.slot_id).unwrap().number = None;
            }
            records.push(ChangeRecord {
                seq: result.changeset_seq,
                hash: result.changeset_hash.clone(),
                touched_slots: vec![surv.slot_id.clone(), absorbed.slot_id.clone()],
                prior_inputs: vec![
                    PriorInput {
                        cents: ea.cents,
                        date: ea.date.clone(),
                        slot_id: ea.slot_id.clone(),
                        document_id: ea.document_id.clone(),
                        preferred_number: Some(ea.number),
                        locked: ea.locked,
                    },
                    PriorInput {
                        cents: eb.cents,
                        date: eb.date.clone(),
                        slot_id: eb.slot_id.clone(),
                        document_id: eb.document_id.clone(),
                        preferred_number: Some(eb.number),
                        locked: eb.locked,
                    },
                ],
                is_undo: false,
                undone: false,
            });
        } else if op < 78 {
            // void 1->0
            let pick = next(&mut seed) as usize % live_ids.len();
            let id = live_ids[pick].clone();
            let old = entries[&id].clone();
            let result = ledger
                .void_voucher(&VoidVoucherRequest {
                    change: meta(&rid, "random void"),
                    snapshot: snapshot(&ledger, &id.parse().unwrap()),
                })
                .unwrap();
            entries.get_mut(&id).unwrap().live = false;
            slots.get_mut(&old.slot_id).unwrap().current = None;
            if !old.locked {
                slots.get_mut(&old.slot_id).unwrap().number = None;
            }
            records.push(ChangeRecord {
                seq: result.changeset_seq,
                hash: result.changeset_hash.clone(),
                touched_slots: vec![old.slot_id.clone()],
                prior_inputs: vec![PriorInput {
                    cents: old.cents,
                    date: old.date.clone(),
                    slot_id: old.slot_id,
                    document_id: old.document_id,
                    preferred_number: Some(old.number),
                    locked: old.locked,
                }],
                is_undo: false,
                undone: false,
            });
        } else if op < 85 {
            // manual or citation lock on a live unlocked slot
            let unlocked: Vec<&String> =
                live_ids.iter().filter(|id| !entries[*id].locked).collect();
            if unlocked.is_empty() {
                continue;
            }
            let id = unlocked[(next(&mut seed) as usize) % unlocked.len()].clone();
            let old = entries[&id].clone();
            let view = ledger
                .journal_voucher(&id.parse().unwrap())
                .unwrap()
                .unwrap();
            let slot = SlotId::parse(view.slot_id.as_deref().unwrap()).unwrap();
            if next(&mut seed) % 2 == 0 {
                ledger
                    .lock_number(&LockNumberRequest {
                        change: meta(&rid, "random manual lock"),
                        slot_id: slot,
                        snapshot: snapshot(&ledger, &id.parse().unwrap()),
                        expected_number: old.number,
                        expected_tenure: view.tenure.clone().unwrap(),
                        reference: format!("manual-{request_counter}"),
                    })
                    .unwrap();
            } else {
                ledger
                    .lock_number_for_artifact(&LockNumberForArtifactRequest {
                        change: meta(&rid, "random citation lock"),
                        slot_id: slot,
                        snapshot: snapshot(&ledger, &id.parse().unwrap()),
                        expected_number: old.number,
                        expected_tenure: view.tenure.clone().unwrap(),
                        artifact_digest: Hash::from_bytes([request_counter as u8; 32]),
                        reference_id: format!("citation-{request_counter}"),
                        pending_delivery: "staged".into(),
                    })
                    .unwrap();
            }
            entries.get_mut(&id).unwrap().locked = true;
            slots.get_mut(&old.slot_id).unwrap().locked = true;
            locked_owner.insert(old.number, old.slot_id);
        } else if op < 93 {
            // close then reopen the January period
            if sealed {
                ledger
                    .reopen_period(
                        &jan,
                        auth.as_ref().unwrap(),
                        aggountant_ledger::PeriodState::Open,
                        "rand",
                    )
                    .unwrap();
                sealed = false;
                auth = None;
            } else {
                let a = ledger
                    .begin_close(&jan, &format!("run-{request_counter}"), "rand")
                    .unwrap();
                let approval = ledger.period_close_approval(&jan).unwrap();
                let expected: std::collections::BTreeSet<String> = entries
                    .iter()
                    .filter(|(_, e)| e.live && e.date.starts_with("2026-01") && !e.locked)
                    .map(|(_, e)| e.slot_id.clone())
                    .collect();
                let closed = ledger
                    .seal_period_with_approval(&jan, &a, &approval, &meta(&rid, "random close"))
                    .unwrap();
                let actual: std::collections::BTreeSet<String> =
                    closed.locks.iter().map(|l| l.slot_id.clone()).collect();
                assert_eq!(actual, expected, "step {step}: close lock subset");
                for (id, entry) in entries.iter_mut() {
                    if entry.live && entry.date.starts_with("2026-01") {
                        entry.locked = true;
                        slots.get_mut(&entry.slot_id).unwrap().locked = true;
                        locked_owner.insert(entry.number, entry.slot_id.clone());
                        let _ = id;
                    }
                }
                sealed = true;
                auth = Some(a);
            }
        } else {
            // undo a recent non-undo changeset (nested undo works after newer
            // logical origins are restored)
            let Some(target_index) = records
                .iter()
                .enumerate()
                .rev()
                .find(|(_, r)| !r.is_undo && !r.undone && r.prior_inputs.len() <= 2)
                .map(|(i, _)| i)
            else {
                continue;
            };
            let target = records[target_index].clone();
            match ledger.undo_changeset(&UndoChangesetRequest {
                change: meta(&rid, "random undo"),
                target_changeset_seq: target.seq,
                target_changeset_hash: target.hash.clone(),
            }) {
                Ok(result) => {
                    // Current live representatives of touched slots are retired.
                    let touched: std::collections::BTreeSet<String> =
                        target.touched_slots.iter().cloned().collect();
                    let prior_slots: std::collections::BTreeSet<String> = target
                        .prior_inputs
                        .iter()
                        .map(|p| p.slot_id.clone())
                        .collect();
                    for slot_id in &touched {
                        let Some(current) = slots[slot_id].current.clone() else {
                            continue;
                        };
                        entries.get_mut(&current).unwrap().live = false;
                        slots.get_mut(slot_id).unwrap().current = None;
                        if !slots[slot_id].locked && !prior_slots.contains(slot_id) {
                            slots.get_mut(slot_id).unwrap().number = None;
                        }
                    }
                    assert_eq!(
                        result.created.len(),
                        target.prior_inputs.len(),
                        "step {step}"
                    );
                    for (idx, prior) in target.prior_inputs.iter().enumerate() {
                        let out = &result.created[idx];
                        let out_id = out.id.clone();
                        let slot = slots.get_mut(&prior.slot_id).unwrap();
                        let number = if let Some(n) = slot.number {
                            n
                        } else {
                            let chosen = match prior.preferred_number {
                                Some(preferred)
                                    if !slots.values().any(|s| s.number == Some(preferred)) =>
                                {
                                    preferred
                                }
                                _ => smallest_free(&slots),
                            };
                            slots.get_mut(&prior.slot_id).unwrap().number = Some(chosen);
                            chosen
                        };
                        assert_eq!(out.number, Some(number), "step {step}: undo number");
                        let locked = slots[&prior.slot_id].locked;
                        slots.get_mut(&prior.slot_id).unwrap().current = Some(out_id.clone());
                        entries.insert(
                            out_id,
                            ModelEntry {
                                slot_id: prior.slot_id.clone(),
                                document_id: prior.document_id.clone(),
                                cents: prior.cents,
                                date: prior.date.clone(),
                                number,
                                locked,
                                live: true,
                            },
                        );
                        let _ = locked;
                    }
                    records[target_index].undone = true;
                    records.push(ChangeRecord {
                        seq: result.changeset_seq,
                        hash: result.changeset_hash.clone(),
                        touched_slots: touched.into_iter().collect(),
                        prior_inputs: vec![],
                        is_undo: true,
                        undone: false,
                    });
                }
                Err(error) => {
                    assert!(
                        matches!(
                            error.error_code(),
                            "VOUCHER_STATE_CONFLICT" | "NUMBER_ASSIGNMENT_CONFLICT"
                        ),
                        "step {step}: unexpected undo refusal {error}"
                    );
                }
            }
        }
        check(&ledger, &entries, &slots, &locked_owner, step);
    }
    // Finish with a fresh close/reopen to prove every state still verifies.
    if sealed {
        ledger
            .reopen_period(
                &jan,
                auth.as_ref().unwrap(),
                aggountant_ledger::PeriodState::Open,
                "rand",
            )
            .unwrap();
    }
    assert!(ledger.verify().unwrap().ok);

    // Extend the randomized source-document oracle with bank import, human
    // dismissal and reinstatement by recreation.
    #[derive(Clone)]
    struct BankModel {
        bank_ref: String,
        statement: Hash,
        description: String,
        cents: i64,
        live: bool,
        owner: String,
        version: u64,
    }
    let human = |id: &str, reason: &str| VoucherChangeMeta {
        request_id: id.into(),
        actor: VoucherChangeActor {
            kind: "human".into(),
            id: "fictional-person".into(),
        },
        principal: "Esimerkki Oy".into(),
        reason: reason.into(),
    };
    let bank_prefix = "bank-import:rand:";
    let mut bank_model: Vec<BankModel> = Vec::new();
    let mut bank_counter = 0u64;
    let bank_check = |ledger: &Ledger, model: &[BankModel], step: u64| {
        assert!(ledger.verify_journal().unwrap().ok, "bank step {step}");
        let verify = ledger.verify_journal().unwrap();
        assert_eq!(
            verify.bank_event_count as usize,
            model.len(),
            "bank step {step}"
        );
        assert_eq!(
            verify.dismissed_count as usize,
            model.iter().filter(|m| !m.live).count(),
            "bank step {step}"
        );
        let live = ledger.list_journal_live().unwrap();
        let live_ids: std::collections::BTreeSet<String> =
            live.iter().map(|v| v.id.clone()).collect();
        for item in model {
            let key = format!("{bank_prefix}holvi:FI2112345600000785:{}", item.bank_ref);
            let event = ledger.journal_bank_event(&key).unwrap().unwrap();
            if item.live {
                assert_eq!(
                    event.voucher_id.as_deref(),
                    Some(item.owner.as_str()),
                    "bank step {step}"
                );
                assert!(live_ids.contains(&item.owner), "bank step {step}");
                let view = ledger
                    .journal_voucher(&VoucherId::parse(&item.owner).unwrap())
                    .unwrap()
                    .unwrap();
                assert_eq!(view.state, "live", "bank step {step}");
                assert_eq!(view.version, 1, "bank step {step}");
            } else {
                assert_eq!(event.voucher_id, None, "bank step {step}");
                let view = ledger
                    .journal_voucher(&VoucherId::parse(&item.owner).unwrap())
                    .unwrap()
                    .unwrap();
                assert_eq!(view.state, "void", "bank step {step}");
            }
        }
        // Raw signed row sum still equals live totals including bank entries.
        let raw = ledger.journal_signed_effects().unwrap();
        let live_eff = ledger.journal_live_signed_effects().unwrap();
        for account in ["7690", "1910"] {
            let raw_net: rust_decimal::Decimal = raw
                .postings
                .iter()
                .filter(|p| p.account.as_str() == account)
                .map(|p| p.signed_amount)
                .sum();
            let live_net: rust_decimal::Decimal = live_eff
                .postings
                .iter()
                .filter(|p| p.account.as_str() == account)
                .map(|p| p.signed_amount)
                .sum();
            assert_eq!(raw_net, live_net, "bank step {step}: raw net");
        }
    };
    for bank_step in 0..25u64 {
        request_counter += 1;
        let rid = format!("bank-rand-req-{request_counter}");
        let active: Vec<usize> = bank_model
            .iter()
            .enumerate()
            .filter(|(_, m)| m.live)
            .map(|(i, _)| i)
            .collect();
        let dismissed: Vec<usize> = bank_model
            .iter()
            .enumerate()
            .filter(|(_, m)| !m.live)
            .map(|(i, _)| i)
            .collect();
        let mut op = next(&mut seed) % 4;
        if bank_model.is_empty() || (op == 1 && active.is_empty()) {
            op = 0;
        }
        if op == 2 && dismissed.is_empty() {
            op = 0;
        }
        match op {
            0 => {
                bank_counter += 1;
                let bank_ref = format!("RAND-BANK-{bank_counter}");
                let cents = 1000 + (next(&mut seed) % 5000) as i64;
                let statement = ledger
                    .attach_artifact(format!("<rand statement {bank_counter}/>").as_bytes())
                    .unwrap();
                let d = VoucherDraft::new(
                    Date::parse("2026-02-15").unwrap(),
                    Date::parse("2026-02-15").unwrap(),
                    format!("Bank rand {bank_counter}"),
                    vec![
                        posting("7690", &amount(cents), Side::Debit),
                        posting("1910", &amount(cents), Side::Credit),
                    ],
                    Some(statement),
                )
                .unwrap();
                let entry = aggountant_ledger::BankEventEntry {
                    event_key: format!("{bank_prefix}holvi:FI2112345600000785:{bank_ref}"),
                    source_fingerprint: format!("fp-bank-rand-{bank_counter}"),
                    facts: aggountant_ledger::BankEntryFacts {
                        bank_ref: bank_ref.clone(),
                        bank_account: AccountId::new("1910").unwrap(),
                        amount: Money::parse(&amount(cents), eur()).unwrap(),
                        bank_side: Side::Credit,
                        booking_date: Date::parse("2026-02-15").unwrap(),
                        value_date: None,
                    },
                    booking: aggountant_ledger::BankEventBooking::New {
                        draft: d,
                        not_booked_by: Vec::new(),
                        not_booked_by_snapshots: Vec::new(),
                        not_imported_bank_accounts: Vec::new(),
                    },
                };
                let entries_slice = [entry];
                let change = meta(&rid, "random bank import");
                let report = ledger
                    .seal_bank_batch(&aggountant_ledger::BankBatch {
                        artifact: statement,
                        entries: &entries_slice,
                        unbooked: &[],
                        backfill: &[],
                        actor: &change.actor.id,
                        policy_set: "fi.core.2026-01@stub",
                        event_key_prefix: bank_prefix,
                        change: Some(&change),
                    })
                    .unwrap();
                assert!(
                    report.written,
                    "bank step {bank_step}: {:?}",
                    report.conflicts
                );
                let owner = report.results[0]
                    .voucher
                    .as_ref()
                    .unwrap()
                    .voucher_id
                    .clone()
                    .unwrap();
                bank_model.push(BankModel {
                    bank_ref,
                    statement,
                    description: format!("Bank rand {bank_counter}"),
                    cents,
                    live: true,
                    owner,
                    version: 1,
                });
            }
            1 => {
                let pick = (next(&mut seed) as usize) % active.len();
                let index = active[pick];
                let snapshot = snapshot(
                    &ledger,
                    &VoucherId::parse(&bank_model[index].owner).unwrap(),
                );
                let key = format!(
                    "{bank_prefix}holvi:FI2112345600000785:{}",
                    bank_model[index].bank_ref
                );
                let dismissed_res = ledger
                    .dismiss_bank_event(&aggountant_ledger::BankExceptionRequest {
                        change: human(&rid, "random bank dismissal"),
                        event_key: key,
                        voucher: snapshot,
                    })
                    .unwrap();
                assert_eq!(dismissed_res.event.voucher_id, None);
                bank_model[index].live = false;
                bank_model[index].version += 1;
            }
            2 => {
                let pick = (next(&mut seed) as usize) % dismissed.len();
                let index = dismissed[pick];
                let snapshot = snapshot(
                    &ledger,
                    &VoucherId::parse(&bank_model[index].owner).unwrap(),
                );
                let key = format!(
                    "{bank_prefix}holvi:FI2112345600000785:{}",
                    bank_model[index].bank_ref
                );
                let reinstated = ledger
                    .reinstate_bank_event(&aggountant_ledger::BankExceptionRequest {
                        change: human(&rid, "random bank reinstatement"),
                        event_key: key,
                        voucher: snapshot,
                    })
                    .unwrap();
                bank_model[index].owner = reinstated.event.voucher_id.clone().unwrap();
                bank_model[index].live = true;
            }
            _ => {
                // Reimport an existing event: reports current owner or dismissal.
                let pick = (next(&mut seed) as usize) % bank_model.len();
                let item = bank_model[pick].clone();
                let cents = item.cents;
                let d = VoucherDraft::new(
                    Date::parse("2026-02-15").unwrap(),
                    Date::parse("2026-02-15").unwrap(),
                    item.description.clone(),
                    vec![
                        posting("7690", &amount(cents), Side::Debit),
                        posting("1910", &amount(cents), Side::Credit),
                    ],
                    Some(item.statement),
                )
                .unwrap();
                let entry = aggountant_ledger::BankEventEntry {
                    event_key: format!("{bank_prefix}holvi:FI2112345600000785:{}", item.bank_ref),
                    source_fingerprint: format!(
                        "fp-bank-rand-{}",
                        item.bank_ref.trim_start_matches("RAND-BANK-")
                    ),
                    facts: aggountant_ledger::BankEntryFacts {
                        bank_ref: item.bank_ref.clone(),
                        bank_account: AccountId::new("1910").unwrap(),
                        amount: Money::parse(&amount(cents), eur()).unwrap(),
                        bank_side: Side::Credit,
                        booking_date: Date::parse("2026-02-15").unwrap(),
                        value_date: None,
                    },
                    booking: aggountant_ledger::BankEventBooking::New {
                        draft: d,
                        not_booked_by: Vec::new(),
                        not_booked_by_snapshots: Vec::new(),
                        not_imported_bank_accounts: Vec::new(),
                    },
                };
                let entries_slice = [entry];
                let change = meta(&rid, "random bank reimport");
                let report = ledger
                    .seal_bank_batch(&aggountant_ledger::BankBatch {
                        artifact: item.statement,
                        entries: &entries_slice,
                        unbooked: &[],
                        backfill: &[],
                        actor: &change.actor.id,
                        policy_set: "fi.core.2026-01@stub",
                        event_key_prefix: bank_prefix,
                        change: Some(&change),
                    })
                    .unwrap();
                assert!(
                    report.written,
                    "bank step {bank_step}: {:?}",
                    report.conflicts
                );
                if item.live {
                    assert_eq!(
                        report.results[0].outcome,
                        aggountant_ledger::BankEventOutcome::DuplicateSourceObservation,
                        "bank step {bank_step}"
                    );
                } else {
                    assert_eq!(
                        report.results[0].outcome,
                        aggountant_ledger::BankEventOutcome::Dismissed,
                        "bank step {bank_step}"
                    );
                }
            }
        }
        bank_check(&ledger, &bank_model, bank_step);
    }
    let _ = entries.values().map(|e| {
        (
            e.cents,
            order(&ModelSlot {
                document_id: e.document_id.clone(),
                current: None,
                number: Some(e.number),
                locked: e.locked,
            }),
        )
    });
}

fn assert_reversal_cancels(ledger: &Ledger, name: &str, draft: VoucherDraft) {
    use aggountant_domain::{derive_signed_effects, VatAccountRoleTable};
    let v = create_with(
        ledger,
        &format!("corrupt-shape-c-{name}"),
        &format!("corrupt-shape-{name}"),
        draft,
    );
    let old_view = ledger.journal_voucher(&v).unwrap().unwrap();
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta(&format!("corrupt-shape-e-{name}"), "replacement"),
            snapshot: snapshot(ledger, &v),
            draft: draft_with_description(&body_of(&old_view).draft(), "replacement shape"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let reversal = VoucherId::parse(&edit.reversals[0].id).unwrap();
    let all = ledger.journal_signed_effects().unwrap();
    let ordinary = derive_signed_effects(
        &[aggountant_domain::SignedEntryInput::Ordinary {
            id: &v,
            fields: body_of(&old_view).fields(),
        }],
        VatAccountRoleTable::bundled(),
    )
    .unwrap();
    let target_rows: Vec<_> = all.postings.iter().filter(|p| p.entry_id == v).collect();
    let rev_rows: Vec<_> = all
        .postings
        .iter()
        .filter(|p| p.entry_id == reversal)
        .collect();
    let expected_rows = &ordinary.postings;
    assert_eq!(target_rows.len(), expected_rows.len(), "{name}");
    assert_eq!(rev_rows.len(), expected_rows.len(), "{name}");
    for (expected, (target, rev)) in expected_rows
        .iter()
        .zip(target_rows.iter().zip(rev_rows.iter()))
    {
        assert_eq!(expected.account, target.account, "{name}");
        assert_eq!(expected.amount, target.amount, "{name}");
        assert_eq!(rev.account, target.account, "{name}");
        assert_eq!(rev.amount, target.amount, "{name}");
        assert_eq!(rev.signed_amount, -target.signed_amount, "{name}");
    }
    let tv = all.vat.iter().find(|e| e.entry_id == v).unwrap();
    let rv = all.vat.iter().find(|e| e.entry_id == reversal).unwrap();
    assert_eq!(rv.sales_vat.amount(), -tv.sales_vat.amount(), "{name}");
    assert_eq!(
        rv.purchase_vat.amount(),
        -tv.purchase_vat.amount(),
        "{name}"
    );
    assert_eq!(
        tv.fields
            .iter()
            .map(|f| (f.field, f.amount.amount()))
            .collect::<Vec<_>>(),
        rv.fields
            .iter()
            .map(|f| (f.field, -f.amount.amount()))
            .collect::<Vec<_>>(),
        "{name}"
    );
    // field presence comes from live originals alone
    let live = ledger.journal_live_signed_effects().unwrap();
    assert!(live
        .vat
        .iter()
        .all(|e| e.entry_id != v && e.entry_id != reversal));
    assert!(ledger.verify_journal().unwrap().ok, "{name}");
}

#[test]
fn reversal_cancels_partial_reverse_charge_and_multi_line_receipt() {
    use aggountant_domain::{
        vat_expand_lines_with_role_table, vat_expand_with_role_table, VatAccountRoleTable,
        VatDeductibility, VatDeductibilityProvenance, VatExpandInput, VatExpandLine,
        VatExpandLinesInput, VatTreatment,
    };
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let roles = VatAccountRoleTable::bundled();
    let chart = roles
        .snapshots()
        .iter()
        .find(|c| c.is_active())
        .unwrap()
        .chart_version()
        .to_string();
    let d = Date::parse("2026-02-15").unwrap();
    let partial = VatTreatment::ReverseChargePartial {
        rate_class: "domestic-standard".into(),
        scope: aggountant_domain::ReverseChargeScope::EuGoods,
        deductibility: VatDeductibility::new(
            1,
            2,
            VatDeductibilityProvenance::DocumentedUseAllocation {
                reference: "synthetic-use-log".into(),
            },
        )
        .unwrap(),
    };
    let draft = vat_expand_with_role_table(
        &VatExpandInput {
            amount: Money::parse("100.00", eur()).unwrap(),
            net_account: AccountId::new("7690").unwrap(),
            contra_account: AccountId::new("1910").unwrap(),
            treatment: partial,
            document_date: d,
            posting_date: d,
            description: "partial reverse charge".into(),
            attachment_ref: None,
            source_vat: None,
        },
        &chart,
        roles,
    )
    .unwrap();
    assert_reversal_cancels(&ledger, "partial-rc", draft);
    let multi = vat_expand_lines_with_role_table(
        &VatExpandLinesInput {
            lines: vec![
                VatExpandLine {
                    amount: Money::parse("83.00", eur()).unwrap(),
                    net_account: AccountId::new("7690").unwrap(),
                    treatment: VatTreatment::DomesticInput {
                        rate_class: "domestic-standard".into(),
                    },
                    source_vat: None,
                },
                VatExpandLine {
                    amount: Money::parse("30.00", eur()).unwrap(),
                    net_account: AccountId::new("7600").unwrap(),
                    treatment: VatTreatment::DomesticInput {
                        rate_class: "domestic-standard".into(),
                    },
                    source_vat: None,
                },
            ],
            contra_account: AccountId::new("1910").unwrap(),
            document_date: d,
            posting_date: d,
            description: "multi-line receipt".into(),
            attachment_ref: None,
        },
        &chart,
        roles,
    )
    .unwrap();
    assert_reversal_cancels(&ledger, "multi-line", multi);
    // No-vat expansion has no VAT field keys, but its postings still cancel.
    let no_vat = vat_expand_with_role_table(
        &VatExpandInput {
            amount: Money::parse("50.00", eur()).unwrap(),
            net_account: AccountId::new("7690").unwrap(),
            contra_account: AccountId::new("1910").unwrap(),
            treatment: VatTreatment::NoVat,
            document_date: d,
            posting_date: d,
            description: "no vat".into(),
            attachment_ref: None,
            source_vat: None,
        },
        &chart,
        roles,
    )
    .unwrap();
    assert_reversal_cancels(&ledger, "no-vat", no_vat);
    // Generated-leg direction check is not loosened: a generated VAT leg with
    // the opposite direction is still refused by model validation.
    let leg_draft = VoucherDraft::new(
        d,
        d,
        "direction probe".into(),
        vec![
            Posting {
                account: AccountId::new("7690").unwrap(),
                amount: Money::parse("10.00", eur()).unwrap(),
                side: Side::Credit,
                vat_code: None,
            },
            Posting {
                account: AccountId::new("1910").unwrap(),
                amount: Money::parse("10.00", eur()).unwrap(),
                side: Side::Debit,
                vat_code: None,
            },
        ],
        None,
    )
    .unwrap();
    let expansion = aggountant_model::VatExpansion::new(
        1,
        aggountant_model::VatExpansionTreatment::DomesticInput {
            rate_class: "zero-rated".into(),
        },
        Money::parse("10.00", eur()).unwrap(),
        AccountId::new("7690").unwrap(),
        AccountId::new("1910").unwrap(),
        Some("0.00".into()),
        PolicySet::default().id,
        Hash::zero(),
        vec![aggountant_model::GeneratedVatLeg {
            posting_index: 0,
            role: aggountant_model::GeneratedVatRole::Input,
        }],
    )
    .unwrap();
    let err = leg_draft.with_vat_expansion(expansion).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_VAT_EXPANSION");
}

#[test]
fn corrupt_target_and_double_spend_are_refused() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "10.00");
    let view = ledger.journal_voucher(&a).unwrap().unwrap();
    // Corrupt target snapshot (wrong content hash) refuses before writing.
    let corrupt = VoucherSnapshot::new(a.clone(), view.version, Hash::from_bytes([7; 32])).unwrap();
    let changesets = ledger.verify_journal().unwrap().changeset_count;
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("r2", "corrupt target"),
            snapshot: corrupt,
            draft: draft("11.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "STALE_BASE_VERSION");
    assert_eq!(ledger.verify_journal().unwrap().changeset_count, changesets);
    // Edit succeeds once; a second request against the same old entry cannot
    // reverse it twice.
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("r3", "edit"),
            snapshot: snapshot(&ledger, &a),
            draft: draft("12.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("r4", "double spend"),
            snapshot: snapshot(&ledger, &a),
            draft: draft("13.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");
    assert_eq!(
        ledger
            .list_journal_history()
            .unwrap()
            .into_iter()
            .filter(|v| {
                v.state == "reversal"
                    && v.reversal_of
                        .as_ref()
                        .is_some_and(|r| r.target_id == a.as_str())
            })
            .count(),
        1
    );
    assert!(ledger.verify_journal().unwrap().ok);
    let _ = edit;
}

#[test]
fn unchanged_siblings_stay_live_and_untouched() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "100.00");
    let split = ledger
        .split_voucher(&SplitVoucherRequest {
            change: meta("r2", "split"),
            snapshot: snapshot(&ledger, &a),
            drafts: vec![
                draft_desc("sib a", "60.00", "2026-01-15"),
                draft_desc("sib b", "40.00", "2026-01-15"),
            ],
            continuing_index: 0,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let sib_a = VoucherId::parse(&split.created[0].id).unwrap();
    let sib_b = VoucherId::parse(&split.created[1].id).unwrap();
    let doc = split.created[0].document_id.clone();
    let b_before = ledger.journal_voucher(&sib_b).unwrap().unwrap();
    // Editing one sibling keeps the other live with the same snapshot and both
    // remain current document entries.
    ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("r3", "edit sibling a"),
            snapshot: snapshot(&ledger, &sib_a),
            draft: draft_desc("sib a edited", "61.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let b_after = ledger.journal_voucher(&sib_b).unwrap().unwrap();
    assert_eq!(b_before.id, b_after.id);
    assert_eq!(b_before.content_hash, b_after.content_hash);
    assert_eq!(b_after.state, "live");
    assert_eq!(b_after.number, Some(2));
    let doc_view = ledger
        .journal_document(&DocumentId::parse(&doc).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(doc_view.live_entries.len(), 2);
    assert!(doc_view.live_entries.iter().any(|v| v.id == sib_b.as_str()));
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn competing_allocators_never_share_a_number() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    // Seed one entry so threads start from a non-empty series.
    let _ = create(&ledger, "seed", "seed", "5.00");
    let path = home.path().to_path_buf();
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let path = path.clone();
            std::thread::spawn(move || {
                let ledger = Ledger::open_with_gate(&path, EditableVouchersGate::Enabled).unwrap();
                let result = ledger
                    .create_voucher(&CreateVoucherRequest {
                        change: meta(&format!("thread-{i}"), "competing allocation"),
                        draft: draft("10.00", "2026-01-15"),
                        natural_keys: vec![format!("thread-key-{i}")],
                        producer: "voucher".into(),
                        policy_set: PolicySet::default(),
                        source_fingerprint: None,
                    })
                    .unwrap();
                result.created[0].number.unwrap()
            })
        })
        .collect();
    let mut numbers: Vec<u64> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    numbers.sort();
    assert_eq!(numbers, (2..=9).collect::<Vec<_>>());
    let reopened = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    assert!(reopened.verify_journal().unwrap().ok);
    let live = reopened.list_journal_live().unwrap();
    let mut live_nums: Vec<u64> = live.iter().map(|v| v.number.unwrap()).collect();
    live_nums.sort();
    assert_eq!(live_nums, (1..=9).collect::<Vec<_>>());
}

#[test]
fn close_retry_replays_and_other_period_close_leaves_siblings() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let jan = PeriodId::parse("2026-01").unwrap();
    let a = create(&ledger, "r1", "a", "10.00");
    let b = create(&ledger, "r2", "b", "20.00");
    let auth = ledger.begin_close(&jan, "run-jan", "closer").unwrap();
    let approval = ledger.period_close_approval(&jan).unwrap();
    let change = meta("close-retry", "close jan");
    let first = ledger
        .seal_period_with_approval(&jan, &auth, &approval, &change)
        .unwrap();
    let retry = ledger
        .seal_period_with_approval(&jan, &auth, &approval, &change)
        .unwrap();
    assert!(retry.replayed);
    assert_eq!(retry.locks, first.locks);
    assert_eq!(
        ledger
            .journal_voucher(&a)
            .unwrap()
            .unwrap()
            .number_status
            .as_deref(),
        Some("locked")
    );
    assert_eq!(
        ledger
            .journal_voucher(&b)
            .unwrap()
            .unwrap()
            .number_status
            .as_deref(),
        Some("locked")
    );
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn verifier_rejects_forged_close_lock_subset_and_slot_number_tampering() {
    use sha2::{Digest, Sha256};
    fn frame(tag: &str, parts: &[&[u8]]) -> Vec<u8> {
        let mut h = Sha256::new();
        h.update((tag.len() as u64).to_be_bytes());
        h.update(tag.as_bytes());
        for part in parts {
            h.update((part.len() as u64).to_be_bytes());
            h.update(part);
        }
        h.finalize().to_vec()
    }
    fn copy_home(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let src = entry.path();
            let dst = to.join(entry.file_name());
            if src.is_dir() {
                copy_home(&src, &dst);
            } else {
                std::fs::copy(&src, &dst).unwrap();
            }
        }
    }
    let base = tempfile::tempdir().unwrap();
    let ledger = init_journal(base.path());
    let jan = PeriodId::parse("2026-01").unwrap();
    let a = create(&ledger, "r1", "a", "10.00");
    let b = create(&ledger, "r2", "b", "20.00");
    let auth = ledger.begin_close(&jan, "run-jan", "closer").unwrap();
    let approval = ledger.period_close_approval(&jan).unwrap();
    let closed = ledger
        .seal_period_with_approval(&jan, &auth, &approval, &meta("close-jan", "close"))
        .unwrap();
    assert_eq!(closed.locks.len(), 2);

    // Tamper a reserved number in the projection: rejected by tenure replay.
    let t1 = tempfile::tempdir().unwrap();
    copy_home(base.path(), t1.path());
    let conn = Connection::open(t1.path().join("fiscal.sqlite")).unwrap();
    conn.execute_batch(
        "DROP TRIGGER voucher_slot_immutable;
         UPDATE voucher_slot SET number = 99 WHERE slot_id = (SELECT slot_id FROM voucher_slot WHERE current_entry_id IS NOT NULL LIMIT 1);",
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(t1.path(), EditableVouchersGate::Enabled).unwrap();
    assert_eq!(
        opened.verify_journal().unwrap_err().error_code(),
        "HASH_CHAIN_BROKEN"
    );

    // Tamper lock evidence on a locked slot: rejected by projection equality.
    let t2 = tempfile::tempdir().unwrap();
    copy_home(base.path(), t2.path());
    let conn = Connection::open(t2.path().join("fiscal.sqlite")).unwrap();
    conn.execute_batch(
        "DROP TRIGGER voucher_slot_immutable;
         UPDATE voucher_slot SET lock_ref = 'forged' WHERE slot_id = (SELECT slot_id FROM voucher_slot WHERE locked = 1 LIMIT 1);",
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(t2.path(), EditableVouchersGate::Enabled).unwrap();
    assert_eq!(
        opened.verify_journal().unwrap_err().error_code(),
        "HASH_CHAIN_BROKEN"
    );

    // Self-consistently rewrite the close changeset and checkpoint so only one
    // of the two live members is locked: the verifier must recompute the exact
    // close subset and refuse the forged header/log, not just the projection.
    let t3 = tempfile::tempdir().unwrap();
    copy_home(base.path(), t3.path());
    let db = t3.path().join("fiscal.sqlite");
    let conn = Connection::open(&db).unwrap();
    let close_seq = closed.changeset_seq;
    let (header_blob, prev_blob): (Vec<u8>, Vec<u8>) = conn
        .query_row(
            "SELECT header, prev_hash FROM changeset WHERE seq = ?1",
            [close_seq as i64],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let mut header: serde_json::Value = serde_json::from_slice(&header_blob).unwrap();
    let ops: Vec<(u64, String, Option<String>, Vec<u8>)> = conn
        .prepare("SELECT idx, kind, id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx")
        .unwrap()
        .query_map([close_seq as i64], |r| {
            Ok((r.get::<_, i64>(0)? as u64, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let mut values: Vec<(String, Option<String>, serde_json::Value)> = ops
        .iter()
        .map(|(_, kind, id, payload)| {
            (
                kind.clone(),
                id.clone(),
                serde_json::from_slice::<serde_json::Value>(payload).unwrap(),
            )
        })
        .collect();
    // Drop the last close lock and trim both newly_locked arrays to the first.
    let dropped_slot = values
        .last()
        .unwrap()
        .2
        .get("slot_id")
        .and_then(|v| v.as_str())
        .unwrap()
        .to_string();
    values.pop();
    let first_locked = values
        .get(1)
        .unwrap()
        .2
        .get("slot_id")
        .and_then(|v| v.as_str())
        .unwrap()
        .to_string();
    if let Some(arr) = values[0]
        .2
        .get_mut("newly_locked")
        .and_then(|v| v.as_array_mut())
    {
        arr.retain(|x| x.get("slot_id").and_then(|v| v.as_str()) == Some(first_locked.as_str()));
    }
    let arr = header
        .get_mut("period_transition")
        .and_then(|v| v.get_mut("newly_locked"))
        .and_then(|v| v.as_array_mut())
        .unwrap();
    arr.retain(|x| x.get("slot_id").and_then(|v| v.as_str()) == Some(first_locked.as_str()));
    conn.execute_batch("DROP TRIGGER changeset_no_update; DROP TRIGGER changeset_op_no_delete; DROP TRIGGER changeset_op_no_update;")
        .unwrap();
    conn.execute(
        "DELETE FROM changeset_op WHERE cs = ?1 AND idx = ?2",
        rusqlite::params![close_seq as i64, values.len() as i64],
    )
    .unwrap();
    let mut digests: Vec<Vec<u8>> = Vec::new();
    for (idx, (kind, id, payload)) in values.iter().enumerate() {
        let canonical = aggountant_wire::canonical_bytes(payload).unwrap();
        conn.execute(
            "UPDATE changeset_op SET payload = ?1 WHERE cs = ?2 AND idx = ?3",
            rusqlite::params![canonical, close_seq as i64, idx as i64],
        )
        .unwrap();
        let present = if id.is_some() {
            b"1".as_slice()
        } else {
            b"0".as_slice()
        };
        digests.push(frame(
            "aggountant-journal-op-v1",
            &[
                kind.as_bytes(),
                present,
                id.as_deref().unwrap_or("").as_bytes(),
                &canonical,
            ],
        ));
    }
    let header_bytes = aggountant_wire::canonical_bytes(&header).unwrap();
    let cs_seq_bytes = close_seq.to_be_bytes();
    let op_count = (digests.len() as u64).to_be_bytes();
    let mut parts: Vec<&[u8]> = vec![&prev_blob, &cs_seq_bytes, &header_bytes, &op_count];
    for d in &digests {
        parts.push(d);
    }
    let new_hash = frame("aggountant-journal-changeset-v1", &parts);
    conn.execute(
        "UPDATE changeset SET header = ?1, hash = ?2 WHERE seq = ?3",
        rusqlite::params![header_bytes, new_hash, close_seq as i64],
    )
    .unwrap();
    // Unlock the dropped slot in the materialized table too so only the
    // close-subset replay (not mere projection equality) can catch the forgery.
    conn.execute_batch("DROP TRIGGER voucher_slot_immutable;")
        .unwrap();
    conn.execute(
        "UPDATE voucher_slot SET locked = 0, lock_kind = NULL, lock_ref = NULL, lock_cs = NULL, lock_idx = NULL WHERE slot_id = ?1",
        [dropped_slot],
    )
    .unwrap();
    drop(conn);
    // Update the trusted checkpoint head to the forged changeset hash.
    let cp_path = base.path().join("fiscal.sqlite.journal-checkpoint");
    let mut cp: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&cp_path).unwrap()).unwrap();
    cp["changeset_seq"] = serde_json::json!(close_seq);
    cp["changeset_head"] = serde_json::json!(hex::encode(new_hash));
    std::fs::write(
        t3.path().join("fiscal.sqlite.journal-checkpoint"),
        serde_json::to_vec(&cp).unwrap(),
    )
    .unwrap();
    let opened = Ledger::open_with_gate(t3.path(), EditableVouchersGate::Enabled).unwrap();
    let err = opened.verify_journal().unwrap_err();
    assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN", "{err}");
    let _ = (a, b);
}

#[test]
fn artifact_lock_locks_all_citations_atomically_or_none() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "10.00");
    let b = create(&ledger, "r2", "b", "20.00");
    let av = ledger.journal_voucher(&a).unwrap().unwrap();
    let bv = ledger.journal_voucher(&b).unwrap().unwrap();
    let ca = aggountant_ledger::NumberCitation {
        slot_id: SlotId::parse(av.slot_id.as_deref().unwrap()).unwrap(),
        snapshot: snapshot(&ledger, &a),
        expected_number: av.number.unwrap(),
        expected_tenure: av.tenure.clone().unwrap(),
    };
    let cb = aggountant_ledger::NumberCitation {
        slot_id: SlotId::parse(bv.slot_id.as_deref().unwrap()).unwrap(),
        snapshot: snapshot(&ledger, &b),
        expected_number: bv.number.unwrap(),
        expected_tenure: bv.tenure.clone().unwrap(),
    };
    // One bad citation rolls back the whole artifact lock changeset.
    let mut bad_b = cb.clone();
    bad_b.expected_number += 100;
    let changesets = ledger.verify_journal().unwrap().changeset_count;
    let err = ledger
        .lock_numbers_for_artifact(&aggountant_ledger::LockNumbersForArtifactRequest {
            change: meta("artifact-bad", "bad artifact lock"),
            citations: vec![ca.clone(), bad_b],
            artifact_digest: Hash::from_bytes([4; 32]),
            reference_id: "artifact-bad".into(),
            pending_delivery: "staged".into(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "STALE_BASE_VERSION");
    assert_eq!(ledger.verify_journal().unwrap().changeset_count, changesets);
    assert_eq!(
        ledger
            .journal_voucher(&a)
            .unwrap()
            .unwrap()
            .number_status
            .as_deref(),
        Some("reserved")
    );
    // All good citations commit together; a repeated artifact adds evidence.
    let result = ledger
        .lock_numbers_for_artifact(&aggountant_ledger::LockNumbersForArtifactRequest {
            change: meta("artifact-good", "good artifact lock"),
            citations: vec![ca.clone(), cb.clone()],
            artifact_digest: Hash::from_bytes([5; 32]),
            reference_id: "artifact-good".into(),
            pending_delivery: "staged".into(),
        })
        .unwrap();
    assert_eq!(result.number_changes.len(), 2);
    for id in [&a, &b] {
        assert_eq!(
            ledger
                .journal_voucher(id)
                .unwrap()
                .unwrap()
                .number_status
                .as_deref(),
            Some("locked")
        );
    }
    let repeat = ledger
        .lock_numbers_for_artifact(&aggountant_ledger::LockNumbersForArtifactRequest {
            change: meta("artifact-repeat", "repeat artifact"),
            citations: vec![ca, cb],
            artifact_digest: Hash::from_bytes([6; 32]),
            reference_id: "artifact-repeat".into(),
            pending_delivery: "staged".into(),
        })
        .unwrap();
    assert!(repeat
        .number_changes
        .iter()
        .all(|c| c.reason == "citation_evidence"));
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn late_manual_lock_requires_the_snapshot_to_belong_to_that_tenure() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "10.00");
    let void1 = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("r2", "void first"),
            snapshot: snapshot(&ledger, &a),
        })
        .unwrap();
    let undo = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("r3", "restore"),
            target_changeset_seq: void1.changeset_seq,
            target_changeset_hash: void1.changeset_hash.clone(),
        })
        .unwrap();
    let a2 = VoucherId::parse(&undo.created[0].id).unwrap();
    let a2_view = ledger.journal_voucher(&a2).unwrap().unwrap();
    let tenure2 = a2_view.tenure.clone().unwrap();
    let number2 = a2_view.number.unwrap();
    let slot = SlotId::parse(a2_view.slot_id.as_deref().unwrap()).unwrap();
    ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("r4", "void second"),
            snapshot: snapshot(&ledger, &a2),
        })
        .unwrap();
    // The old entry from the first tenure is not a valid snapshot for the
    // released second tenure, even though it belongs to the same slot.
    let err = ledger
        .lock_number(&LockNumberRequest {
            change: meta("r5", "wrong tenure snapshot"),
            slot_id: slot.clone(),
            snapshot: snapshot(&ledger, &a),
            expected_number: number2,
            expected_tenure: tenure2.clone(),
            reference: "wrong-tenure".into(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "NUMBER_ASSIGNMENT_CONFLICT");
    // The second tenure's own entry is accepted for the late lock.
    ledger
        .lock_number(&LockNumberRequest {
            change: meta("r6", "right tenure snapshot"),
            slot_id: slot,
            snapshot: snapshot(&ledger, &a2),
            expected_number: number2,
            expected_tenure: tenure2,
            reference: "right-tenure".into(),
        })
        .unwrap();
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn rebook_refuses_absorbed_merge_input_and_bank_dismissed_void() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "100.00");
    let split = ledger
        .split_voucher(&SplitVoucherRequest {
            change: meta("r2", "split"),
            snapshot: snapshot(&ledger, &a),
            drafts: vec![
                draft_desc("part a", "60.00", "2026-01-15"),
                draft_desc("part b", "40.00", "2026-01-15"),
            ],
            continuing_index: 0,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let p60 = VoucherId::parse(&split.created[0].id).unwrap();
    let p40 = VoucherId::parse(&split.created[1].id).unwrap();
    let merge = ledger
        .merge_vouchers(&MergeVoucherRequest {
            change: meta("r3", "merge"),
            snapshots: vec![snapshot(&ledger, &p60), snapshot(&ledger, &p40)],
            survivor_entry_id: p60.clone(),
            draft: draft_desc("merged", "100.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    // The absorbed 40 is void only as part of a merge changeset, not a
    // stand-alone void; rebooking it would duplicate 40.
    let err = ledger
        .rebook_voucher(&RebookVoucherRequest {
            change: meta("r4", "bad rebook absorbed"),
            retired: snapshot(&ledger, &p40),
            siblings: vec![snapshot(
                &ledger,
                &VoucherId::parse(&merge.created[0].id).unwrap(),
            )],
            draft: draft_doc_post("2026-01-15", "2026-01-16", "40.00"),
            missing_amount: Money::parse("40.00", eur()).unwrap(),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");

    // A bank-dismissed owner is also not a standalone void for rebook.
    let statement = ledger.attach_artifact(b"<rebook dismiss/>").unwrap();
    let entries = [aggountant_ledger::BankEventEntry {
        event_key: "bank-import:test:holvi:FI2112345600000785:REF-RB".into(),
        source_fingerprint: "fp-rb".into(),
        facts: aggountant_ledger::BankEntryFacts {
            bank_ref: "REF-RB".into(),
            bank_account: AccountId::new("1910").unwrap(),
            amount: Money::parse("25.00", eur()).unwrap(),
            bank_side: Side::Credit,
            booking_date: Date::parse("2026-01-15").unwrap(),
            value_date: None,
        },
        booking: aggountant_ledger::BankEventBooking::New {
            draft: VoucherDraft::new(
                Date::parse("2026-01-15").unwrap(),
                Date::parse("2026-01-15").unwrap(),
                "bank rebook target".into(),
                vec![
                    posting("7690", "25.00", Side::Debit),
                    posting("1910", "25.00", Side::Credit),
                ],
                Some(statement),
            )
            .unwrap(),
            not_booked_by: Vec::new(),
            not_booked_by_snapshots: Vec::new(),
            not_imported_bank_accounts: Vec::new(),
        },
    }];
    let change = meta("bank-rb-import", "import");
    let report = ledger
        .seal_bank_batch(&aggountant_ledger::BankBatch {
            artifact: statement,
            entries: &entries,
            unbooked: &[],
            backfill: &[],
            actor: &change.actor.id,
            policy_set: "fi.core.2026-01@stub",
            event_key_prefix: "bank-import:test:",
            change: Some(&change),
        })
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
    let human = VoucherChangeMeta {
        request_id: "bank-rb-dismiss".into(),
        actor: VoucherChangeActor {
            kind: "human".into(),
            id: "fictional-person".into(),
        },
        principal: "Esimerkki Oy".into(),
        reason: "dismiss".into(),
    };
    ledger
        .dismiss_bank_event(&aggountant_ledger::BankExceptionRequest {
            change: human,
            event_key: "bank-import:test:holvi:FI2112345600000785:REF-RB".into(),
            voucher: snapshot(&ledger, &owner),
        })
        .unwrap();
    let err = ledger
        .rebook_voucher(&RebookVoucherRequest {
            change: meta("r5", "bad rebook dismissed"),
            retired: snapshot(&ledger, &owner),
            siblings: vec![],
            draft: draft_doc_post("2026-01-15", "2026-01-16", "25.00"),
            missing_amount: Money::parse("25.00", eur()).unwrap(),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn manual_citation_on_locked_retired_slot_checks_slot_membership() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "10.00");
    let b = create(&ledger, "r2", "b", "20.00");
    let av = ledger.journal_voucher(&a).unwrap().unwrap();
    let slot_a = SlotId::parse(av.slot_id.as_deref().unwrap()).unwrap();
    let number_a = av.number.unwrap();
    let tenure_a = av.tenure.clone().unwrap();
    ledger
        .lock_number(&LockNumberRequest {
            change: meta("r3", "lock a"),
            slot_id: slot_a.clone(),
            snapshot: snapshot(&ledger, &a),
            expected_number: number_a,
            expected_tenure: tenure_a.clone(),
            reference: "first-lock".into(),
        })
        .unwrap();
    ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("r4", "void a"),
            snapshot: snapshot(&ledger, &a),
        })
        .unwrap();
    // Another entry's snapshot cannot be attached to a's locked slot.
    let err = ledger
        .lock_number(&LockNumberRequest {
            change: meta("r5", "wrong slot citation"),
            slot_id: slot_a.clone(),
            snapshot: snapshot(&ledger, &b),
            expected_number: number_a,
            expected_tenure: tenure_a.clone(),
            reference: "wrong-slot".into(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "STALE_BASE_VERSION");
    // a's own historical snapshot is accepted and adds citation evidence.
    let result = ledger
        .lock_number(&LockNumberRequest {
            change: meta("r6", "right slot citation"),
            slot_id: slot_a,
            snapshot: snapshot(&ledger, &a),
            expected_number: number_a,
            expected_tenure: tenure_a,
            reference: "right-slot".into(),
        })
        .unwrap();
    assert_eq!(result.number_changes[0].reason, "manual_lock_evidence");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn gated_calculations_use_live_slot_number_not_creation_rank() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "10.00");
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("r2", "edit"),
            snapshot: snapshot(&ledger, &a),
            draft: draft("12.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let fresh = VoucherId::parse(&edit.created[0].id).unwrap();
    let data = ledger.fiscal_year_data(2026).unwrap();
    assert_eq!(data.vouchers.len(), 1);
    assert_eq!(data.vouchers[0].number(), 1);
    let period = PeriodId::parse("2026-01").unwrap();
    let report = ledger
        .monthly_statements_report(&period, "Esimerkki Oy", MonthlyReportOptions::default())
        .unwrap();
    assert_eq!(report.sources.len(), 1);
    assert_eq!(
        report.sources[0].voucher_id.as_deref(),
        Some(fresh.as_str())
    );
    assert_eq!(report.sources[0].voucher_number, 0);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn signed_effect_reads_refuse_an_unverified_registry_state() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let _ = create(&ledger, "r1", "a", "10.00");
    let db = home.path().join("fiscal.sqlite");
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        "DROP TRIGGER voucher_registry_state;
         UPDATE voucher_registry SET state = 'void', version = 2;",
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    assert_eq!(
        opened.journal_signed_effects().unwrap_err().error_code(),
        "HASH_CHAIN_BROKEN"
    );
    assert_eq!(
        opened
            .journal_live_signed_effects()
            .unwrap_err()
            .error_code(),
        "HASH_CHAIN_BROKEN"
    );
}

fn test_frame_hash(tag: &str, parts: &[&[u8]]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update((tag.len() as u64).to_be_bytes());
    h.update(tag.as_bytes());
    for part in parts {
        h.update((part.len() as u64).to_be_bytes());
        h.update(part);
    }
    h.finalize().to_vec()
}

fn copy_home_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            copy_home_dir(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

fn rewrite_last_changeset(
    home: &std::path::Path,
    seq: u64,
    new_ops: &[(String, Option<String>, Vec<u8>)],
) {
    let db = home.join("fiscal.sqlite");
    let conn = Connection::open(&db).unwrap();
    let (header, prev): (Vec<u8>, Vec<u8>) = conn
        .query_row(
            "SELECT header, prev_hash FROM changeset WHERE seq = ?1",
            [seq as i64],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    conn.execute_batch(
        "DROP TRIGGER changeset_no_update;
         DROP TRIGGER changeset_op_no_delete;
         DROP TRIGGER changeset_op_no_update;",
    )
    .unwrap();
    conn.execute("DELETE FROM changeset_op WHERE cs = ?1", [seq as i64])
        .unwrap();
    let mut digests = Vec::new();
    for (idx, (kind, id, payload)) in new_ops.iter().enumerate() {
        conn.execute(
            "INSERT INTO changeset_op(cs, idx, kind, id, payload) VALUES(?1,?2,?3,?4,?5)",
            rusqlite::params![seq as i64, idx as i64, kind, id, payload],
        )
        .unwrap();
        let present = if id.is_some() {
            b"1".as_slice()
        } else {
            b"0".as_slice()
        };
        digests.push(test_frame_hash(
            "aggountant-journal-op-v1",
            &[
                kind.as_bytes(),
                present,
                id.as_deref().unwrap_or("").as_bytes(),
                payload,
            ],
        ));
    }
    let seq_bytes = seq.to_be_bytes();
    let count = (digests.len() as u64).to_be_bytes();
    let mut parts: Vec<&[u8]> = vec![&prev, &seq_bytes, &header, &count];
    for d in &digests {
        parts.push(d);
    }
    let new_hash = test_frame_hash("aggountant-journal-changeset-v1", &parts);
    conn.execute(
        "UPDATE changeset SET hash = ?1 WHERE seq = ?2",
        rusqlite::params![new_hash, seq as i64],
    )
    .unwrap();
    drop(conn);
    let cp_path = home.join("fiscal.sqlite.journal-checkpoint");
    let mut cp: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&cp_path).unwrap()).unwrap();
    cp["changeset_seq"] = serde_json::json!(seq);
    cp["changeset_head"] = serde_json::json!(hex::encode(new_hash));
    std::fs::write(&cp_path, serde_json::to_vec(&cp).unwrap()).unwrap();
}

#[test]
fn verifier_requires_reserve_release_completeness_and_immutable_locked_tenure() {
    // Omitted reservation: a live slot left unnumbered in a self-consistent log.
    let base = tempfile::tempdir().unwrap();
    let ledger = init_journal(base.path());
    let a = create(&ledger, "r1", "a", "10.00");
    drop(ledger);
    for label in ["omitted_reserve", "omitted_release", "locked_tenure_tamper"] {
        let dir = tempfile::tempdir().unwrap();
        copy_home_dir(base.path(), dir.path());
        let db = dir.path().join("fiscal.sqlite");
        let conn = Connection::open(&db).unwrap();
        let seq: u64 = conn
            .query_row("SELECT MAX(seq) FROM changeset", [], |r| r.get::<_, i64>(0))
            .unwrap() as u64;
        let ops: Vec<(String, Option<String>, Vec<u8>)> = conn
            .prepare("SELECT kind, id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx")
            .unwrap()
            .query_map([seq as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        if label == "omitted_reserve" {
            let kept = vec![ops[0].clone()];
            rewrite_last_changeset(dir.path(), seq, &kept);
            conn.execute(
                "UPDATE voucher_slot SET number = NULL, tenure_cs = NULL, tenure_idx = NULL WHERE slot_id = ?1",
                [a.as_str()],
            )
            .unwrap();
        } else if label == "omitted_release" {
            let void = ledger_void(dir.path(), &a);
            let _ = void;
            let conn = Connection::open(&db).unwrap();
            let seq: u64 = conn
                .query_row("SELECT MAX(seq) FROM changeset", [], |r| r.get::<_, i64>(0))
                .unwrap() as u64;
            let ops: Vec<(String, Option<String>, Vec<u8>)> = conn
                .prepare("SELECT kind, id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx")
                .unwrap()
                .query_map([seq as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            let release_idx = ops
                .iter()
                .position(|(kind, _, _)| kind == "number.release")
                .unwrap();
            let release_payload: serde_json::Value =
                serde_json::from_slice(&ops[release_idx].2).unwrap();
            let number = release_payload["number"].as_u64().unwrap();
            let tenure_cs = release_payload["tenure_cs"].as_u64().unwrap();
            let tenure_idx = release_payload["tenure_idx"].as_u64().unwrap();
            let mut kept = ops.clone();
            kept.remove(release_idx);
            rewrite_last_changeset(dir.path(), seq, &kept);
            conn.execute_batch("DROP TRIGGER IF EXISTS voucher_slot_immutable;")
                .unwrap();
            conn.execute(
                "UPDATE voucher_slot SET number = ?1, tenure_cs = ?2, tenure_idx = ?3, locked = 0 WHERE slot_id = ?4",
                rusqlite::params![number as i64, tenure_cs as i64, tenure_idx as i64, a.as_str()],
            )
            .unwrap();
        } else {
            // Build a locked home from scratch for this case instead of reusing base.
            drop(conn);
            let locked_home = tempfile::tempdir().unwrap();
            let ledger = init_journal(locked_home.path());
            let l = create(&ledger, "r1", "a", "10.00");
            let v = ledger.journal_voucher(&l).unwrap().unwrap();
            ledger
                .lock_number(&LockNumberRequest {
                    change: meta("lock", "lock for tamper"),
                    slot_id: SlotId::parse(v.slot_id.as_deref().unwrap()).unwrap(),
                    snapshot: snapshot(&ledger, &l),
                    expected_number: v.number.unwrap(),
                    expected_tenure: v.tenure.clone().unwrap(),
                    reference: "tamper".into(),
                })
                .unwrap();
            let void = ledger
                .void_voucher(&VoidVoucherRequest {
                    change: meta("void", "void locked"),
                    snapshot: snapshot(&ledger, &l),
                })
                .unwrap();
            drop(ledger);
            let conn = Connection::open(locked_home.path().join("fiscal.sqlite")).unwrap();
            let mut ops: Vec<(String, Option<String>, Vec<u8>)> = conn
                .prepare("SELECT kind, id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx")
                .unwrap()
                .query_map([void.changeset_seq as i64], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            let retire_idx = ops
                .iter()
                .position(|(kind, id, _)| {
                    kind == "voucher.retire" && id.as_deref() == Some(l.as_str())
                })
                .unwrap();
            let mut payload: serde_json::Value =
                serde_json::from_slice(&ops[retire_idx].2).unwrap();
            let old_tenure = payload["slot_after"]["tenure_cs"].as_u64().unwrap();
            let new_tenure = old_tenure + 1000;
            payload["slot_after"]["tenure_cs"] = serde_json::json!(new_tenure);
            let canonical = aggountant_wire::canonical_bytes(&payload).unwrap();
            ops[retire_idx].2 = canonical;
            rewrite_last_changeset(locked_home.path(), void.changeset_seq, &ops);
            conn.execute_batch("DROP TRIGGER IF EXISTS voucher_slot_immutable;")
                .unwrap();
            conn.execute(
                "UPDATE voucher_slot SET tenure_cs = ?1 WHERE slot_id = ?2",
                rusqlite::params![new_tenure as i64, l.as_str()],
            )
            .unwrap();
            drop(conn);
            let opened =
                Ledger::open_with_gate(locked_home.path(), EditableVouchersGate::Enabled).unwrap();
            let err = opened.verify_journal().unwrap_err();
            assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN", "{label}: {err}");
            continue;
        }
        drop(conn);
        let opened = Ledger::open_with_gate(dir.path(), EditableVouchersGate::Enabled).unwrap();
        let err = opened.verify_journal().unwrap_err();
        assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN", "{label}: {err}");
    }
    fn ledger_void(
        home: &std::path::Path,
        id: &VoucherId,
    ) -> aggountant_ledger::JournalChangeResult {
        let ledger = Ledger::open_with_gate(home, EditableVouchersGate::Enabled).unwrap();
        ledger
            .void_voucher(&VoidVoucherRequest {
                change: meta("void", "void for completeness"),
                snapshot: snapshot(&ledger, id),
            })
            .unwrap()
    }
}

#[test]
fn noop_edit_is_refused_and_historical_snapshot_keeps_current_tenure() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "10.00");
    let av = ledger.journal_voucher(&a).unwrap().unwrap();
    let changesets = ledger.verify_journal().unwrap().changeset_count;
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("r2", "no-op edit"),
            snapshot: snapshot(&ledger, &a),
            draft: body_of(&av).draft(),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");
    assert_eq!(ledger.verify_journal().unwrap().changeset_count, changesets);

    // Edit once in the same tenure, then cite the first snapshot for a manual
    // lock: the historical snapshot belongs to the continuing tenure.
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("r3", "edit"),
            snapshot: snapshot(&ledger, &a),
            draft: draft_with_description(&body_of(&av).draft(), "edited once"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let b = VoucherId::parse(&edit.created[0].id).unwrap();
    let bv = ledger.journal_voucher(&b).unwrap().unwrap();
    ledger
        .lock_number(&LockNumberRequest {
            change: meta("r4", "historical snapshot citation"),
            slot_id: SlotId::parse(bv.slot_id.as_deref().unwrap()).unwrap(),
            snapshot: snapshot(&ledger, &a),
            expected_number: bv.number.unwrap(),
            expected_tenure: bv.tenure.clone().unwrap(),
            reference: "paper-old-snapshot".into(),
        })
        .unwrap();
    assert_eq!(
        ledger
            .journal_voucher(&b)
            .unwrap()
            .unwrap()
            .number_status
            .as_deref(),
        Some("locked")
    );
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn undo_merge_restores_each_inputs_own_evidence_and_document_supplements() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "40.00");
    let b = create(&ledger, "r2", "b", "60.00");
    let av = ledger.journal_voucher(&a).unwrap().unwrap();
    let bv = ledger.journal_voucher(&b).unwrap().unwrap();
    let doc_a = DocumentId::parse(&av.document_id).unwrap();
    let doc_b = DocumentId::parse(&bv.document_id).unwrap();
    let e_a = Hash::parse_hex(&"aa".repeat(32)).unwrap();
    let e_b = Hash::parse_hex(&"bb".repeat(32)).unwrap();
    for (doc, id, ev) in [(&doc_a, &a, e_a), (&doc_b, &b, e_b)] {
        ledger
            .attach_evidence(&AttachEvidenceRequest {
                change: meta(&format!("ev-{}", id.as_str()), "own evidence"),
                document_id: doc.clone(),
                entry: snapshot(&ledger, id),
                evidence_hash: ev,
                reference: format!("orig-{}", id.as_str()),
            })
            .unwrap();
    }
    // Merge requires same document, so split a document first instead: create
    // document with two parts, attach per-part evidence, merge and undo.
    let home2 = tempfile::tempdir().unwrap();
    let ledger = init_journal(home2.path());
    let root = create(&ledger, "s1", "root", "100.00");
    let root_view = ledger.journal_voucher(&root).unwrap().unwrap();
    let doc = DocumentId::parse(&root_view.document_id).unwrap();
    let split = ledger
        .split_voucher(&SplitVoucherRequest {
            change: meta("s2", "split for evidence"),
            snapshot: snapshot(&ledger, &root),
            drafts: vec![
                draft_desc("part a", "40.00", "2026-01-15"),
                draft_desc("part b", "60.00", "2026-01-15"),
            ],
            continuing_index: 0,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let pa = VoucherId::parse(&split.created[0].id).unwrap();
    let pb = VoucherId::parse(&split.created[1].id).unwrap();
    let ev_a = Hash::parse_hex(&"a1".repeat(32)).unwrap();
    let ev_b = Hash::parse_hex(&"b1".repeat(32)).unwrap();
    let ev_sup = Hash::parse_hex(&"c1".repeat(32)).unwrap();
    for (id, ev, reference) in [(&pa, ev_a, "part-a-ev"), (&pb, ev_b, "part-b-ev")] {
        ledger
            .attach_evidence(&AttachEvidenceRequest {
                change: meta(&format!("ev-{}", id.as_str()), "part evidence"),
                document_id: doc.clone(),
                entry: snapshot(&ledger, id),
                evidence_hash: ev,
                reference: reference.into(),
            })
            .unwrap();
    }
    let merge = ledger
        .merge_vouchers(&MergeVoucherRequest {
            change: meta("s3", "merge parts"),
            snapshots: vec![snapshot(&ledger, &pa), snapshot(&ledger, &pb)],
            survivor_entry_id: pa.clone(),
            draft: draft_desc("merged", "100.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let merged_id = VoucherId::parse(&merge.created[0].id).unwrap();
    ledger
        .attach_evidence(&AttachEvidenceRequest {
            change: meta("s4", "document supplement after merge"),
            document_id: doc,
            entry: snapshot(&ledger, &merged_id),
            evidence_hash: ev_sup,
            reference: "supplement-after-merge".into(),
        })
        .unwrap();
    let undo = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("s5", "undo merge"),
            target_changeset_seq: merge.changeset_seq,
            target_changeset_hash: merge.changeset_hash.clone(),
        })
        .unwrap();
    assert_eq!(undo.created.len(), 2);
    let new_a = VoucherId::parse(&undo.created[0].id).unwrap();
    let new_b = VoucherId::parse(&undo.created[1].id).unwrap();
    let ev_of = |id: &VoucherId| -> Vec<String> {
        ledger.list_journal_history().unwrap();
        // read evidence through the document view and filter by entry id
        let doc_id =
            DocumentId::parse(&ledger.journal_voucher(id).unwrap().unwrap().document_id).unwrap();
        ledger
            .journal_document(&doc_id)
            .unwrap()
            .unwrap()
            .evidence
            .into_iter()
            .filter(|e| e.entry_id == id.as_str())
            .map(|e| e.reference)
            .collect()
    };
    assert_eq!(ev_of(&new_a), vec!["part-a-ev", "supplement-after-merge"]);
    assert_eq!(ev_of(&new_b), vec!["part-b-ev", "supplement-after-merge"]);
    assert!(ledger.verify_journal().unwrap().ok);
    let _ = (ledger, av, bv);
}

#[test]
fn rebook_refuses_a_draft_that_adds_a_correction_link() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "r1", "a", "40.00");
    let target = create(&ledger, "r2", "t", "5.00");
    ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("r3", "void"),
            snapshot: snapshot(&ledger, &a),
        })
        .unwrap();
    let bad = draft_doc_post("2026-01-15", "2026-01-16", "40.00")
        .with_corrects(snapshot(&ledger, &target))
        .unwrap();
    let err = ledger
        .rebook_voucher(&RebookVoucherRequest {
            change: meta("r4", "rebook with correction link"),
            retired: snapshot(&ledger, &a),
            siblings: vec![],
            draft: bad,
            missing_amount: Money::parse("40.00", eur()).unwrap(),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");
    assert!(ledger.verify_journal().unwrap().ok);
}
