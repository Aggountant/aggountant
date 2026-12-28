//! Editable-voucher journal store (R2): gated schema, writer, reads, verifier,
//! replay, refusals and crash recovery.

use aggountant_domain::PolicySet;
use aggountant_ledger::{
    CreateVoucherRequest, EditableVouchersGate, JournalRange, Ledger, MonthlyReportOptions,
    RestoreVoucherRequest, ReviseVoucherRequest, VoidVoucherRequest, VoucherChangeActor,
    VoucherChangeMeta,
};
use aggountant_model::{
    AccountId, Currency, Date, Hash, Money, PeriodId, Posting, Side, VoucherDraft, VoucherId,
    VoucherSnapshot,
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

fn draft(description: &str, amount: &str, date: &str) -> VoucherDraft {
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

fn create(ledger: &Ledger, request_id: &str, key: &str, amount: &str) -> VoucherId {
    let result = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta(request_id, "create synthetic voucher"),
            draft: draft("Synthetic office purchase", amount, "2026-01-15"),
            natural_keys: vec![key.into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap();
    VoucherId::parse(&result.vouchers[0].id).unwrap()
}

fn init_journal(home: &std::path::Path) -> Ledger {
    Ledger::init_with_gate(home, EditableVouchersGate::Enabled).unwrap()
}

#[test]
fn gate_on_create_revise_void_restore_and_history() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    assert!(ledger.journal_enabled());
    assert_eq!(aggountant_ledger::EDITABLE_VOUCHERS_SCHEMA_VERSION, 10);
    let id = create(&ledger, "req-1", "synthetic:1", "100.00");
    let first = ledger.journal_voucher(&id).unwrap().unwrap();
    assert_eq!(first.version, 1);
    assert_eq!(first.state, "live");
    assert_eq!(first.final_number, None);
    assert_eq!(first.body.postings().len(), 2);
    assert_eq!(ledger.list_journal_live().unwrap().len(), 1);
    assert!(ledger.verify().unwrap().ok);
    let report = ledger.verify_journal().unwrap();
    assert!(report.ok);
    assert_eq!(report.live_count, 1);
    assert_eq!(report.changeset_count, 1);

    let revised = ledger
        .revise_voucher(&ReviseVoucherRequest {
            change: meta("req-2", "fix amount"),
            id: id.clone(),
            base_version: 1,
            draft: draft(
                "Synthetic office purchase corrected",
                "120.00",
                "2026-01-15",
            ),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    assert_eq!(revised.vouchers[0].version, 2);
    assert_ne!(revised.vouchers[0].content_hash, first.content_hash);

    let voided = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("req-3", "duplicate"),
            id: id.clone(),
            base_version: 2,
        })
        .unwrap();
    assert_eq!(voided.vouchers[0].version, 3);
    assert_eq!(voided.vouchers[0].state, "void");
    assert!(ledger.list_journal_live().unwrap().is_empty());
    assert_eq!(ledger.list_journal_history().unwrap().len(), 1);

    let restored = ledger
        .restore_voucher(&RestoreVoucherRequest {
            change: meta("req-4", "restore after checking"),
            id: id.clone(),
            base_version: 3,
        })
        .unwrap();
    assert_eq!(restored.vouchers[0].version, 4);
    assert_eq!(restored.vouchers[0].state, "live");
    assert_eq!(ledger.list_journal_live().unwrap().len(), 1);

    let history = ledger.journal_history(&id).unwrap();
    assert_eq!(history.len(), 4);
    assert_eq!(history[0].kind, "voucher.create");
    assert_eq!(history[1].kind, "voucher.revise");
    assert_eq!(history[2].kind, "voucher.void");
    assert_eq!(history[3].kind, "voucher.restore");
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn reports_read_the_live_state_of_the_journal_store() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let id = create(&ledger, "req-1", "synthetic:1", "100.00");
    let period = PeriodId::parse("2026-01").unwrap();
    let before = ledger
        .monthly_statements_report(&period, "Esimerkki Oy", MonthlyReportOptions::default())
        .unwrap();
    assert_eq!(before.sources.len(), 1);
    let export_before = ledger
        .export_journal(&JournalRange::FiscalYear(2026))
        .unwrap();
    assert_eq!(export_before.transactions.len(), 1);

    ledger
        .revise_voucher(&ReviseVoucherRequest {
            change: meta("req-2", "correct amount"),
            id: id.clone(),
            base_version: 1,
            draft: draft("Synthetic corrected", "150.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let after = ledger
        .monthly_statements_report(&period, "Esimerkki Oy", MonthlyReportOptions::default())
        .unwrap();
    assert_ne!(
        format!("{:?}", before.sections),
        format!("{:?}", after.sections)
    );
    ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("req-3", "void"),
            id: id.clone(),
            base_version: 2,
        })
        .unwrap();
    let empty = ledger
        .monthly_statements_report(&period, "Esimerkki Oy", MonthlyReportOptions::default())
        .unwrap();
    assert!(empty.sources.is_empty());
    let export_after = ledger
        .export_journal(&JournalRange::FiscalYear(2026))
        .unwrap();
    assert!(export_after.transactions.is_empty());
}

#[test]
fn exact_retry_returns_recorded_result_and_reused_keys_or_stale_bases_refuse() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let req = CreateVoucherRequest {
        change: meta("req-1", "create"),
        draft: draft("Synthetic", "100.00", "2026-01-15"),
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
    assert_eq!(retry.changeset_hash, first.changeset_hash);
    assert_eq!(retry.vouchers[0].id, first.vouchers[0].id);

    // Same request id with another intent refuses and adds only a rejection.
    let mut changed = req.clone();
    changed.change.reason = "different reason".into();
    let rejections_before = ledger.rejection_count().unwrap();
    let err = ledger.create_voucher(&changed).unwrap_err();
    assert_eq!(err.error_code(), "IDEMPOTENCY_KEY_REUSE");
    assert_eq!(ledger.rejection_count().unwrap(), rejections_before + 1);
    assert_eq!(ledger.list_journal_live().unwrap().len(), 1);

    // Same natural key with another request id refuses.
    let mut key_reuse = req.clone();
    key_reuse.change.request_id = "req-other".into();
    key_reuse.draft = draft("Synthetic changed", "200.00", "2026-01-15");
    let err = ledger.create_voucher(&key_reuse).unwrap_err();
    assert_eq!(err.error_code(), "IDEMPOTENCY_KEY_REUSE");

    // A create retry through the natural key after void stays bound and replays.
    let id = VoucherId::parse(&first.vouchers[0].id).unwrap();
    ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("req-void", "void"),
            id: id.clone(),
            base_version: 1,
        })
        .unwrap();
    // The same request ID is still the exact recorded result.
    let exact_retry = ledger.create_voucher(&req).unwrap();
    assert!(exact_retry.replayed);
    assert_eq!(exact_retry.vouchers[0].state, "live");
    assert_eq!(ledger.list_journal_live().unwrap().len(), 0);
    // A retry through the natural key with a fresh request ID keeps the alias
    // bound, does not resurrect the voucher, and reports its current void state.
    let mut natural_retry = req.clone();
    natural_retry.change.request_id = "req-retry-natural".into();
    let replay = ledger.create_voucher(&natural_retry).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.vouchers[0].state, "void");
    assert_eq!(replay.changeset_seq, first.changeset_seq);
    assert_eq!(ledger.list_journal_live().unwrap().len(), 0);

    // Stale base version refuses.
    let err = ledger
        .restore_voucher(&RestoreVoucherRequest {
            change: meta("req-stale", "restore"),
            id: id.clone(),
            base_version: 1,
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "STALE_BASE_VERSION");
}

#[test]
fn stale_correction_target_and_target_protection() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let target = create(&ledger, "req-target", "synthetic:target", "100.00");
    let target_view = ledger.journal_voucher(&target).unwrap().unwrap();
    let stale_snapshot = VoucherSnapshot::new(
        target.clone(),
        target_view.version,
        Hash::parse_hex(&target_view.content_hash).unwrap(),
    )
    .unwrap();

    // Revise the target, making the captured snapshot stale.
    ledger
        .revise_voucher(&ReviseVoucherRequest {
            change: meta("req-revise-target", "revise"),
            id: target.clone(),
            base_version: 1,
            draft: draft("Synthetic corrected", "110.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let rejections = ledger.rejection_count().unwrap();
    let err = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta("req-correction", "correct stale target"),
            draft: draft("Synthetic correction", "10.00", "2026-01-16")
                .with_corrects(stale_snapshot)
                .unwrap(),
            natural_keys: vec!["synthetic:correction".into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "STALE_CORRECTION_TARGET");
    assert_eq!(ledger.rejection_count().unwrap(), rejections + 1);
    assert_eq!(ledger.list_journal_live().unwrap().len(), 1);

    // Now create with the current snapshot, then protect the target from change.
    let current = ledger.journal_voucher(&target).unwrap().unwrap();
    let snapshot = VoucherSnapshot::new(
        target.clone(),
        current.version,
        Hash::parse_hex(&current.content_hash).unwrap(),
    )
    .unwrap();
    let correction = ledger
        .create_voucher(&CreateVoucherRequest {
            change: meta("req-correction-ok", "valid correction"),
            draft: draft("Synthetic correction", "5.00", "2026-01-16")
                .with_corrects(snapshot)
                .unwrap(),
            natural_keys: vec!["synthetic:correction-ok".into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap();
    let correction_id = VoucherId::parse(&correction.vouchers[0].id).unwrap();
    let err = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("req-void-protected", "void target"),
            id: target.clone(),
            base_version: current.version,
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "CORRECTION_TARGET_PROTECTED");
    // Voiding the correction lifts the guard.
    ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("req-void-correction", "void correction"),
            id: correction_id,
            base_version: 1,
        })
        .unwrap();
    ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("req-void-target", "void target"),
            id: target,
            base_version: current.version,
        })
        .unwrap();
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn gate_off_keeps_old_format_and_previous_binary_readability() {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init(home.path()).unwrap();
    assert!(!ledger.journal_enabled());
    let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    let version: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 9);
    let next: i64 = conn
        .query_row(
            "SELECT next_number FROM counter WHERE series='main'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(next, 1);
    // Gate-off open refuses a v10 home rather than converting or reading it.
    drop(conn);
    let journal_home = tempfile::tempdir().unwrap();
    let journal = init_journal(journal_home.path());
    drop(journal);
    let err = match Ledger::open(journal_home.path()) {
        Ok(_) => panic!("gate-off open must refuse v10"),
        Err(error) => error,
    };
    assert_eq!(err.error_code(), "STORE_ERROR");
}

#[test]
fn verifier_reports_tampered_metadata_pointer_missing_op_orphan_and_truncation() {
    let base = tempfile::tempdir().unwrap();
    let ledger = init_journal(base.path());
    let id = create(&ledger, "req-1", "synthetic:1", "100.00");
    create(&ledger, "req-2", "synthetic:2", "200.00");
    ledger
        .revise_voucher(&ReviseVoucherRequest {
            change: meta("req-3", "revise"),
            id: id.clone(),
            base_version: 1,
            draft: draft("Synthetic corrected", "120.00", "2026-01-15"),
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let expected = ledger.verify_journal().unwrap();
    assert!(expected.ok);
    assert_eq!(expected.changeset_count, 3);
    assert_eq!(expected.content_count, 3);
    drop(ledger);

    let checkpoint = base.path().join("fiscal.sqlite.journal-checkpoint").clone();

    // Each case uses a copy of the home so one mutation cannot affect another.
    type Mutation = Box<dyn Fn(&Connection)>;
    let cases: Vec<(&str, Mutation)> = vec![
        (
            "tampered metadata",
            Box::new(|conn| {
                conn.execute_batch(
                    "DROP TRIGGER voucher_registry_immutable;
                     UPDATE voucher_registry SET producer = 'tampered' WHERE id = (SELECT id FROM voucher_registry LIMIT 1);",
                )
                .unwrap();
            }),
        ),
        (
            "wrong content pointer",
            Box::new(|conn| {
                conn.execute(
                    "UPDATE voucher_registry SET content_seq = 1 WHERE version = 2",
                    [],
                )
                .unwrap();
            }),
        ),
        (
            "missing operation",
            Box::new(|conn| {
                conn.execute_batch(
                    "DROP TRIGGER changeset_op_no_delete; DELETE FROM changeset_op WHERE cs = 2;",
                )
                .unwrap();
            }),
        ),
        (
            "orphan content row",
            Box::new(|conn| {
                conn.execute_batch(
                    "DROP TRIGGER voucher_content_no_update;
                     DROP TRIGGER voucher_content_no_delete;
                     DROP TRIGGER voucher_content_contiguous;
                     DROP TRIGGER chain_head_no_delete;
                     DROP TRIGGER chain_head_contiguous;
                     INSERT INTO voucher_content(seq, id, prev_hash, hash, canonical_bytes,
                        chart_version, sealed_at, actor, natural_key, request_hash,
                        source_fingerprint, policy_set, software_version, sent_hash, cs)
                     VALUES(4, 'v-00000000000000000000000000000000', X'0000000000000000000000000000000000000000000000000000000000000000',
                        X'1111111111111111111111111111111111111111111111111111111111111111', X'7b7d',
                        'chart', '2026-01-01T00:00:00Z', 'actor', 'key', 'req', NULL, 'policy', 'sw', NULL, 3);
                     UPDATE chain_head SET head_seq = 4, head_hash = X'1111111111111111111111111111111111111111111111111111111111111111' WHERE series='main';",
                )
                .unwrap();
            }),
        ),
        (
            "tampered idempotency key",
            Box::new(|conn| {
                conn.execute_batch(
                    "DROP TRIGGER idempotency_no_update; DROP TRIGGER idempotency_no_delete;
                     UPDATE idempotency SET original_request_hash = 'tampered' WHERE natural_key='synthetic:1';",
                )
                .unwrap();
            }),
        ),
        (
            "tampered link",
            Box::new(|conn| {
                conn.execute_batch(
                    "INSERT INTO voucher_link(correcting_id, target_id, target_version, target_hash, origin_cs)
                     VALUES((SELECT id FROM voucher_registry LIMIT 1),
                            (SELECT id FROM voucher_registry LIMIT 1), 1,
                            X'2222222222222222222222222222222222222222222222222222222222222222', 1);",
                )
                .unwrap();
            }),
        ),
    ];
    for (label, mutate) in cases {
        let dir = tempfile::tempdir().unwrap();
        copy_tree(base.path(), dir.path());
        let conn = Connection::open(dir.path().join("fiscal.sqlite")).unwrap();
        conn.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
        mutate(&conn);
        drop(conn);
        let ledger = Ledger::open_with_gate(dir.path(), EditableVouchersGate::Enabled);
        // Opening may already fail on a violated trigger/checkpoint; either way
        // verification must refuse or the open itself must refuse.
        match ledger {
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

    // Truncated log (against checkpoint): remove the last changeset and its op,
    // leaving internal consistency but losing the checkpointed tail.
    let dir = tempfile::tempdir().unwrap();
    copy_tree(base.path(), dir.path());
    {
        let conn = Connection::open(dir.path().join("fiscal.sqlite")).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys=OFF;
             DROP TRIGGER changeset_no_delete;
             DROP TRIGGER changeset_op_no_delete;
             DROP TRIGGER voucher_content_no_update;
             DROP TRIGGER voucher_content_no_delete;
             DROP TRIGGER voucher_registry_no_delete;
             DROP TRIGGER voucher_registry_immutable;
             DROP TRIGGER chain_head_no_delete;
             DROP TRIGGER chain_head_contiguous;
             UPDATE voucher_registry SET version = 1, content_seq = 1, last_cs = 1, origin_cs = 1;
             DELETE FROM changeset_op WHERE cs = 3;
             DELETE FROM changeset WHERE seq = 3;
             DELETE FROM voucher_content WHERE seq = 3;
             UPDATE chain_head SET head_seq = 2, head_hash = (SELECT hash FROM voucher_content WHERE seq = 2) WHERE series='main';",
        )
        .unwrap();
    }
    let err = match Ledger::open_with_gate(dir.path(), EditableVouchersGate::Enabled) {
        Ok(ledger) => ledger.verify_journal().unwrap_err(),
        Err(error) => error,
    };
    assert_eq!(err.error_code(), "HASH_CHAIN_BROKEN");
    assert!(err.to_string().contains("truncated"), "{err}");
    let _ = checkpoint;
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

fn table_dump(conn: &Connection) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut out = std::collections::BTreeMap::new();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    for table in tables {
        if table == "rejections" {
            continue;
        }
        let cols: Vec<String> = conn
            .prepare(&format!("PRAGMA table_info(\"{table}\")"))
            .unwrap()
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let expr = cols
            .iter()
            .map(|c| format!("quote(\"{c}\")"))
            .collect::<Vec<_>>()
            .join(" || ',' || ");
        let sql = format!("SELECT {expr} FROM \"{table}\" ORDER BY rowid");
        let rows: Vec<String> = conn
            .prepare(&sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        out.insert(table, rows);
    }
    out
}

#[test]
fn a_refusal_changes_nothing_except_the_rejection_log() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let id = create(&ledger, "req-1", "synthetic:1", "100.00");
    let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    let before = table_dump(&conn);
    drop(conn);

    let err = ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("req-stale", "stale base must refuse"),
            id: id.clone(),
            base_version: 7,
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "STALE_BASE_VERSION");
    assert_eq!(ledger.rejection_count().unwrap(), 1);

    let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    let after = table_dump(&conn);
    assert_eq!(before, after);
    assert_eq!(
        conn.query_row("SELECT count(*) FROM rejections", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    drop(conn);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn gate_on_open_refuses_a_v9_home_without_converting_it() {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init(home.path()).unwrap();
    ledger
        .seal(
            &draft("Legacy synthetic", "100.00", "2026-01-15"),
            &aggountant_ledger::SealRequest {
                natural_key: "legacy:1".into(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap();
    drop(ledger);
    let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    let before = table_dump(&conn);
    drop(conn);
    let err = match Ledger::open_with_gate(home.path(), EditableVouchersGate::Enabled) {
        Ok(_) => panic!("gate-on open must refuse a v9 home"),
        Err(error) => error,
    };
    assert_eq!(err.error_code(), "STORE_MIGRATION_REQUIRED");
    let conn = Connection::open(home.path().join("fiscal.sqlite")).unwrap();
    let version: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 9);
    assert_eq!(before, table_dump(&conn));
}

#[test]
fn randomized_long_sequence_matches_a_source_document_model() {
    #[derive(Clone)]
    struct Invoice {
        id: VoucherId,
        key: String,
        cents: i64,
        live: bool,
        version: u64,
        final_no: Option<u64>,
    }
    fn amount(cents: i64) -> String {
        format!("{}.{:02}", cents / 100, cents % 100)
    }
    fn next(seed: &mut u64) -> u64 {
        // Deterministic LCG, no external RNG dependency.
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*seed >> 33) & 0x7fff_ffff
    }

    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let period = PeriodId::parse("2026-01").unwrap();
    let mut model: Vec<Invoice> = Vec::new();
    let mut next_invoice = 0u64;
    let mut seed = 0x5eed_c0de_u64;
    let mut request_counter = 0u64;
    let mut sealed = false;
    let mut current_auth: Option<aggountant_ledger::ClosingAuthority> = None;
    for _step in 0..120 {
        let live_indices: Vec<usize> = model
            .iter()
            .enumerate()
            .filter(|(_, inv)| inv.live)
            .map(|(i, _)| i)
            .collect();
        let void_indices: Vec<usize> = model
            .iter()
            .enumerate()
            .filter(|(_, inv)| !inv.live)
            .map(|(i, _)| i)
            .collect();
        let mut op = if sealed { 4 } else { next(&mut seed) % 5 };
        if op == 1 || op == 2 {
            if live_indices.is_empty() {
                op = if void_indices.is_empty() || next(&mut seed) % 2 == 0 {
                    0
                } else {
                    3
                };
            }
        }
        if op == 3 && (void_indices.is_empty() || sealed) {
            op = if model.len() < 18 { 0 } else { 4 };
        }
        if op == 0 && model.len() >= 18 {
            op = if !void_indices.is_empty() && !sealed {
                3
            } else {
                4
            };
        }
        if op == 4 && sealed {
            // Reopen before filing: all assignments stay; later closes only add
            // numbers for new live unnumbered members.
            ledger
                .reopen_period(
                    &period,
                    current_auth.as_ref().unwrap(),
                    aggountant_ledger::PeriodState::Open,
                    "fuzzer",
                )
                .unwrap();
            sealed = false;
            assert!(ledger.verify_journal().unwrap().ok, "step {_step} reopen");
            continue;
        }
        request_counter += 1;
        let request_id = format!("req-{request_counter}");
        match op {
            0 => {
                let key = format!("invoice-{}", next_invoice);
                next_invoice += 1;
                let cents = 1000 + (next(&mut seed) % 20000) as i64;
                let result = ledger
                    .create_voucher(&CreateVoucherRequest {
                        change: meta(&request_id, "create invoice from source document"),
                        draft: draft(&format!("Invoice {key}"), &amount(cents), "2026-01-15"),
                        natural_keys: vec![key.clone()],
                        producer: "voucher".into(),
                        policy_set: PolicySet::default(),
                        source_fingerprint: None,
                    })
                    .unwrap();
                let id = VoucherId::parse(&result.vouchers[0].id).unwrap();
                model.push(Invoice {
                    id,
                    key,
                    cents,
                    live: true,
                    version: 1,
                    final_no: None,
                });
            }
            1 => {
                let pick = (next(&mut seed) as usize) % live_indices.len();
                let index = live_indices[pick];
                let cents = 1000 + (next(&mut seed) % 20000) as i64;
                let version = model[index].version;
                let id = model[index].id.clone();
                let key = model[index].key.clone();
                let result = ledger
                    .revise_voucher(&ReviseVoucherRequest {
                        change: meta(&request_id, "revise invoice from corrected document"),
                        id,
                        base_version: version,
                        draft: draft(&format!("Invoice {key}"), &amount(cents), "2026-01-15"),
                        policy_set: PolicySet::default(),
                    })
                    .unwrap();
                model[index].cents = cents;
                model[index].version = result.vouchers[0].version;
                assert_eq!(result.vouchers[0].final_number, model[index].final_no);
            }
            2 => {
                let pick = (next(&mut seed) as usize) % live_indices.len();
                let index = live_indices[pick];
                let version = model[index].version;
                let result = ledger
                    .void_voucher(&VoidVoucherRequest {
                        change: meta(&request_id, "cancel invoice document"),
                        id: model[index].id.clone(),
                        base_version: version,
                    })
                    .unwrap();
                model[index].live = false;
                model[index].version = result.vouchers[0].version;
                assert_eq!(model[index].final_no, result.vouchers[0].final_number);
            }
            3 => {
                let pick = (next(&mut seed) as usize) % void_indices.len();
                let index = void_indices[pick];
                let version = model[index].version;
                let result = ledger
                    .restore_voucher(&RestoreVoucherRequest {
                        change: meta(&request_id, "reinstated invoice document"),
                        id: model[index].id.clone(),
                        base_version: version,
                    })
                    .unwrap();
                model[index].live = true;
                model[index].version = result.vouchers[0].version;
                assert_eq!(model[index].final_no, result.vouchers[0].final_number);
            }
            _ => {
                // Open: begin a close, then reject it or seal and assign numbers.
                // The preview must match the source-document model exactly.
                let auth = ledger
                    .begin_close(&period, &format!("run-{request_counter}"), "fuzzer")
                    .unwrap();
                let h = model
                    .iter()
                    .filter_map(|inv| inv.final_no)
                    .max()
                    .unwrap_or(0);
                let expected_assignments: Vec<(String, u64)> = model
                    .iter()
                    .filter(|inv| inv.live && inv.final_no.is_none())
                    .enumerate()
                    .map(|(rank, inv)| (inv.id.as_str().to_string(), h + rank as u64 + 1))
                    .collect();
                let preview = ledger.period_close_preview(&period).unwrap();
                let preview_live: Vec<(String, String)> = preview
                    .members
                    .iter()
                    .filter_map(|m| {
                        m.preview
                            .as_ref()
                            .map(|label| (m.id.clone(), label.clone()))
                    })
                    .collect();
                let expected_preview: Vec<(String, String)> = expected_assignments
                    .iter()
                    .map(|(id, number)| (id.clone(), format!("~2026-01:{number}")))
                    .collect();
                assert_eq!(preview_live, expected_preview, "step {_step}");
                if next(&mut seed) % 4 == 0 {
                    ledger.reject_close(&period, &auth, "fuzzer").unwrap();
                } else {
                    let approval = ledger.period_close_approval(&period).unwrap();
                    let closed = ledger
                        .seal_period_with_approval(
                            &period,
                            &auth,
                            &approval,
                            &meta(&format!("{request_id}-close"), "random close"),
                        )
                        .unwrap();
                    assert_eq!(
                        closed
                            .assignments
                            .iter()
                            .map(|a| (a.id.clone(), a.number))
                            .collect::<Vec<_>>(),
                        expected_assignments,
                        "step {_step}"
                    );
                    let mut cursor = 0usize;
                    for invoice in &mut model {
                        if invoice.live && invoice.final_no.is_none() {
                            invoice.final_no = Some(expected_assignments[cursor].1);
                            cursor += 1;
                        }
                    }
                    assert_eq!(cursor, expected_assignments.len());
                    sealed = true;
                    current_auth = Some(auth);
                }
            }
        }

        // The source-document model is the oracle: an invoice nobody cancelled
        // is in the books exactly once, with its latest amount and permanent
        // number when a close has numbered it.
        assert!(ledger.verify_journal().unwrap().ok, "step {_step}");
        let live = ledger.list_journal_live().unwrap();
        let expected_live: Vec<&Invoice> = model.iter().filter(|inv| inv.live).collect();
        assert_eq!(live.len(), expected_live.len(), "step {_step}");
        let live_ids: std::collections::BTreeSet<String> =
            live.iter().map(|v| v.id.clone()).collect();
        for invoice in &model {
            let view = ledger.journal_voucher(&invoice.id).unwrap().unwrap();
            assert_eq!(view.version, invoice.version, "step {_step}");
            assert_eq!(view.final_number, invoice.final_no, "step {_step}");
            assert_eq!(view.state, if invoice.live { "live" } else { "void" });
            if invoice.live {
                assert!(live_ids.contains(invoice.id.as_str()), "step {_step}");
                let debit = view
                    .body
                    .postings()
                    .iter()
                    .find(|p| p.side == Side::Debit)
                    .unwrap();
                assert_eq!(
                    debit.amount.amount_str(),
                    amount(invoice.cents),
                    "step {_step}"
                );
                if sealed {
                    assert!(view.preview.is_none(), "step {_step}");
                }
            } else {
                assert!(!live_ids.contains(invoice.id.as_str()), "step {_step}");
            }
        }
        if _step % 10 == 0 {
            let report = ledger
                .monthly_statements_report(&period, "Esimerkki Oy", MonthlyReportOptions::default())
                .unwrap();
            assert_eq!(report.sources.len(), expected_live.len(), "step {_step}");
            let export = ledger
                .export_journal(&JournalRange::FiscalYear(2026))
                .unwrap();
            assert_eq!(
                export.transactions.len(),
                expected_live.len(),
                "step {_step}"
            );
        }
    }
    assert!(ledger.verify().unwrap().ok);
    let expected_live = model.iter().filter(|inv| inv.live).count();
    let report = ledger
        .monthly_statements_report(&period, "Esimerkki Oy", MonthlyReportOptions::default())
        .unwrap();
    assert_eq!(report.sources.len(), expected_live);
    let export = ledger
        .export_journal(&JournalRange::FiscalYear(2026))
        .unwrap();
    assert_eq!(export.transactions.len(), expected_live);
}

/// Measurement used for the R2 cost record; run explicitly with `--ignored`.
#[test]
#[ignore]
fn measure_posting_cost_on_1000_and_4000_vouchers() {
    use std::time::Instant;
    for count in [1000u64, 4000] {
        let sample = draft("Synthetic measurement", "10.00", "2026-01-15");
        let legacy_home = tempfile::tempdir().unwrap();
        let legacy = Ledger::init(legacy_home.path()).unwrap();
        let policy = PolicySet::default();
        let started = Instant::now();
        for number in 1..=count {
            legacy
                .seal(
                    &sample,
                    &aggountant_ledger::SealRequest {
                        natural_key: format!("measure:{number}"),
                        actor: "test".into(),
                        policy_set: policy.clone(),
                    },
                )
                .unwrap();
        }
        let legacy_ms = started.elapsed().as_millis();
        let legacy_verify_started = Instant::now();
        assert!(legacy.verify().unwrap().ok);
        let legacy_verify_ms = legacy_verify_started.elapsed().as_millis();

        let journal_home = tempfile::tempdir().unwrap();
        let journal = init_journal(journal_home.path());
        let started = Instant::now();
        for number in 1..=count {
            journal
                .create_voucher(&CreateVoucherRequest {
                    change: meta(&format!("measure-{number}"), "measure posting"),
                    draft: sample.clone(),
                    natural_keys: vec![format!("measure:{number}")],
                    producer: "voucher".into(),
                    policy_set: policy.clone(),
                    source_fingerprint: None,
                })
                .unwrap();
        }
        let journal_ms = started.elapsed().as_millis();
        let journal_verify_started = Instant::now();
        assert!(journal.verify_journal().unwrap().ok);
        let journal_verify_ms = journal_verify_started.elapsed().as_millis();
        println!(
            "MEASURE vouchers={count} legacy_seal_total_ms={legacy_ms} legacy_verify_ms={legacy_verify_ms} \
             journal_create_total_ms={journal_ms} journal_verify_ms={journal_verify_ms}"
        );
    }
}

#[test]
fn export_and_report_use_stable_journal_ids_not_shifted_ordinals() {
    use aggountant_ledger::{JournalFormat, JournalRange};
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "req-a", "synthetic:a", "100.00");
    let b = create(&ledger, "req-b", "synthetic:b", "200.00");
    let before = ledger
        .export_journal(&JournalRange::FiscalYear(2026))
        .unwrap();
    assert_eq!(before.transactions.len(), 2);
    assert!(before
        .transactions
        .iter()
        .all(|t| t.voucher_number == 0 && t.voucher_id.is_some()));
    let before_text = JournalFormat::Hledger.render(&before);
    assert!(before_text.contains(&format!("({})", a.as_str())));
    assert!(before_text.contains(&format!("({})", b.as_str())));
    assert!(!before_text.contains("voucher:0"));
    let period = PeriodId::parse("2026-01").unwrap();
    let before_report = ledger
        .monthly_statements_report(&period, "Esimerkki Oy", MonthlyReportOptions::default())
        .unwrap();
    let before_html = aggountant_ledger::render_monthly_report_html(&before_report);
    assert!(before_html.contains(a.as_str()));
    assert!(before_html.contains(b.as_str()));
    assert!(!before_html.contains("Tosite #"));

    ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("req-void-a", "void a"),
            id: a.clone(),
            base_version: 1,
        })
        .unwrap();
    let after = ledger
        .export_journal(&JournalRange::FiscalYear(2026))
        .unwrap();
    assert_eq!(after.transactions.len(), 1);
    assert_eq!(
        after.transactions[0].voucher_id.as_deref(),
        Some(b.as_str())
    );
    assert_eq!(after.transactions[0].voucher_number, 0);
    let after_text = JournalFormat::Hledger.render(&after);
    assert!(after_text.contains(&format!("({})", b.as_str())));
    assert!(!after_text.contains("voucher:1"));
    let after_report = ledger
        .monthly_statements_report(&period, "Esimerkki Oy", MonthlyReportOptions::default())
        .unwrap();
    let after_html = aggountant_ledger::render_monthly_report_html(&after_report);
    assert!(after_html.contains(b.as_str()));
    assert!(!after_html.contains("Tosite #"));
    assert!(!after_html.contains(a.as_str()));
}

#[test]
fn legacy_seal_and_unmigrated_year_mutations_refuse_on_a_journal_home() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    create(&ledger, "req-1", "synthetic:1", "100.00");
    let period = PeriodId::parse("2026-01").unwrap();
    // Period transitions are open in R3 and each records a changeset boundary.
    let before = ledger.verify_journal().unwrap().changeset_count;
    let auth = ledger.begin_close(&period, "close-run", "test").unwrap();
    assert_eq!(ledger.verify_journal().unwrap().changeset_count, before + 1);
    let view = ledger.reject_close(&period, &auth, "test").unwrap();
    assert_eq!(view.state, aggountant_ledger::PeriodState::Open);
    assert_eq!(ledger.verify_journal().unwrap().changeset_count, before + 2);
    // The legacy seal path and fiscal-year sealing remain refused.
    let seal_err = ledger
        .seal(
            &draft("Legacy seal on journal", "100.00", "2026-01-15"),
            &aggountant_ledger::SealRequest {
                natural_key: "legacy:journal".into(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap_err();
    assert_eq!(seal_err.error_code(), "JOURNAL_NOT_ENABLED");
    let year_err = ledger
        .define_fiscal_year(
            Date::parse("2026-01-01").unwrap(),
            Date::parse("2026-12-31").unwrap(),
            "test",
        )
        .unwrap_err();
    assert_eq!(year_err.error_code(), "JOURNAL_NOT_ENABLED");
    assert_eq!(ledger.rejection_count().unwrap(), 0);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn bridge_creation_rank_is_stable_for_other_report_consumers() {
    let home = tempfile::tempdir().unwrap();
    let ledger = init_journal(home.path());
    let a = create(&ledger, "req-a", "synthetic:a", "100.00");
    let _b = create(&ledger, "req-b", "synthetic:b", "200.00");
    let number_of_b = |ledger: &Ledger| -> u64 {
        ledger
            .year_vouchers(2026)
            .unwrap()
            .into_iter()
            .find(|v| v.postings()[0].amount.amount_str() == "200.00")
            .unwrap()
            .number()
    };
    let before = number_of_b(&ledger);
    ledger
        .void_voucher(&VoidVoucherRequest {
            change: meta("req-void-a", "void a"),
            id: a,
            base_version: 1,
        })
        .unwrap();
    assert_eq!(number_of_b(&ledger), before);
    assert_eq!(ledger.year_vouchers(2026).unwrap().len(), 1);
}
