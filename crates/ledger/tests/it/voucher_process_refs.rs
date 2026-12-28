//! R5: process references, dependency protection, journal year attribution and
//! year seal, rebooking/supplemental evidence and the legacy/journal figure tie.

use aggountant_domain::PolicySet;
use aggountant_ledger::{
    AttachEvidenceRequest, CreateProcessVoucherRequest, CreateVoucherRequest, EditVoucherRequest,
    EditableVouchersGate, JournalAttributionRequest, Ledger, PeriodCloseApproval, ProcessBinding,
    ProcessDependencyKind, ProcessDependencySpec, RebookVoucherRequest, SplitVoucherRequest,
    UndoChangesetRequest, VoidVoucherRequest, VoucherChangeActor, VoucherChangeMeta,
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
    assert!(text.contains("obl-run-1"), "{text}");
    assert!(
        text.contains("correcting voucher") || text.contains("resolve"),
        "{text}"
    );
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

    // Complete the pending effect: still protected as process output, naming
    // the run and effect.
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
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    assert!(err.to_string().contains("run-1"));
    assert!(err.to_string().contains("produced by run"), "{err}");

    // Releasing the obligation removes that named blocker; the produced
    // voucher remains protected by its process output.
    ledger
        .release_process_dependency(
            &meta("release-1", "resolve obligation"),
            "obligation:obl-run-1",
        )
        .unwrap();
    assert!(ledger.verify_journal().unwrap().ok);
    let err = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("edit-2", "try edit again"),
            snapshot: snapshot(&ledger, &id),
            draft: draft("130.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    assert!(!err.to_string().contains("obl-run-1"), "{err}");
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
