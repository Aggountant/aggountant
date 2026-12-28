//! R5: process references, dependency protection, journal year attribution and
//! year seal, rebooking/supplemental evidence and the legacy/journal figure tie.

use aggountant_domain::PolicySet;
use aggountant_ledger::{
    AttachEvidenceRequest, CreateProcessVoucherRequest, CreateVoucherRequest, EditVoucherRequest,
    EditableVouchersGate, JournalAttributionRequest, Ledger, MergeVoucherRequest,
    PeriodCloseApproval, ProcessBinding, ProcessDependencyKind, ProcessDependencySpec,
    RebookVoucherRequest, SplitVoucherRequest, UndoChangesetRequest, VoidVoucherRequest,
    VoucherChangeActor, VoucherChangeMeta,
};
use aggountant_model::{
    AccountId, Currency, Date, DocumentId, Hash, Money, PeriodId, Posting, Side, VoucherDraft,
    VoucherId, VoucherSnapshot,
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
    draft_desc("Synthetic purchase", amount, date)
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
fn snapshot(ledger: &Ledger, id: &VoucherId) -> VoucherSnapshot {
    let view = ledger.journal_voucher(id).unwrap().unwrap();
    VoucherSnapshot::new(
        VoucherId::parse(&view.id).unwrap(),
        view.version,
        Hash::parse_hex(&view.content_hash).unwrap(),
    )
    .unwrap()
}
fn create_generic(ledger: &Ledger, rid: &str, key: &str, amount: &str, date: &str) -> VoucherId {
    let result = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta(rid, "create synthetic"),
            draft: draft(amount, date),
            natural_keys: vec![key.into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap();
    VoucherId::parse(&result.created[0].id).unwrap()
}
fn seal_all_quarters(ledger: &Ledger, year: i32) {
    for q in 1..=4 {
        let p = PeriodId::new(year, q).unwrap();
        let run = format!("close-{year}-q{q}");
        let auth = ledger.begin_close(&p, &run, "test").unwrap();
        if ledger.journal_enabled() {
            let approval: PeriodCloseApproval = ledger.period_close_approval(&p).unwrap();
            ledger
                .seal_period_with_approval(
                    &p,
                    &auth,
                    &approval,
                    &meta(&format!("seal-{year}-q{q}"), "close"),
                )
                .unwrap();
        } else {
            ledger.seal_period(&p, &auth, "test").unwrap();
        }
    }
}

#[test]
fn process_effect_is_atomic_protected_and_completed_by_run_key() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let req = CreateProcessVoucherRequest {
        change: meta("proc-1", "process voucher"),
        draft: draft("100.00", "2026-01-15"),
        natural_keys: vec!["capture:2026:abc".into()],
        producer: "process:capture-receipt".into(),
        policy_set: PolicySet::default(),
        source_fingerprint: None,
        binding: ProcessBinding {
            run_id: "run-1".into(),
            effect_key: "seal-voucher".into(),
            resume_key: "capture:2026:abc".into(),
            kind: "capture-receipt".into(),
            dependencies: vec![ProcessDependencySpec {
                id: "obligation:obl-run-1".into(),
                kind: ProcessDependencyKind::Obligation,
                reference: "obligation obl-run-1 (ajopaivakirja-missing, period 2026-Q1)".into(),
            }],
        },
    };
    let outcome = ledger.create_process_voucher(&req).unwrap();
    assert!(outcome.posted);
    assert!(!outcome.replayed);
    assert_eq!(outcome.current_entries.len(), 1);
    let id = VoucherId::parse(&outcome.current_entries[0].id).unwrap();
    assert!(ledger.verify_journal().unwrap().ok);

    // Pending process effect and open obligation both refuse generic changes,
    // and the refusal names the run and obligation with a way forward.
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("edit-1", "try edit"),
            snapshot: snapshot(&ledger, &id),
            draft: draft("120.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    let text = err.to_string();
    assert!(text.contains("run-1"), "{text}");
    assert!(text.contains("pending effect"), "{text}");
    assert!(text.contains("resume run run-1"), "{text}");
    for result in [
        ledger
            .void_voucher(&VoidVoucherRequest {
                change: meta("void-1", "try void"),
                snapshot: snapshot(&ledger, &id),
            })
            .err(),
        ledger
            .split_voucher(&SplitVoucherRequest {
                change: meta("split-1", "try split"),
                snapshot: snapshot(&ledger, &id),
                drafts: vec![draft("40.00", "2026-01-15"), draft("60.00", "2026-01-15")],
                continuing_index: 0,
                policy_set: PolicySet::default(),
            })
            .err(),
    ] {
        let err = result.expect("change must refuse");
        assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
        assert!(err.to_string().contains("run-1"), "{err}");
    }

    // Complete the pending effect: the completed run no longer protects the
    // voucher by itself; the open obligation still does.
    ledger
        .complete_process_effect(
            &meta("complete-1", "complete"),
            "run-1",
            "seal-voucher",
            Some("capture:2026:abc"),
        )
        .unwrap();
    assert!(ledger.verify_journal().unwrap().ok);
    // Exact repeat of completion replays without a new changeset.
    let before = ledger.verify_journal().unwrap().changeset_seq;
    ledger
        .complete_process_effect(
            &meta("complete-2", "complete again"),
            "run-1",
            "seal-voucher",
            Some("capture:2026:abc"),
        )
        .unwrap();
    assert_eq!(ledger.verify_journal().unwrap().changeset_seq, before);

    let err = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("void-2", "try void"),
            snapshot: snapshot(&ledger, &id),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_STATEMENT_REQUIRED");
    assert!(err.to_string().contains("obl-run-1"), "{err}");
    assert!(!err.to_string().contains("process effect"), "{err}");

    // Releasing the obligation removes the last blocker: the completed run
    // does not protect its output, so a normal edit succeeds.
    ledger
        .release_process_dependency(
            &meta("release-1", "resolve obligation"),
            "obligation:obl-run-1",
        )
        .unwrap();
    assert!(ledger.verify_journal().unwrap().ok);
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("edit-2", "edit after completion"),
            snapshot: snapshot(&ledger, &id),
            draft: draft("130.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    assert_eq!(edit.created.len(), 1);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn repeated_process_key_after_generic_edit_reports_current_entries_without_reposting() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let original = create_generic(
        &ledger,
        "c1",
        "voucher-match:bank:t1",
        "100.00",
        "2026-01-15",
    );
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("e1", "edit generic"),
            snapshot: snapshot(&ledger, &original),
            draft: draft("120.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let current = VoucherId::parse(&edit.created[0].id).unwrap();
    let seq_before = ledger.verify_journal().unwrap().changeset_seq;
    let outcome = ledger
        .create_process_voucher(&CreateProcessVoucherRequest {
            change: meta("p1", "repeated hunt"),
            draft: draft("100.00", "2026-01-15"),
            natural_keys: vec!["voucher-match:bank:t1".into()],
            producer: "process:hunt-receipts".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
            binding: ProcessBinding {
                run_id: "run-2".into(),
                effect_key: "seal:bank:t1".into(),
                resume_key: "voucher-match:bank:t1".into(),
                kind: "hunt-receipts".into(),
                dependencies: Vec::new(),
            },
        })
        .unwrap();
    assert!(!outcome.posted);
    assert!(outcome.replayed);
    assert_eq!(ledger.verify_journal().unwrap().changeset_seq, seq_before);
    assert_eq!(outcome.original.id, original.as_str());
    assert_eq!(outcome.original.state, "void");
    assert_eq!(outcome.current_entries.len(), 1);
    assert_eq!(outcome.current_entries[0].id, current.as_str());
    assert!(outcome.retired);
    let lookup = ledger
        .journal_lookup_key("voucher-match:bank:t1")
        .unwrap()
        .unwrap();
    assert_eq!(lookup.current_entries[0].id, current.as_str());
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn rebook_one_missing_part_once_and_undo_carries_late_evidence() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let v100 = create_generic(&ledger, "r1", "keys:100", "100.00", "2026-01-15");
    let split = ledger
        .split_voucher(&SplitVoucherRequest {
            change: meta("r2", "split 100"),
            snapshot: snapshot(&ledger, &v100),
            drafts: vec![
                draft_desc("part a", "60.00", "2026-01-15"),
                draft_desc("part b", "40.00", "2026-01-15"),
            ],
            continuing_index: 0,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let part_a = split.created[0].id.clone();
    let part_b = VoucherId::parse(&split.created[1].id).unwrap();
    let void = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("r3", "mistaken void of part b"),
            snapshot: snapshot(&ledger, &part_b),
        })
        .unwrap();
    let retired = snapshot(&ledger, &part_b);
    let sibling = snapshot(&ledger, &VoucherId::parse(&part_a).unwrap());
    let d16 = Date::parse("2026-01-16").unwrap();
    let rebook_draft = VoucherDraft::new(
        Date::parse("2026-01-15").unwrap(),
        d16,
        "part b".into(),
        vec![
            posting("7690", "40.00", Side::Debit),
            posting("1910", "40.00", Side::Credit),
        ],
        None,
    )
    .unwrap();
    let rebooked = ledger
        .rebook_voucher(&RebookVoucherRequest {
            change: meta("r4", "rebook missing part b"),
            retired: retired.clone(),
            siblings: vec![sibling],
            draft: rebook_draft,
            missing_amount: Money::parse("40.00", eur()).unwrap(),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    assert_eq!(rebooked.created.len(), 1);
    assert_eq!(rebooked.created[0].number, Some(3));
    // The void cannot be rebooked twice.
    let err = ledger
        .rebook_voucher(&RebookVoucherRequest {
            change: meta("r5", "second rebook"),
            retired,
            siblings: vec![],
            draft: {
                let d17 = Date::parse("2026-01-17").unwrap();
                VoucherDraft::new(
                    Date::parse("2026-01-15").unwrap(),
                    d17,
                    "part b".into(),
                    vec![
                        posting("7690", "40.00", Side::Debit),
                        posting("1910", "40.00", Side::Credit),
                    ],
                    None,
                )
                .unwrap()
            },
            missing_amount: Money::parse("40.00", eur()).unwrap(),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");
    // Original key reports both live parts, never the retired void.
    let lookup = ledger.journal_lookup_key("keys:100").unwrap().unwrap();
    let live: Vec<String> = lookup
        .current_entries
        .iter()
        .map(|v| v.id.clone())
        .collect();
    assert!(live.contains(&part_a));
    assert!(live.contains(&rebooked.created[0].id));
    assert!(!live.contains(&part_b.to_string()));
    let _ = void;
    assert!(ledger.verify_journal().unwrap().ok);

    // Undo after late evidence: create, edit, attach later evidence to the new
    // output, then undo the edit; recreated prior input carries the supplement.
    let a = create_generic(&ledger, "u1", "undo:key", "50.00", "2026-01-15");
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("u2", "edit before undo"),
            snapshot: snapshot(&ledger, &a),
            draft: draft("55.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let b = VoucherId::parse(&edit.created[0].id).unwrap();
    let doc = DocumentId::parse(&edit.created[0].document_id).unwrap();
    let evidence = Hash::parse_hex(&"ab".repeat(32)).unwrap();
    ledger
        .attach_evidence(&AttachEvidenceRequest {
            change: meta("u3", "late supporting evidence"),
            document_id: doc.clone(),
            entry: snapshot(&ledger, &b),
            evidence_hash: evidence,
            reference: "late-receipt".into(),
        })
        .unwrap();
    let undo = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("u4", "undo edit"),
            target_changeset_seq: edit.changeset_seq,
            target_changeset_hash: edit.changeset_hash.clone(),
        })
        .unwrap();
    let restored = VoucherId::parse(&undo.created[0].id).unwrap();
    let doc_view = ledger.journal_document(&doc).unwrap().unwrap();
    assert!(doc_view
        .evidence
        .iter()
        .any(|e| e.entry_id == restored.as_str() && e.reference == "late-receipt"));
    // The original creation can still be undone with the supplement preserved.
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn journal_attribution_is_id_unique_across_sources_and_seals_year_like_legacy() {
    fn books(ledger: &Ledger, journal: bool) {
        let cap = create_on(
            ledger,
            "cap",
            "5000.00",
            "2026-01-05",
            "1910",
            "2000",
            journal,
        );
        let sale = create_on(
            ledger,
            "sale",
            "10000.00",
            "2026-03-31",
            "1910",
            "3000",
            journal,
        );
        let exp = create_on(
            ledger,
            "exp",
            "2000.00",
            "2026-06-30",
            "7690",
            "1910",
            journal,
        );
        let adj = create_on(
            ledger,
            "adj",
            "500.00",
            "2027-01-10",
            "7690",
            "1910",
            journal,
        );
        seal_all_quarters(ledger, 2026);
        if journal {
            let adj_view = ledger
                .list_journal_live()
                .unwrap()
                .into_iter()
                .find(|v| v.number == Some(adj))
                .unwrap();
            let adj_id = VoucherId::parse(&adj_view.id).unwrap();
            let snap = snapshot(ledger, &adj_id);
            ledger
                .attribute_journal_voucher(&JournalAttributionRequest {
                    change: meta("attr-1", "attribute 2027 adjustment to 2026"),
                    entry: snap,
                    effective_year: 2026,
                    run_id: "cy-2026".into(),
                    actor: "process:close-year".into(),
                })
                .unwrap();
            // Same attribution repeats without a new changeset or second row.
            let seq_before = ledger.verify_journal().unwrap().changeset_seq;
            let outcome = ledger
                .attribute_journal_voucher(&JournalAttributionRequest {
                    change: meta("attr-2", "repeat"),
                    entry: snapshot(ledger, &adj_id),
                    effective_year: 2026,
                    run_id: "cy-2026".into(),
                    actor: "process:close-year".into(),
                })
                .unwrap();
            assert!(outcome.replayed);
            assert_eq!(ledger.verify_journal().unwrap().changeset_seq, seq_before);
        } else {
            ledger
                .attribute_adjustment(adj, 2026, "cy-2026", "process:close-year")
                .unwrap();
        }
        ledger
            .seal_year(
                2026,
                &"a".repeat(64),
                &Default::default(),
                "cy-2026",
                "test",
            )
            .unwrap();
        let _ = (cap, sale, exp);
    }
    fn create_on(
        ledger: &Ledger,
        key: &str,
        amount: &str,
        date: &str,
        debit: &str,
        credit: &str,
        journal: bool,
    ) -> u64 {
        let d = Date::parse(date).unwrap();
        let body = VoucherDraft::new(
            d,
            d,
            format!("Synthetic {key}"),
            vec![
                posting(debit, amount, Side::Debit),
                posting(credit, amount, Side::Credit),
            ],
            None,
        )
        .unwrap();
        if journal {
            let result = ledger
                .create_voucher(&CreateVoucherRequest {
                    change: meta(key, "create"),
                    draft: body,
                    natural_keys: vec![key.into()],
                    producer: "voucher".into(),
                    policy_set: PolicySet::default(),
                    source_fingerprint: None,
                })
                .unwrap();
            result.created[0].number.unwrap()
        } else {
            ledger
                .seal(
                    &body,
                    &aggountant_ledger::SealRequest {
                        natural_key: key.into(),
                        actor: "test".into(),
                        policy_set: PolicySet::default(),
                    },
                )
                .unwrap()
                .number
        }
    }

    let legacy_home = tempfile::tempdir().unwrap();
    let legacy = Ledger::init(legacy_home.path()).unwrap();
    books(&legacy, false);
    let legacy_hash = legacy
        .close_package_hash_for_year(2026, "fi.core.2026-01@stub", &"b".repeat(64))
        .unwrap();
    let legacy_data = legacy.fiscal_year_data(2026).unwrap();
    let legacy_amounts: Vec<String> = legacy_data
        .vouchers
        .iter()
        .map(|v| v.postings()[0].amount.amount_str().to_string())
        .collect();

    let journal_home = tempfile::tempdir().unwrap();
    let journal = init_journal(journal_home.path());
    books(&journal, true);
    let journal_hash = journal
        .close_package_hash_for_year(2026, "fi.core.2026-01@stub", &"b".repeat(64))
        .unwrap();
    let journal_data = journal.fiscal_year_data(2026).unwrap();
    let journal_amounts: Vec<String> = journal_data
        .vouchers
        .iter()
        .map(|v| v.postings()[0].amount.amount_str().to_string())
        .collect();
    assert_eq!(journal_hash, legacy_hash);
    assert_eq!(journal_amounts, legacy_amounts);
    assert_eq!(journal_data.vouchers.len(), 4);
    assert!(journal.verify_journal().unwrap().ok);
    // A different year is refused and changes only the rejection log.
    let adj = journal
        .list_journal_live()
        .unwrap()
        .into_iter()
        .max_by_key(|v| v.number)
        .unwrap();
    let err = journal
        .attribute_journal_voucher(&JournalAttributionRequest {
            change: meta("attr-different", "try other year"),
            entry: VoucherSnapshot::new(
                VoucherId::parse(&adj.id).unwrap(),
                adj.version,
                Hash::parse_hex(&adj.content_hash).unwrap(),
            )
            .unwrap(),
            effective_year: 2025,
            run_id: "other".into(),
            actor: "test".into(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "IDEMPOTENCY_KEY_REUSE");
    assert!(journal.verify_journal().unwrap().ok);

    // Tampering in the journal attribution projection is refused.
    fn copy_home(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let src = entry.path();
            let dst = to.join(entry.file_name());
            if src.is_dir() {
                copy_home(&src, &dst);
            } else if src.is_file() {
                std::fs::copy(&src, &dst).unwrap();
            }
        }
    }
    let tampered = tempfile::tempdir().unwrap();
    copy_home(journal_home.path(), tampered.path());
    let conn = Connection::open(tampered.path().join("fiscal.sqlite")).unwrap();
    conn.execute_batch(
        "DROP TRIGGER journal_attribution_no_update;
         UPDATE journal_attribution SET effective_year = 2025;",
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(tampered.path(), EditableVouchersGate::Enabled).unwrap();
    assert!(opened.verify_journal().is_err());
}

#[test]
fn payroll_keys_are_protected_and_context_reports_current_entries() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let key = "hourly-pay:ref-1:accrual";
    let draft_a = draft("100.00", "2026-01-15");
    let result = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta("pay1", "payroll accrual"),
            draft: draft_a.clone(),
            natural_keys: vec![key.into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap();
    let id = VoucherId::parse(&result.created[0].id).unwrap();
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("pay2", "try edit payroll"),
            snapshot: snapshot(&ledger, &id),
            draft: draft("110.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    assert!(err.to_string().contains(key), "{err}");

    let context = Ledger::voucher_proposal_context(home.path()).unwrap();
    let view = context.sealed_key(key).unwrap().unwrap();
    assert_eq!(view.current_entries.len(), 1);
    assert_eq!(view.current_entries[0].id, id.as_str());
    assert_eq!(context.sealed_number(key).unwrap(), Some(1));
    assert_eq!(context.check_seal(&draft_a, key).unwrap(), Some(1));

    // A generic key edited 1:1 still resolves to the edited entry, never the
    // retired original.
    let generic = "hourly-pay-other:ref-2:accrual";
    let original = create_generic(&ledger, "g1", generic, "60.00", "2026-01-15");
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("g2", "edit generic"),
            snapshot: snapshot(&ledger, &original),
            draft: draft("65.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let current = edit.created[0].id.clone();
    let view = context.sealed_key(generic).unwrap().unwrap();
    assert_eq!(view.current_entries[0].id, current);
    assert_eq!(view.original_entry_id, original.as_str());
    assert!(view.retired);
    assert_eq!(context.sealed_number(generic).unwrap(), Some(2));
    assert_eq!(
        context
            .check_seal(&draft("60.00", "2026-01-15"), generic)
            .unwrap(),
        Some(2)
    );
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn attachments_are_indexed_across_live_parts_of_a_document() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement = ledger.attach_artifact(b"<synthetic receipt/>").unwrap();
    let d = Date::parse("2026-01-15").unwrap();
    let with_attachment = VoucherDraft::new(
        d,
        d,
        "receipt with attachment".into(),
        vec![
            posting("7690", "100.00", Side::Debit),
            posting("1910", "100.00", Side::Credit),
        ],
        Some(statement),
    )
    .unwrap();
    let result = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta("a1", "receipt"),
            draft: with_attachment,
            natural_keys: vec!["receipt:split".into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap();
    let id = VoucherId::parse(&result.created[0].id).unwrap();
    let d0 = Date::parse("2026-01-15").unwrap();
    let part_a = VoucherDraft::new(
        d0,
        d0,
        "part a".into(),
        vec![
            posting("7690", "60.00", Side::Debit),
            posting("1910", "60.00", Side::Credit),
        ],
        Some(statement),
    )
    .unwrap();
    let part_b = VoucherDraft::new(
        d0,
        d0,
        "part b".into(),
        vec![
            posting("7690", "40.00", Side::Debit),
            posting("1910", "40.00", Side::Credit),
        ],
        None,
    )
    .unwrap();
    let split = ledger
        .split_voucher(&SplitVoucherRequest {
            change: meta("a2", "split receipt"),
            snapshot: snapshot(&ledger, &id),
            drafts: vec![part_a, part_b],
            continuing_index: 0,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let mut wanted = std::collections::BTreeSet::new();
    wanted.insert(statement);
    let found = ledger.vouchers_attaching(&wanted).unwrap();
    let numbers = found.get(&statement).unwrap();
    assert_eq!(numbers.len(), 2, "{numbers:?}");
    let mut expected: Vec<u64> = split.created.iter().map(|v| v.number.unwrap()).collect();
    expected.sort_unstable();
    assert_eq!(numbers, &expected);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn journal_fiscal_year_definition_replays_and_verifies() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let start = Date::parse("2026-07-01").unwrap();
    let end = Date::parse("2027-06-30").unwrap();
    let first = ledger.define_fiscal_year(start, end, "test").unwrap();
    assert!(!first.replayed);
    assert_eq!(first.year, 2027);
    assert_eq!(first.start, start);
    assert_eq!(first.end, end);
    assert!(ledger.verify_journal().unwrap().ok);
    let again = ledger.define_fiscal_year(start, end, "test").unwrap();
    assert!(again.replayed);
    assert_eq!(
        ledger.fiscal_calendar().unwrap().year(2027).unwrap().end(),
        end
    );
    // An 18-month+ definition is refused.
    let bad = ledger
        .define_fiscal_year(
            Date::parse("2028-01-01").unwrap(),
            Date::parse("2029-07-02").unwrap(),
            "test",
        )
        .unwrap_err();
    assert_eq!(bad.error_code(), "INVALID_FISCAL_YEAR");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn permanent_dependencies_cannot_be_released() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let key = "hourly-pay:ref-release:accrual";
    let result = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta("rel-1", "payroll accrual"),
            draft: draft("100.00", "2026-01-15"),
            natural_keys: vec![key.into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap();
    let id = result.created[0].id.clone();
    let before = ledger.verify_journal().unwrap().changeset_seq;
    let err = ledger
        .release_process_dependency(
            &meta("rel-2", "try release payroll"),
            &format!("payroll:{id}:0"),
        )
        .unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CHANGE_REQUEST");
    assert_eq!(ledger.verify_journal().unwrap().changeset_seq, before);
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("rel-3", "still protected"),
            snapshot: snapshot(&ledger, &VoucherId::parse(&id).unwrap()),
            draft: draft("110.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");

    let v = create_generic(&ledger, "rel-4", "plain:release", "80.00", "2026-01-15");
    ledger
        .attribute_journal_voucher(&JournalAttributionRequest {
            change: meta("rel-5", "attribute"),
            entry: snapshot(&ledger, &v),
            effective_year: 2026,
            run_id: "cy".into(),
            actor: "test".into(),
        })
        .unwrap();
    let err = ledger
        .release_process_dependency(
            &meta("rel-6", "try release attribution"),
            &format!("attribution:{v}"),
        )
        .unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CHANGE_REQUEST");
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("rel-7", "still attributed"),
            snapshot: snapshot(&ledger, &v),
            draft: draft("90.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn process_reuse_records_a_new_dependency_atomically_on_the_current_entry() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let original = create_generic(
        &ledger,
        "reuse-c1",
        "voucher-match:bank:reuse",
        "100.00",
        "2026-01-15",
    );
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("reuse-e1", "edit generic"),
            snapshot: snapshot(&ledger, &original),
            draft: draft("120.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let current = VoucherId::parse(&edit.created[0].id).unwrap();
    let before = ledger.verify_journal().unwrap().changeset_seq;
    let outcome = ledger
        .create_process_voucher(&CreateProcessVoucherRequest {
            change: meta("reuse-p1", "hunt reuse"),
            draft: draft("100.00", "2026-01-15"),
            natural_keys: vec!["voucher-match:bank:reuse".into()],
            producer: "process:hunt-receipts".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
            binding: ProcessBinding {
                run_id: "hunt-run".into(),
                effect_key: "seal:bank:reuse".into(),
                resume_key: "voucher-match:bank:reuse".into(),
                kind: "hunt-receipts".into(),
                dependencies: vec![ProcessDependencySpec {
                    id: "matched-receipt:voucher-match:bank:reuse".into(),
                    kind: ProcessDependencyKind::MatchedReceipt,
                    reference: "intake candidate voucher-match:bank:reuse of run hunt-run".into(),
                }],
            },
        })
        .unwrap();
    assert!(!outcome.posted);
    assert!(outcome.replayed);
    assert_eq!(outcome.current_entries[0].id, current.as_str());
    assert_eq!(ledger.verify_journal().unwrap().changeset_seq, before + 1);
    let err = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("reuse-void", "matched receipt cannot be removed"),
            snapshot: snapshot(&ledger, &current),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    assert!(
        err.to_string().contains("voucher-match:bank:reuse"),
        "{err}"
    );
    // Completing the adopted run effect succeeds.
    ledger
        .complete_process_effect(
            &meta("reuse-complete", "complete adopted"),
            "hunt-run",
            "seal:bank:reuse",
            Some("voucher-match:bank:reuse"),
        )
        .unwrap();
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn two_non_calendar_definitions_then_a_calendar_quarter_close_still_verify() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    ledger
        .define_fiscal_year(
            Date::parse("2026-07-01").unwrap(),
            Date::parse("2027-06-30").unwrap(),
            "test",
        )
        .unwrap();
    ledger
        .define_fiscal_year(
            Date::parse("2027-07-01").unwrap(),
            Date::parse("2028-12-31").unwrap(),
            "test",
        )
        .unwrap();
    let period = PeriodId::new(2029, 1).unwrap();
    ledger
        .begin_close(&period, "close-2029-q1", "test")
        .unwrap();
    assert!(ledger.verify_journal().unwrap().ok);
}

fn dep_spec(id: &str, kind: ProcessDependencyKind, reference: &str) -> ProcessDependencySpec {
    ProcessDependencySpec {
        id: id.into(),
        kind,
        reference: reference.into(),
    }
}

fn process_voucher(
    ledger: &Ledger,
    rid: &str,
    key: &str,
    run: &str,
    effect: &str,
    d: VoucherDraft,
    deps: Vec<ProcessDependencySpec>,
) -> VoucherId {
    let outcome = ledger
        .create_process_voucher(&CreateProcessVoucherRequest {
            change: meta(rid, "process voucher"),
            draft: d,
            natural_keys: vec![key.into()],
            producer: "process:test".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
            binding: ProcessBinding {
                run_id: run.into(),
                effect_key: effect.into(),
                resume_key: key.into(),
                kind: "test".into(),
                dependencies: deps,
            },
        })
        .unwrap();
    assert!(outcome.posted);
    VoucherId::parse(&outcome.current_entries[0].id).unwrap()
}

fn complete(ledger: &Ledger, rid: &str, run: &str, effect: &str, key: &str) {
    ledger
        .complete_process_effect(
            &meta(rid, "complete process effect"),
            run,
            effect,
            Some(key),
        )
        .unwrap();
}

fn draft_with(
    account: &str,
    description: &str,
    amount: &str,
    date: &str,
    attachment: Option<Hash>,
    buyer_vat_id: Option<&str>,
) -> VoucherDraft {
    let d = Date::parse(date).unwrap();
    let draft = VoucherDraft::new(
        d,
        d,
        description.into(),
        vec![
            posting(account, amount, Side::Debit),
            posting("1910", amount, Side::Credit),
        ],
        attachment,
    )
    .unwrap();
    match buyer_vat_id {
        Some(id) => draft.with_buyer_vat_id(id.into()).unwrap(),
        None => draft,
    }
}

#[test]
fn pending_effect_alone_protects_and_completed_run_does_not() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let id = process_voucher(
        &ledger,
        "p1",
        "capture:2026:pending",
        "run-pending",
        "seal-voucher",
        draft("100.00", "2026-01-15"),
        Vec::new(),
    );
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("p2", "edit while pending"),
            snapshot: snapshot(&ledger, &id),
            draft: draft("110.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    assert!(err.to_string().contains("run-pending"), "{err}");
    assert!(err.to_string().contains("resume run run-pending"), "{err}");

    complete(
        &ledger,
        "p3",
        "run-pending",
        "seal-voucher",
        "capture:2026:pending",
    );
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("p4", "edit after completion"),
            snapshot: snapshot(&ledger, &id),
            draft: draft("110.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    assert_eq!(edit.created.len(), 1);
    assert_eq!(edit.created[0].number, Some(1));
    let lookup = ledger
        .journal_lookup_key("capture:2026:pending")
        .unwrap()
        .unwrap();
    assert_eq!(lookup.current_entries[0].id, edit.created[0].id);
    assert!(lookup.retired);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn edit_moves_obligation_receipt_evidence_bank_link_and_key_then_undo_restores() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let statement = ledger
        .attach_artifact(b"<synthetic receipt for edit/>")
        .unwrap();
    let bank_artifact = ledger
        .attach_artifact(b"<synthetic statement for bank match/>")
        .unwrap();
    let key = "capture:2026:edit-key";
    let run = "run-edit";
    let intake_id = "voucher-match:FI2112345600000785:t1";
    let id = process_voucher(
        &ledger,
        "e1",
        key,
        run,
        "seal-voucher",
        draft_with(
            "7690",
            "Synthetic purchase",
            "100.00",
            "2026-01-15",
            Some(statement),
            None,
        ),
        vec![
            dep_spec(
                "obligation:obl-run-edit",
                ProcessDependencyKind::Obligation,
                "obligation obl-run-edit (synthetic, period 2026-Q1)",
            ),
            dep_spec(
                &format!("matched-receipt:{intake_id}"),
                ProcessDependencyKind::MatchedReceipt,
                &format!("intake candidate {intake_id} of run run-hunt"),
            ),
        ],
    );
    // A late evidence row must follow too.
    let late = Hash::parse_hex(&"cd".repeat(32)).unwrap();
    let doc =
        DocumentId::parse(&ledger.journal_voucher(&id).unwrap().unwrap().document_id).unwrap();
    ledger
        .attach_evidence(&AttachEvidenceRequest {
            change: meta("e-ev", "late evidence"),
            document_id: doc.clone(),
            entry: snapshot(&ledger, &id),
            evidence_hash: late,
            reference: "late-receipt".into(),
        })
        .unwrap();
    // Bind a bank event to this exact voucher.
    let facts = aggountant_ledger::BankEntryFacts {
        bank_ref: "REF-EDIT".into(),
        bank_account: AccountId::new("1910").unwrap(),
        amount: Money::parse("100.00", eur()).unwrap(),
        bank_side: Side::Credit,
        booking_date: Date::parse("2026-01-15").unwrap(),
        value_date: None,
    };
    let event_key = "bank-import:test:holvi:FI2112345600000785:REF-EDIT".to_string();
    let entries = [aggountant_ledger::BankEventEntry {
        event_key: event_key.clone(),
        source_fingerprint: "fp-edit".into(),
        facts,
        booking: aggountant_ledger::BankEventBooking::ExistingSnapshot {
            snapshot: snapshot(&ledger, &id),
        },
    }];
    let bank_change = meta("e-bank", "bind bank event");
    let batch = aggountant_ledger::BankBatch {
        artifact: bank_artifact,
        entries: &entries,
        unbooked: &[],
        backfill: &[],
        actor: &bank_change.actor.id,
        policy_set: "fi.core.2026-01@stub",
        event_key_prefix: "bank-import:test:",
        change: Some(&bank_change),
    };
    let report = ledger.seal_bank_batch(&batch).unwrap();
    assert!(report.written);
    assert_eq!(
        report.results[0].outcome,
        aggountant_ledger::BankEventOutcome::BoundExistingVoucher
    );

    complete(&ledger, "e-comp", run, "seal-voucher", key);
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("e2", "fix account and description"),
            snapshot: snapshot(&ledger, &id),
            draft: draft_with(
                "7010",
                "Synthetic corrected purchase",
                "100.00",
                "2026-01-15",
                Some(statement),
                None,
            ),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let new_id = VoucherId::parse(&edit.created[0].id).unwrap();
    assert_eq!(edit.created[0].number, Some(1));
    assert_eq!(edit.created[0].slot_id.as_deref(), Some(id.as_str()));
    for dep_id in [
        "obligation:obl-run-edit".to_string(),
        format!("matched-receipt:{intake_id}"),
    ] {
        let dep = ledger.journal_dependency(&dep_id).unwrap().unwrap();
        assert_eq!(dep.state, "open");
        assert_eq!(dep.entry_id, new_id.as_str());
        assert_eq!(dep.document_id, doc.as_str());
        assert_eq!(dep.last_cs, edit.changeset_seq);
    }
    let doc_view = ledger.journal_document(&doc).unwrap().unwrap();
    assert!(doc_view
        .evidence
        .iter()
        .any(|e| e.entry_id == new_id.as_str() && e.reference == "late-receipt"));
    let event = ledger.journal_bank_event(&event_key).unwrap().unwrap();
    assert_eq!(event.voucher_id.as_deref(), Some(new_id.as_str()));
    let lookup = ledger.journal_lookup_key(key).unwrap().unwrap();
    assert_eq!(lookup.current_entries[0].id, new_id.as_str());
    assert!(ledger.verify_journal().unwrap().ok);

    // Undo restores the old entry and moves the dependencies, evidence and bank
    // link to the fresh restoration (never back to the retired ID).
    let undo = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("e3", "undo edit"),
            target_changeset_seq: edit.changeset_seq,
            target_changeset_hash: edit.changeset_hash.clone(),
        })
        .unwrap();
    let restored = VoucherId::parse(&undo.created[0].id).unwrap();
    for dep_id in [
        "obligation:obl-run-edit".to_string(),
        format!("matched-receipt:{intake_id}"),
    ] {
        let dep = ledger.journal_dependency(&dep_id).unwrap().unwrap();
        assert_eq!(dep.state, "open");
        assert_eq!(dep.entry_id, restored.as_str());
        assert_eq!(dep.last_cs, undo.changeset_seq);
    }
    let event = ledger.journal_bank_event(&event_key).unwrap().unwrap();
    assert_eq!(event.voucher_id.as_deref(), Some(restored.as_str()));
    let doc_view = ledger.journal_document(&doc).unwrap().unwrap();
    assert!(doc_view
        .evidence
        .iter()
        .any(|e| e.entry_id == restored.as_str() && e.reference == "late-receipt"));
    let lookup = ledger.journal_lookup_key(key).unwrap().unwrap();
    assert_eq!(lookup.current_entries[0].id, restored.as_str());
    let body = ledger.journal_voucher(&restored).unwrap().unwrap();
    assert!(body.body_string_contains("7690"));
    assert!(ledger.verify_journal().unwrap().ok);
}

trait BodyContains {
    fn body_string_contains(&self, needle: &str) -> bool;
}
impl BodyContains for aggountant_ledger::JournalVoucherView {
    fn body_string_contains(&self, needle: &str) -> bool {
        serde_json::to_string(&self.body).unwrap().contains(needle)
    }
}

#[test]
fn obligation_amount_counterparty_and_period_change_need_a_statement() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let id = process_voucher(
        &ledger,
        "o1",
        "capture:2026:obligation",
        "run-ob",
        "seal-voucher",
        draft("100.00", "2026-01-15"),
        vec![dep_spec(
            "obligation:obl-run-ob",
            ProcessDependencyKind::Obligation,
            "obligation obl-run-ob (synthetic, period 2026-Q1)",
        )],
    );
    complete(
        &ledger,
        "o2",
        "run-ob",
        "seal-voucher",
        "capture:2026:obligation",
    );
    // Account-only edit keeps the debt and follows automatically.
    let account_edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("o3", "change account only"),
            snapshot: snapshot(&ledger, &id),
            draft: draft_with(
                "7010",
                "Synthetic purchase",
                "100.00",
                "2026-01-15",
                None,
                None,
            ),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let current = VoucherId::parse(&account_edit.created[0].id).unwrap();
    assert_eq!(
        ledger
            .journal_dependency("obligation:obl-run-ob")
            .unwrap()
            .unwrap()
            .entry_id,
        current.as_str()
    );

    // Changing the amount without a statement is refused by name and says what to add.
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("o4", "change amount without statement"),
            snapshot: snapshot(&ledger, &current),
            draft: draft("120.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_STATEMENT_REQUIRED");
    let text = err.to_string();
    assert!(text.contains("obl-run-ob"), "{text}");
    assert!(text.contains("\"action\":\"follow\""), "{text}");
    assert!(text.contains("\"action\":\"settle\""), "{text}");
    assert_eq!(
        ledger.journal_voucher(&current).unwrap().unwrap().state,
        "live"
    );

    // Follow carries the obligation with the new amount.
    let follow = ledger
        .edit_voucher_with_dependencies(
            &EditVoucherRequest {
                change: meta("o5", "change amount and follow"),
                snapshot: snapshot(&ledger, &current),
                draft: draft("120.00", "2026-01-15"),
                policy_set: PolicySet::default(),
            },
            &aggountant_ledger::DependencyDisposition {
                obligation: Some(aggountant_ledger::ObligationDisposition::Follow),
                ..Default::default()
            },
        )
        .unwrap();
    let current2 = VoucherId::parse(&follow.created[0].id).unwrap();
    let dep = ledger
        .journal_dependency("obligation:obl-run-ob")
        .unwrap()
        .unwrap();
    assert_eq!(dep.state, "open");
    assert_eq!(dep.entry_id, current2.as_str());

    // A period move while the obligation is open is refused.
    let err = ledger
        .edit_voucher_with_dependencies(
            &EditVoucherRequest {
                change: meta("o6", "move period with open obligation"),
                snapshot: snapshot(&ledger, &current2),
                draft: draft("120.00", "2026-02-15"),
                policy_set: PolicySet::default(),
            },
            &aggountant_ledger::DependencyDisposition {
                obligation: Some(aggountant_ledger::ObligationDisposition::Follow),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    assert!(err.to_string().contains("another period"), "{err}");

    // Settling releases the dependency with the stated reason.
    let settled = ledger
        .edit_voucher_with_dependencies(
            &EditVoucherRequest {
                change: meta("o7", "settle obligation on edit"),
                snapshot: snapshot(&ledger, &current2),
                draft: draft("125.00", "2026-01-15"),
                policy_set: PolicySet::default(),
            },
            &aggountant_ledger::DependencyDisposition {
                obligation: Some(aggountant_ledger::ObligationDisposition::Settle {
                    reason: "paid from the card statement".into(),
                }),
                ..Default::default()
            },
        )
        .unwrap();
    let dep = ledger
        .journal_dependency("obligation:obl-run-ob")
        .unwrap()
        .unwrap();
    assert_eq!(dep.state, "released");
    assert_eq!(dep.release_action.as_deref(), Some("settled"));
    assert_eq!(
        dep.release_reason.as_deref(),
        Some("paid from the card statement")
    );
    assert_eq!(dep.entry_id, current2.as_str());
    // Undo restores the entry and reopens the obligation on the fresh entry.
    let undo = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("o7u", "undo settled edit"),
            target_changeset_seq: settled.changeset_seq,
            target_changeset_hash: settled.changeset_hash.clone(),
        })
        .unwrap();
    let restored = undo.created[0].id.clone();
    let dep = ledger
        .journal_dependency("obligation:obl-run-ob")
        .unwrap()
        .unwrap();
    assert_eq!(dep.state, "open");
    assert_eq!(dep.entry_id, restored);
    assert!(dep.release_action.is_none());
    assert!(dep.release_reason.is_none());
    assert!(ledger.verify_journal().unwrap().ok);

    // Changing the counterparty (buyer VAT ID) also requires a statement.
    let id2 = process_voucher(
        &ledger,
        "o8",
        "capture:2026:counterparty",
        "run-cp",
        "seal-voucher",
        draft_with(
            "7690",
            "Synthetic sale",
            "50.00",
            "2026-01-15",
            None,
            Some("FI12345678"),
        ),
        vec![dep_spec(
            "obligation:obl-run-cp",
            ProcessDependencyKind::Obligation,
            "obligation obl-run-cp (synthetic, period 2026-Q1)",
        )],
    );
    complete(
        &ledger,
        "o9",
        "run-cp",
        "seal-voucher",
        "capture:2026:counterparty",
    );
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("o10", "change counterparty"),
            snapshot: snapshot(&ledger, &id2),
            draft: draft_with(
                "7690",
                "Synthetic sale",
                "50.00",
                "2026-01-15",
                None,
                Some("FI87654321"),
            ),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_STATEMENT_REQUIRED");
    assert!(err.to_string().contains("counterparty"), "{err}");

    // An open matched receipt is protected from a period move too.
    let receipt_id = process_voucher(
        &ledger,
        "o11",
        "capture:2026:receipt-move",
        "run-move",
        "seal-voucher",
        draft("40.00", "2026-01-15"),
        vec![dep_spec(
            "matched-receipt:voucher-match:bank:move",
            ProcessDependencyKind::MatchedReceipt,
            "intake candidate voucher-match:bank:move of run run-hunt",
        )],
    );
    complete(
        &ledger,
        "o12",
        "run-move",
        "seal-voucher",
        "capture:2026:receipt-move",
    );
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("o13", "move matched receipt period"),
            snapshot: snapshot(&ledger, &receipt_id),
            draft: draft("40.00", "2026-02-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    assert!(err.to_string().contains("another period"), "{err}");
    assert!(ledger.verify_journal().unwrap().ok);
    let _ = AccountId::new("1910").unwrap();
}

#[test]
fn split_names_the_dependency_part_and_merge_refuses_untrue_joins() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let intake_id = "voucher-match:FI2112345600000785:split";
    let id = process_voucher(
        &ledger,
        "s1",
        "capture:2026:split",
        "run-split",
        "seal-voucher",
        draft("100.00", "2026-01-15"),
        vec![
            dep_spec(
                "obligation:obl-run-split",
                ProcessDependencyKind::Obligation,
                "obligation obl-run-split (synthetic, period 2026-Q1)",
            ),
            dep_spec(
                &format!("matched-receipt:{intake_id}"),
                ProcessDependencyKind::MatchedReceipt,
                &format!("intake candidate {intake_id} of run run-hunt"),
            ),
        ],
    );
    complete(
        &ledger,
        "s2",
        "run-split",
        "seal-voucher",
        "capture:2026:split",
    );
    let base = SplitVoucherRequest {
        change: meta("s3", "split without naming"),
        snapshot: snapshot(&ledger, &id),
        drafts: vec![
            draft_desc("part a", "60.00", "2026-01-15"),
            draft_desc("part b", "40.00", "2026-01-15"),
        ],
        continuing_index: 0,
        policy_set: PolicySet::default(),
    };
    let err = ledger.split_voucher(&base).unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_STATEMENT_REQUIRED");
    assert!(err.to_string().contains("obl-run-split"), "{err}");
    assert!(err.to_string().contains("transfer_target_index"), "{err}");

    // Naming the part changes the obligation amount, so the request must also
    // state that the obligation follows the new amount.
    let err = ledger
        .split_voucher_with_dependencies(
            &base,
            &aggountant_ledger::DependencyDisposition {
                transfer_target_index: Some(1),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_STATEMENT_REQUIRED");
    assert!(err.to_string().contains("\"action\":\"follow\""), "{err}");
    let split = ledger
        .split_voucher_with_dependencies(
            &base,
            &aggountant_ledger::DependencyDisposition {
                transfer_target_index: Some(1),
                obligation: Some(aggountant_ledger::ObligationDisposition::Follow),
                ..Default::default()
            },
        )
        .unwrap();
    let part_a = VoucherId::parse(&split.created[0].id).unwrap();
    let part_b = VoucherId::parse(&split.created[1].id).unwrap();
    for dep_id in [
        "obligation:obl-run-split".to_string(),
        format!("matched-receipt:{intake_id}"),
    ] {
        let dep = ledger.journal_dependency(&dep_id).unwrap().unwrap();
        assert_eq!(dep.state, "open");
        assert_eq!(dep.entry_id, part_b.as_str());
    }
    // Merging the dependant part with its sibling changes the obligation amount,
    // so it needs a statement; Follow joins the dependencies on the survivor.
    let merge_req = MergeVoucherRequest {
        change: meta("s4", "merge parts"),
        snapshots: vec![snapshot(&ledger, &part_a), snapshot(&ledger, &part_b)],
        survivor_entry_id: part_a.clone(),
        draft: draft_desc("merged", "100.00", "2026-01-15"),
        policy_set: PolicySet::default(),
    };
    let err = ledger.merge_vouchers(&merge_req).unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_STATEMENT_REQUIRED");
    assert!(err.to_string().contains("obl-run-split"), "{err}");
    let merged = ledger
        .merge_vouchers_with_dependencies(
            &merge_req,
            &aggountant_ledger::DependencyDisposition {
                obligation: Some(aggountant_ledger::ObligationDisposition::Follow),
                ..Default::default()
            },
        )
        .unwrap();
    let survivor = VoucherId::parse(&merged.created[0].id).unwrap();
    for dep_id in [
        "obligation:obl-run-split".to_string(),
        format!("matched-receipt:{intake_id}"),
    ] {
        let dep = ledger.journal_dependency(&dep_id).unwrap().unwrap();
        assert_eq!(dep.entry_id, survivor.as_str());
        assert_eq!(dep.state, "open");
    }
    assert!(ledger.verify_journal().unwrap().ok);

    // A document part carrying two different obligations refuses a merge that
    // would join them, naming both.
    let two = process_voucher(
        &ledger,
        "m1",
        "capture:2026:two-obligations",
        "run-two",
        "seal-voucher",
        draft("80.00", "2026-01-15"),
        vec![
            dep_spec(
                "obligation:obl-join-a",
                ProcessDependencyKind::Obligation,
                "obligation obl-join-a",
            ),
            dep_spec(
                "obligation:obl-join-b",
                ProcessDependencyKind::Obligation,
                "obligation obl-join-b",
            ),
        ],
    );
    complete(
        &ledger,
        "m2",
        "run-two",
        "seal-voucher",
        "capture:2026:two-obligations",
    );
    let mut targets = std::collections::BTreeMap::new();
    targets.insert("obligation:obl-join-a".to_string(), 0usize);
    targets.insert("obligation:obl-join-b".to_string(), 1usize);
    let split_two = ledger
        .split_voucher_with_dependencies(
            &SplitVoucherRequest {
                change: meta("m3", "split two obligations"),
                snapshot: snapshot(&ledger, &two),
                drafts: vec![
                    draft_desc("left", "30.00", "2026-01-15"),
                    draft_desc("right", "50.00", "2026-01-15"),
                ],
                continuing_index: 0,
                policy_set: PolicySet::default(),
            },
            &aggountant_ledger::DependencyDisposition {
                target_indices: targets,
                obligation: Some(aggountant_ledger::ObligationDisposition::Follow),
                ..Default::default()
            },
        )
        .unwrap();
    let left = VoucherId::parse(&split_two.created[0].id).unwrap();
    let right = VoucherId::parse(&split_two.created[1].id).unwrap();
    let err = ledger
        .merge_vouchers_with_dependencies(
            &MergeVoucherRequest {
                change: meta("m4", "merge two obligations"),
                snapshots: vec![snapshot(&ledger, &left), snapshot(&ledger, &right)],
                survivor_entry_id: left.clone(),
                draft: draft_desc("joined", "80.00", "2026-01-15"),
                policy_set: PolicySet::default(),
            },
            &aggountant_ledger::DependencyDisposition {
                obligation: Some(aggountant_ledger::ObligationDisposition::Follow),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    assert!(err.to_string().contains("obl-join-a"), "{err}");
    assert!(err.to_string().contains("obl-join-b"), "{err}");
    assert!(err.to_string().contains("join"), "{err}");

    // The same refusal applies to two different matched receipts.
    let two_receipts = process_voucher(
        &ledger,
        "mr1",
        "capture:2026:two-receipts",
        "run-two-receipts",
        "seal-voucher",
        draft("70.00", "2026-01-15"),
        vec![
            dep_spec(
                "matched-receipt:voucher-match:bank:join-a",
                ProcessDependencyKind::MatchedReceipt,
                "intake candidate voucher-match:bank:join-a of run run-hunt",
            ),
            dep_spec(
                "matched-receipt:voucher-match:bank:join-b",
                ProcessDependencyKind::MatchedReceipt,
                "intake candidate voucher-match:bank:join-b of run run-hunt",
            ),
        ],
    );
    complete(
        &ledger,
        "mr2",
        "run-two-receipts",
        "seal-voucher",
        "capture:2026:two-receipts",
    );
    let mut receipt_targets = std::collections::BTreeMap::new();
    receipt_targets.insert(
        "matched-receipt:voucher-match:bank:join-a".to_string(),
        0usize,
    );
    receipt_targets.insert(
        "matched-receipt:voucher-match:bank:join-b".to_string(),
        1usize,
    );
    let split_receipts = ledger
        .split_voucher_with_dependencies(
            &SplitVoucherRequest {
                change: meta("mr3", "split two receipts"),
                snapshot: snapshot(&ledger, &two_receipts),
                drafts: vec![
                    draft_desc("left", "30.00", "2026-01-15"),
                    draft_desc("right", "40.00", "2026-01-15"),
                ],
                continuing_index: 0,
                policy_set: PolicySet::default(),
            },
            &aggountant_ledger::DependencyDisposition {
                target_indices: receipt_targets,
                ..Default::default()
            },
        )
        .unwrap();
    let rleft = VoucherId::parse(&split_receipts.created[0].id).unwrap();
    let rright = VoucherId::parse(&split_receipts.created[1].id).unwrap();
    let err = ledger
        .merge_vouchers_with_dependencies(
            &MergeVoucherRequest {
                change: meta("mr4", "merge two receipts"),
                snapshots: vec![snapshot(&ledger, &rleft), snapshot(&ledger, &rright)],
                survivor_entry_id: rleft.clone(),
                draft: draft_desc("joined", "70.00", "2026-01-15"),
                policy_set: PolicySet::default(),
            },
            &aggountant_ledger::DependencyDisposition {
                matched_receipt: Some(aggountant_ledger::MatchedReceiptDisposition::Follow),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    assert!(err.to_string().contains("join-a"), "{err}");
    assert!(err.to_string().contains("join-b"), "{err}");
    assert!(err.to_string().contains("join"), "{err}");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn void_duplicate_states_obligation_end_and_receipt_disposition_and_undo_restores() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let intake_id = "voucher-match:FI2112345600000785:dup";
    let id = process_voucher(
        &ledger,
        "v1",
        "capture:2026:duplicate",
        "run-dup",
        "seal-voucher",
        draft("100.00", "2026-01-15"),
        vec![
            dep_spec(
                "obligation:obl-run-dup",
                ProcessDependencyKind::Obligation,
                "obligation obl-run-dup (synthetic, period 2026-Q1)",
            ),
            dep_spec(
                &format!("matched-receipt:{intake_id}"),
                ProcessDependencyKind::MatchedReceipt,
                &format!("intake candidate {intake_id} of run run-hunt"),
            ),
        ],
    );
    complete(
        &ledger,
        "v2",
        "run-dup",
        "seal-voucher",
        "capture:2026:duplicate",
    );
    let err = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("v3", "void without disposition"),
            snapshot: snapshot(&ledger, &id),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_STATEMENT_REQUIRED");
    let text = err.to_string();
    assert!(text.contains("\"action\":\"settle\""), "{text}");
    assert!(text.contains("obl-run-dup"), "{text}");

    // Only the obligation stated: the receipt still refuses by name and says what to add.
    let err = ledger
        .void_voucher_with_dependencies(
            &VoidVoucherRequest {
                change: meta("v4", "void without receipt disposition"),
                snapshot: snapshot(&ledger, &id),
            },
            &aggountant_ledger::DependencyDisposition {
                obligation: Some(aggountant_ledger::ObligationDisposition::Settle {
                    reason: "duplicate invoice".into(),
                }),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_STATEMENT_REQUIRED");
    let text = err.to_string();
    assert!(text.contains("\"action\":\"unmatch\""), "{text}");
    assert!(text.contains("\"action\":\"discard\""), "{text}");
    assert!(text.contains(intake_id), "{text}");

    let void = ledger
        .void_voucher_with_dependencies(
            &VoidVoucherRequest {
                change: meta("v5", "void duplicate"),
                snapshot: snapshot(&ledger, &id),
            },
            &aggountant_ledger::DependencyDisposition {
                obligation: Some(aggountant_ledger::ObligationDisposition::Settle {
                    reason: "duplicate invoice".into(),
                }),
                matched_receipt: Some(aggountant_ledger::MatchedReceiptDisposition::Discard {
                    reason: "duplicate capture".into(),
                }),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(void.created.len(), 0);
    assert_eq!(void.retired.len(), 1);
    let obligation = ledger
        .journal_dependency("obligation:obl-run-dup")
        .unwrap()
        .unwrap();
    assert_eq!(obligation.state, "released");
    assert_eq!(obligation.release_action.as_deref(), Some("ended"));
    assert_eq!(
        obligation.release_reason.as_deref(),
        Some("duplicate invoice")
    );
    let receipt = ledger
        .journal_dependency(&format!("matched-receipt:{intake_id}"))
        .unwrap()
        .unwrap();
    assert_eq!(receipt.state, "released");
    assert_eq!(receipt.release_action.as_deref(), Some("discarded"));
    assert_eq!(receipt.release_reason.as_deref(), Some("duplicate capture"));
    assert!(ledger.verify_journal().unwrap().ok);

    // Undo restores the entry and reopens both dependencies on the fresh entry.
    let undo = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("v6", "undo duplicate void"),
            target_changeset_seq: void.changeset_seq,
            target_changeset_hash: void.changeset_hash.clone(),
        })
        .unwrap();
    let restored = VoucherId::parse(&undo.created[0].id).unwrap();
    for dep_id in [
        "obligation:obl-run-dup".to_string(),
        format!("matched-receipt:{intake_id}"),
    ] {
        let dep = ledger.journal_dependency(&dep_id).unwrap().unwrap();
        assert_eq!(dep.state, "open");
        assert_eq!(dep.entry_id, restored.as_str());
        assert!(dep.release_action.is_none());
        assert!(dep.release_reason.is_none());
        assert!(dep.released_cs.is_none());
    }
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn undo_refuses_after_payment_or_filing_recorded_meanwhile() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let key = "capture:2026:undo-pay";
    let id = process_voucher(
        &ledger,
        "u1",
        key,
        "run-undo",
        "seal-voucher",
        draft("100.00", "2026-01-15"),
        vec![dep_spec(
            "obligation:obl-run-undo",
            ProcessDependencyKind::Obligation,
            "obligation obl-run-undo (synthetic, period 2026-Q1)",
        )],
    );
    complete(&ledger, "u2", "run-undo", "seal-voucher", key);
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("u3", "account edit"),
            snapshot: snapshot(&ledger, &id),
            draft: draft_with(
                "7010",
                "Synthetic purchase",
                "100.00",
                "2026-01-15",
                None,
                None,
            ),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    // The obligation is paid (resolved) after the edit: undoing the edit would
    // resurrect a paid debt.
    ledger
        .release_process_dependency(
            &meta("u4", "pay obligation after edit"),
            "obligation:obl-run-undo",
        )
        .unwrap();
    let err = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("u5", "undo edit after payment"),
            target_changeset_seq: edit.changeset_seq,
            target_changeset_hash: edit.changeset_hash.clone(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_STATE_CONFLICT");
    assert!(err.to_string().contains("payment"), "{err}");
    assert!(ledger.verify_journal().unwrap().ok);

    // A filing (sealed period) recorded after an edit refuses its undo too.
    let id2 = process_voucher(
        &ledger,
        "u6",
        "capture:2026:undo-file",
        "run-file",
        "seal-voucher",
        draft("30.00", "2026-01-20"),
        Vec::new(),
    );
    complete(
        &ledger,
        "u7",
        "run-file",
        "seal-voucher",
        "capture:2026:undo-file",
    );
    let edit2 = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("u8", "edit before close"),
            snapshot: snapshot(&ledger, &id2),
            draft: draft("35.00", "2026-01-20"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let p = PeriodId::new(2026, 1).unwrap();
    let auth = ledger.begin_close(&p, "close-q1", "test").unwrap();
    let approval: PeriodCloseApproval = ledger.period_close_approval(&p).unwrap();
    ledger
        .seal_period_with_approval(&p, &auth, &approval, &meta("u9", "close q1"))
        .unwrap();
    let err = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("u10", "undo after filing"),
            target_changeset_seq: edit2.changeset_seq,
            target_changeset_hash: edit2.changeset_hash.clone(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "PERIOD_SEALED");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn permanent_dependencies_still_refuse_every_generic_change() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let id = process_voucher(
        &ledger,
        "perm1",
        "capture:2026:permanent",
        "run-perm",
        "seal-voucher",
        draft("100.00", "2026-01-15"),
        vec![
            dep_spec(
                "year:2026",
                ProcessDependencyKind::YearClose,
                "year-close output 2026",
            ),
            dep_spec(
                "proposal:perm",
                ProcessDependencyKind::Proposal,
                "payroll proposal perm",
            ),
        ],
    );
    complete(
        &ledger,
        "perm2",
        "run-perm",
        "seal-voucher",
        "capture:2026:permanent",
    );
    for err in [
        ledger
            .edit_voucher(&EditVoucherRequest {
                change: meta("perm-e", "edit permanent"),
                snapshot: snapshot(&ledger, &id),
                draft: draft("110.00", "2026-01-15"),
                policy_set: PolicySet::default(),
            })
            .unwrap_err(),
        ledger
            .split_voucher(&SplitVoucherRequest {
                change: meta("perm-s", "split permanent"),
                snapshot: snapshot(&ledger, &id),
                drafts: vec![draft("40.00", "2026-01-15"), draft("60.00", "2026-01-15")],
                continuing_index: 0,
                policy_set: PolicySet::default(),
            })
            .unwrap_err(),
        ledger
            .void_voucher(&VoidVoucherRequest {
                change: meta("perm-v", "void permanent"),
                snapshot: snapshot(&ledger, &id),
            })
            .unwrap_err(),
    ] {
        assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
        assert!(
            err.to_string().contains("YearClose") || err.to_string().contains("year-close"),
            "{err}"
        );
    }
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn verifier_rejects_dependency_projection_tampering() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let id = process_voucher(
        &ledger,
        "t1",
        "capture:2026:tamper",
        "run-tamper",
        "seal-voucher",
        draft("100.00", "2026-01-15"),
        vec![dep_spec(
            "obligation:obl-run-tamper",
            ProcessDependencyKind::Obligation,
            "obligation obl-run-tamper",
        )],
    );
    complete(
        &ledger,
        "t2",
        "run-tamper",
        "seal-voucher",
        "capture:2026:tamper",
    );
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("t3", "account edit"),
            snapshot: snapshot(&ledger, &id),
            draft: draft_with(
                "7010",
                "Synthetic purchase",
                "100.00",
                "2026-01-15",
                None,
                None,
            ),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    drop(ledger);
    let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    let original_entry: String = conn
        .query_row(
            "SELECT entry_id FROM voucher_dependency WHERE dep_id = 'obligation:obl-run-tamper'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(original_entry, edit.created[0].id);
    // Projection points at the retired old entry.
    conn.execute(
        "UPDATE voucher_dependency SET entry_id = ?1 WHERE dep_id = 'obligation:obl-run-tamper'",
        [id.as_str()],
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    assert_eq!(
        opened.verify_journal().unwrap_err().error_code(),
        "HASH_CHAIN_BROKEN"
    );
    let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    conn.execute(
        "UPDATE voucher_dependency SET entry_id = ?1 WHERE dep_id = 'obligation:obl-run-tamper'",
        [&original_entry],
    )
    .unwrap();
    // A release without a reason is refused.
    conn.execute(
        "UPDATE voucher_dependency SET state = 'released', released_cs = 99, last_cs = 99,
            release_action = 'settled', release_reason = NULL
         WHERE dep_id = 'obligation:obl-run-tamper'",
        [],
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    assert_eq!(
        opened.verify_journal().unwrap_err().error_code(),
        "HASH_CHAIN_BROKEN"
    );
    let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    conn.execute(
        "UPDATE voucher_dependency SET state = 'open', released_cs = NULL, last_cs = 100,
            release_action = NULL, release_reason = NULL
         WHERE dep_id = 'obligation:obl-run-tamper'",
        [],
    )
    .unwrap();
    // A dependency transferred to another document is refused by the projection
    // and the replay identity check.
    conn.execute_batch("DROP TRIGGER voucher_dependency_immutable;")
        .unwrap();
    conn.execute(
        "UPDATE voucher_dependency SET document_id = 'd-00000000000000000000000000000000'
         WHERE dep_id = 'obligation:obl-run-tamper'",
        [],
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    assert!(opened.verify_journal().is_err());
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
    let (max_seq, max_hash): (i64, Vec<u8>) = conn
        .query_row(
            "SELECT seq, hash FROM changeset ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    drop(conn);
    let cp_path = home.join("fiscal.sqlite.journal-checkpoint");
    let mut cp: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&cp_path).unwrap()).unwrap();
    cp["changeset_seq"] = serde_json::json!(max_seq);
    cp["changeset_head"] = serde_json::json!(hex::encode(max_hash));
    std::fs::write(&cp_path, serde_json::to_vec(&cp).unwrap()).unwrap();
}

#[test]
fn verifier_replays_and_refuses_bad_dependency_transfers_and_reasonless_releases() {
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
    let id = process_voucher(
        &ledger,
        "rv1",
        "capture:2026:verifier",
        "run-verifier",
        "seal-voucher",
        draft("100.00", "2026-01-15"),
        vec![dep_spec(
            "obligation:obl-run-verifier",
            ProcessDependencyKind::Obligation,
            "obligation obl-run-verifier",
        )],
    );
    // An unrelated live document exists before the edit, so the edit stays the
    // last changeset and replay tests do not trip over a rewritten chain.
    let other_id = create_generic(&ledger, "rv-other", "other-key", "50.00", "2026-01-15");
    let other_view = ledger.journal_voucher(&other_id).unwrap().unwrap();
    complete(
        &ledger,
        "rv2",
        "run-verifier",
        "seal-voucher",
        "capture:2026:verifier",
    );
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("rv3", "account edit"),
            snapshot: snapshot(&ledger, &id),
            draft: draft_with(
                "7010",
                "Synthetic purchase",
                "100.00",
                "2026-01-15",
                None,
                None,
            ),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let edit_seq = edit.changeset_seq;
    let edit_hash = edit.changeset_hash.clone();
    let new_id = edit.created[0].id.clone();
    drop(ledger);

    // Transfer to the retired old entry is refused by replay.
    let dir = tempfile::tempdir().unwrap();
    copy_home(base.path(), dir.path());
    let conn = Connection::open(dir.path().join("fiscal.sqlite")).unwrap();
    let ops: Vec<(String, Option<String>, Vec<u8>)> = conn
        .prepare("SELECT kind, id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx")
        .unwrap()
        .query_map([edit_seq as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let mut ops_retired = ops.clone();
    let idx = ops_retired
        .iter()
        .position(|(kind, _, _)| kind == "dependency.transfer")
        .unwrap();
    let mut payload: serde_json::Value = serde_json::from_slice(&ops_retired[idx].2).unwrap();
    payload["to"]["entry_id"] = serde_json::json!(id.as_str());
    payload["to"]["snapshot_version"] = serde_json::json!(1);
    payload["to"]["snapshot_hash"] =
        serde_json::json!(ledger_content_hash(base.path(), id.as_str()));
    ops_retired[idx].2 = aggountant_wire::canonical_bytes(&payload).unwrap();
    rewrite_last_changeset(dir.path(), edit_seq, &ops_retired);
    conn.execute(
        "UPDATE voucher_dependency SET entry_id = ?1 WHERE dep_id = 'obligation:obl-run-verifier'",
        [id.as_str()],
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(dir.path(), EditableVouchersGate::Enabled).unwrap();
    let err = opened.verify_journal().unwrap_err();
    assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN", "{err}");

    // Transfer to an entry of another document is refused by replay.
    let dir2 = tempfile::tempdir().unwrap();
    copy_home(base.path(), dir2.path());
    let conn = Connection::open(dir2.path().join("fiscal.sqlite")).unwrap();
    let mut ops_other = ops.clone();
    let mut payload: serde_json::Value = serde_json::from_slice(&ops_other[idx].2).unwrap();
    payload["to"]["entry_id"] = serde_json::json!(other_id.as_str());
    payload["to"]["slot_id"] = serde_json::json!(other_id.as_str());
    payload["to"]["snapshot_version"] = serde_json::json!(other_view.version);
    payload["to"]["snapshot_hash"] = serde_json::json!(other_view.content_hash);
    payload["to"]["document_id"] = serde_json::json!(other_view.document_id);
    ops_other[idx].2 = aggountant_wire::canonical_bytes(&payload).unwrap();
    rewrite_last_changeset(dir2.path(), edit_seq, &ops_other);
    conn.execute_batch("DROP TRIGGER voucher_dependency_immutable;")
        .unwrap();
    conn.execute(
        "UPDATE voucher_dependency SET entry_id = ?1, slot_id = ?1, document_id = ?2,
            snapshot_hash = ?3
         WHERE dep_id = 'obligation:obl-run-verifier'",
        rusqlite::params![
            other_id.as_str(),
            other_view.document_id,
            Hash::parse_hex(&other_view.content_hash)
                .unwrap()
                .as_bytes()
                .as_slice(),
        ],
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(dir2.path(), EditableVouchersGate::Enabled).unwrap();
    let err = opened.verify_journal().unwrap_err();
    assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN", "{err}");
    assert!(err.to_string().contains("dependency.transfer"), "{err}");
    assert!(err.to_string().contains("obl-run-verifier"), "{err}");

    // A release without a reason is refused by replay.
    let dir3 = tempfile::tempdir().unwrap();
    copy_home(base.path(), dir3.path());
    let opened = Ledger::open_with_gate(dir3.path(), EditableVouchersGate::Enabled).unwrap();
    let void = opened
        .void_voucher_with_dependencies(
            &VoidVoucherRequest {
                change: meta("rv-void", "void"),
                snapshot: snapshot(&opened, &VoucherId::parse(&new_id).unwrap()),
            },
            &aggountant_ledger::DependencyDisposition {
                obligation: Some(aggountant_ledger::ObligationDisposition::Settle {
                    reason: "settled".into(),
                }),
                ..Default::default()
            },
        )
        .unwrap();
    drop(opened);
    let conn = Connection::open(dir3.path().join("fiscal.sqlite")).unwrap();
    let mut void_ops: Vec<(String, Option<String>, Vec<u8>)> = conn
        .prepare("SELECT kind, id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx")
        .unwrap()
        .query_map([void.changeset_seq as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let release_idx = void_ops
        .iter()
        .position(|(kind, _, _)| kind == "dependency.release")
        .unwrap();
    let mut payload: serde_json::Value = serde_json::from_slice(&void_ops[release_idx].2).unwrap();
    payload["dependency"]["release_reason"] = serde_json::Value::Null;
    void_ops[release_idx].2 = aggountant_wire::canonical_bytes(&payload).unwrap();
    rewrite_last_changeset(dir3.path(), void.changeset_seq, &void_ops);
    conn.execute(
        "UPDATE voucher_dependency SET release_reason = NULL
         WHERE dep_id = 'obligation:obl-run-verifier'",
        [],
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(dir3.path(), EditableVouchersGate::Enabled).unwrap();
    let err = opened.verify_journal().unwrap_err();
    assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN", "{err}");
    let _ = edit_hash;
}

fn ledger_content_hash(home: &std::path::Path, id: &str) -> String {
    let conn = Connection::open(home.join("fiscal.sqlite")).unwrap();
    let blob: Vec<u8> = conn
        .query_row(
            "SELECT c.hash FROM voucher_registry r
             JOIN voucher_content c ON c.seq = r.content_seq WHERE r.id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    hex::encode(blob)
}

#[test]
fn nested_undo_restores_dependencies_through_fresh_slot_representatives() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let key = "capture:2026:nested-undo";
    let a = process_voucher(
        &ledger,
        "n1",
        key,
        "run-nested",
        "seal-voucher",
        draft("100.00", "2026-01-15"),
        vec![dep_spec(
            "obligation:obl-run-nested",
            ProcessDependencyKind::Obligation,
            "obligation obl-run-nested",
        )],
    );
    complete(&ledger, "n2", "run-nested", "seal-voucher", key);
    let follow = || aggountant_ledger::DependencyDisposition {
        obligation: Some(aggountant_ledger::ObligationDisposition::Follow),
        ..Default::default()
    };
    let edit1 = ledger
        .edit_voucher_with_dependencies(
            &EditVoucherRequest {
                change: meta("n3", "edit a to b"),
                snapshot: snapshot(&ledger, &a),
                draft: draft_with("7010", "Synthetic b", "100.00", "2026-01-15", None, None),
                policy_set: PolicySet::default(),
            },
            &follow(),
        )
        .unwrap();
    let b = VoucherId::parse(&edit1.created[0].id).unwrap();
    let edit2 = ledger
        .edit_voucher_with_dependencies(
            &EditVoucherRequest {
                change: meta("n4", "edit b to c"),
                snapshot: snapshot(&ledger, &b),
                draft: draft_with("7010", "Synthetic c", "100.00", "2026-01-15", None, None),
                policy_set: PolicySet::default(),
            },
            &follow(),
        )
        .unwrap();
    let undo2 = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("n5", "undo second edit"),
            target_changeset_seq: edit2.changeset_seq,
            target_changeset_hash: edit2.changeset_hash.clone(),
        })
        .unwrap();
    let d = undo2.created[0].id.clone();
    let dep = ledger
        .journal_dependency("obligation:obl-run-nested")
        .unwrap()
        .unwrap();
    assert_eq!(dep.state, "open");
    assert_eq!(dep.entry_id, d);
    // Undo the first edit too: the dependency follows to the fresh restoration.
    let undo1 = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("n6", "undo first edit"),
            target_changeset_seq: edit1.changeset_seq,
            target_changeset_hash: edit1.changeset_hash.clone(),
        })
        .unwrap();
    let restored = undo1.created[0].id.clone();
    let dep = ledger
        .journal_dependency("obligation:obl-run-nested")
        .unwrap()
        .unwrap();
    assert_eq!(dep.state, "open");
    assert_eq!(dep.entry_id, restored);
    let lookup = ledger.journal_lookup_key(key).unwrap().unwrap();
    assert_eq!(lookup.current_entries[0].id, restored);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn verifier_refuses_receipt_release_during_an_edit_and_missing_undo_restore() {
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
    // A matched receipt may only be released by a void, not by an edit.
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let id = process_voucher(
        &ledger,
        "vr1",
        "capture:2026:release-edit",
        "run-release",
        "seal-voucher",
        draft("100.00", "2026-01-15"),
        vec![dep_spec(
            "matched-receipt:voucher-match:bank:release-edit",
            ProcessDependencyKind::MatchedReceipt,
            "intake candidate voucher-match:bank:release-edit of run run-hunt",
        )],
    );
    complete(
        &ledger,
        "vr2",
        "run-release",
        "seal-voucher",
        "capture:2026:release-edit",
    );
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("vr3", "edit matched receipt"),
            snapshot: snapshot(&ledger, &id),
            draft: draft_with(
                "7010",
                "Synthetic purchase",
                "100.00",
                "2026-01-15",
                None,
                None,
            ),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let edit_seq = edit.changeset_seq;
    drop(ledger);
    let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    let mut ops: Vec<(String, Option<String>, Vec<u8>)> = conn
        .prepare("SELECT kind, id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx")
        .unwrap()
        .query_map([edit_seq as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let idx = ops
        .iter()
        .position(|(kind, _, _)| kind == "dependency.transfer")
        .unwrap();
    let transfer: serde_json::Value = serde_json::from_slice(&ops[idx].2).unwrap();
    let mut from = transfer["from"].clone();
    let mut released = from.clone();
    released["state"] = serde_json::json!("released");
    released["last_cs"] = serde_json::json!(edit_seq);
    released["released_cs"] = serde_json::json!(edit_seq);
    released["release_action"] = serde_json::json!("discarded");
    released["release_reason"] = serde_json::json!("not allowed on edit");
    from["state"] = serde_json::json!("open");
    ops[idx].0 = "dependency.release".into();
    ops[idx].2 = aggountant_wire::canonical_bytes(&serde_json::json!({
        "format_version": 1,
        "from": from,
        "dependency": released,
    }))
    .unwrap();
    rewrite_last_changeset(home.path(), edit_seq, &ops);
    conn.execute(
        "UPDATE voucher_dependency SET state = 'released', released_cs = ?1, last_cs = ?1,
            release_action = 'discarded', release_reason = 'not allowed on edit'
         WHERE dep_id = 'matched-receipt:voucher-match:bank:release-edit'",
        [edit_seq as i64],
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    let err = opened.verify_journal().unwrap_err();
    assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN");
    assert!(err.to_string().contains("only a void"), "{err}");

    // Undo of a void that released an obligation must restore it; removing the
    // restore op from the undo changeset is refused.
    let base = tempfile::tempdir().unwrap();
    let ledger = init_journal(base.path());
    let vid = process_voucher(
        &ledger,
        "vu1",
        "capture:2026:undo-restore",
        "run-undo-restore",
        "seal-voucher",
        draft("90.00", "2026-01-15"),
        vec![dep_spec(
            "obligation:obl-run-undo-restore",
            ProcessDependencyKind::Obligation,
            "obligation obl-run-undo-restore",
        )],
    );
    complete(
        &ledger,
        "vu2",
        "run-undo-restore",
        "seal-voucher",
        "capture:2026:undo-restore",
    );
    let void = ledger
        .void_voucher_with_dependencies(
            &VoidVoucherRequest {
                change: meta("vu3", "void and end obligation"),
                snapshot: snapshot(&ledger, &vid),
            },
            &aggountant_ledger::DependencyDisposition {
                obligation: Some(aggountant_ledger::ObligationDisposition::Settle {
                    reason: "duplicate".into(),
                }),
                ..Default::default()
            },
        )
        .unwrap();
    let undo = ledger
        .undo_changeset(&UndoChangesetRequest {
            change: meta("vu4", "undo void"),
            target_changeset_seq: void.changeset_seq,
            target_changeset_hash: void.changeset_hash.clone(),
        })
        .unwrap();
    drop(ledger);
    let dir = tempfile::tempdir().unwrap();
    copy_home(base.path(), dir.path());
    let conn = Connection::open(dir.path().join("fiscal.sqlite")).unwrap();
    let ops: Vec<(String, Option<String>, Vec<u8>)> = conn
        .prepare("SELECT kind, id, payload FROM changeset_op WHERE cs = ?1 ORDER BY idx")
        .unwrap()
        .query_map([undo.changeset_seq as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let kept: Vec<_> = ops
        .into_iter()
        .filter(|(kind, _, _)| kind != "dependency.restore")
        .collect();
    rewrite_last_changeset(dir.path(), undo.changeset_seq, &kept);
    // Projection stays as the target released it.
    conn.execute_batch("DROP TRIGGER voucher_dependency_immutable;")
        .unwrap();
    conn.execute(
        "UPDATE voucher_dependency SET state = 'released', entry_id = ?1,
            released_cs = ?2, last_cs = ?2, release_action = 'ended',
            release_reason = 'duplicate'
         WHERE dep_id = 'obligation:obl-run-undo-restore'",
        rusqlite::params![vid.as_str(), void.changeset_seq as i64],
    )
    .unwrap();
    drop(conn);
    let opened = Ledger::open_with_gate(dir.path(), EditableVouchersGate::Enabled).unwrap();
    let err = opened.verify_journal().unwrap_err();
    assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN");
    assert!(
        err.to_string().contains("does not restore dependency"),
        "{err}"
    );
}

#[test]
fn reverse_charge_to_domestic_vat_change_requires_obligation_statement() {
    use aggountant_domain::{
        vat_expand_with_role_table, ReverseChargeScope, VatAccountRoleTable, VatExpandInput,
        VatTreatment,
    };
    fn expanded(treatment: VatTreatment, amount: &str, description: &str) -> VoucherDraft {
        let d = Date::parse("2026-01-15").unwrap();
        let input = VatExpandInput {
            amount: Money::parse(amount, eur()).unwrap(),
            net_account: AccountId::new("7690").unwrap(),
            contra_account: AccountId::new("1910").unwrap(),
            treatment,
            document_date: d,
            posting_date: d,
            description: description.into(),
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
    }
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let reverse = expanded(
        VatTreatment::ReverseCharge {
            rate_class: "domestic-standard".into(),
            scope: ReverseChargeScope::EuGoods,
        },
        "100.00",
        "Synthetic reverse charge purchase",
    );
    let id = process_voucher(
        &ledger,
        "vc1",
        "capture:2026:vat-change",
        "run-vat-change",
        "seal-voucher",
        reverse,
        vec![dep_spec(
            "obligation:obl-run-vat-change",
            ProcessDependencyKind::Obligation,
            "obligation obl-run-vat-change",
        )],
    );
    complete(
        &ledger,
        "vc2",
        "run-vat-change",
        "seal-voucher",
        "capture:2026:vat-change",
    );
    // Domestic gross 125.50 has the same total debit as the reverse-charge
    // 100.00 net + 25.50 VAT, but the amount owed to the supplier rises from
    // 100.00 to 125.50. Nothing about the debt may change silently.
    let domestic = expanded(
        VatTreatment::DomesticInput {
            rate_class: "domestic-standard".into(),
        },
        "125.50",
        "Synthetic domestic purchase",
    );
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("vc3", "change VAT treatment without statement"),
            snapshot: snapshot(&ledger, &id),
            draft: domestic.clone(),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_STATEMENT_REQUIRED");
    assert!(err.to_string().contains("amount"), "{err}");
    let edit = ledger
        .edit_voucher_with_dependencies(
            &EditVoucherRequest {
                change: meta("vc4", "change VAT treatment and follow"),
                snapshot: snapshot(&ledger, &id),
                draft: domestic,
                policy_set: PolicySet::default(),
            },
            &aggountant_ledger::DependencyDisposition {
                obligation: Some(aggountant_ledger::ObligationDisposition::Follow),
                ..Default::default()
            },
        )
        .unwrap();
    let dep = ledger
        .journal_dependency("obligation:obl-run-vat-change")
        .unwrap()
        .unwrap();
    assert_eq!(dep.state, "open");
    assert_eq!(dep.entry_id, edit.created[0].id);
    assert!(ledger.verify_journal().unwrap().ok);
}
