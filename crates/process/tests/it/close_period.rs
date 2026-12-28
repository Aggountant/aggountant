//! S2 process-engine tests: the derived-Run-state bet, the gate, resume, the
//! crash-injection reconcile gate (invariant 4), and workflow versioning.

use std::fs;

use aggountant_domain::PolicySet;
use aggountant_ledger::{Ledger, PeriodState, SealRequest};
use aggountant_model::{AccountId, Currency, Date, Money, PeriodId, Posting, Side, VoucherDraft};
use aggountant_process::{current_workflow_version, EffectStatus, ProcessEngine, RunStatus, Seam};

fn q1() -> PeriodId {
    PeriodId::parse("2026-Q1").unwrap()
}

/// Init a fiscal home and return its path (owned by the tempdir).
fn init_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    Ledger::init(home.path()).unwrap();
    home
}

fn effect_status(view: &aggountant_process::RunView, key: &str) -> EffectStatus {
    view.effects.iter().find(|e| e.key == key).unwrap().status
}

/// Seal one balanced voucher dated `date` through the ordinary (authority-less)
/// path, as `capture-receipt record` would.
fn seal_voucher(
    ledger: &Ledger,
    date: &str,
    key: &str,
) -> Result<u64, aggountant_ledger::LedgerError> {
    let eur = Currency::new("EUR").unwrap();
    let posting = |acc: &str, side| Posting {
        account: AccountId::new(acc).unwrap(),
        amount: Money::parse("12.40", eur.clone()).unwrap(),
        side,
        vat_code: None,
    };
    let d = Date::parse(date).unwrap();
    let draft = VoucherDraft::new(
        d,
        d,
        "Esimerkki Oy hosting".into(),
        vec![posting("7690", Side::Debit), posting("1910", Side::Credit)],
        None,
    )
    .unwrap();
    let req = SealRequest {
        natural_key: key.into(),
        actor: "test".into(),
        policy_set: PolicySet::default(),
    };
    ledger.seal(&draft, &req).map(|sealed| sealed.number)
}

#[test]
fn happy_path_open_closing_gate_sealed() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());

    let started = engine
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap();
    // Parked on the gate; transition Succeeded, seal still Planned.
    assert_eq!(started.status, RunStatus::AwaitingGate);
    assert_eq!(
        effect_status(&started, "transition"),
        EffectStatus::Succeeded
    );
    assert_eq!(effect_status(&started, "seal"), EffectStatus::Planned);
    assert_eq!(started.gates.len(), 1);
    assert_eq!(started.gates[0].gate_id, "ApproveClose");
    assert!(started.gates[0].answered.is_none());

    // Fiscal is authoritative: the period is already Closing.
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.period_view(&q1()).unwrap().state,
        PeriodState::Closing
    );

    let done = engine
        .answer(&started.run_id, "ApproveClose", "approve")
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(effect_status(&done, "seal"), EffectStatus::Succeeded);
    assert_eq!(
        ledger.period_view(&q1()).unwrap().state,
        PeriodState::Sealed
    );
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn run_status_is_derived_not_stored() {
    // `show` must reconstruct status by folding effects — there is no status
    // field in the journal to read. We assert the derivation transitions purely
    // as a function of the recorded effect states.
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap();

    let shown = engine.show(&started.run_id).unwrap();
    assert_eq!(shown.status, RunStatus::AwaitingGate);
    // Sanity: the derived status is a pure function of effects+gates.
    assert_eq!(shown.effects.len(), 2);
    assert!(shown.gates[0].answered.is_none());

    engine
        .answer(&started.run_id, "ApproveClose", "approve")
        .unwrap();
    assert_eq!(
        engine.show(&started.run_id).unwrap().status,
        RunStatus::Completed
    );
}

#[test]
fn reject_gate_returns_the_period_to_open_without_sealing() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap();

    let after = engine
        .answer(&started.run_id, "ApproveClose", "reject")
        .unwrap();
    assert_eq!(after.status, RunStatus::Rejected);
    assert_eq!(effect_status(&after, "seal"), EffectStatus::Planned);
    assert_eq!(
        effect_status(&after, "reject-close"),
        EffectStatus::Succeeded
    );
    // The rejection took Closing→Open under this run's authority.
    let ledger = Ledger::open(home.path()).unwrap();
    let view = ledger.period_view(&q1()).unwrap();
    assert_eq!(view.state, PeriodState::Open);
    assert_eq!(view.owning_run_id.as_deref(), Some(started.run_id.as_str()));
    // The answered gate cannot be answered again.
    let err = engine
        .answer(&started.run_id, "ApproveClose", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "GATE_NOT_OPEN");
}

#[test]
fn reject_record_close_seal_then_the_home_verifies() {
    let month = PeriodId::parse("2026-05").unwrap();
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(&ledger, "2026-05-04", "k:before").unwrap();

    let first = engine
        .start_close_period(&month, &PolicySet::default())
        .unwrap();
    let err = seal_voucher(&ledger, "2026-05-20", "k:missing").unwrap_err();
    assert_eq!(err.error_code(), "PERIOD_CLOSING");
    engine
        .answer(&first.run_id, "ApproveClose", "reject")
        .unwrap();

    // The month takes the missing voucher, and a new close seals it.
    seal_voucher(&ledger, "2026-05-20", "k:missing").unwrap();
    let second = engine
        .start_close_period(&month, &PolicySet::default())
        .unwrap();
    assert_ne!(second.run_id, first.run_id);
    let done = engine
        .answer(&second.run_id, "ApproveClose", "approve")
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    let view = ledger.period_view(&month).unwrap();
    assert_eq!(view.state, PeriodState::Sealed);
    assert_eq!(view.owning_run_id.as_deref(), Some(second.run_id.as_str()));
    assert_eq!(ledger.period_vouchers(&month).unwrap().len(), 2);
    let report = ledger.verify().unwrap();
    assert!(report.ok, "{report:?}");
    // The rejected run stays rejected and does not touch the new close.
    let resumed = engine.resume(&first.run_id).unwrap();
    assert_eq!(resumed.status, RunStatus::Rejected);
    assert_eq!(
        ledger.period_view(&month).unwrap().state,
        PeriodState::Sealed
    );
}

#[test]
fn resume_returns_the_period_after_a_crash_between_reject_and_reopen() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap();
    let run_id = started.run_id;

    // Crash after GateAnswered(reject), before RejectClose ran. The journal now
    // looks like a Run an older binary rejected and left Closing.
    let crashed = engine
        .answer_seam(
            &run_id,
            "ApproveClose",
            "reject",
            Seam::CrashAfterGateAnswer,
        )
        .unwrap();
    assert_eq!(crashed.status, RunStatus::Rejected);
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.period_view(&q1()).unwrap().state,
        PeriodState::Closing
    );

    let resumed = engine.resume(&run_id).unwrap();
    assert_eq!(resumed.status, RunStatus::Rejected);
    assert_eq!(
        effect_status(&resumed, "reject-close"),
        EffectStatus::Succeeded
    );
    assert_eq!(ledger.period_view(&q1()).unwrap().state, PeriodState::Open);
    // A second resume changes nothing.
    let events = engine.journal(&run_id).unwrap().len();
    let seq = ledger.period_view(&q1()).unwrap().head_transition_seq;
    engine.resume(&run_id).unwrap();
    assert_eq!(engine.journal(&run_id).unwrap().len(), events);
    assert_eq!(ledger.period_view(&q1()).unwrap().head_transition_seq, seq);
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn resume_reconciles_a_reopen_that_committed_before_the_crash() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap();
    let run_id = started.run_id;
    engine
        .answer_seam(
            &run_id,
            "ApproveClose",
            "reject",
            Seam::CrashAfterGateAnswer,
        )
        .unwrap();
    // The fiscal Closing→Open COMMIT landed, the journal never recorded it.
    let ledger = Ledger::open(home.path()).unwrap();
    let auth = ledger.acquire_authority(&q1(), &run_id).unwrap();
    ledger.reject_close(&q1(), &auth, "test").unwrap();
    let seq = ledger.period_view(&q1()).unwrap().head_transition_seq;

    // Resume adopts fiscal instead of taking the edge a second time.
    let resumed = engine.resume(&run_id).unwrap();
    assert_eq!(resumed.status, RunStatus::Rejected);
    assert_eq!(
        effect_status(&resumed, "reject-close"),
        EffectStatus::Succeeded
    );
    assert!(engine
        .journal(&run_id)
        .unwrap()
        .iter()
        .any(|e| e.event_type == "effect_reconciled"));
    let view = ledger.period_view(&q1()).unwrap();
    assert_eq!(view.state, PeriodState::Open);
    assert_eq!(view.head_transition_seq, seq);
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn invalid_gate_answer_is_rejected() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap();
    let err = engine
        .answer(&started.run_id, "ApproveClose", "maybe")
        .unwrap_err();
    assert_eq!(err.error_code(), "INVALID_ANSWER");
}

// --- Invariant 4: resume reads authoritative fiscal PeriodState (fiscal wins) --

#[test]
fn resume_reconciles_crash_between_fiscal_commit_and_effectstate() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());

    // Crash the run right after the fiscal COMMIT of TransitionPeriod, before the
    // process EffectState (and the gate) are written.
    let crashed = engine
        .start_close_period_seam(&q1(), &PolicySet::default(), Seam::CrashAfterFiscalCommit)
        .unwrap();
    let run_id = crashed.run_id.clone();

    // Process side: the transition is stuck Executing, no gate opened.
    assert_eq!(
        effect_status(&crashed, "transition"),
        EffectStatus::Executing
    );
    assert!(crashed.gates.is_empty());
    // Fiscal side (authoritative): the period IS Closing, owned by the run.
    let ledger = Ledger::open(home.path()).unwrap();
    let fiscal = ledger.period_view(&q1()).unwrap();
    assert_eq!(fiscal.state, PeriodState::Closing);
    assert_eq!(fiscal.owning_run_id.as_deref(), Some(run_id.as_str()));

    // Resume (fresh engine = fresh process) reconciles the process EffectState to
    // fiscal — never the reverse — and converges to the parked-at-gate state.
    let resumed = ProcessEngine::open(home.path()).resume(&run_id).unwrap();
    assert_eq!(
        effect_status(&resumed, "transition"),
        EffectStatus::Succeeded
    );
    assert_eq!(resumed.status, RunStatus::AwaitingGate);
    assert_eq!(resumed.gates.len(), 1);

    // And the reconciled run can be driven to a clean seal.
    let done = ProcessEngine::open(home.path())
        .answer(&run_id, "ApproveClose", "approve")
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(
        ledger.period_view(&q1()).unwrap().state,
        PeriodState::Sealed
    );
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn resume_completes_an_approved_but_crashed_seal() {
    // The wedge the review found: approve the gate, crash before SealPeriod. The
    // gate is answered, so the "open the gate" converge branch is skipped — resume
    // must instead complete the seal, or the period is stuck Closing forever.
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap();
    let run_id = started.run_id;

    let crashed = engine
        .answer_seam(
            &run_id,
            "ApproveClose",
            "approve",
            Seam::CrashAfterGateAnswer,
        )
        .unwrap();
    assert_eq!(effect_status(&crashed, "seal"), EffectStatus::Planned);
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.period_view(&q1()).unwrap().state,
        PeriodState::Closing
    );

    // Resume completes the approved-but-unsealed close.
    let resumed = ProcessEngine::open(home.path()).resume(&run_id).unwrap();
    assert_eq!(resumed.status, RunStatus::Completed);
    assert_eq!(effect_status(&resumed, "seal"), EffectStatus::Succeeded);
    assert_eq!(
        ledger.period_view(&q1()).unwrap().state,
        PeriodState::Sealed
    );
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn resume_is_idempotent_after_convergence() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let crashed = engine
        .start_close_period_seam(&q1(), &PolicySet::default(), Seam::CrashAfterFiscalCommit)
        .unwrap();
    let run_id = crashed.run_id;

    let first = engine.resume(&run_id).unwrap();
    let second = engine.resume(&run_id).unwrap();
    // A second resume adds no new reconciliation and keeps the same derived state.
    assert_eq!(first.status, second.status);
    assert_eq!(second.status, RunStatus::AwaitingGate);
    assert_eq!(second.gates.len(), 1, "no duplicate gate opened");
    // Exactly one reconcile event for the transition.
    let reconciles = engine
        .journal(&run_id)
        .unwrap()
        .iter()
        .filter(|e| e.event_type == "effect_reconciled")
        .count();
    assert_eq!(reconciles, 1);
}

#[test]
fn a_new_close_after_a_rejection_resumes_a_crash_before_its_fiscal_commit() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let first = engine
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap();
    engine
        .answer(&first.run_id, "ApproveClose", "reject")
        .unwrap();

    // The second close crashes before Open→Closing commits. The Open row still
    // names the rejecting run, which must not stop the retry.
    let crashed = engine
        .start_close_period_seam(&q1(), &PolicySet::default(), Seam::CrashBeforeFiscalCommit)
        .unwrap();
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.period_view(&q1()).unwrap().owning_run_id.as_deref(),
        Some(first.run_id.as_str())
    );

    // The retry is a start, so an open obligation blocks it like a fresh start.
    let obligation = engine
        .obligations()
        .create(&q1(), "missing", "missing receipt", "2026-04-30", "capture")
        .unwrap();
    let err = engine.resume(&crashed.run_id).unwrap_err();
    assert_eq!(err.error_code(), "OPEN_OBLIGATION");
    assert_eq!(ledger.period_view(&q1()).unwrap().state, PeriodState::Open);
    engine.obligations().resolve(&obligation.id).unwrap();

    let resumed = engine.resume(&crashed.run_id).unwrap();
    assert_eq!(resumed.status, RunStatus::AwaitingGate);
    let view = ledger.period_view(&q1()).unwrap();
    assert_eq!(view.state, PeriodState::Closing);
    assert_eq!(view.owning_run_id.as_deref(), Some(crashed.run_id.as_str()));
    let done = engine
        .answer(&crashed.run_id, "ApproveClose", "approve")
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert!(ledger.verify().unwrap().ok);
}

// --- Workflow versioning ---------------------------------------------------

#[test]
fn resume_refuses_a_version_mismatch_until_migrated() {
    let home = init_home();
    // Start under the real version.
    let v1 = current_workflow_version();
    let engine_v1 = ProcessEngine::open_with_version(home.path(), v1);
    let started = engine_v1
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap();
    let run_id = started.run_id;

    // A newer engine version refuses to resume.
    let engine_v2 = ProcessEngine::open_with_version(home.path(), "wf-deadbeefdeadbeef");
    let err = engine_v2.resume(&run_id).unwrap_err();
    assert_eq!(err.error_code(), "WORKFLOW_VERSION_MISMATCH");

    // Migrate, then the newer engine resumes cleanly.
    engine_v2.migrate(&run_id).unwrap();
    let resumed = engine_v2.resume(&run_id).unwrap();
    assert_eq!(resumed.workflow_version, "wf-deadbeefdeadbeef");
    assert_eq!(resumed.status, RunStatus::AwaitingGate);
}

// --- Lease + journal integrity + not-found ---------------------------------

#[test]
fn a_held_lease_blocks_another_driver() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap();
    let run_id = started.run_id;

    // Plant a fresh (non-expired) lease as if another driver held it.
    let lease = home
        .path()
        .join("process")
        .join("runs")
        .join(&run_id)
        .join("lease");
    let future = aggountant_model::Instant::now()
        .checked_add(jiff::SignedDuration::from_secs(120))
        .unwrap()
        .to_string();
    fs::write(&lease, format!("{future}\n")).unwrap();

    let err = engine.resume(&run_id).unwrap_err();
    assert_eq!(err.error_code(), "RUN_LEASED");

    // A read (`show`) needs no lease and still works.
    assert!(engine.show(&run_id).is_ok());
}

#[test]
fn a_stale_lease_is_stealable() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap();
    let run_id = started.run_id;

    // A lease from a crashed driver, already expired.
    let lease = home
        .path()
        .join("process")
        .join("runs")
        .join(&run_id)
        .join("lease");
    let past = aggountant_model::Instant::now()
        .checked_add(jiff::SignedDuration::from_secs(-1))
        .unwrap()
        .to_string();
    fs::write(&lease, format!("{past}\n")).unwrap();

    // resume steals it and proceeds.
    assert!(engine.resume(&run_id).is_ok());
}

#[test]
fn unknown_run_is_not_found() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    assert_eq!(
        engine.show("cp-does-not-exist").unwrap_err().error_code(),
        "RUN_NOT_FOUND"
    );
    assert_eq!(
        engine.resume("cp-does-not-exist").unwrap_err().error_code(),
        "RUN_NOT_FOUND"
    );
}

#[test]
fn tampered_journal_is_detected() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap();
    let run_id = started.run_id;

    // Corrupt the first event file's payload without fixing its hash.
    let ev = home
        .path()
        .join("process")
        .join("runs")
        .join(&run_id)
        .join("events")
        .join("000001.json");
    let body = fs::read_to_string(&ev).unwrap();
    let tampered = body.replace("close-period", "tampered-workflow");
    assert_ne!(
        body, tampered,
        "the substitution must actually change bytes"
    );
    fs::write(&ev, tampered).unwrap();

    let err = engine.show(&run_id).unwrap_err();
    assert_eq!(err.error_code(), "JOURNAL_CORRUPT");
}

#[test]
fn monthly_close_is_independent_and_overlap_obligations_block() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let july = PeriodId::parse("2026-07").unwrap();
    let quarter = PeriodId::parse("2026-Q3").unwrap();
    let obligation = engine
        .obligations()
        .create(
            &quarter,
            "missing",
            "missing receipt",
            "2026-08-31",
            "capture",
        )
        .unwrap();
    let error = engine
        .start_close_period(&july, &PolicySet::default())
        .unwrap_err();
    assert_eq!(error.error_code(), "OPEN_OBLIGATION");
    engine.obligations().resolve(&obligation.id).unwrap();

    let started = engine
        .start_close_period(&july, &PolicySet::default())
        .unwrap();
    let done = engine
        .answer(&started.run_id, "ApproveClose", "approve")
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(
        Ledger::open(home.path())
            .unwrap()
            .period_view(&july)
            .unwrap()
            .state,
        PeriodState::Sealed
    );
}

#[test]
fn monthly_obligation_blocks_legacy_quarter_close() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    engine
        .obligations()
        .create(
            &PeriodId::parse("2026-07").unwrap(),
            "missing",
            "missing receipt",
            "2026-08-31",
            "capture",
        )
        .unwrap();
    let error = engine
        .start_close_period(&PeriodId::parse("2026-Q3").unwrap(), &PolicySet::default())
        .unwrap_err();
    assert_eq!(error.error_code(), "OPEN_OBLIGATION");
}

#[test]
fn malformed_obligation_period_fails_visibly() {
    let home = init_home();
    let root = home.path().join("process/obligations");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("bad.json"),
        r#"{
          "id":"bad","period":"2026-7","kind":"missing",
          "description":"bad stored period","deadline":"2026-08-31",
          "created_by_run":"capture","status":"open"
        }"#,
    )
    .unwrap();
    let error = ProcessEngine::open(home.path())
        .start_close_period(&PeriodId::parse("2026-07").unwrap(), &PolicySet::default())
        .unwrap_err();
    assert_eq!(error.error_code(), "JOURNAL_CORRUPT");
    assert!(error.to_string().contains("invalid period"));
}

#[test]
fn malformed_resolved_obligation_does_not_block() {
    let home = init_home();
    let root = home.path().join("process/obligations");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("old.json"),
        r#"{
          "id":"old","period":"2026-7","kind":"old",
          "description":"resolved legacy data","deadline":"2026-08-31",
          "created_by_run":"capture","status":"resolved"
        }"#,
    )
    .unwrap();
    assert!(ProcessEngine::open(home.path())
        .start_close_period(&PeriodId::parse("2026-07").unwrap(), &PolicySet::default())
        .is_ok());
}

// --- issue virtually-tidy-owl: the close shows what the user approves --------

#[test]
fn close_preview_changes_nothing_and_matches_the_gate_content() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let ledger = Ledger::open(home.path()).unwrap();
    let july = PeriodId::parse("2026-07").unwrap();
    seal_voucher(&ledger, "2026-06-30", "co:june").unwrap();
    let july_first = seal_voucher(&ledger, "2026-07-10", "co:july-1").unwrap();
    let july_last = seal_voucher(&ledger, "2026-07-20", "co:july-2").unwrap();
    seal_voucher(&ledger, "2026-08-01", "co:august").unwrap();

    let preview = engine.preview_close_period(&july).unwrap();
    assert!(preview.ready, "{:?}", preview.blockers);
    assert_eq!(preview.state, PeriodState::Open);
    assert_eq!(
        preview.next_command.as_deref(),
        Some("aggountant run start close-period --period 2026-07")
    );
    let content = &preview.content;
    assert_eq!(content.vouchers.count, 2);
    assert_eq!(content.vouchers.first_number, Some(july_first));
    assert_eq!(content.vouchers.last_number, Some(july_last));
    // The month's result counts July only; the balance runs to 31 July, so it
    // includes June but not August.
    assert_eq!(content.income_statement.result, "-24.80");
    assert_eq!(content.income_statement.year_to_date_result, "-37.20");
    let bank = content
        .balance_sheet
        .accounts
        .iter()
        .find(|a| a.account == "1910")
        .unwrap();
    assert_eq!(bank.balance, "-37.20");
    assert!(content.balance_sheet.balanced);
    assert!(content.open_obligations.is_empty());
    // The same figures as the monthly report.
    let report = ledger
        .monthly_statements_report(&july, "Esimerkki Oy", Default::default())
        .unwrap();
    assert_eq!(
        content.income_statement.result,
        report.sections.month_income.result
    );
    assert_eq!(
        content.income_statement.year_to_date_result,
        report.sections.year_to_date_income.result
    );
    assert_eq!(
        content.balance_sheet.assets_total,
        report.sections.balance.assets_total
    );
    // Nothing changed.
    assert_eq!(ledger.period_view(&july).unwrap().state, PeriodState::Open);
    assert!(engine.list().unwrap().is_empty());

    let started = engine
        .start_close_period(&july, &PolicySet::default())
        .unwrap();
    let view = engine.close_period_view(started).unwrap();
    let gate = view.open_gate.as_ref().expect("ApproveClose content");
    assert!(gate.bound);
    assert_eq!(gate.content, preview.content);
    assert_eq!(gate.content_hash, preview.content_hash);
    assert_eq!(gate.snapshot_hash, view.run.gates[0].snapshot_hash);
    let command = view.next_command.as_deref().unwrap();
    assert_eq!(
        command,
        format!(
            "aggountant run answer --run-id {} --gate ApproveClose --answer '<approve|reject>'",
            view.run.run_id
        )
    );
    // The placeholder as a shell passes it, quoted as one argument, is refused and
    // leaves the gate open; unquoted, a shell would read `approve|reject` as a pipe
    // and approve.
    let placeholder = command
        .rsplit("--answer ")
        .next()
        .unwrap()
        .trim_matches('\'');
    assert_eq!(placeholder, "<approve|reject>");
    let err = engine
        .answer(&view.run.run_id, "ApproveClose", placeholder)
        .unwrap_err();
    assert_eq!(err.error_code(), "INVALID_ANSWER");
    assert_eq!(
        ledger.period_view(&july).unwrap().state,
        PeriodState::Closing
    );

    let done = engine
        .answer(&view.run.run_id, "ApproveClose", "approve")
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    // A finished close carries no gate content.
    assert!(engine.close_period_view(done).unwrap().open_gate.is_none());
}

#[test]
fn approval_is_refused_when_the_shown_content_changed() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let ledger = Ledger::open(home.path()).unwrap();
    let july = PeriodId::parse("2026-07").unwrap();
    seal_voucher(&ledger, "2026-07-10", "co:july").unwrap();
    let started = engine
        .start_close_period(&july, &PolicySet::default())
        .unwrap();
    let run_id = started.run_id.clone();

    // June is still open; a voucher there changes July's closing balance.
    seal_voucher(&ledger, "2026-06-15", "co:june-late").unwrap();

    let view = engine
        .close_period_view(engine.show(&run_id).unwrap())
        .unwrap();
    let gate = view.open_gate.unwrap();
    assert!(!gate.bound);
    assert!(view.next_command.unwrap().ends_with("--answer reject"));

    let err = engine
        .answer(&run_id, "ApproveClose", "approve")
        .unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_CONTENT_CHANGED");
    assert_eq!(
        ledger.period_view(&july).unwrap().state,
        PeriodState::Closing
    );

    let rejected = engine.answer(&run_id, "ApproveClose", "reject").unwrap();
    assert_eq!(rejected.status, RunStatus::Rejected);
    let again = engine
        .start_close_period(&july, &PolicySet::default())
        .unwrap();
    let done = engine
        .answer(&again.run_id, "ApproveClose", "approve")
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
}

#[test]
fn close_preview_names_what_blocks_a_close() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let july = PeriodId::parse("2026-07").unwrap();
    let obligation = engine
        .obligations()
        .create(&july, "missing", "missing receipt", "2026-08-31", "capture")
        .unwrap();
    let preview = engine.preview_close_period(&july).unwrap();
    assert!(!preview.ready);
    assert_eq!(preview.content.open_obligations, vec![obligation.clone()]);
    assert!(preview.blockers[0].starts_with("OPEN_OBLIGATION"));
    assert_eq!(
        preview.next_command.as_deref(),
        Some("aggountant obligation list")
    );

    engine.obligations().resolve(&obligation.id).unwrap();
    let started = engine
        .start_close_period(&july, &PolicySet::default())
        .unwrap();
    let preview = engine.preview_close_period(&july).unwrap();
    assert!(!preview.ready);
    assert_eq!(preview.state, PeriodState::Closing);
    assert_eq!(
        preview.next_command,
        Some(format!("aggountant run show --run-id {}", started.run_id))
    );
}

#[test]
fn a_quarter_spanning_two_fiscal_years_is_refused_before_it_closes() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    ledger
        .define_fiscal_year(
            Date::parse("2026-02-01").unwrap(),
            Date::parse("2027-01-31").unwrap(),
            "test",
        )
        .unwrap();
    let engine = ProcessEngine::open(home.path());
    let err = engine
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "PERIOD_TRANSITION_CONFLICT");
    assert_eq!(ledger.period_view(&q1()).unwrap().state, PeriodState::Open);
    assert!(engine.list().unwrap().is_empty());
}

#[test]
fn january_closes_while_the_previous_fiscal_year_is_still_open() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let ledger = Ledger::open(home.path()).unwrap();
    let january = PeriodId::parse("2027-01").unwrap();
    seal_voucher(&ledger, "2026-12-15", "co:december").unwrap();
    seal_voucher(&ledger, "2027-01-10", "co:january").unwrap();

    let preview = engine.preview_close_period(&january).unwrap();
    assert!(preview.ready, "{:?}", preview.blockers);
    let balance = &preview.content.balance_sheet;
    let note = balance.opening_note.as_deref().expect("opening note");
    assert!(note.contains("fiscal year 2027"), "{note}");
    // Movements of 2027 only: December's payment is not in the bank balance.
    let bank = balance
        .accounts
        .iter()
        .find(|a| a.account == "1910")
        .unwrap();
    assert_eq!(bank.balance, "-12.40");
    assert_eq!(preview.content.income_statement.result, "-12.40");

    let started = engine
        .start_close_period(&january, &PolicySet::default())
        .unwrap();
    let done = engine
        .answer(&started.run_id, "ApproveClose", "approve")
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
}

#[test]
fn a_full_previous_year_gives_balances_with_no_opening_note() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let ledger = Ledger::open(home.path()).unwrap();
    seal_voucher(&ledger, "2026-07-10", "co:july").unwrap();
    let preview = engine
        .preview_close_period(&PeriodId::parse("2026-07").unwrap())
        .unwrap();
    assert!(preview.content.balance_sheet.opening_note.is_none());
}

#[test]
fn journal_close_gate_binds_the_preview_and_assigns_permanent_numbers() {
    let home = tempfile::tempdir().unwrap();
    let ledger = aggountant_ledger::Ledger::init_with_gate(
        home.path(),
        aggountant_ledger::EditableVouchersGate::Enabled,
    )
    .unwrap();
    let jan = PeriodId::parse("2026-01").unwrap();
    let created = ledger
        .create_voucher(&aggountant_ledger::CreateVoucherRequest {
            change: aggountant_ledger::VoucherChangeMeta {
                request_id: "create-1".into(),
                actor: aggountant_ledger::VoucherChangeActor {
                    kind: "agent".into(),
                    id: "fictional-agent".into(),
                },
                principal: "Esimerkki Oy".into(),
                reason: "create journal voucher".into(),
            },
            draft: {
                let eur = Currency::new("EUR").unwrap();
                let posting = |acc: &str, side| Posting {
                    account: AccountId::new(acc).unwrap(),
                    amount: Money::parse("12.40", eur.clone()).unwrap(),
                    side,
                    vat_code: None,
                };
                let d = Date::parse("2026-01-15").unwrap();
                VoucherDraft::new(
                    d,
                    d,
                    "Esimerkki Oy hosting".into(),
                    vec![posting("7690", Side::Debit), posting("1910", Side::Credit)],
                    None,
                )
                .unwrap()
            },
            natural_keys: vec!["journal:1".into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap();
    let id = created.created[0].id.clone();
    let engine = ProcessEngine::open_with_gate(
        home.path(),
        aggountant_ledger::EditableVouchersGate::Enabled,
    );
    let started = engine
        .start_close_period(&jan, &PolicySet::default())
        .unwrap();
    let view = engine
        .close_period_view(engine.show(&started.run_id).unwrap())
        .unwrap();
    let numbering = view
        .open_gate
        .as_ref()
        .unwrap()
        .content
        .numbering
        .as_ref()
        .expect("journal close content carries a preview");
    assert_eq!(numbering.members.len(), 1);
    assert_eq!(numbering.members[0].entry_id, id);
    assert_eq!(numbering.members[0].number, 1);
    assert!(!numbering.members[0].locked);
    let done = engine
        .answer(&started.run_id, "ApproveClose", "approve")
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    let view = ledger
        .journal_voucher(&aggountant_model::VoucherId::parse(&id).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(view.number, Some(1));
    assert_eq!(view.number_status.as_deref(), Some("locked"));
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn a_stale_approved_journal_close_can_be_rejected_and_refreshed() {
    let home = tempfile::tempdir().unwrap();
    let ledger = aggountant_ledger::Ledger::init_with_gate(
        home.path(),
        aggountant_ledger::EditableVouchersGate::Enabled,
    )
    .unwrap();
    let draft = |date: &str, amount: &str| {
        let eur = Currency::new("EUR").unwrap();
        let posting = |acc: &str, side| Posting {
            account: AccountId::new(acc).unwrap(),
            amount: Money::parse(amount, eur.clone()).unwrap(),
            side,
            vat_code: None,
        };
        let d = Date::parse(date).unwrap();
        VoucherDraft::new(
            d,
            d,
            "Esimerkki Oy hosting".into(),
            vec![posting("7690", Side::Debit), posting("1910", Side::Credit)],
            None,
        )
        .unwrap()
    };
    let meta = |request_id: &str| aggountant_ledger::VoucherChangeMeta {
        request_id: request_id.into(),
        actor: aggountant_ledger::VoucherChangeActor {
            kind: "agent".into(),
            id: "fictional-agent".into(),
        },
        principal: "Esimerkki Oy".into(),
        reason: "test close".into(),
    };
    let create = |request_id: &str, key: &str, date: &str, amount: &str| {
        ledger
            .create_voucher(&aggountant_ledger::CreateVoucherRequest {
                change: meta(request_id),
                draft: draft(date, amount),
                natural_keys: vec![key.into()],
                producer: "voucher".into(),
                policy_set: PolicySet::default(),
                source_fingerprint: None,
            })
            .unwrap()
            .created[0]
            .id
            .clone()
    };
    let jan = PeriodId::parse("2026-01").unwrap();
    let feb = PeriodId::parse("2026-02").unwrap();
    let jan_id = create("c1", "journal:jan", "2026-01-15", "12.40");
    let engine = ProcessEngine::open_with_gate(
        home.path(),
        aggountant_ledger::EditableVouchersGate::Enabled,
    );
    let started = engine
        .start_close_period(&jan, &PolicySet::default())
        .unwrap();
    engine
        .answer_seam(
            &started.run_id,
            "ApproveClose",
            "approve",
            Seam::CrashAfterGateAnswer,
        )
        .unwrap();

    // An owner-authorized posting arrives in January while the approved close
    // is interrupted, so its approved membership changed before seal could run.
    let jan_auth = ledger.acquire_authority(&jan, &started.run_id).unwrap();
    ledger
        .create_voucher_with_authority(
            &aggountant_ledger::CreateVoucherRequest {
                change: meta("c2"),
                draft: draft("2026-01-20", "20.00"),
                natural_keys: vec!["journal:jan2".into()],
                producer: "voucher".into(),
                policy_set: PolicySet::default(),
                source_fingerprint: None,
            },
            &jan_auth,
        )
        .unwrap();
    let _ = feb;

    let err = engine.resume(&started.run_id).unwrap_err();
    assert_eq!(err.error_code(), "CLOSE_CONTENT_CHANGED");
    // The approved-but-unsealed stale close can be rejected back to Open.
    let rejected = engine
        .answer(&started.run_id, "ApproveClose", "reject")
        .unwrap();
    assert_eq!(rejected.status, RunStatus::Rejected);
    assert_eq!(ledger.period_view(&jan).unwrap().state, PeriodState::Open);

    let restarted = engine
        .start_close_period(&jan, &PolicySet::default())
        .unwrap();
    let done = engine
        .answer(&restarted.run_id, "ApproveClose", "approve")
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(
        ledger
            .journal_voucher(&aggountant_model::VoucherId::parse(&jan_id).unwrap())
            .unwrap()
            .unwrap()
            .number,
        Some(1)
    );
    assert!(ledger.verify_journal().unwrap().ok);
}

fn create_journal_voucher(
    ledger: &aggountant_ledger::Ledger,
    request_id: &str,
    key: &str,
    date: &str,
    amount: &str,
) -> String {
    let eur = Currency::new("EUR").unwrap();
    let posting = |acc: &str, side| Posting {
        account: AccountId::new(acc).unwrap(),
        amount: Money::parse(amount, eur.clone()).unwrap(),
        side,
        vat_code: None,
    };
    let d = Date::parse(date).unwrap();
    let draft = VoucherDraft::new(
        d,
        d,
        "Esimerkki Oy hosting".into(),
        vec![posting("7690", Side::Debit), posting("1910", Side::Credit)],
        None,
    )
    .unwrap();
    ledger
        .create_voucher(&aggountant_ledger::CreateVoucherRequest {
            change: aggountant_ledger::VoucherChangeMeta {
                request_id: request_id.into(),
                actor: aggountant_ledger::VoucherChangeActor {
                    kind: "agent".into(),
                    id: "fictional-agent".into(),
                },
                principal: "Esimerkki Oy".into(),
                reason: "create journal voucher".into(),
            },
            draft,
            natural_keys: vec![key.into()],
            producer: "voucher".into(),
            policy_set: PolicySet::default(),
            source_fingerprint: None,
        })
        .unwrap()
        .created[0]
        .id
        .clone()
}

#[test]
fn journal_close_gate_ignores_unrelated_posting_and_hides_bridge_numbers() {
    let home = tempfile::tempdir().unwrap();
    let ledger = aggountant_ledger::Ledger::init_with_gate(
        home.path(),
        aggountant_ledger::EditableVouchersGate::Enabled,
    )
    .unwrap();
    let jan = PeriodId::parse("2026-01").unwrap();
    let jan_id = create_journal_voucher(&ledger, "c1", "journal:jan", "2026-01-15", "12.40");
    let engine = ProcessEngine::open_with_gate(
        home.path(),
        aggountant_ledger::EditableVouchersGate::Enabled,
    );
    let started = engine
        .start_close_period(&jan, &PolicySet::default())
        .unwrap();
    // An unrelated posting in February moves the global changeset head but not
    // January's approved image.
    let feb_id = create_journal_voucher(&ledger, "c2", "journal:feb", "2026-02-15", "20.00");
    let view = engine
        .close_period_view(engine.show(&started.run_id).unwrap())
        .unwrap();
    let content = &view.open_gate.as_ref().unwrap().content;
    assert_eq!(content.vouchers.count, 1);
    assert_eq!(content.vouchers.first_number, None);
    assert_eq!(content.vouchers.last_number, None);
    assert!(content.numbering.is_some());
    let done = engine
        .answer(&started.run_id, "ApproveClose", "approve")
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(
        ledger
            .journal_voucher(&aggountant_model::VoucherId::parse(&jan_id).unwrap())
            .unwrap()
            .unwrap()
            .number,
        Some(1)
    );
    let feb_view = ledger
        .journal_voucher(&aggountant_model::VoucherId::parse(&feb_id).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(feb_view.number, Some(2));
    assert_eq!(feb_view.number_status.as_deref(), Some("reserved"));
    assert!(ledger.verify_journal().unwrap().ok);
}

#[test]
fn legacy_approved_crash_still_refuses_reject_and_resume_seals() {
    let home = init_home();
    let engine = ProcessEngine::open(home.path());
    let started = engine
        .start_close_period(&q1(), &PolicySet::default())
        .unwrap();
    engine
        .answer_seam(
            &started.run_id,
            "ApproveClose",
            "approve",
            Seam::CrashAfterGateAnswer,
        )
        .unwrap();
    let err = engine
        .answer(&started.run_id, "ApproveClose", "reject")
        .unwrap_err();
    assert_eq!(err.error_code(), "GATE_NOT_OPEN");
    let resumed = engine.resume(&started.run_id).unwrap();
    assert_eq!(resumed.status, RunStatus::Completed);
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(
        ledger.period_view(&q1()).unwrap().state,
        PeriodState::Sealed
    );
}

#[test]
fn journal_close_approval_survives_an_intervening_citation_lock() {
    let home = tempfile::tempdir().unwrap();
    let ledger = aggountant_ledger::Ledger::init_with_gate(
        home.path(),
        aggountant_ledger::EditableVouchersGate::Enabled,
    )
    .unwrap();
    let jan = PeriodId::parse("2026-01").unwrap();
    let jan_id = create_journal_voucher(&ledger, "c1", "journal:citation", "2026-01-15", "12.40");
    let engine = ProcessEngine::open_with_gate(
        home.path(),
        aggountant_ledger::EditableVouchersGate::Enabled,
    );
    let started = engine
        .start_close_period(&jan, &PolicySet::default())
        .unwrap();
    let before = engine
        .close_period_view(engine.show(&started.run_id).unwrap())
        .unwrap()
        .open_gate
        .unwrap()
        .content;
    assert!(!before.numbering.as_ref().unwrap().members[0].locked);
    let id = aggountant_model::VoucherId::parse(&jan_id).unwrap();
    let view = ledger.journal_voucher(&id).unwrap().unwrap();
    ledger
        .lock_number_for_artifact(&aggountant_ledger::LockNumberForArtifactRequest {
            change: aggountant_ledger::VoucherChangeMeta {
                request_id: "citation-during-close".into(),
                actor: aggountant_ledger::VoucherChangeActor {
                    kind: "agent".into(),
                    id: "fictional-agent".into(),
                },
                principal: "Esimerkki Oy".into(),
                reason: "artifact staged during approval".into(),
            },
            slot_id: aggountant_model::SlotId::parse(view.slot_id.as_deref().unwrap()).unwrap(),
            snapshot: aggountant_model::VoucherSnapshot::new(
                id,
                view.version,
                aggountant_model::Hash::parse_hex(&view.content_hash).unwrap(),
            )
            .unwrap(),
            expected_number: view.number.unwrap(),
            expected_tenure: view.tenure.clone().unwrap(),
            artifact_digest: aggountant_model::Hash::from_bytes([3; 32]),
            reference_id: "artifact-during-close".into(),
            pending_delivery: "staged journal".into(),
        })
        .unwrap();
    let after = engine
        .close_period_view(engine.show(&started.run_id).unwrap())
        .unwrap()
        .open_gate
        .unwrap()
        .content;
    assert!(after.numbering.as_ref().unwrap().members[0].locked);
    assert_eq!(before.content_hash(), after.content_hash());
    let done = engine
        .answer(&started.run_id, "ApproveClose", "approve")
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert!(ledger.verify_journal().unwrap().ok);
}
