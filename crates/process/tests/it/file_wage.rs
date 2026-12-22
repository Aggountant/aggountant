use aggountant_broker::{
    tulorekisteri::{
        interpret_status, ExpectedItem, COMPARE_REPORT_ON_FILE, COMPARE_WAGE_DELIVERY,
        DELIVERY_REFERENCE_REUSED, REPORT_ALREADY_ON_FILE, SVC_STATUS, SVC_WAGE,
    },
    *,
};
use aggountant_domain::{TaxCard, WageReport};
use aggountant_ledger::{EmployeeState, Ledger};
use aggountant_model::Instant;
use aggountant_process::{ProcessEngine, RunStatus};
use serde_json::json;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
fn report() -> WageReport {
    serde_json::from_value(json!({"business_id":"1234567-1","source_reference":"test-expense","employee_id":"emp-1","payment_date":"2026-10-25","period_start":"2026-09-01","period_end":"2026-09-30","joint_owner":true,"contact_name":"Fictional Contact","contact_phone":"+358 40 1234567","lines":[{"income_type":"311","amount":"120.00","kilometers":200},{"income_type":"331","amount":"54.00","allowance_code":3}]})).unwrap()
}
fn time() -> Instant {
    "2026-10-25T12:00:00Z".parse().unwrap()
}
fn employee(hetu: &str) -> EmployeeState {
    EmployeeState {
        employee_id: "emp-1".into(),
        name: "Fictional Employee".into(),
        hetu: hetu.into(),
        iban: "FI2112345600000785".into(),
        tax_card: TaxCard {
            withholding_pct: "0".into(),
        },
    }
}
fn home() -> tempfile::TempDir {
    let h = tempfile::tempdir().unwrap();
    let l = Ledger::init(h.path()).unwrap();
    l.upsert_employee(&employee("010101A123N")).unwrap();
    h
}
struct Mock {
    status: bool,
    unknown: bool,
    reject_status: bool,
    duplicate_on_status: Option<bool>,
    reused_delivery: bool,
    earlier_delivery_at: Option<Instant>,
    calls: Arc<AtomicUsize>,
}
impl RequestResponse for Mock {
    fn service(&self) -> &str {
        if self.status {
            SVC_STATUS
        } else {
            SVC_WAGE
        }
    }
    fn kind(&self) -> AdapterKind {
        if self.status {
            AdapterKind::Pull
        } else {
            AdapterKind::Submit
        }
    }
    fn assurance(&self) -> DeliverySemantics {
        DeliverySemantics::AtMostOnce
    }
    fn call(
        &self,
        envelope: &Envelope,
        _: &CredentialHandle,
    ) -> Result<AdapterResponse, AdapterError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.duplicate_on_status == Some(self.status) {
            return Err(AdapterError::AmbiguousDelivery {
                code: REPORT_ALREADY_ON_FILE.into(),
                detail: COMPARE_REPORT_ON_FILE.into(),
            });
        }
        if self.status && self.reject_status {
            return Err(AdapterError::Rejected {
                code: "TULOREKISTERI_REJECTED".into(),
                message: "safe structured rejection".into(),
            });
        }
        if self.reused_delivery && !self.status {
            return Err(AdapterError::AmbiguousDelivery {
                code: DELIVERY_REFERENCE_REUSED.into(),
                detail: "delivery reference already used".into(),
            });
        }
        if self.unknown && !self.status {
            return Err(AdapterError::Timeout("test timeout".into()));
        }
        if let Some(at) = self.earlier_delivery_at.filter(|_| self.status) {
            let proposal: WageReport =
                serde_json::from_value(envelope.body["report"].clone()).unwrap();
            let proposed_at = envelope.body["delivery_timestamp"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap();
            let actors = [
                "DeliveryDataOwner",
                "DeliveryDataCreator",
                "DeliveryDataSender",
            ]
            .map(|name| format!("<{name}><Type>1</Type><Code>1234567-1</Code></{name}>"))
            .join("");
            let xml = format!(concat!(
                "<soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\"><soap:Body>",
                "<ir:StatusResponseFromIR xmlns:ir=\"http://www.tulorekisteri.fi/2017/1/StatusResponseFromIR\">",
                "<DeliveryData><Timestamp>{}</Timestamp><DeliveryDataType>100</DeliveryDataType>",
                "<DeliveryId>{}</DeliveryId><ProductionEnvironment>true</ProductionEnvironment>{}</DeliveryData>",
                "<StatusResponse><DeliveryDataStatus>3</DeliveryDataStatus>",
                "<IRDeliveryId>11111111222233334444555555555555</IRDeliveryId>",
                "<ValidItems><Item><ItemId>{}</ItemId><IRItemId>22222222222233334444555555555555</IRItemId>",
                "<ItemVersion>1</ItemVersion></Item></ValidItems></StatusResponse>",
                "</ir:StatusResponseFromIR></soap:Body></soap:Envelope>"),
                at, report().delivery_id(), actors, report().report_id());
            return interpret_status(&xml, &ExpectedItem::wage_status(&proposal, proposed_at));
        }
        Ok(AdapterResponse::Accepted {
            receipt: "11111111222233334444555555555555/22222222222233334444555555555555/1".into(),
            body: json!({"ir_delivery_id":"11111111222233334444555555555555","ir_report_id":"22222222222233334444555555555555","version":1}),
        })
    }
}
fn broker(h: &std::path::Path, unknown: bool) -> (Broker, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    broker_with_status(h, unknown, false)
}
fn broker_with_status(
    h: &std::path::Path,
    unknown: bool,
    reject_status: bool,
) -> (Broker, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    scripted_broker(h, unknown, reject_status, None)
}
fn scripted_broker(
    h: &std::path::Path,
    unknown: bool,
    reject_status: bool,
    duplicate_on_status: Option<bool>,
) -> (Broker, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    wage_broker(h, unknown, reject_status, duplicate_on_status, false, None)
}
fn wage_broker(
    h: &std::path::Path,
    unknown: bool,
    reject_status: bool,
    duplicate_on_status: Option<bool>,
    reused_delivery: bool,
    earlier_delivery_at: Option<Instant>,
) -> (Broker, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let mut v = Vault::new();
    let mut r = Registry::new();
    let send = Arc::new(AtomicUsize::new(0));
    let read = Arc::new(AtomicUsize::new(0));
    for (status, calls) in [(false, send.clone()), (true, read.clone())] {
        let a = Mock {
            status,
            unknown,
            reject_status,
            duplicate_on_status,
            reused_delivery,
            earlier_delivery_at,
            calls,
        };
        v.set(a.service(), "test");
        r.register(Box::new(a));
    }
    (Broker::new(h, v, r), send, read)
}
#[test]
fn restored_home_parks_duplicate_wage_report_until_manual_evidence() {
    let report = report();
    for duplicate_on_status in [false, true] {
        let before = home();
        let (original, first_sends, _) = broker(before.path(), false);
        let e = ProcessEngine::open(before.path());
        let p = e.preview_wage(&report, time()).unwrap();
        let first = e.start_wage(&report, time()).unwrap();
        assert_eq!(
            e.approve_wage(&first.run_id, &p.record_hash, &original)
                .unwrap()
                .status,
            RunStatus::Completed
        );

        // The restored home has the same source data, but neither filing nor outbox.
        let restored = home();
        let (b, sends, reads) =
            scripted_broker(restored.path(), true, false, Some(duplicate_on_status));
        let e = ProcessEngine::open(restored.path());
        let run = e.start_wage(&report, time()).unwrap();
        assert_eq!(run.run_id, first.run_id);
        let sent = e.approve_wage(&run.run_id, &p.record_hash, &b).unwrap();
        let held = if duplicate_on_status {
            e.reconcile_wage(&run.run_id, &b, time()).unwrap()
        } else {
            sent
        };
        assert_eq!(held.status, RunStatus::NeedsAttention);
        assert!(matches!(&held.effects[0].outcome,
            Some(aggountant_process::AuthorityOutcome::OutcomeUnknown { next_command: None, message }) if message == COMPARE_REPORT_ON_FILE));
        assert!(e.wage_report_status(&run.run_id).unwrap().current.is_none());
        e.reconcile_wage(&run.run_id, &b, time()).unwrap();
        e.approve_wage(&run.run_id, &p.record_hash, &b).unwrap();
        assert_eq!(
            reads.load(Ordering::SeqCst),
            usize::from(duplicate_on_status)
        );
        assert!(b
            .outbox_entry(SVC_WAGE, &report.delivery_id())
            .unwrap()
            .unwrap()
            .pending_attempt()
            .is_some());

        let completed = e
            .complete_wage_manual(
                &run.run_id,
                "11111111222233334444555555555555",
                "22222222222233334444555555555555",
            )
            .unwrap();
        assert_eq!(completed.status, RunStatus::Completed);
        let status = e.wage_report_status(&run.run_id).unwrap();
        assert_eq!(status.current.unwrap().source, "e_service");
        assert!(!status.report_is_current);
        e.approve_wage(&run.run_id, &p.record_hash, &b).unwrap();
        assert_eq!(sends.load(Ordering::SeqCst), 1);
        assert_eq!(first_sends.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn restored_home_cannot_adopt_an_earlier_wage_delivery() {
    let mut r = report();
    r.lines.truncate(1);
    assert_eq!(r.lines[0].amount().to_string(), "120.00");
    let original = home();
    let e = ProcessEngine::open(original.path());
    let p = e.preview_wage(&r, time()).unwrap();
    let first = e.start_wage(&r, time()).unwrap();
    let (b, first_sends, _) = broker(original.path(), false);
    assert_eq!(
        e.approve_wage(&first.run_id, &p.record_hash, &b)
            .unwrap()
            .status,
        RunStatus::Completed
    );

    for (same_content, same_timestamp, duplicate_reply, crash, identity_changed) in [
        (false, false, true, false, false),
        (false, false, true, true, false),
        (false, false, false, false, false),
        (true, false, false, false, false),
        (true, true, true, false, false),
        (true, true, true, true, true),
        (true, true, false, false, false),
    ] {
        let restored = home();
        let e = ProcessEngine::open(restored.path());
        let mut candidate = r.clone();
        if !same_content {
            candidate.lines[0] = serde_json::from_value(
                json!({"income_type":"311","amount":"96.00","kilometers":160}),
            )
            .unwrap();
        }
        let at = if same_timestamp {
            time()
        } else {
            "2026-10-25T13:00:00Z".parse().unwrap()
        };
        let run = e.start_wage(&candidate, at).unwrap();
        // A restored pending proposal can keep its timestamp and non-PII
        // hash even after an employee identity correction.
        if identity_changed {
            Ledger::open(restored.path())
                .unwrap()
                .upsert_employee(&employee("131052-308T"))
                .unwrap();
        }
        let preview = e.preview_wage(&candidate, at).unwrap();
        assert_eq!(preview.delivery_id, p.delivery_id);
        assert_eq!(preview.report_id, p.report_id);
        assert_eq!(
            preview.record_hash == p.record_hash,
            same_content && same_timestamp && !identity_changed
        );
        let (b, sends, reads) = wage_broker(
            restored.path(),
            true,
            false,
            None,
            duplicate_reply,
            Some(time()),
        );
        let sent = e
            .approve_wage(&run.run_id, &preview.record_hash, &b)
            .unwrap();
        assert_eq!(sent.status, RunStatus::NeedsAttention);
        if duplicate_reply {
            assert!(matches!(&sent.effects[0].outcome,
                Some(aggountant_process::AuthorityOutcome::OutcomeUnknown { next_command: None, message }) if message == COMPARE_WAGE_DELIVERY));
        }
        let entry = b.outbox_entry(SVC_WAGE, &p.delivery_id).unwrap().unwrap();
        let expected_code = if duplicate_reply {
            DELIVERY_REFERENCE_REUSED
        } else {
            "TIMEOUT"
        };
        assert!(matches!(&entry.pending_attempt().unwrap().outcome,
            AttemptOutcome::Unknown { code, .. } if code == expected_code));
        if crash {
            remove_tail_event(restored.path(), &run.run_id);
        }
        // The mock status answer names the original accepted delivery and report.
        let held = e.reconcile_wage(&run.run_id, &b, at).unwrap();
        let expected_reads = usize::from(!duplicate_reply);
        assert_eq!(reads.load(Ordering::SeqCst), expected_reads);
        if same_timestamp && !duplicate_reply {
            assert_eq!(held.status, RunStatus::Completed);
            let current = e.wage_report_status(&run.run_id).unwrap();
            assert!(current.report_is_current);
            assert_eq!(current.current.unwrap().source, "api");
            assert_eq!(sends.load(Ordering::SeqCst), 1);
            continue;
        }
        assert_eq!(
            held.status,
            RunStatus::NeedsAttention,
            "duplicate_reply={duplicate_reply}, crash={crash}"
        );
        assert!(matches!(&held.effects[0].outcome,
            Some(aggountant_process::AuthorityOutcome::OutcomeUnknown { next_command: None, message }) if message == COMPARE_WAGE_DELIVERY));
        e.reconcile_wage(&run.run_id, &b, at).unwrap();
        assert_eq!(reads.load(Ordering::SeqCst), expected_reads);
        let status = e.wage_report_status(&run.run_id).unwrap();
        assert_eq!(
            status.state,
            aggountant_process::WageReportState::OutcomeUnknown
        );
        assert!(status.current.is_none());
        let completed = e
            .complete_wage_manual(
                &run.run_id,
                "11111111222233334444555555555555",
                "22222222222233334444555555555555",
            )
            .unwrap();
        assert_eq!(completed.status, RunStatus::Completed);
        let status = e.wage_report_status(&run.run_id).unwrap();
        assert_eq!(status.current.unwrap().source, "e_service");
        assert!(!status.report_is_current);
        e.approve_wage(&run.run_id, &preview.record_hash, &b)
            .unwrap();
        assert!(b
            .outbox_entry(SVC_WAGE, &p.delivery_id)
            .unwrap()
            .unwrap()
            .pending_attempt()
            .is_some());
        assert_eq!(sends.load(Ordering::SeqCst), 1);
    }
    assert_eq!(first_sends.load(Ordering::SeqCst), 1);
}

#[test]
fn retained_outbox_refuses_changed_wage_bytes_before_recording_a_dispatch() {
    let h = home();
    let e = ProcessEngine::open(h.path());
    let original = report();
    let p = e.preview_wage(&original, time()).unwrap();
    let first = e.start_wage(&original, time()).unwrap();
    let (b, sends, reads) = broker(h.path(), false);
    e.approve_wage(&first.run_id, &p.record_hash, &b).unwrap();
    // Restore only the run directory to before the original proposal; keep the
    // later outbox, as when restoring process state separately from integration.
    std::fs::remove_dir_all(h.path().join("process/runs").join(&first.run_id)).unwrap();

    let mut changed = original;
    changed.joint_owner = false;
    let p = e.preview_wage(&changed, time()).unwrap();
    let run = e.start_wage(&changed, time()).unwrap();
    assert_eq!(run.run_id, first.run_id);
    let err = e.approve_wage(&run.run_id, &p.record_hash, &b).unwrap_err();
    assert!(err
        .to_string()
        .contains("retained delivery attempt used different bytes"));
    assert_eq!(e.show(&run.run_id).unwrap().status, RunStatus::AwaitingGate);
    assert!(e.reconcile_wage(&run.run_id, &b, time()).is_err());
    assert!(e.wage_report_status(&run.run_id).unwrap().current.is_none());
    assert_eq!(sends.load(Ordering::SeqCst), 1);
    assert_eq!(reads.load(Ordering::SeqCst), 0);

    // Also model an older build that wrote EffectExecuting and then hit the
    // retained outbox's hash mismatch. Keep the new dispatch marker but put
    // the already accepted outbox attempt from BEFORE it back in place.
    let outbox = h.path().join("integration/outbox");
    let saved = h.path().join("saved-outbox");
    std::fs::rename(&outbox, &saved).unwrap();
    let (timeout, _, _) = broker(h.path(), true);
    e.approve_wage(&run.run_id, &p.record_hash, &timeout)
        .unwrap();
    remove_tail_event(h.path(), &run.run_id);
    std::fs::remove_dir_all(&outbox).unwrap();
    std::fs::rename(&saved, &outbox).unwrap();
    let held = e.reconcile_wage(&run.run_id, &b, time()).unwrap();
    assert!(matches!(&held.effects[0].outcome,
        Some(aggountant_process::AuthorityOutcome::OutcomeUnknown { next_command: None, message }) if message == COMPARE_WAGE_DELIVERY));
    assert!(e.wage_report_status(&run.run_id).unwrap().current.is_none());
    assert_eq!(sends.load(Ordering::SeqCst), 1);
    assert_eq!(reads.load(Ordering::SeqCst), 0);
}

#[test]
fn offline_preview_start_and_approve_once_with_pii_isolation() {
    let h = home();
    let e = ProcessEngine::open(h.path());
    let r = report();
    let p = e.preview_wage(&r, time()).unwrap();
    assert_eq!(p.deadline, "2026-11-05");
    assert!(p.report.joint_owner);
    assert_eq!(p.report.period_start.to_string(), "2026-09-01");
    let preview = serde_json::to_string(&p).unwrap();
    assert!(!preview.contains("010101A123N"));
    let json: serde_json::Value = serde_json::from_str(&preview).unwrap();
    let note = json["sensitive"]["record_hash"].as_str().unwrap();
    assert!(note.contains("personal identity code"), "{note}");
    assert!(note.contains("do not store, log or share"), "{note}");
    assert!(!h.path().join("process").exists());
    let run = e.start_wage(&r, time()).unwrap();
    assert_eq!(run.status, RunStatus::AwaitingGate);
    let (b, send, _) = broker(h.path(), false);
    assert!(e.approve_wage(&run.run_id, "wrong", &b).is_err());
    assert_eq!(send.load(Ordering::SeqCst), 0);
    assert_eq!(
        e.approve_wage(&run.run_id, &p.record_hash, &b)
            .unwrap()
            .status,
        RunStatus::Completed
    );
    e.approve_wage(&run.run_id, &p.record_hash, &b).unwrap();
    assert_eq!(send.load(Ordering::SeqCst), 1);
    let sidecar = std::fs::read_to_string(
        h.path()
            .join("process/runs")
            .join(&run.run_id)
            .join("wage.json"),
    )
    .unwrap();
    assert!(!sidecar.contains("010101A123N"));
    assert!(!sidecar.contains(&p.record_hash));
    assert_ne!(run.gates[0].snapshot_hash, p.record_hash);
    let events = serde_json::to_string(&e.journal(&run.run_id).unwrap()).unwrap();
    assert!(!events.contains(&p.record_hash));
    assert_eq!(e.start_wage(&r, time()).unwrap().run_id, run.run_id);
}
#[test]
fn unknown_is_reconcile_only_across_restart_and_reapproval() {
    let h = home();
    let e = ProcessEngine::open(h.path());
    let r = report();
    let p = e.preview_wage(&r, time()).unwrap();
    let run = e.start_wage(&r, time()).unwrap();
    let (b, send, read) = wage_broker(h.path(), true, false, None, false, Some(time()));
    assert_eq!(
        e.approve_wage(&run.run_id, &p.record_hash, &b)
            .unwrap()
            .status,
        RunStatus::NeedsAttention
    );
    let e = ProcessEngine::open(h.path());
    e.approve_wage(&run.run_id, &p.record_hash, &b).unwrap();
    assert_eq!(send.load(Ordering::SeqCst), 1);
    let queried_at = "2026-10-26T08:00:00Z".parse().unwrap();
    assert_eq!(
        e.reconcile_wage(&run.run_id, &b, queried_at)
            .unwrap()
            .status,
        RunStatus::Completed
    );
    assert_eq!(send.load(Ordering::SeqCst), 1);
    assert_eq!(read.load(Ordering::SeqCst), 1);
}
#[test]
fn pii_mutation_and_payload_mutation_refused() {
    let h = home();
    let e = ProcessEngine::open(h.path());
    let mut r = report();
    let p = e.preview_wage(&r, time()).unwrap();
    let run = e.start_wage(&r, time()).unwrap();
    r.joint_owner = false;
    assert!(e.start_wage(&r, time()).is_err());
    Ledger::open(h.path())
        .unwrap()
        .upsert_employee(&employee("131052-308T"))
        .unwrap();
    let (b, send, _) = broker(h.path(), false);
    assert!(e.approve_wage(&run.run_id, &p.record_hash, &b).is_err());
    assert_eq!(send.load(Ordering::SeqCst), 0);
    // A fresh explicit preview authorizes corrected PII before any dispatch;
    // there is no need to persist a HETU-verifiable digest in git to enforce this.
    let fresh = e.preview_wage(&report(), time()).unwrap();
    assert_eq!(
        e.approve_wage(&run.run_id, &fresh.record_hash, &b)
            .unwrap()
            .status,
        RunStatus::Completed
    );
    assert_eq!(send.load(Ordering::SeqCst), 1);
}
#[test]
fn invalid_inputs_do_not_create_runs_and_manual_requires_guid_evidence() {
    let h = home();
    let e = ProcessEngine::open(h.path());
    let mut r = report();
    r.period_end = aggountant_model::Date::parse("2026-08-01").unwrap();
    assert!(e.start_wage(&r, time()).is_err());
    let r = report();
    let run = e.start_wage(&r, time()).unwrap();
    assert!(e.complete_wage_manual(&run.run_id, "", "text").is_err());
    assert_eq!(
        e.complete_wage_manual(
            &run.run_id,
            "11111111222233334444555555555555",
            "22222222222233334444555555555555"
        )
        .unwrap()
        .status,
        RunStatus::Completed
    );
    assert!(e.complete_wage_manual("../other", "", " ").is_err());
}

#[test]
fn crash_after_broker_success_recovers_without_network() {
    let h = home();
    let e = ProcessEngine::open(h.path());
    let r = report();
    let p = e.preview_wage(&r, time()).unwrap();
    let run = e.start_wage(&r, time()).unwrap();
    let (b, send, read) = broker(h.path(), false);
    e.approve_wage(&run.run_id, &p.record_hash, &b).unwrap();
    remove_tail_event(h.path(), &run.run_id);
    assert_eq!(
        e.reconcile_wage(&run.run_id, &b, time()).unwrap().status,
        RunStatus::Completed
    );
    assert_eq!(send.load(Ordering::SeqCst), 1);
    assert_eq!(read.load(Ordering::SeqCst), 0);
}

// Model a crash before the last append: preserve the outbox and the preceding
// journal events, leaving a valid hash chain in this disposable home.
fn remove_tail_event(home: &std::path::Path, run_id: &str) {
    let dir = home.join("process/runs").join(run_id).join("events");
    let mut files = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect::<Vec<_>>();
    files.sort();
    std::fs::remove_file(files.last().unwrap()).unwrap();
}

#[test]
fn status_and_manual_completion_survive_pii_correction_and_erasure() {
    for manual in [false, true] {
        let h = home();
        let e = ProcessEngine::open(h.path());
        let r = report();
        let p = e.preview_wage(&r, time()).unwrap();
        let run = e.start_wage(&r, time()).unwrap();
        let (b, send, _) = broker(h.path(), true);
        e.approve_wage(&run.run_id, &p.record_hash, &b).unwrap();
        // No open Ledger connection survives each engine step. Delete the entire
        // synthetic PII DB to prove these operations do not even reopen it.
        std::fs::remove_file(h.path().join("masterdata/pii.sqlite")).unwrap();
        let view = if manual {
            e.complete_wage_manual(
                &run.run_id,
                "11111111222233334444555555555555",
                "22222222222233334444555555555555",
            )
            .unwrap()
        } else {
            e.reconcile_wage(&run.run_id, &b, time()).unwrap()
        };
        assert_eq!(view.status, RunStatus::Completed);
        // Manual evidence does not verify the proposed XML even when the
        // journal never recorded why the send was uncertain.
        assert_eq!(
            e.wage_report_status(&run.run_id).unwrap().report_is_current,
            !manual
        );
        assert_eq!(send.load(Ordering::SeqCst), 1);
        assert!(!h.path().join("masterdata/pii.sqlite").exists());
    }
}
#[test]
fn definitive_status_rejection_is_journalled_not_described_as_pending() {
    let h = home();
    let e = ProcessEngine::open(h.path());
    let r = report();
    let p = e.preview_wage(&r, time()).unwrap();
    let run = e.start_wage(&r, time()).unwrap();
    let (b, send, read) = broker_with_status(h.path(), true, true);
    e.approve_wage(&run.run_id, &p.record_hash, &b).unwrap();
    assert_eq!(
        e.reconcile_wage(&run.run_id, &b, time()).unwrap().status,
        RunStatus::NeedsAttention
    );
    let events = e.journal(&run.run_id).unwrap();
    assert!(
        matches!(&events.last().unwrap().payload, aggountant_process::EventPayload::EffectRejected {error_code,..} if error_code=="TULOREKISTERI_REJECTED")
    );
    assert_eq!(send.load(Ordering::SeqCst), 1);
    assert_eq!(read.load(Ordering::SeqCst), 1);
}

/// The approve output and `run show` carry the Incomes Register receipt once the
/// report is accepted, and name `reconcile` while the outcome is unknown.
#[test]
fn receipt_is_in_approve_output_and_run_show() {
    use aggountant_process::{AuthorityOutcome, AuthorityReceipt};
    const DELIVERY: &str = "11111111222233334444555555555555";
    const REPORT: &str = "22222222222233334444555555555555";
    let h = home();
    let e = ProcessEngine::open(h.path());
    let p = e.preview_wage(&report(), time()).unwrap();
    let run = e.start_wage(&report(), time()).unwrap();
    assert_eq!(run.effects[0].outcome, None, "nothing sent yet");
    let (b, _, _) = broker(h.path(), true);
    let unknown = e.approve_wage(&run.run_id, &p.record_hash, &b).unwrap();
    match &unknown.effects[0].outcome {
        Some(AuthorityOutcome::OutcomeUnknown { next_command, .. }) => assert_eq!(
            next_command.as_deref(),
            Some(format!("aggountant file-wage reconcile {}", run.run_id).as_str())
        ),
        other => panic!("expected outcome_unknown, got {other:?}"),
    }
    let json = serde_json::to_value(&unknown).unwrap();
    assert_eq!(json["effects"][0]["outcome"]["state"], "outcome_unknown");

    let settled = e.reconcile_wage(&run.run_id, &b, time()).unwrap();
    let shown = e.show(&run.run_id).unwrap();
    for view in [&settled, &shown] {
        let Some(AuthorityOutcome::Accepted {
            receipt: Some(AuthorityReceipt::Tulorekisteri(receipt)),
            ..
        }) = &view.effects[0].outcome
        else {
            panic!(
                "expected accepted receipt, got {:?}",
                view.effects[0].outcome
            );
        };
        assert_eq!(receipt.ir_delivery_id.as_deref(), Some(DELIVERY));
        assert_eq!(receipt.ir_report_id, REPORT);
        assert_eq!(receipt.version, Some(1));
        assert_eq!(receipt.source, "api");
    }
    let json = serde_json::to_value(&shown).unwrap();
    assert_eq!(json["effects"][0]["outcome"]["state"], "accepted");
    assert_eq!(
        json["effects"][0]["outcome"]["receipt"]["authority"],
        "tulorekisteri"
    );
    assert_eq!(
        json["effects"][0]["outcome"]["receipt"]["ir_delivery_id"],
        DELIVERY
    );

    // Manual completion from e-service evidence has no version.
    let h = home();
    let e = ProcessEngine::open(h.path());
    let run = e.start_wage(&report(), time()).unwrap();
    let view = e
        .complete_wage_manual(&run.run_id, DELIVERY, REPORT)
        .unwrap();
    let Some(AuthorityOutcome::Accepted {
        receipt: Some(AuthorityReceipt::Tulorekisteri(receipt)),
        ..
    }) = &view.effects[0].outcome
    else {
        panic!(
            "expected accepted receipt, got {:?}",
            view.effects[0].outcome
        );
    };
    assert_eq!(receipt.source, "e_service");
    assert_eq!(receipt.ir_report_id, REPORT);
    assert_eq!(receipt.version, None);
}

#[test]
fn manual_evidence_takes_the_e_service_form_and_stores_32_lowercase_hex() {
    use aggountant_process::{AuthorityOutcome, AuthorityReceipt};
    for (delivery, reference) in [
        (
            "11111111-2222-3333-4444-5555555555aa",
            "22222222-2222-3333-4444-5555555555bb",
        ),
        (
            "11111111-2222-3333-4444-5555555555AA",
            "22222222-2222-3333-4444-5555555555BB",
        ),
        (
            "111111112222333344445555555555AA",
            "222222222222333344445555555555bb",
        ),
    ] {
        let h = home();
        let e = ProcessEngine::open(h.path());
        let run = e.start_wage(&report(), time()).unwrap();
        let view = e
            .complete_wage_manual(&run.run_id, delivery, reference)
            .unwrap();
        let Some(AuthorityOutcome::Accepted {
            receipt: Some(AuthorityReceipt::Tulorekisteri(receipt)),
            ..
        }) = &view.effects[0].outcome
        else {
            panic!(
                "expected accepted receipt, got {:?}",
                view.effects[0].outcome
            );
        };
        assert_eq!(
            receipt.ir_delivery_id.as_deref(),
            Some("111111112222333344445555555555aa")
        );
        assert_eq!(receipt.ir_report_id, "222222222222333344445555555555bb");
    }
    let h = home();
    let e = ProcessEngine::open(h.path());
    let run = e.start_wage(&report(), time()).unwrap();
    for bad in [
        "11111111-2222-3333-4444-55555555555",
        "{11111111-2222-3333-4444-555555555555}",
        "1111111122223333-4444-555555555555",
        "11111111-2222-3333-4444-55555555555g",
    ] {
        let err = e
            .complete_wage_manual(&run.run_id, bad, "222222222222333344445555555555bb")
            .unwrap_err()
            .to_string();
        assert!(err.contains("hyphenated"), "{bad}: {err}");
    }
    assert!(e.show(&run.run_id).unwrap().effects[0].outcome.is_none());
}
