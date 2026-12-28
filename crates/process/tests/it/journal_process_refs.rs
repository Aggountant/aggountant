//! R5 process integration on the gated journal home: capture crash recovery,
//! matched receipt protection, and a complete close-year with the same figures
//! as a legacy home.

use std::fs;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use aggountant_broker::{
    Broker, ConsultLlmAdapter, EmailPullAdapter, RawResponse, Registry, ScriptedTransport,
    TransportError, Vault, SVC_CONSULT_LLM, SVC_EMAIL_PULL, SVC_KAUPPATILI_PULL,
};
use aggountant_domain::{build_draft, DraftInput, PolicySet};
use aggountant_ledger::{
    CreateProcessVoucherRequest, EditVoucherRequest, EditableVouchersGate, Ledger,
    PeriodCloseApproval, ProcessBinding, ProcessDependencyKind, ProcessDependencySpec,
    VoucherChangeActor, VoucherChangeMeta,
};
use aggountant_model::{Date, PeriodId, VoucherDraft, VoucherId, VoucherSnapshot};
use aggountant_process::{
    CaptureReceiptInput, CloseYearInput, EventPayload, HuntReceiptsInput, MatchStatus,
    ProcessEngine, RunStatus, SystemClock,
};

type Steps = Vec<Result<RawResponse, TransportError>>;
fn ok(status: u16, body: Value) -> Result<RawResponse, TransportError> {
    Ok(RawResponse::new(status, body))
}
fn consult_broker(home: &std::path::Path, script: Steps) -> Broker {
    let mut vault = Vault::new();
    vault.set(SVC_CONSULT_LLM, "secret");
    let mut reg = Registry::new();
    reg.register_stream(Box::new(ConsultLlmAdapter::new(Box::new(
        ScriptedTransport::new(script),
    ))));
    Broker::new(home, vault, reg)
}
fn hunt_broker(home: &std::path::Path, email: Steps) -> Broker {
    let mut vault = Vault::new();
    vault.set(SVC_EMAIL_PULL, "secret");
    vault.set(SVC_KAUPPATILI_PULL, "secret");
    let mut reg = Registry::new();
    reg.register(Box::new(EmailPullAdapter::new(Box::new(
        ScriptedTransport::new(email),
    ))));
    reg.register(Box::new(aggountant_broker::KauppatiliPullAdapter::new(
        Box::new(ScriptedTransport::new(vec![])),
    )));
    Broker::new(home, vault, reg)
}
fn short_hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_be_bytes());
        h.update(p.as_bytes());
    }
    hex::encode(h.finalize())[..32].to_string()
}
fn process_meta(
    action: &str,
    run_id: &str,
    effect: &str,
    resume: &str,
    reason: String,
) -> VoucherChangeMeta {
    VoucherChangeMeta {
        request_id: format!("process-{}", short_hash(&[action, run_id, effect, resume])),
        actor: VoucherChangeActor {
            kind: "process".into(),
            id: "process".into(),
        },
        principal: "aggountant process".into(),
        reason,
    }
}
fn append_gate_answered(home: &std::path::Path, run_id: &str, gate_id: &str) {
    let dir = home.join(format!("process/runs/{run_id}/events"));
    let mut files: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    let last: Value = serde_json::from_slice(&fs::read(files.last().unwrap()).unwrap()).unwrap();
    let seq = last["seq"].as_u64().unwrap() + 1;
    let prev_hash = last["hash"].as_str().unwrap().to_string();
    let ts = aggountant_model::Instant::now().to_string();
    let typed = EventPayload::GateAnswered {
        gate_id: gate_id.to_string(),
        answer: "approve".to_string(),
    };
    let payload_json = serde_json::to_vec(&typed).unwrap();
    let payload = serde_json::to_value(&typed).unwrap();
    let mut h = Sha256::new();
    h.update(prev_hash.as_bytes());
    h.update(1u32.to_be_bytes());
    for field in [
        b"gate_answered".as_slice(),
        ts.as_bytes(),
        payload_json.as_slice(),
    ] {
        h.update((field.len() as u64).to_be_bytes());
        h.update(field);
    }
    let hash = hex::encode(h.finalize());
    let event = json!({
        "seq": seq,
        "event_type": "gate_answered",
        "schema_version": 1,
        "ts": ts,
        "prev_hash": prev_hash,
        "hash": hash,
        "payload": payload
    });
    let bytes = serde_json::to_vec_pretty(&event).unwrap();
    fs::write(dir.join(format!("{seq:06}.json")), bytes).unwrap();
}

fn meta(request_id: &str) -> VoucherChangeMeta {
    VoucherChangeMeta {
        request_id: request_id.into(),
        actor: VoucherChangeActor {
            kind: "agent".into(),
            id: "fictional-agent".into(),
        },
        principal: "Esimerkki Oy".into(),
        reason: "test change".into(),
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
fn snapshot(ledger: &Ledger, id: &VoucherId) -> VoucherSnapshot {
    let view = ledger.journal_voucher(id).unwrap().unwrap();
    VoucherSnapshot::new(
        VoucherId::parse(&view.id).unwrap(),
        view.version,
        aggountant_model::Hash::parse_hex(&view.content_hash).unwrap(),
    )
    .unwrap()
}
fn journal_engine(home: &std::path::Path) -> ProcessEngine {
    ProcessEngine::open_with_gate(home, EditableVouchersGate::Enabled)
}

fn capture_input() -> CaptureReceiptInput {
    serde_json::from_value(json!({
        "period": "2026-Q1",
        "topic": "vat-deductibility",
        "question": "Is the VAT on this passenger-car lease deductible at 70%?",
        "facts": [{"key": "expense_nature", "value": "passenger-car leasing invoice"}],
        "raw_source": "FICTIONAL RECEIPT FIXTURE amount=124.00",
        "nature": "passenger-car-mixed-use",
        "receipt_vat": {"amount": "124.00", "currency": "EUR"},
        "claimed_business_share": "0.70",
        "document_date": "2026-03-14",
        "obligation": {
            "kind": "ajopaivakirja-missing",
            "description": "ajopäiväkirja puuttuu",
            "deadline": "2026-04-30"
        },
        "knowledge_slug": "passenger-car-lease-vat",
        "draft": {
            "document_date": "2026-03-14",
            "posting_date": "2026-03-14",
            "description": "Auton leasing",
            "postings": [
                {"account": "7690", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "debit"},
                {"account": "1910", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "credit"}
            ]
        },
        "tool_results": []
    }))
    .unwrap()
}

#[test]
fn capture_crash_between_posting_and_obligation_converges_on_resume_once() {
    let home = tempfile::tempdir().unwrap();
    let mut ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    let engine = journal_engine(home.path());
    let broker = consult_broker(
        home.path(),
        vec![ok(
            200,
            json!({"type": "final", "advice": {"summary": "deterministic", "citations": ["fixture"]}}),
        )],
    );
    let input = capture_input();
    let run = engine
        .start_capture_receipt(&input, &PolicySet::default())
        .unwrap();
    let run_id = run.run_id.clone();
    engine
        .answer_capture_receipt(
            &run_id,
            "ApproveConsultDisclosure",
            "approve",
            &broker,
            &SystemClock,
        )
        .unwrap();
    // Read the persisted state to build the same process create the run would
    // post, then post it as if the run crashed after the ledger COMMIT and
    // before the obligation effect.
    let state: Value = serde_json::from_slice(
        &fs::read(
            home.path()
                .join(format!("process/runs/{run_id}/capture_state.json")),
        )
        .unwrap(),
    )
    .unwrap();
    let draft_sent_hash = state["draft_sent_hash"].as_str().unwrap();
    let period = state["period"].as_str().unwrap();
    let natural_key = format!("capture:{period}:{draft_sent_hash}");
    let draft_input: DraftInput = serde_json::from_value(state["draft"].clone()).unwrap();
    let draft = build_draft(draft_input).unwrap();
    let effect_key = "seal-voucher";
    let create_meta = process_meta(
        "voucher",
        &run_id,
        effect_key,
        &natural_key,
        format!("run {run_id} effect {effect_key}: process voucher {natural_key}"),
    );
    ledger
        .create_process_voucher(&CreateProcessVoucherRequest {
            change: create_meta,
            draft,
            natural_keys: vec![natural_key.clone()],
            producer: "process:capture-receipt".into(),
            policy_set: PolicySet {
                id: state["policy_set"].as_str().unwrap().to_string(),
            },
            source_fingerprint: None,
            binding: ProcessBinding {
                run_id: run_id.clone(),
                effect_key: effect_key.into(),
                resume_key: natural_key.clone(),
                kind: "capture-receipt".into(),
                dependencies: vec![ProcessDependencySpec {
                    id: format!("obligation:obl-{run_id}"),
                    kind: ProcessDependencyKind::Obligation,
                    reference: format!(
                        "obligation obl-{run_id} (ajopaivakirja-missing, period {period})"
                    ),
                }],
            },
        })
        .unwrap();
    let posted = ledger.verify_journal().unwrap().live_count;
    assert_eq!(posted, 1);
    // Before the obligation file exists, dependent process reads fail closed
    // instead of reporting no blocker for the open journal obligation.
    let missing = engine.obligations().list().unwrap_err();
    assert!(
        missing.to_string().contains(&format!("obl-{run_id}")),
        "{missing}"
    );
    // The pending effect protects the voucher before the dependent obligation.
    let live = ledger.list_journal_live().unwrap();
    let voucher_id = VoucherId::parse(&live[0].id).unwrap();
    let err = ledger
        .void_voucher(&aggountant_ledger::VoidVoucherRequest {
            change: meta("void-open"),
            snapshot: snapshot(&ledger, &voucher_id),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    assert!(err.to_string().contains(&run_id), "{err}");
    assert!(err.to_string().contains("pending effect"), "{err}");
    assert!(err.to_string().contains("resume run"), "{err}");

    // Resuming the answered gate completes the obligation and the pending
    // effect, never posting the voucher again.
    append_gate_answered(home.path(), &run_id, "ApproveVoucher");
    let view = engine
        .resume_capture_receipt(&run_id, &broker, &SystemClock)
        .unwrap();
    assert_eq!(view.status, RunStatus::AwaitingGate);
    assert_eq!(ledger.verify_journal().unwrap().live_count, 1);
    assert_eq!(
        engine
            .obligations()
            .open_for_period(&PeriodId::parse("2026-Q1").unwrap())
            .unwrap()
            .len(),
        1
    );
    assert!(ledger.verify_journal().unwrap().ok);

    // Resolve the obligation; the release is recorded and the obligation file
    // disagrees no more. The completed run does not protect its voucher, so a
    // normal void now succeeds (its history keeps the producer record).
    let obligation = engine.obligations().list().unwrap().remove(0);
    engine.obligations().resolve(&obligation.id).unwrap();
    assert!(ledger.verify_journal().unwrap().ok);
    let resolved = engine.obligations().get(&obligation.id).unwrap();
    assert_eq!(
        resolved.status,
        aggountant_process::ObligationStatus::Resolved
    );
    ledger
        .void_voucher(&aggountant_ledger::VoidVoucherRequest {
            change: meta("void-after"),
            snapshot: snapshot(&ledger, &voucher_id),
        })
        .unwrap();
    assert!(ledger.verify_journal().unwrap().ok);
    let _ = &mut ledger;
}

#[test]
fn hunt_crash_between_posting_and_matched_marker_converges_and_protects_receipt() {
    let home = tempfile::tempdir().unwrap();
    let mut ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    let engine = journal_engine(home.path());
    let found = json!({
        "email_body": "SECRET-BODY must not persist",
        "document": {"receipt": "WK-999", "amount": "124.00"}
    });
    let broker = hunt_broker(home.path(), vec![ok(200, found)]);
    let input: HuntReceiptsInput = serde_json::from_value(json!({
        "transactions": [{
            "bank_account": "FI2112345600000785",
            "txn_id": "t1",
            "counterparty": "Verkkokauppa Oy",
            "amount": {"amount": "124.00", "currency": "EUR"},
            "date": "2026-03-14",
            "evidence_status": "missing",
            "proposed_draft": {
                "document_date": "2026-03-14",
                "posting_date": "2026-03-14",
                "description": "Verkkokauppa osto",
                "postings": [
                    {"account": "7690", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "debit"},
                    {"account": "1910", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "credit"}
                ]
            }
        }]
    }))
    .unwrap();
    let run = engine
        .start_hunt_receipts(&input, &broker, &PolicySet::default(), &SystemClock)
        .unwrap();
    let run_id = run.run_id.clone();
    let gate = "ApproveMatch:FI2112345600000785:t1";
    let state: Value = serde_json::from_slice(
        &fs::read(
            home.path()
                .join(format!("process/runs/{run_id}/hunt_state.json")),
        )
        .unwrap(),
    )
    .unwrap();
    let txn = &state["txns"][0];
    let draft_input: DraftInput = serde_json::from_value(txn["draft_body"].clone()).unwrap();
    let draft = build_draft(draft_input).unwrap();
    let natural_key = aggountant_process::Intake::candidate_id("FI2112345600000785", "t1");
    let intake_id = txn["intake_id"].as_str().unwrap().to_string();
    let effect_key = "seal:FI2112345600000785:t1";
    let create_meta = process_meta(
        "voucher",
        &run_id,
        effect_key,
        &natural_key,
        format!("run {run_id} effect {effect_key}: process voucher {natural_key}"),
    );
    ledger
        .create_process_voucher(&CreateProcessVoucherRequest {
            change: create_meta,
            draft,
            natural_keys: vec![natural_key.clone()],
            producer: "process:hunt-receipts".into(),
            policy_set: PolicySet {
                id: state["policy_set"].as_str().unwrap().to_string(),
            },
            source_fingerprint: None,
            binding: ProcessBinding {
                run_id: run_id.clone(),
                effect_key: effect_key.into(),
                resume_key: natural_key.clone(),
                kind: "hunt-receipts".into(),
                dependencies: vec![ProcessDependencySpec {
                    id: format!("matched-receipt:{intake_id}"),
                    kind: ProcessDependencyKind::MatchedReceipt,
                    reference: format!("intake candidate {intake_id} of run {run_id}"),
                }],
            },
        })
        .unwrap();
    assert_eq!(ledger.verify_journal().unwrap().live_count, 1);
    append_gate_answered(home.path(), &run_id, gate);
    let view = engine
        .resume_hunt_receipts(&run_id, &broker, &SystemClock)
        .unwrap();
    assert_eq!(view.status, RunStatus::Completed);
    assert_eq!(ledger.verify_journal().unwrap().live_count, 1);
    let candidate = aggountant_process::Intake::open(home.path())
        .get(&intake_id)
        .unwrap();
    assert_eq!(candidate.status, MatchStatus::Matched);
    let matched = candidate.matched_voucher.unwrap();
    assert_eq!(matched.current_entries.len(), 1);
    assert_eq!(matched.current_entries[0].number, 1);
    // A repeated hunt of the same transaction reuses the key and the existing
    // matched-receipt dependency without posting again.
    let broker2 = hunt_broker(
        home.path(),
        vec![ok(
            200,
            json!({
                "email_body": "SECRET-BODY must not persist",
                "document": {"receipt": "WK-999", "amount": "124.00"}
            }),
        )],
    );
    let view2 = engine
        .start_hunt_receipts(&input, &broker2, &PolicySet::default(), &SystemClock)
        .unwrap();
    engine.answer_hunt(&view2.run_id, gate, "approve").unwrap();
    assert_eq!(
        engine.show(&view2.run_id).unwrap().status,
        RunStatus::Completed
    );
    assert_eq!(ledger.verify_journal().unwrap().live_count, 1);
    let again = aggountant_process::Intake::open(home.path())
        .get(&intake_id)
        .unwrap();
    assert_eq!(again.status, MatchStatus::Matched);
    assert_eq!(
        again.matched_voucher.unwrap().current_entries[0].id,
        matched.current_entries[0].id
    );
    assert!(ledger.verify_journal().unwrap().ok);
    // Matched receipt cannot be removed.
    let id = VoucherId::parse(&matched.current_entries[0].id).unwrap();
    let err = ledger
        .void_voucher(&aggountant_ledger::VoidVoucherRequest {
            change: meta("void-matched"),
            snapshot: snapshot(&ledger, &id),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    assert!(err.to_string().contains(&run_id), "{err}");
    assert!(err.to_string().contains(&intake_id), "{err}");
    assert!(ledger.verify_journal().unwrap().ok);
    let _ = &mut ledger;
}

#[test]
fn close_year_on_a_journal_home_matches_the_legacy_statements() {
    fn seed(home: &std::path::Path, journal: bool) -> ProcessEngine {
        let ledger = if journal {
            Ledger::init_with_gate(home, EditableVouchersGate::Enabled).unwrap()
        } else {
            Ledger::init(home).unwrap()
        };
        for (key, amount, date, debit, credit) in [
            ("cap", "5000.00", "2026-01-05", "1910", "2000"),
            ("sale", "10000.00", "2026-03-31", "1910", "3000"),
            ("exp", "2000.00", "2026-06-30", "7690", "1910"),
        ] {
            let d = Date::parse(date).unwrap();
            let body = VoucherDraft::new(
                d,
                d,
                format!("Synthetic {key}"),
                vec![
                    aggountant_model::Posting {
                        account: aggountant_model::AccountId::new(debit).unwrap(),
                        amount: aggountant_model::Money::parse(
                            amount,
                            aggountant_model::Currency::new("EUR").unwrap(),
                        )
                        .unwrap(),
                        side: aggountant_model::Side::Debit,
                        vat_code: None,
                    },
                    aggountant_model::Posting {
                        account: aggountant_model::AccountId::new(credit).unwrap(),
                        amount: aggountant_model::Money::parse(
                            amount,
                            aggountant_model::Currency::new("EUR").unwrap(),
                        )
                        .unwrap(),
                        side: aggountant_model::Side::Credit,
                        vat_code: None,
                    },
                ],
                None,
            )
            .unwrap();
            if journal {
                ledger
                    .create_voucher(&aggountant_ledger::CreateVoucherRequest {
                        change: meta(key),
                        draft: body,
                        natural_keys: vec![key.into()],
                        producer: "voucher".into(),
                        policy_set: PolicySet::default(),
                        source_fingerprint: None,
                    })
                    .unwrap();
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
                    .unwrap();
            }
        }
        for q in 1..=4 {
            let p = PeriodId::new(2026, q).unwrap();
            let auth = ledger.begin_close(&p, &format!("q{q}"), "test").unwrap();
            if journal {
                let approval: PeriodCloseApproval = ledger.period_close_approval(&p).unwrap();
                ledger
                    .seal_period_with_approval(&p, &auth, &approval, &meta(&format!("seal-q{q}")))
                    .unwrap();
            } else {
                ledger.seal_period(&p, &auth, "test").unwrap();
            }
        }
        if journal {
            journal_engine(home)
        } else {
            ProcessEngine::open(home)
        }
    }
    fn close_input() -> CloseYearInput {
        CloseYearInput {
            year: 2026,
            assets: vec![],
            removed_assets: vec![],
            accruals: vec![aggountant_domain::AccrualInput {
                accrual_id: "sahko".into(),
                description: "sähkölaskun jaksotus".into(),
                debit_account: aggountant_model::AccountId::new("7010").unwrap(),
                credit_account: aggountant_model::AccountId::new("2760").unwrap(),
                amount: aggountant_model::Money::parse(
                    "300.00",
                    aggountant_model::Currency::new("EUR").unwrap(),
                )
                .unwrap(),
            }],
            corrections: vec![],
        }
    }
    let legacy_home = tempfile::tempdir().unwrap();
    let legacy_engine = seed(legacy_home.path(), false);
    let started = legacy_engine
        .start_close_year(&close_input(), &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    for gate in [
        "ApproveAdjustments",
        "ApproveTaseErittelyt",
        "ApproveLiitetiedot",
        "ApproveStatements",
    ] {
        legacy_engine
            .answer_close_year(&run_id, gate, "approve")
            .unwrap();
    }
    assert_eq!(
        legacy_engine.show(&run_id).unwrap().status,
        RunStatus::Completed
    );
    let legacy_archive: Value = serde_json::from_slice(
        &fs::read(legacy_home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();

    let journal_home = tempfile::tempdir().unwrap();
    let journal_engine = seed(journal_home.path(), true);
    let started = journal_engine
        .start_close_year(&close_input(), &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    for gate in [
        "ApproveAdjustments",
        "ApproveTaseErittelyt",
        "ApproveLiitetiedot",
        "ApproveStatements",
    ] {
        journal_engine
            .answer_close_year(&run_id, gate, "approve")
            .unwrap();
    }
    assert_eq!(
        journal_engine.show(&run_id).unwrap().status,
        RunStatus::Completed
    );
    let journal_archive: Value = serde_json::from_slice(
        &fs::read(journal_home.path().join("archive/2026/tilinpaatos.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(journal_archive["statements"], legacy_archive["statements"]);
    let ledger =
        Ledger::open_with_gate(journal_home.path(), EditableVouchersGate::Enabled).unwrap();
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn rehunting_a_matched_receipt_and_discarding_keeps_the_match_record() {
    let home = tempfile::tempdir().unwrap();
    let _ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    let engine = journal_engine(home.path());
    let input: HuntReceiptsInput = serde_json::from_value(json!({
        "transactions": [{
            "bank_account": "FI2112345600000785",
            "txn_id": "t1",
            "counterparty": "Verkkokauppa Oy",
            "amount": {"amount": "124.00", "currency": "EUR"},
            "date": "2026-03-14",
            "evidence_status": "missing",
            "proposed_draft": {
                "document_date": "2026-03-14",
                "posting_date": "2026-03-14",
                "description": "Verkkokauppa osto",
                "postings": [
                    {"account": "7690", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "debit"},
                    {"account": "1910", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "credit"}
                ]
            }
        }]
    }))
    .unwrap();
    let found = || {
        vec![ok(
            200,
            json!({"document": {"receipt": "WK-999", "amount": "124.00"}}),
        )]
    };
    let b1 = hunt_broker(home.path(), found());
    let v1 = engine
        .start_hunt_receipts(&input, &b1, &PolicySet::default(), &SystemClock)
        .unwrap();
    engine
        .answer_hunt(&v1.run_id, "ApproveMatch:FI2112345600000785:t1", "approve")
        .unwrap();
    let id = aggountant_process::Intake::candidate_id("FI2112345600000785", "t1");
    let matched = aggountant_process::Intake::open(home.path())
        .get(&id)
        .unwrap()
        .matched_voucher
        .unwrap();
    let b2 = hunt_broker(home.path(), found());
    let v2 = engine
        .start_hunt_receipts(&input, &b2, &PolicySet::default(), &SystemClock)
        .unwrap();
    engine
        .answer_hunt(&v2.run_id, "ApproveMatch:FI2112345600000785:t1", "discard")
        .unwrap();
    let after = aggountant_process::Intake::open(home.path())
        .get(&id)
        .unwrap();
    assert_eq!(after.status, MatchStatus::Matched);
    assert_eq!(
        after.matched_voucher.unwrap().current_entries[0].id,
        matched.current_entries[0].id
    );
}

#[test]
fn gate_off_intake_json_keeps_its_old_shape() {
    let home = tempfile::tempdir().unwrap();
    let _ledger = Ledger::init(home.path()).unwrap();
    let engine = ProcessEngine::open(home.path());
    let broker = hunt_broker(
        home.path(),
        vec![ok(
            200,
            json!({"document": {"receipt": "WK-999", "amount": "124.00"}}),
        )],
    );
    let input: HuntReceiptsInput = serde_json::from_value(json!({
        "transactions": [{
            "bank_account": "FI2112345600000785",
            "txn_id": "t1",
            "counterparty": "Verkkokauppa Oy",
            "amount": {"amount": "124.00", "currency": "EUR"},
            "date": "2026-03-14",
            "evidence_status": "missing",
            "proposed_draft": {
                "document_date": "2026-03-14",
                "posting_date": "2026-03-14",
                "description": "Verkkokauppa osto",
                "postings": [
                    {"account": "7690", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "debit"},
                    {"account": "1910", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "credit"}
                ]
            }
        }]
    }))
    .unwrap();
    engine
        .start_hunt_receipts(&input, &broker, &PolicySet::default(), &SystemClock)
        .unwrap();
    let dir = home.path().join("intake");
    let file = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "json"))
        .unwrap();
    let text = fs::read_to_string(file).unwrap();
    assert!(!text.contains("matched_voucher"), "{text}");
}

fn live_voucher_ids(ledger: &Ledger) -> Vec<VoucherId> {
    ledger
        .list_journal_live()
        .unwrap()
        .into_iter()
        .map(|v| VoucherId::parse(&v.id).unwrap())
        .collect()
}

fn run_capture_to_voucher(
    engine: &ProcessEngine,
    home: &std::path::Path,
    input: &CaptureReceiptInput,
) -> String {
    let broker = consult_broker(
        home,
        vec![ok(
            200,
            json!({"type": "final", "advice": {"summary": "deterministic", "citations": ["fixture"]}}),
        )],
    );
    let run = engine
        .start_capture_receipt(input, &PolicySet::default())
        .unwrap();
    let run_id = run.run_id.clone();
    engine
        .answer_capture_receipt(
            &run_id,
            "ApproveConsultDisclosure",
            "approve",
            &broker,
            &SystemClock,
        )
        .unwrap();
    engine
        .answer_capture_receipt(&run_id, "ApproveVoucher", "approve", &broker, &SystemClock)
        .unwrap();
    run_id
}

#[test]
fn end_to_end_capture_correct_account_and_pay_obligation_after_edit() {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    let engine = journal_engine(home.path());
    let input = capture_input();
    let run_id = run_capture_to_voucher(&engine, home.path(), &input);
    assert_eq!(live_voucher_ids(&ledger).len(), 1);
    let original = live_voucher_ids(&ledger)[0].clone();
    let obligation_id = format!("obl-{run_id}");
    let obligation = engine.obligations().get(&obligation_id).unwrap();
    assert_eq!(
        obligation.status,
        aggountant_process::ObligationStatus::Open
    );
    assert_eq!(ledger.verify_journal().unwrap().live_count, 1);

    // Correct the wrong account on the captured receipt; the obligation and
    // natural key follow in one changeset.
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("capture-edit-account"),
            snapshot: snapshot(&ledger, &original),
            draft: {
                let view = ledger.journal_voucher(&original).unwrap().unwrap();
                let draft = match &view.body {
                    aggountant_ledger::VoucherEntryBodyView::Ordinary(body) => body.draft(),
                    _ => panic!("ordinary expected"),
                };
                let mut value = serde_json::to_value(&draft).unwrap();
                value["postings"][0]["account"] = json!("7010");
                serde_json::from_value(value).unwrap()
            },
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let corrected = VoucherId::parse(&edit.created[0].id).unwrap();
    assert_eq!(edit.created[0].number, Some(1));
    let dep = ledger
        .journal_dependency(&format!("obligation:{obligation_id}"))
        .unwrap()
        .unwrap();
    assert_eq!(dep.state, "open");
    assert_eq!(dep.entry_id, corrected.as_str());
    // Process files reconcile from the journal; obligation is still open.
    engine.reconcile_journal_dependencies().unwrap();
    assert_eq!(
        engine.obligations().get(&obligation_id).unwrap().status,
        aggountant_process::ObligationStatus::Open
    );

    // Pay/resolve the obligation after the edit: release lands on the current entry.
    let resolved = engine.obligations().resolve(&obligation_id).unwrap();
    assert_eq!(
        resolved.status,
        aggountant_process::ObligationStatus::Resolved
    );
    let dep = ledger
        .journal_dependency(&format!("obligation:{obligation_id}"))
        .unwrap()
        .unwrap();
    assert_eq!(dep.state, "released");
    assert_eq!(dep.entry_id, corrected.as_str());
    assert_eq!(dep.release_action.as_deref(), Some("settled"));
    // A stale process file written before the crash converges from the journal.
    let mut stale = resolved.clone();
    stale.status = aggountant_process::ObligationStatus::Open;
    stale.resolution_action = None;
    stale.resolution_reason = None;
    fs::write(
        home.path()
            .join(format!("process/obligations/{obligation_id}.json")),
        serde_json::to_vec_pretty(&stale).unwrap(),
    )
    .unwrap();
    engine.reconcile_journal_dependencies().unwrap();
    // Use the raw getter through list (auto-reconciles) to observe convergence.
    let after = engine
        .obligations()
        .list()
        .unwrap()
        .into_iter()
        .find(|o| o.id == obligation_id)
        .unwrap();
    assert_eq!(after.status, aggountant_process::ObligationStatus::Resolved);
    assert_eq!(after.resolution_action.as_deref(), Some("settled"));
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn end_to_end_capture_same_invoice_twice_and_void_one() {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    let engine = journal_engine(home.path());
    let input = capture_input();
    let run1 = run_capture_to_voucher(&engine, home.path(), &input);
    let run2 = run_capture_to_voucher(&engine, home.path(), &input);
    assert_ne!(run1, run2);
    let ids = live_voucher_ids(&ledger);
    assert_eq!(ids.len(), 2);
    assert_eq!(ledger.verify_journal().unwrap().live_count, 2);
    let duplicate = ids[1].clone();
    let keep = ids[0].clone();
    let duplicate_obligation = format!("obl-{run2}");
    let keep_obligation = format!("obl-{run1}");
    assert_eq!(
        engine
            .obligations()
            .get(&duplicate_obligation)
            .unwrap()
            .status,
        aggountant_process::ObligationStatus::Open
    );
    // Void without stating what happens to the open obligation is refused by name.
    let err = ledger
        .void_voucher(&aggountant_ledger::VoidVoucherRequest {
            change: meta("dup-void-missing"),
            snapshot: snapshot(&ledger, &duplicate),
        })
        .unwrap_err();
    assert_eq!(err.error_code(), "DEPENDENCY_PROTECTED");
    assert!(err.to_string().contains(&duplicate_obligation), "{err}");
    assert!(
        err.to_string().contains("ObligationDisposition::Settle"),
        "{err}"
    );
    // State that the duplicate's obligation ends with it.
    let void = ledger
        .void_voucher_with_dependencies(
            &aggountant_ledger::VoidVoucherRequest {
                change: meta("dup-void"),
                snapshot: snapshot(&ledger, &duplicate),
            },
            &aggountant_ledger::DependencyDisposition {
                obligation: Some(aggountant_ledger::ObligationDisposition::Settle {
                    reason: "duplicate invoice".into(),
                }),
                ..Default::default()
            },
        )
        .unwrap();
    // The process file still says open until reconciliation; then both agree.
    engine.reconcile_journal_dependencies().unwrap();
    let dup = engine.obligations().get(&duplicate_obligation).unwrap();
    assert_eq!(dup.status, aggountant_process::ObligationStatus::Resolved);
    assert_eq!(dup.resolution_action.as_deref(), Some("ended"));
    assert_eq!(dup.resolution_reason.as_deref(), Some("duplicate invoice"));
    assert_eq!(
        engine.obligations().get(&keep_obligation).unwrap().status,
        aggountant_process::ObligationStatus::Open
    );
    assert_eq!(live_voucher_ids(&ledger), vec![keep.clone()]);
    // Undoing the void restores the entry and opens the obligation again; the
    // process file follows the journal back to open.
    let undo = ledger
        .undo_changeset(&aggountant_ledger::UndoChangesetRequest {
            change: meta("dup-undo"),
            target_changeset_seq: void.changeset_seq,
            target_changeset_hash: void.changeset_hash.clone(),
        })
        .unwrap();
    let restored = VoucherId::parse(&undo.created[0].id).unwrap();
    engine.reconcile_journal_dependencies().unwrap();
    let restored_obligation = engine.obligations().get(&duplicate_obligation).unwrap();
    assert_eq!(
        restored_obligation.status,
        aggountant_process::ObligationStatus::Open
    );
    assert!(restored_obligation.resolution_action.is_none());
    assert!(restored_obligation.resolution_reason.is_none());
    let dep = ledger
        .journal_dependency(&format!("obligation:{duplicate_obligation}"))
        .unwrap()
        .unwrap();
    assert_eq!(dep.state, "open");
    assert_eq!(dep.entry_id, restored.as_str());
    assert_eq!(live_voucher_ids(&ledger).len(), 2);
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn end_to_end_hunt_match_to_bank_and_change_vat_treatment() {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    let engine = journal_engine(home.path());
    let found = json!({
        "email_body": "SECRET-BODY must not persist",
        "document": {"receipt": "WK-777", "amount": "124.00"}
    });
    let broker = hunt_broker(home.path(), vec![ok(200, found)]);
    let input: HuntReceiptsInput = serde_json::from_value(json!({
        "transactions": [{
            "bank_account": "FI2112345600000785",
            "txn_id": "t-vat",
            "counterparty": "Verkkokauppa Oy",
            "amount": {"amount": "124.00", "currency": "EUR"},
            "date": "2026-03-14",
            "evidence_status": "missing",
            "proposed_draft": {
                "document_date": "2026-03-14",
                "posting_date": "2026-03-14",
                "description": "Verkkokauppa osto",
                "postings": [
                    {"account": "7690", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "debit"},
                    {"account": "1910", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "credit"}
                ]
            }
        }]
    }))
    .unwrap();
    let view = engine
        .start_hunt_receipts(&input, &broker, &PolicySet::default(), &SystemClock)
        .unwrap();
    let run_id = view.run_id.clone();
    let gate = "ApproveMatch:FI2112345600000785:t-vat";
    engine.answer_hunt(&run_id, gate, "approve").unwrap();
    let voucher_id = live_voucher_ids(&ledger)[0].clone();
    let intake_id = aggountant_process::Intake::candidate_id("FI2112345600000785", "t-vat");
    let intake = aggountant_process::Intake::open(home.path());
    let candidate = intake.get(&intake_id).unwrap();
    assert_eq!(candidate.status, aggountant_process::MatchStatus::Matched);
    assert_eq!(
        candidate.matched_voucher.as_ref().unwrap().current_entries[0].id,
        voucher_id.as_str()
    );

    // Match the receipt to a bank entry by binding the bank event to the exact snapshot.
    let statement = ledger
        .attach_artifact(b"<synthetic bank statement/>")
        .unwrap();
    let facts = aggountant_ledger::BankEntryFacts {
        bank_ref: "REF-HUNT".into(),
        bank_account: aggountant_model::AccountId::new("1910").unwrap(),
        amount: aggountant_model::Money::parse(
            "124.00",
            aggountant_model::Currency::new("EUR").unwrap(),
        )
        .unwrap(),
        bank_side: aggountant_model::Side::Credit,
        booking_date: aggountant_model::Date::parse("2026-03-14").unwrap(),
        value_date: None,
    };
    let event_key = "bank-import:test:holvi:FI2112345600000785:REF-HUNT".to_string();
    let entries = [aggountant_ledger::BankEventEntry {
        event_key: event_key.clone(),
        source_fingerprint: "fp-hunt".into(),
        facts,
        booking: aggountant_ledger::BankEventBooking::ExistingSnapshot {
            snapshot: snapshot(&ledger, &voucher_id),
        },
    }];
    let change = meta("hunt-bank");
    let batch = aggountant_ledger::BankBatch {
        artifact: statement,
        entries: &entries,
        unbooked: &[],
        backfill: &[],
        actor: &change.actor.id,
        policy_set: "fi.core.2026-01@stub",
        event_key_prefix: "bank-import:test:",
        change: Some(&change),
    };
    let report = ledger.seal_bank_batch(&batch).unwrap();
    assert!(report.written);
    assert_eq!(
        report.results[0].outcome,
        aggountant_ledger::BankEventOutcome::BoundExistingVoucher
    );

    // Change the VAT treatment on the matched receipt; dependency, bank link and
    // intake snapshot follow in one changeset.
    let old_view = ledger.journal_voucher(&voucher_id).unwrap().unwrap();
    let old_draft = match &old_view.body {
        aggountant_ledger::VoucherEntryBodyView::Ordinary(body) => body.draft(),
        _ => panic!("ordinary expected"),
    };
    let mut draft_value = serde_json::to_value(&old_draft).unwrap();
    draft_value["postings"][0]["vat_code"] = json!("purchase-domestic-standard");
    let new_draft: aggountant_model::VoucherDraft = serde_json::from_value(draft_value).unwrap();
    let edit = ledger
        .edit_voucher(&EditVoucherRequest {
            change: meta("hunt-vat-edit"),
            snapshot: snapshot(&ledger, &voucher_id),
            draft: new_draft,
            policy_set: PolicySet::default(),
        })
        .unwrap();
    let corrected = VoucherId::parse(&edit.created[0].id).unwrap();
    let dep = ledger
        .journal_dependency(&format!("matched-receipt:{intake_id}"))
        .unwrap()
        .unwrap();
    assert_eq!(dep.state, "open");
    assert_eq!(dep.entry_id, corrected.as_str());
    let event = ledger.journal_bank_event(&event_key).unwrap().unwrap();
    assert_eq!(event.voucher_id.as_deref(), Some(corrected.as_str()));
    // The intake file still carries the old snapshot until reconciled from the journal.
    engine.reconcile_journal_dependencies().unwrap();
    let candidate = intake.get(&intake_id).unwrap();
    assert_eq!(candidate.status, aggountant_process::MatchStatus::Matched);
    assert_eq!(
        candidate.matched_voucher.as_ref().unwrap().current_entries[0].id,
        corrected.as_str()
    );
    // A bank-linked matched receipt can be removed through the human bank
    // dismissal path when the dismissal states Unmatch.
    let dismissed = ledger
        .dismiss_bank_event_with_dependencies(
            &aggountant_ledger::BankExceptionRequest {
                change: human_meta("hunt-bank-dismiss", "wrong bank entry"),
                event_key: event_key.clone(),
                voucher: snapshot(&ledger, &corrected),
            },
            &aggountant_ledger::DependencyDisposition {
                matched_receipt: Some(aggountant_ledger::MatchedReceiptDisposition::Unmatch {
                    reason: "wrong bank entry".into(),
                }),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(dismissed.event.voucher_id.is_none());
    let dep = ledger
        .journal_dependency(&format!("matched-receipt:{intake_id}"))
        .unwrap()
        .unwrap();
    assert_eq!(dep.state, "released");
    assert_eq!(dep.release_action.as_deref(), Some("unmatched"));
    engine.reconcile_journal_dependencies().unwrap();
    let candidate = intake.get(&intake_id).unwrap();
    assert_eq!(candidate.status, aggountant_process::MatchStatus::Pending);
    assert!(candidate.matched_voucher.is_none());
    assert_eq!(candidate.status_reason.as_deref(), Some("wrong bank entry"));
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn void_matched_receipt_unmatch_and_discard_reconcile_intake() {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init_with_gate(home.path(), EditableVouchersGate::Enabled).unwrap();
    let engine = journal_engine(home.path());
    let input: HuntReceiptsInput = serde_json::from_value(json!({
        "transactions": [
            {
                "bank_account": "FI2112345600000785",
                "txn_id": "t-unmatch",
                "counterparty": "Verkkokauppa Oy",
                "amount": {"amount": "124.00", "currency": "EUR"},
                "date": "2026-03-14",
                "evidence_status": "missing",
                "proposed_draft": {
                    "document_date": "2026-03-14",
                    "posting_date": "2026-03-14",
                    "description": "Verkkokauppa osto",
                    "postings": [
                        {"account": "7690", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "debit"},
                        {"account": "1910", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "credit"}
                    ]
                }
            },
            {
                "bank_account": "FI2112345600000785",
                "txn_id": "t-discard",
                "counterparty": "Verkkokauppa Oy",
                "amount": {"amount": "124.00", "currency": "EUR"},
                "date": "2026-03-14",
                "evidence_status": "missing",
                "proposed_draft": {
                    "document_date": "2026-03-14",
                    "posting_date": "2026-03-14",
                    "description": "Verkkokauppa osto",
                    "postings": [
                        {"account": "7690", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "debit"},
                        {"account": "1910", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "credit"}
                    ]
                }
            }
        ]
    }))
    .unwrap();
    // One hunted document per transaction; the broker returns two found docs.
    let broker = hunt_broker(
        home.path(),
        vec![
            ok(
                200,
                json!({"document": {"receipt": "WK-UNMATCH", "amount": "124.00"}}),
            ),
            ok(
                200,
                json!({"document": {"receipt": "WK-DISCARD", "amount": "124.00"}}),
            ),
        ],
    );
    let view = engine
        .start_hunt_receipts(&input, &broker, &PolicySet::default(), &SystemClock)
        .unwrap();
    let run_id = view.run_id.clone();
    engine
        .answer_hunt(
            &run_id,
            "ApproveMatch:FI2112345600000785:t-unmatch",
            "approve",
        )
        .unwrap();
    engine
        .answer_hunt(
            &run_id,
            "ApproveMatch:FI2112345600000785:t-discard",
            "approve",
        )
        .unwrap();
    let ids = live_voucher_ids(&ledger);
    assert_eq!(ids.len(), 2);
    let intake = aggountant_process::Intake::open(home.path());
    let unmatch_id = aggountant_process::Intake::candidate_id("FI2112345600000785", "t-unmatch");
    let discard_id = aggountant_process::Intake::candidate_id("FI2112345600000785", "t-discard");
    // Find the vouchers by their matched intake snapshots.
    let unmatch_voucher = VoucherId::parse(
        &intake
            .get(&unmatch_id)
            .unwrap()
            .matched_voucher
            .unwrap()
            .current_entries[0]
            .id,
    )
    .unwrap();
    let discard_voucher = VoucherId::parse(
        &intake
            .get(&discard_id)
            .unwrap()
            .matched_voucher
            .unwrap()
            .current_entries[0]
            .id,
    )
    .unwrap();
    let unmatch_void = ledger
        .void_voucher_with_dependencies(
            &aggountant_ledger::VoidVoucherRequest {
                change: meta("hunt-void-unmatch"),
                snapshot: snapshot(&ledger, &unmatch_voucher),
            },
            &aggountant_ledger::DependencyDisposition {
                matched_receipt: Some(aggountant_ledger::MatchedReceiptDisposition::Unmatch {
                    reason: "wrong bank transaction".into(),
                }),
                ..Default::default()
            },
        )
        .unwrap();
    ledger
        .void_voucher_with_dependencies(
            &aggountant_ledger::VoidVoucherRequest {
                change: meta("hunt-void-discard"),
                snapshot: snapshot(&ledger, &discard_voucher),
            },
            &aggountant_ledger::DependencyDisposition {
                matched_receipt: Some(aggountant_ledger::MatchedReceiptDisposition::Discard {
                    reason: "not a receipt".into(),
                }),
                ..Default::default()
            },
        )
        .unwrap();
    engine.reconcile_journal_dependencies().unwrap();
    let unmatch = intake.get(&unmatch_id).unwrap();
    assert_eq!(unmatch.status, aggountant_process::MatchStatus::Pending);
    assert!(unmatch.matched_voucher.is_none());
    assert_eq!(
        unmatch.status_reason.as_deref(),
        Some("wrong bank transaction")
    );
    let discard = intake.get(&discard_id).unwrap();
    assert_eq!(discard.status, aggountant_process::MatchStatus::Discarded);
    assert!(discard.matched_voucher.is_none());
    assert_eq!(discard.status_reason.as_deref(), Some("not a receipt"));
    // An unmatched candidate can be discarded and the decision sticks across
    // later reads; the release is applied once, not replayed every read.
    let manually_discarded = intake.mark_discarded(&unmatch_id).unwrap();
    assert_eq!(
        manually_discarded.status,
        aggountant_process::MatchStatus::Discarded
    );
    let after_discard = intake.get(&unmatch_id).unwrap();
    assert_eq!(
        after_discard.status,
        aggountant_process::MatchStatus::Discarded
    );
    assert_eq!(
        after_discard.status_reason.as_deref(),
        Some("wrong bank transaction")
    );
    // Re-hunting and approving the same released key is refused before the gate
    // answer is recorded, instead of parking the run on a dead end.
    let rehunt_input: HuntReceiptsInput = serde_json::from_value(json!({
        "transactions": [{
            "bank_account": "FI2112345600000785",
            "txn_id": "t-unmatch",
            "counterparty": "Verkkokauppa Oy",
            "amount": {"amount": "124.00", "currency": "EUR"},
            "date": "2026-03-14",
            "evidence_status": "missing",
            "proposed_draft": {
                "document_date": "2026-03-14",
                "posting_date": "2026-03-14",
                "description": "Verkkokauppa osto",
                "postings": [
                    {"account": "7690", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "debit"},
                    {"account": "1910", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "credit"}
                ]
            }
        }]
    }))
    .unwrap();
    let rehunt_broker = hunt_broker(
        home.path(),
        vec![ok(
            200,
            json!({"document": {"receipt": "WK-UNMATCH", "amount": "124.00"}}),
        )],
    );
    let rehunt = engine
        .start_hunt_receipts(
            &rehunt_input,
            &rehunt_broker,
            &PolicySet::default(),
            &SystemClock,
        )
        .unwrap();
    let err = engine
        .answer_hunt(
            &rehunt.run_id,
            "ApproveMatch:FI2112345600000785:t-unmatch",
            "approve",
        )
        .unwrap_err();
    assert!(err.to_string().contains("released by voiding"), "{err}");
    engine
        .answer_hunt(
            &rehunt.run_id,
            "ApproveMatch:FI2112345600000785:t-unmatch",
            "discard",
        )
        .unwrap();
    assert_eq!(
        intake.get(&unmatch_id).unwrap().status,
        aggountant_process::MatchStatus::Discarded
    );
    assert_eq!(
        intake.get(&unmatch_id).unwrap().status,
        aggountant_process::MatchStatus::Discarded
    );
    // Undo the unmatch void: the entry and matched candidate come back together.
    let undo = ledger
        .undo_changeset(&aggountant_ledger::UndoChangesetRequest {
            change: meta("hunt-undo-unmatch"),
            target_changeset_seq: unmatch_void.changeset_seq,
            target_changeset_hash: unmatch_void.changeset_hash.clone(),
        })
        .unwrap();
    let restored = VoucherId::parse(&undo.created[0].id).unwrap();
    engine.reconcile_journal_dependencies().unwrap();
    let unmatch = intake.get(&unmatch_id).unwrap();
    assert_eq!(unmatch.status, aggountant_process::MatchStatus::Matched);
    assert_eq!(
        unmatch.matched_voucher.as_ref().unwrap().current_entries[0].id,
        restored.as_str()
    );
    assert!(unmatch.status_reason.is_none());
    assert!(ledger.verify_journal().unwrap().ok);
}
