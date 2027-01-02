//! # aggountant-process (F10)
//!
//! The **git-native process engine** for workflow Runs (ADR-1 process namespace),
//! proven by the S2 thin `close-period` Run. It owns the non-authoritative
//! orchestration around a period close — the Run's `Journal`, `EffectState`,
//! `Lease` and `Gate` — and drives the **Ledger** for the authoritative fiscal
//! transitions (ADR-6). It never writes fiscal state directly and never stores the
//! `ClosingAuthority` (non-serialisable): on resume it re-derives authority from
//! the authoritative fiscal `PeriodState`, and **fiscal always wins**.
//!
//! Two v3 bets this crate exists to test (M2):
//! - **Derived Run state.** [`RunView`] status is *folded from effect states*
//!   (`run show`), never read from a materialized `status` field (`candidate.md
//!   §3`). See [`fold`].
//! - **Crash/resume correctness.** A crash between the fiscal COMMIT and the
//!   process `EffectState` write reconciles to fiscal on [`ProcessEngine::resume`]
//!   (ADR-6 §3). The crash seam is [`Seam::CrashAfterFiscalCommit`].
//!
//! The `close-period` workflow (thin S2 slice): `TransitionPeriod(Open→Closing)`
//! → `ApproveClose` gate → `SealPeriod(Closing→Sealed)`, or on a rejected gate
//! `RejectClose(Closing→Open)`.

#![forbid(unsafe_code)]

mod authority;
mod capture_receipt;
mod close_notice;
mod close_period;
mod close_year;
mod company_knowledge;
mod error;
pub mod expense_claim;
mod file_vat;
mod hunt_receipts;
mod intake;
mod journal;
mod knowledge;
mod obligation;
mod run_payroll;
mod tax_payments;
mod vat_reconciliation;

pub use authority::{AuthorityOutcome, AuthorityReceipt};
pub use capture_receipt::{
    prepare_structured_receipt, record_structured_receipt, CaptureReceiptInput,
    NoAttachmentStatement, PreparedReceipt, ReceiptProposalLine, ReceiptSourceFacts,
    ReceiptSourceLine, ReceiptTreatmentProposal, ReceiptVatProposal, StructuredReceiptInput,
    ToolResult,
};
pub use close_notice::CloseNotice;
pub use close_period::{
    AccountBalance, ClosePeriodContent, ClosePeriodGate, ClosePeriodPreview, ClosePeriodRunView,
    PeriodBalance, PeriodIncome, PeriodVouchers,
};
pub use close_year::{
    AdjustmentsContent, CloseYearGateView, CloseYearInput, CloseYearNext, CloseYearNextFor,
    CloseYearPreview, CloseYearShow, CloseYearStart, CloseYearWarning, CorrectionInput,
    CorrectionStatus, GateContent, WARNING_ASSET_NOT_DEPRECIATED, WARNING_ASSET_OUTSIDE_REGISTER,
    WARNING_NEGATIVE_EQUITY, WARNING_VAT_UNFILED,
};
pub use company_knowledge::{
    AddCompanyKnowledge, CompanyKnowledgeDocument, CompanyKnowledgeItem, CompanyKnowledgeRevision,
    CompanyKnowledgeSource, CompanyKnowledgeStatus, RetireCompanyKnowledge, UpdateCompanyKnowledge,
};
pub use file_vat::{
    AuthorityCheck, FileVatFilingStatus, FileVatInput, FileVatReconcile, FileVatReconcileOutcome,
    FileVatStart, FileVatStatus, FileVatStatusPlan, FiledVatQuery, VatPayment, VatPaymentState,
};
pub use hunt_receipts::{BankTransaction, HuntReceiptsInput};
pub use intake::{Intake, MatchCandidate, MatchStatus};
pub use knowledge::Knowledge;
pub use obligation::{Obligation, ObligationStatus, Obligations};
pub use tax_payments::{
    read_tax_payments, resolve_vat_payee, tax_payments_path, validate_payee_iban,
    write_tax_payments, TaxPaymentDetails, TaxPaymentWarning, TaxReferenceKind, VatPayee,
    VatPaymentReference, VatReferenceKind, TAX_PAYMENTS_SCHEMA_VERSION,
};
pub use vat_reconciliation::{VatAttentionItem, VatReconciliationAcknowledgement};

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sha2::{Digest, Sha256};

use aggountant_domain::PolicySet;
use aggountant_ledger::{Ledger, PeriodState};
use aggountant_model::{Date, Instant, PeriodId};

pub use error::ProcessError;
pub use journal::{EventPayload, JournalEvent};

/// The `close-period` workflow definition source (the typed state machine lives
/// in code — `candidate.md §3`). Its hash is the `workflow_version` the resume
/// check pins. Bumping the definition bumps the hash → old Runs need `run migrate`.
const CLOSE_PERIOD_WORKFLOW: &str =
    "close-period/v2: TransitionPeriod(Open->Closing) -> gate:ApproveClose -> SealPeriod(Closing->Sealed)";

/// The `file-vat` workflow definition source (S3/RF3). Its hash is the version the
/// resume/answer check pins for a `file-vat` Run.
const FILE_VAT_WORKFLOW: &str = "file-vat/v2: Reconcile(vero-verotili) -> \
     gate:ApproveFiling(bind sent_hash) -> Submit(vero-api) -> file_vat(audited) -> \
     gate:ApprovePayment(bind sent_hash) -> Submit(pankki-maksu)";

/// The `run-payroll` workflow definition source (S4/RF4). Its hash is the version
/// the resume/answer check pins for a `run-payroll` Run.
const PAYROLL_WORKFLOW: &str = "run-payroll/v1: \
     per-employee[Compute(hetu-preflight + deterministic payslip)] -> \
     gate:ApproveRun(bind batch_hash) -> \
     per-employee[RecordVoucher(seal + ytd) -> Pay(pankki-maksu) -> \
     Report(tulorekisteri:palkkatietoilmoitus)] -> \
     Report(tulorekisteri:erillisilmoitus)";

/// The `capture-receipt` workflow definition source (S5/RF1). Its hash is the version
/// the resume/answer check pins for a `capture-receipt` Run.
const CAPTURE_RECEIPT_WORKFLOW: &str = "capture-receipt/v1: BuildDisclosure(projection) -> \
     gate:ApproveConsultDisclosure(bind sent_hash) -> Consult(consult-llm stream, re-bind per turn) -> \
     AssessEligibility(deterministic law) -> gate:ApproveVoucher(bind draft_hash) -> \
     Seal(voucher) + OpenObligation + gate:ApproveKnowledgePR(review-gated knowledge)";

/// The `close-year` workflow definition source (S6/RF6). Its hash is the version the
/// resume/answer check pins for a `close-year` Run (version-pin: a started Run
/// finishes on its start version — `workflow-migration-options.md §4` M1).
const CLOSE_YEAR_WORKFLOW: &str = "close-year/v3: \
     Precheck(subperiods-sealed + must-seal + D7-keys) -> Compute(poistot/jaksotukset) -> \
     D7-corrections(seal to next-open + attribute to year) -> gate:ApproveAdjustments -> \
     Seal(adjustments to next-open + attribute to year) -> Compute(statements) -> \
     gate:ApproveTaseErittelyt -> gate:ApproveLiitetiedot -> \
     gate:ApproveStatements(bind statements_hash) -> SealYear(bind statements_hash)";

/// The `hunt-receipts` workflow definition source (S5/RF2). Its hash is the version the
/// resume/answer check pins for a `hunt-receipts` Run.
const HUNT_RECEIPTS_WORKFLOW: &str = "hunt-receipts/v1: \
     per-transaction[Pull(email/kauppatili, targeted) -> Effect::Wait(quota-backoff) -> \
     Intake(typed match candidate)] -> gate:ApproveMatches(per-item seal) -> \
     per-match[prepare-voucher -> voucher validate -> voucher seal]";

/// Effect keys for the `close-period` effects (stable idempotency keys). The
/// reject effect is planned only when `ApproveClose` is answered `reject`.
const EFFECT_TRANSITION: &str = "transition";
const EFFECT_SEAL: &str = "seal";
const EFFECT_REJECT: &str = "reject-close";
/// The single gate id.
const GATE_APPROVE_CLOSE: &str = "ApproveClose";
const ACTOR: &str = "process:close-period";
/// Lease TTL — a longer-held lease from a crashed driver is stealable.
const LEASE_TTL_SECS: i64 = 300;

static RUN_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A test seam for the crash-injection gate (S2 invariant 4). Production callers
/// pass [`Seam::None`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seam {
    None,
    /// Return after journalling the transition's `EffectExecuting`, before the
    /// fiscal `begin_close` — the crash window in which the period is still Open.
    CrashBeforeFiscalCommit,
    /// Return immediately after the fiscal `begin_close` COMMIT, before writing
    /// the transition's `EffectSucceeded` event or opening the gate — the exact
    /// window ADR-6 §3 must survive (fiscal committed, process EffectState not).
    CrashAfterFiscalCommit,
    /// Return immediately after recording `GateAnswered(approve)`, before the
    /// `SealPeriod` effect runs — the approve-then-crash window `resume` must
    /// recover (otherwise the Run wedges: gate answered but never sealed).
    CrashAfterGateAnswer,
    /// (`file-vat`) Return after journalling the filing's `EffectExecuting`, before the
    /// broker records an attempt: nothing has left the machine.
    CrashBeforeFilingDispatch,
    /// (`file-vat`) Return as soon as the filing submit returns, whatever its outcome,
    /// before the Run records it. With a timeout the outbox holds an `Unknown`
    /// attempt: the request may have reached the Tax Administration.
    CrashAfterFilingDispatch,
    /// (`file-vat`) Return immediately after the filing submit's **broker success**,
    /// before the fiscal `file_vat` COMMIT — the exact window the S3 spike-notes
    /// flag: the authority accepted the return (outbox has a terminal-success
    /// attempt) but fiscal never recorded `vat_filed`. `resume_file_vat` re-drives
    /// the idempotent submit (the outbox replays, no double filing) and commits.
    CrashAfterFilingBrokerSuccess,
    /// (`file-vat`) Return immediately after the fiscal `file_vat` COMMIT, before the
    /// filing's `EffectSucceeded` is journalled — fiscal is authoritative (`vat_filed`
    /// is set) but the process EffectState lags. `resume_file_vat` adopts fiscal
    /// (fiscal wins) without re-hitting the authority.
    CrashAfterFilingFiscalCommit,
    /// (`file-vat`) Return immediately after the filing's `EffectSucceeded` is journalled,
    /// before `finish_filing_postcondition` opens `ApprovePayment` (or records the
    /// no-payment completion) — the Run is left `Running` with no open gate, which
    /// `resume_file_vat` must un-wedge by converging the postcondition.
    CrashAfterFilingSuccess,
}

// ---------------------------------------------------------------------------
// Derived Run state (folded from the journal — never a stored status field)
// ---------------------------------------------------------------------------

/// The derived state of one effect (`candidate.md §3` EffectState machine, thin).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectStatus {
    Planned,
    Executing,
    Succeeded,
    Rejected,
    /// Terminally **skipped** — a legitimate non-success (a discarded match, a seal a
    /// clarified transaction never needs). Terminal for run-completion, like `Succeeded`.
    Skipped,
    /// Parked on a **durable** `Effect::Wait` (S5): the effect hit a rate limit and
    /// recorded a `resume_after` deadline. Distinct from `Rejected` — it is not a
    /// failure, just "come back later"; `resume` re-drives it once the deadline passes.
    Waiting,
}

#[derive(Debug, Clone, Serialize)]
pub struct EffectView {
    pub key: String,
    pub effect_type: String,
    pub status: EffectStatus,
    /// The code the effect was rejected with, while it is `rejected`; absent
    /// otherwise. The same code the journal's `effect_rejected` event holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// The authority's answer to a filing effect (VAT return, Incomes Register
    /// report): the recorded receipt, or that the outcome is unknown and how to
    /// settle it. Absent for every other effect.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<AuthorityOutcome>,
    /// A filed, payable VAT return's payment effect: what is to be paid, and
    /// whether the user pays it. Absent for every other effect.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment: Option<file_vat::VatPayment>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GateView {
    pub gate_id: String,
    pub gate_kind: String,
    pub snapshot_hash: String,
    /// `None` while open (parking the Run); `Some(answer)` once answered.
    pub answered: Option<String>,
}

/// The derived Run status. Not stored — computed from the effect/gate fold every
/// time `run show` is called (the M2 "does derived Run-state work?" question).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    /// Effects still to run and no gate parking us.
    Running,
    /// Parked on an open gate.
    AwaitingGate,
    /// Every planned effect Succeeded.
    Completed,
    /// A gate was answered "reject" — the close was declined.
    Rejected,
    /// A partial failure or an approved filing not yet attempted — needs a decision.
    NeedsAttention,
    /// (`file-vat`) Terminal: the Run stopped before its filing was attempted, so
    /// the return was not filed by this Run and nothing was sent. The rejected
    /// `reconcile` effect carries the reason in `error_code`; a new Run files the
    /// period.
    NotFiled,
    /// An effect is parked on a durable `Effect::Wait` (a quota backoff, S5). Rendered
    /// distinctly from `NeedsAttention`: no human action is needed, just time.
    Waiting,
}

/// The whole derived view of a Run (`run show --json`).
#[derive(Debug, Clone, Serialize)]
pub struct RunView {
    pub run_id: String,
    pub workflow: String,
    pub workflow_version: String,
    pub period: String,
    pub policy_set: String,
    pub status: RunStatus,
    pub effects: Vec<EffectView>,
    pub gates: Vec<GateView>,
    #[serde(flatten)]
    next: Option<RunNext>,
}

/// The message and command for a Run that needs an explicit answer.
#[derive(Debug, Clone, Serialize)]
struct RunNext {
    message: String,
    next_command: String,
}

impl RunStatus {
    /// Whether the Run has ended: `completed`, `rejected` or `not_filed`. Every
    /// other status (`running`, `awaiting_gate`, `needs_attention`, `waiting`) is
    /// open: someone or something still has to act on it.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            RunStatus::Completed | RunStatus::Rejected | RunStatus::NotFiled
        )
    }
}

/// One entry of `run list`: the Run's id and, when its journal folds, the same
/// workflow, version, period and derived status `run show` reports, plus the id
/// of its open gate. A journal that cannot be read carries `error` instead, the
/// code and message `run show` would fail with for that Run.
#[derive(Debug, Clone, Serialize)]
pub struct RunListEntry {
    pub run_id: String,
    #[serde(flatten)]
    pub summary: Option<RunSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RunListError>,
}

impl RunListEntry {
    /// Whether the Run is still open. An unreadable Run counts as open: nothing
    /// shows that it ended, and it needs someone to look at it.
    pub fn is_open(&self) -> bool {
        self.summary
            .as_ref()
            .is_none_or(|summary| !summary.status.is_terminal())
    }
}

/// Offline counts from Run journals, with no receipt, payload or identifier data.
#[derive(Debug, Default)]
pub struct RunDiagnostics {
    pub open: usize,
    pub unreadable: usize,
    pub unknown_filings: usize,
    pub unclassified_filings: usize,
    pub filings_need_fiscal: bool,
}

/// The derived fields of a readable [`RunListEntry`].
#[derive(Debug, Clone, Serialize)]
pub struct RunSummary {
    pub workflow: String,
    pub workflow_version: String,
    pub period: String,
    pub status: RunStatus,
    /// The first gate still waiting for an answer, `null` when none is open.
    pub open_gate_id: Option<String>,
    #[serde(flatten)]
    next: Option<RunNext>,
}

/// Why a Run in `run list` could not be read.
#[derive(Debug, Clone, Serialize)]
pub struct RunListError {
    pub error_code: &'static str,
    pub message: String,
}

/// Metadata + derived state produced by folding a run's journal.
struct Fold {
    run_id: String,
    workflow: String,
    /// The version the Run currently runs under (RunStarted, unless migrated).
    effective_version: String,
    period: String,
    policy_set: String,
    effects: Vec<EffectView>,
    gates: Vec<GateView>,
    /// `effect_key → resume_after` (absolute unix seconds) for effects parked on a
    /// durable `Effect::Wait` (S5). The latest `EffectWaiting` for a key wins.
    waits: std::collections::HashMap<String, u64>,
    /// The ordered per-turn disclosure `sent_hash`es a multi-turn consult re-bound
    /// (S5/RF1) — the audit that every outbound turn re-projected + re-bound.
    disclosure_bindings: Vec<String>,
    /// `effect_key → note` of the effect's latest success or reconciliation (an
    /// authority effect's note is the receipt the broker returned).
    notes: std::collections::HashMap<String, String>,
    /// `effect_key → error_code` of the effect's latest rejection.
    error_codes: std::collections::HashMap<String, String>,
    /// `effect_key → error_code` of a pre-send authority refusal since the effect
    /// last began executing.
    filing_refusals: std::collections::HashMap<String, String>,
}

impl Fold {
    fn effect(&self, key: &str) -> Option<&EffectView> {
        self.effects.iter().find(|e| e.key == key)
    }
    /// The `resume_after` deadline (unix secs) an effect is waiting on, if any.
    fn wait_deadline(&self, key: &str) -> Option<u64> {
        self.effects
            .iter()
            .find(|e| e.key == key && e.status == EffectStatus::Waiting)
            .and_then(|_| self.waits.get(key).copied())
    }
    fn effect_succeeded(&self, key: &str) -> bool {
        self.effect(key)
            .map(|e| e.status == EffectStatus::Succeeded)
            .unwrap_or(false)
    }
    fn gate(&self, id: &str) -> Option<&GateView> {
        self.gates.iter().find(|g| g.gate_id == id)
    }
    /// Whether gate `id` has been answered `approve` (the crash-recovery convergence
    /// predicate the RF1/RF2 resume paths key off).
    fn gate_approved(&self, id: &str) -> bool {
        self.gate(id).and_then(|g| g.answered.as_deref()) == Some("approve")
    }
    fn status(&self) -> RunStatus {
        if self
            .gates
            .iter()
            .any(|g| g.answered.as_deref() == Some("reject"))
        {
            return RunStatus::Rejected;
        }
        if file_vat::stopped_before_filing(self) {
            return RunStatus::NotFiled;
        }
        if file_vat::approved_filing_pending(self)
            || self
                .effects
                .iter()
                .any(|e| e.status == EffectStatus::Rejected)
        {
            return RunStatus::NeedsAttention;
        }
        if self
            .effects
            .iter()
            .any(|e| e.status == EffectStatus::Waiting)
        {
            return RunStatus::Waiting;
        }
        if self.gates.iter().any(|g| g.answered.is_none()) {
            return RunStatus::AwaitingGate;
        }
        if !self.effects.is_empty()
            && self
                .effects
                .iter()
                .all(|e| matches!(e.status, EffectStatus::Succeeded | EffectStatus::Skipped))
        {
            return RunStatus::Completed;
        }
        RunStatus::Running
    }
    fn next(&self, status: RunStatus) -> Option<RunNext> {
        if status != RunStatus::NeedsAttention || !file_vat::approved_filing_pending(self) {
            return None;
        }
        let run_id = &self.run_id;
        let Some(code) = file_vat::filing_refusal_code(self) else {
            return Some(RunNext {
                message: "This run recorded approval but has not attempted to send. Approve \
                    again only if the preview is still current and there is no earlier filing to \
                    resolve. If the original home may have filed, do not approve in the restored \
                    copy: check OmaVero first and allow for processing delay. Reject to stop this \
                    run without sending."
                    .into(),
                next_command: format!(
                    "aggountant file-vat approve-filing --run-id {run_id} --answer '<approve|reject>'"
                ),
            });
        };
        if code == "VAT_STATUS_UNKNOWN" {
            Some(RunNext {
                message: "This run recorded approval but the pre-send status read failed \
                    (VAT_STATUS_UNKNOWN); nothing was sent by this approval attempt. Retry the \
                    approval when the status read is available, only if the preview is still \
                    current and there is no earlier filing to resolve. If the original home may \
                    have filed, do not approve in the restored copy: check OmaVero first and \
                    allow for processing delay."
                    .into(),
                next_command: format!(
                    "aggountant file-vat approve-filing --run-id {run_id} --answer approve"
                ),
            })
        } else {
            Some(RunNext {
                message: format!(
                    "This run recorded approval but the pre-send authority check refused it \
                     ({code}); nothing was sent. Reject this run, check OmaVero, and start a new \
                     preview only if a filing is still needed."
                ),
                next_command: format!(
                    "aggountant file-vat approve-filing --run-id {run_id} --answer reject"
                ),
            })
        }
    }
    fn summary(&self) -> RunSummary {
        let status = self.status();
        RunSummary {
            workflow: self.workflow.clone(),
            workflow_version: self.effective_version.clone(),
            period: self.period.clone(),
            status,
            open_gate_id: self
                .gates
                .iter()
                .find(|g| g.answered.is_none())
                .map(|g| g.gate_id.clone()),
            next: self.next(status),
        }
    }
    fn to_view(&self) -> RunView {
        let status = self.status();
        RunView {
            run_id: self.run_id.clone(),
            workflow: self.workflow.clone(),
            workflow_version: self.effective_version.clone(),
            period: self.period.clone(),
            policy_set: self.policy_set.clone(),
            status,
            effects: self.effects.clone(),
            gates: self.gates.clone(),
            next: self.next(status),
        }
    }
}

/// Fold a journal into derived Run state. "The journal is the truth."
fn fold(run_id: &str, events: &[JournalEvent]) -> Result<Fold, ProcessError> {
    let mut f = Fold {
        run_id: run_id.to_string(),
        workflow: String::new(),
        effective_version: String::new(),
        period: String::new(),
        policy_set: String::new(),
        effects: Vec::new(),
        gates: Vec::new(),
        waits: std::collections::HashMap::new(),
        disclosure_bindings: Vec::new(),
        notes: std::collections::HashMap::new(),
        error_codes: std::collections::HashMap::new(),
        filing_refusals: std::collections::HashMap::new(),
    };
    for event in events {
        match &event.payload {
            EventPayload::RunStarted {
                workflow,
                workflow_version,
                policy_set,
                period,
                ..
            } => {
                f.workflow = workflow.clone();
                f.effective_version = workflow_version.clone();
                f.period = period.clone();
                f.policy_set = policy_set.clone();
            }
            EventPayload::EffectPlanned {
                effect_key,
                effect_type,
            } => f.effects.push(EffectView {
                key: effect_key.clone(),
                effect_type: effect_type.clone(),
                status: EffectStatus::Planned,
                error_code: None,
                outcome: None,
                payment: None,
            }),
            EventPayload::EffectExecuting { effect_key } => {
                f.filing_refusals.remove(effect_key);
                set_effect(&mut f, effect_key, EffectStatus::Executing)?
            }
            EventPayload::EffectSucceeded { effect_key, note }
            | EventPayload::EffectReconciled { effect_key, note } => {
                set_effect(&mut f, effect_key, EffectStatus::Succeeded)?;
                f.notes.insert(effect_key.clone(), note.clone());
            }
            EventPayload::EffectRejected {
                effect_key,
                error_code,
            } => {
                set_effect(&mut f, effect_key, EffectStatus::Rejected)?;
                if let Some(effect) = f.effects.iter_mut().find(|e| &e.key == effect_key) {
                    effect.error_code = Some(error_code.clone());
                }
                f.error_codes.insert(effect_key.clone(), error_code.clone());
            }
            EventPayload::EffectSkipped { effect_key, .. } => {
                set_effect(&mut f, effect_key, EffectStatus::Skipped)?
            }
            EventPayload::EffectWaiting {
                effect_key,
                resume_after_epoch_secs,
                ..
            } => {
                set_effect(&mut f, effect_key, EffectStatus::Waiting)?;
                f.waits.insert(effect_key.clone(), *resume_after_epoch_secs);
            }
            EventPayload::FilingRefusedBeforeSend {
                effect_key,
                error_code,
            } => {
                f.filing_refusals
                    .insert(effect_key.clone(), error_code.clone());
            }
            EventPayload::DisclosureBound { sent_hash, .. } => {
                f.disclosure_bindings.push(sent_hash.clone());
            }
            EventPayload::GateOpened {
                gate_id,
                gate_kind,
                snapshot_hash,
            } => f.gates.push(GateView {
                gate_id: gate_id.clone(),
                gate_kind: gate_kind.clone(),
                snapshot_hash: snapshot_hash.clone(),
                answered: None,
            }),
            EventPayload::GateAnswered { gate_id, answer } => {
                let gate = f
                    .gates
                    .iter_mut()
                    .find(|g| &g.gate_id == gate_id)
                    .ok_or_else(|| {
                        ProcessError::JournalCorrupt(format!("answer for unknown gate {gate_id}"))
                    })?;
                gate.answered = Some(answer.clone());
            }
            EventPayload::WorkflowMigrated { to_version, .. } => {
                f.effective_version = to_version.clone();
            }
        }
    }
    Ok(f)
}

fn set_effect(f: &mut Fold, key: &str, status: EffectStatus) -> Result<(), ProcessError> {
    let e =
        f.effects.iter_mut().find(|e| e.key == key).ok_or_else(|| {
            ProcessError::JournalCorrupt(format!("state for unplanned effect {key}"))
        })?;
    e.status = status;
    e.error_code = None;
    Ok(())
}

// ---------------------------------------------------------------------------
// Clock (injected, so a durable Effect::Wait is tested without wall-clock sleeps)
// ---------------------------------------------------------------------------

/// The current time source for the durable `Effect::Wait` (S5). Production uses
/// [`SystemClock`]; tests inject a [`FixedClock`] and advance it past a persisted
/// `resume_after` deadline, so the wait is proven **without** ever sleeping and a
/// crash-across-the-wait resumes deterministically.
pub trait Clock {
    /// The current unix time in whole seconds.
    fn now_epoch_secs(&self) -> u64;
}

/// The wall-clock clock (production).
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_epoch_secs(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }
}

/// A fixed, advanceable clock for tests.
pub struct FixedClock(std::cell::Cell<u64>);

impl FixedClock {
    pub fn new(now: u64) -> Self {
        FixedClock(std::cell::Cell::new(now))
    }
    /// Advance the clock by `secs` (simulating time passing across a wait).
    pub fn advance(&self, secs: u64) {
        self.0.set(self.0.get() + secs);
    }
}

impl FixedClock {
    /// A fixed clock at noon UTC on `date`, so the Finnish calendar date is `date`.
    pub fn on_date(date: Date) -> Self {
        let timestamp = jiff::tz::Offset::UTC
            .to_timestamp(date.inner().at(12, 0, 0, 0))
            .expect("noon on a valid date is representable");
        Self::new(u64::try_from(timestamp.as_second()).expect("date after the Unix epoch"))
    }
}

impl Clock for FixedClock {
    fn now_epoch_secs(&self) -> u64 {
        self.0.get()
    }
}

/// The current Finnish calendar date from an injected clock.
pub(crate) fn clock_today(clock: &dyn Clock) -> Result<Date, ProcessError> {
    let secs = i64::try_from(clock.now_epoch_secs())
        .ok()
        .and_then(|secs| Instant::from_unix(secs, 0))
        .ok_or_else(|| ProcessError::Store("the clock is out of range".into()))?;
    let civil = aggountant_domain::bank_days::finnish_date(secs);
    Date::from_ymd(
        i32::from(civil.year()),
        civil.month() as u32,
        civil.day() as u32,
    )
    .map_err(|e| ProcessError::Store(format!("the clock's date is invalid: {e}")))
}

/// The one period-not-ended rule: a period can be closed only after its last day
/// has passed, because the remaining days' entries would still belong to it. The
/// message names the first possible day; `None` when the period has ended.
pub(crate) fn period_not_ended_message(
    period: &PeriodId,
    clock: &dyn Clock,
) -> Result<Option<String>, ProcessError> {
    let today = clock_today(clock)?;
    let last = period.last_date();
    if today <= last {
        let next = next_day(last)?;
        return Ok(Some(format!(
            "period {period} ends {last} and cannot be closed before it has ended; closing is \
             possible from {next}"
        )));
    }
    Ok(None)
}

/// Refuse to close a period on or before its last day. The message names the first
/// possible day.
pub(crate) fn assert_period_ended(
    period: &PeriodId,
    clock: &dyn Clock,
) -> Result<(), ProcessError> {
    match period_not_ended_message(period, clock)? {
        Some(message) => Err(ProcessError::PeriodNotEnded(message)),
        None => Ok(()),
    }
}

/// The calendar day after `date`.
pub(crate) fn next_day(date: Date) -> Result<Date, ProcessError> {
    let next = date
        .inner()
        .tomorrow()
        .map_err(|e| ProcessError::Store(format!("no day after {date}: {e}")))?;
    Date::from_ymd(
        i32::from(next.year()),
        next.month() as u32,
        next.day() as u32,
    )
    .map_err(|e| ProcessError::Store(format!("no day after {date}: {e}")))
}

/// The ceiling on a single quota wait (Fork C). A backoff longer than this parks the
/// Run `NeedsAttention` for the driver rather than waiting silently — an operator
/// notify threshold, not a correctness bound.
pub const MAX_WAIT_SECS: u64 = 86_400;

// ---------------------------------------------------------------------------
// The engine
// ---------------------------------------------------------------------------

/// Drives `close-period` Runs against a company home. Cheap to construct; opens a
/// fresh `Ledger` connection per fiscal step (the ADR-1 independent-connection
/// pattern).
pub struct ProcessEngine {
    home: PathBuf,
    /// The workflow version this engine's code implements. Overridable in tests to
    /// exercise `WORKFLOW_VERSION_MISMATCH` without recompiling.
    workflow_version: String,
    /// The current-date source for checks that depend on today (close before the
    /// period has ended). Injected so tests do not depend on the wall clock.
    clock: Box<dyn Clock>,
}

impl ProcessEngine {
    pub fn open(home: &Path) -> Self {
        ProcessEngine {
            home: home.to_path_buf(),
            workflow_version: current_workflow_version(),
            clock: Box::new(SystemClock),
        }
    }

    /// Open the engine with an injected clock for the date-dependent checks.
    pub fn open_at<C: Clock + 'static>(home: &Path, clock: C) -> Self {
        ProcessEngine {
            home: home.to_path_buf(),
            workflow_version: current_workflow_version(),
            clock: Box::new(clock),
        }
    }

    /// Alias of [`Self::open_at`].
    pub fn open_with_clock<C: Clock + 'static>(home: &Path, clock: C) -> Self {
        Self::open_at(home, clock)
    }

    /// Replace this engine's clock.
    pub fn with_clock<C: Clock + 'static>(mut self, clock: C) -> Self {
        self.clock = Box::new(clock);
        self
    }

    /// Test constructor: pretend the engine's code is a different workflow version
    /// (drives the resume version check).
    pub fn open_with_version(home: &Path, workflow_version: impl Into<String>) -> Self {
        ProcessEngine {
            home: home.to_path_buf(),
            workflow_version: workflow_version.into(),
            clock: Box::new(SystemClock),
        }
    }

    fn process_root(&self) -> PathBuf {
        self.home.join("process").join("runs")
    }
    fn run_dir(&self, run_id: &str) -> PathBuf {
        self.process_root().join(run_id)
    }

    /// The F13 obligation store (git-native process namespace). Obligations live in
    /// process state and survive the Run that created them (`candidate.md §3`).
    pub fn obligations(&self) -> obligation::Obligations {
        obligation::Obligations::open(&self.home)
    }

    /// Consult Advice documents (git-native, review-gated writes). Company-local
    /// facts use the separate `company_knowledge` operations.
    pub fn knowledge(&self) -> knowledge::Knowledge {
        knowledge::Knowledge::open(&self.home)
    }

    // --- close-period -----------------------------------------------------

    /// Start a `close-period` Run: plan the effects, run `TransitionPeriod`
    /// (Open→Closing) and park on the `ApproveClose` gate. The Run's fiscal side
    /// (the CAS) is authoritative the instant `begin_close` COMMITs.
    pub fn start_close_period(
        &self,
        period: &PeriodId,
        policy_set: &PolicySet,
    ) -> Result<RunView, ProcessError> {
        self.start_close_period_seam(period, policy_set, Seam::None)
    }

    /// Start a `close-period` Run checking today's date on an explicit clock.
    pub fn start_close_period_at(
        &self,
        period: &PeriodId,
        policy_set: &PolicySet,
        clock: &dyn Clock,
    ) -> Result<RunView, ProcessError> {
        self.start_close_period_seam_at(period, policy_set, clock, Seam::None)
    }

    /// As [`start_close_period_at`], with alias naming the injected clock.
    pub fn start_close_period_with_clock(
        &self,
        period: &PeriodId,
        policy_set: &PolicySet,
        clock: &dyn Clock,
    ) -> Result<RunView, ProcessError> {
        self.start_close_period_at(period, policy_set, clock)
    }

    /// As [`start_close_period`], with a crash seam for the S2 crash-injection gate.
    pub fn start_close_period_seam(
        &self,
        period: &PeriodId,
        policy_set: &PolicySet,
        seam: Seam,
    ) -> Result<RunView, ProcessError> {
        self.start_close_period_seam_at(period, policy_set, self.clock.as_ref(), seam)
    }

    /// As [`start_close_period_seam`], with an explicit clock for today's date.
    pub fn start_close_period_seam_at(
        &self,
        period: &PeriodId,
        policy_set: &PolicySet,
        clock: &dyn Clock,
        seam: Seam,
    ) -> Result<RunView, ProcessError> {
        assert_period_ended(period, clock)?;
        self.refuse_open_obligations(period)?;
        // Build the content the gate will show before anything changes, so a
        // period whose content cannot be built is refused while still Open.
        self.close_period_content(&Ledger::open(&self.home)?, period)?;
        let run_id = new_run_id();
        let run_dir = self.run_dir(&run_id);
        let _lease = self.create_run_lease(&run_id)?;
        let journal = journal::Journal::new(&run_dir);

        journal.append(EventPayload::RunStarted {
            workflow: "close-period".to_string(),
            workflow_version: self.workflow_version.clone(),
            git_commit: git_commit(),
            policy_set: policy_set.id.clone(),
            period: period.to_string(),
        })?;
        journal.append(EventPayload::EffectPlanned {
            effect_key: EFFECT_TRANSITION.to_string(),
            effect_type: "TransitionPeriod".to_string(),
        })?;
        journal.append(EventPayload::EffectPlanned {
            effect_key: EFFECT_SEAL.to_string(),
            effect_type: "SealPeriod".to_string(),
        })?;

        // Effect: TransitionPeriod(Open→Closing).
        journal.append(EventPayload::EffectExecuting {
            effect_key: EFFECT_TRANSITION.to_string(),
        })?;
        if seam == Seam::CrashBeforeFiscalCommit {
            return Ok(fold(&run_id, &journal.read_all()?)?.to_view());
        }
        let ledger = Ledger::open(&self.home)?;
        let auth = match ledger.begin_close(period, &run_id, ACTOR) {
            Ok(a) => a,
            Err(e) => {
                journal.append(EventPayload::EffectRejected {
                    effect_key: EFFECT_TRANSITION.to_string(),
                    error_code: e.error_code().to_string(),
                })?;
                return Err(e.into());
            }
        };

        if seam == Seam::CrashAfterFiscalCommit {
            // Simulated crash: fiscal has COMMITted (period is Closing) but the
            // process EffectState has NOT been advanced. Resume must reconcile.
            let events = journal.read_all()?;
            return Ok(fold(&run_id, &events)?.to_view());
        }

        journal.append(EventPayload::EffectSucceeded {
            effect_key: EFFECT_TRANSITION.to_string(),
            note: format!("period {period} → Closing"),
        })?;
        // The ClosingAuthority is intentionally dropped here — it is never
        // persisted; the seal step re-acquires it from authoritative fiscal state.
        drop(auth);

        self.open_close_gate(&journal, period)?;

        let events = journal.read_all()?;
        Ok(fold(&run_id, &events)?.to_view())
    }

    /// Answer the `ApproveClose` gate. `approve` runs `SealPeriod(Closing→Sealed)`;
    /// `reject` declines the close and runs `RejectClose(Closing→Open)`, so the
    /// period takes vouchers again and a new close can start.
    pub fn answer(
        &self,
        run_id: &str,
        gate_id: &str,
        answer: &str,
    ) -> Result<RunView, ProcessError> {
        self.answer_seam(run_id, gate_id, answer, Seam::None)
    }

    /// As [`answer`], with a crash seam for the approve-then-crash resume gate.
    pub fn answer_seam(
        &self,
        run_id: &str,
        gate_id: &str,
        answer: &str,
        seam: Seam,
    ) -> Result<RunView, ProcessError> {
        let journal = self.open_journal(run_id)?;
        let _lease = self.acquire_lease(run_id)?;
        let events = journal.read_all()?;
        let f = fold(run_id, &events)?;
        self.check_version(&f, "close-period")?;

        let gate = f.gate(gate_id).ok_or_else(|| {
            ProcessError::GateNotOpen(format!("no gate {gate_id} on run {run_id}"))
        })?;
        if gate.answered.is_some() {
            return Err(ProcessError::GateNotOpen(format!(
                "gate {gate_id} already answered"
            )));
        }
        if answer != "approve" && answer != "reject" {
            return Err(ProcessError::InvalidAnswer(format!(
                "ApproveClose accepts approve|reject, got {answer:?}"
            )));
        }

        let period = self.period_of(&f)?;
        if answer == "approve" {
            // The approval binds what the gate showed: the period lock and the
            // close content. Closing blocks writes into the period, but the
            // content also reads earlier periods' balances and the period's
            // obligations, so it is recomputed and compared. A gate opened by an
            // older version bound only the period lock; it is checked as it was.
            let ledger = Ledger::open(&self.home)?;
            if self.snapshot_hash(&ledger, &period, None)? != gate.snapshot_hash {
                let content = self.close_period_content(&ledger, &period)?;
                let recomputed =
                    self.snapshot_hash(&ledger, &period, Some(&content.content_hash()))?;
                if recomputed != gate.snapshot_hash {
                    return Err(ProcessError::CloseContentChanged(format!(
                        "what ApproveClose of run {run_id} showed for period {period} has changed \
                         (bound {}, now {recomputed}); reject this close and start a new one so \
                         the user approves what the books now say",
                        gate.snapshot_hash
                    )));
                }
            }
        }

        journal.append(EventPayload::GateAnswered {
            gate_id: gate_id.to_string(),
            answer: answer.to_string(),
        })?;

        if seam == Seam::CrashAfterGateAnswer {
            // Simulated crash: the gate is answered but SealPeriod has not run.
            return Ok(fold(run_id, &journal.read_all()?)?.to_view());
        }

        if answer == "approve" {
            self.run_seal(&journal, run_id, &period)?;
        } else {
            self.run_reject_close(&journal, run_id, &period)?;
        }

        let events = journal.read_all()?;
        Ok(fold(run_id, &events)?.to_view())
    }

    /// Resume a Run: check the workflow version, reconcile any effect whose fiscal
    /// COMMIT landed but whose `EffectState` did not (ADR-6 §3 — fiscal wins), then
    /// converge to the parked-at-gate state. A `file-vat` Run is handed to
    /// [`Self::resume_file_vat_before_filing`] instead.
    pub fn resume(&self, run_id: &str) -> Result<RunView, ProcessError> {
        let journal = self.open_journal(run_id)?;
        let _lease = self.acquire_lease(run_id)?;
        let f = fold(run_id, &journal.read_all()?)?;
        // A `file-vat` Run is not a close: its own recovery decides what resume may
        // do with it, and the close-period steps below must never touch it.
        if f.workflow == "file-vat" {
            return self.resume_file_vat_before_filing(&journal, &f);
        }
        self.check_version(&f, "close-period")?;

        let period = self.period_of(&f)?;
        let ledger = Ledger::open(&self.home)?;
        let fiscal = ledger.period_view(&period)?;
        let owns = fiscal.owning_run_id.as_deref() == Some(run_id);

        // Reconcile TransitionPeriod: if fiscal shows the period Closing/Sealed
        // under this run but the process never recorded success, adopt fiscal.
        let transition_done = f
            .effect(EFFECT_TRANSITION)
            .map(|e| e.status == EffectStatus::Succeeded)
            .unwrap_or(false);
        if !transition_done
            && owns
            && matches!(fiscal.state, PeriodState::Closing | PeriodState::Sealed)
        {
            journal.append(EventPayload::EffectReconciled {
                effect_key: EFFECT_TRANSITION.to_string(),
                note: format!(
                    "fiscal shows period {period} {} under this run — reconciled (fiscal wins)",
                    state_name(fiscal.state)
                ),
            })?;
        } else if !transition_done && fiscal.state == PeriodState::Open {
            // The other crash window: we recorded EffectExecuting but crashed
            // *before* the fiscal CAS committed — the period is still Open. Retry
            // the first effect idempotently (Open→Closing). An Open period may
            // still name an earlier run (one that rejected its close or reopened
            // a seal); that is history, not a claim, and `begin_close` does not
            // match the owner. The retry is a start, so it passes the same
            // obligation gate and content check; a refusal leaves the Run
            // retryable.
            self.refuse_open_obligations(&period)?;
            self.close_period_content(&ledger, &period)?;
            match ledger.begin_close(&period, run_id, ACTOR) {
                Ok(_) => journal.append(EventPayload::EffectSucceeded {
                    effect_key: EFFECT_TRANSITION.to_string(),
                    note: format!("period {period} → Closing (retried on resume)"),
                })?,
                Err(e) => journal.append(EventPayload::EffectRejected {
                    effect_key: EFFECT_TRANSITION.to_string(),
                    error_code: e.error_code().to_string(),
                })?,
            };
        }

        // Reconcile SealPeriod similarly (fiscal Sealed but process not updated).
        let seal_done = f
            .effect(EFFECT_SEAL)
            .map(|e| e.status == EffectStatus::Succeeded)
            .unwrap_or(false);
        if !seal_done && owns && fiscal.state == PeriodState::Sealed {
            journal.append(EventPayload::EffectReconciled {
                effect_key: EFFECT_SEAL.to_string(),
                note: format!("fiscal shows period {period} Sealed under this run — reconciled"),
            })?;
        }

        // Converge: if the transition is (now) done and no gate has been opened
        // and the seal is still outstanding, open the ApproveClose gate.
        let f2 = fold(run_id, &journal.read_all()?)?;
        let transition_ok = f2
            .effect(EFFECT_TRANSITION)
            .map(|e| e.status == EffectStatus::Succeeded)
            .unwrap_or(false);
        let seal_ok = f2
            .effect(EFFECT_SEAL)
            .map(|e| e.status == EffectStatus::Succeeded)
            .unwrap_or(false);
        if transition_ok && !seal_ok && f2.gate(GATE_APPROVE_CLOSE).is_none() {
            self.open_close_gate(&journal, &period)?;
        }

        // Approve-then-crash recovery: the operator approved the gate but the
        // process crashed before `SealPeriod` finished. If fiscal still shows this
        // run owns a Closing period, complete the seal now — SealPeriod is a CAS
        // the owner can safely repeat, so this is idempotent. Without this the Run
        // would be wedged (gate answered, so the converge branch above is skipped).
        let f3 = fold(run_id, &journal.read_all()?)?;
        let seal_done3 = f3
            .effect(EFFECT_SEAL)
            .map(|e| e.status == EffectStatus::Succeeded)
            .unwrap_or(false);
        let approved = f3
            .gate(GATE_APPROVE_CLOSE)
            .and_then(|g| g.answered.as_deref())
            == Some("approve");
        if approved && !seal_done3 {
            let fiscal2 = ledger.period_view(&period)?;
            if fiscal2.state == PeriodState::Closing
                && fiscal2.owning_run_id.as_deref() == Some(run_id)
            {
                self.run_seal(&journal, run_id, &period)?;
            }
        }

        // Reject-then-crash recovery, and the Runs an older binary rejected
        // without returning the period: finish `RejectClose` so the month is not
        // left Closing under a Run that will never seal it.
        let rejected = f3
            .gate(GATE_APPROVE_CLOSE)
            .and_then(|g| g.answered.as_deref())
            == Some("reject");
        if rejected && !f3.effect_succeeded(EFFECT_REJECT) {
            self.run_reject_close(&journal, run_id, &period)?;
        }

        Ok(fold(run_id, &journal.read_all()?)?.to_view())
    }

    /// `run show` — the derived view of the Run (no lease; a pure read), with the
    /// authority's recorded answer on each filing effect.
    pub fn show(&self, run_id: &str) -> Result<RunView, ProcessError> {
        let f = self.read_run_fold(run_id)?;
        let mut view = f.to_view();
        self.authority_outcomes(&f, &mut view.effects)?;
        self.file_vat_payments(&f, &mut view.effects)?;
        Ok(view)
    }

    fn read_run_fold(&self, run_id: &str) -> Result<Fold, ProcessError> {
        fold(run_id, &self.open_journal(run_id)?.read_all()?)
    }

    /// The raw journal events (`journal show <run-id>`).
    pub fn journal(&self, run_id: &str) -> Result<Vec<JournalEvent>, ProcessError> {
        self.open_journal(run_id)?.read_all()
    }

    /// `run list` — the ids of all known runs.
    pub fn list(&self) -> Result<Vec<String>, ProcessError> {
        let root = self.process_root();
        let root_name = self.home_relative(&root);
        let entries = match fs::read_dir(&root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // A missing root is normal; a dangling link hiding the root isn't.
                match fs::symlink_metadata(&root) {
                    Err(missing) if missing.kind() == std::io::ErrorKind::NotFound => {
                        return Ok(Vec::new());
                    }
                    Err(missing) => {
                        return Err(ProcessError::Store(format!("{root_name}: {missing}")))
                    }
                    Ok(_) => return Err(ProcessError::Store(format!("{root_name}: {e}"))),
                }
            }
            Err(e) => return Err(ProcessError::Store(format!("{root_name}: {e}"))),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| ProcessError::Store(format!("{root_name}: {e}")))?;
            let path = entry.path();
            let name = self.home_relative(&path);
            if fs::metadata(&path)
                .map_err(|e| ProcessError::Store(format!("{name}: {e}")))?
                .is_dir()
            {
                let run_id = entry.file_name().into_string().map_err(|_| {
                    ProcessError::Store(format!("{name}: run directory name is not valid UTF-8"))
                })?;
                match self.open_journal(&run_id) {
                    Ok(_) | Err(ProcessError::JournalCorrupt(_)) => ids.push(run_id),
                    // A directory left by a refused lease is not a Run.
                    Err(ProcessError::RunNotFound(_)) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        ids.sort();
        Ok(ids)
    }

    fn home_relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.home)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    /// `run list` with each Run's derived fields: one journal read and fold per
    /// Run, the same fold `run show` derives its status from. A pure read: no
    /// lease, nothing written. A Run whose journal `run show` could not read
    /// is listed with that error rather than failing the whole list.
    pub fn list_entries(&self) -> Result<Vec<RunListEntry>, ProcessError> {
        Ok(self
            .list()?
            .into_iter()
            .map(|run_id| match self.read_run_fold(&run_id) {
                Ok(f) => RunListEntry {
                    run_id,
                    summary: Some(f.summary()),
                    error: None,
                },
                Err(e) => RunListEntry {
                    run_id,
                    summary: None,
                    error: Some(RunListError {
                        error_code: e.error_code(),
                        message: e.to_string(),
                    }),
                },
            })
            .collect())
    }

    /// Inspect local journals with the same fold and filing classification as
    /// `run show`. An entry in the verified books may already settle an uncertain
    /// VAT Run. Nothing is written and no authority is contacted.
    pub fn run_diagnostics(
        &self,
        fiscal: Option<&aggountant_ledger::FiscalInspection>,
    ) -> Result<RunDiagnostics, ProcessError> {
        let mut diagnostics = RunDiagnostics::default();
        for run_id in self.list()? {
            let Ok(run) = self.read_run_fold(&run_id) else {
                diagnostics.unreadable += 1;
                continue;
            };
            diagnostics.open += usize::from(!run.status().is_terminal());
            for effect in &run.effects {
                if run.workflow == "file-vat" && effect.key == file_vat::EFFECT_SUBMIT_FILING {
                    let code = run.error_codes.get(&effect.key).map(String::as_str);
                    if file_vat::unresolved_dispatch(effect.status, code).is_none() {
                        continue;
                    }
                    match fiscal.map(|fiscal| self.diagnostic_vat_filing_is_recorded(&run, fiscal))
                    {
                        Some(Ok(true)) => {}
                        Some(Ok(false)) => diagnostics.unknown_filings += 1,
                        Some(Err(_)) => diagnostics.unclassified_filings += 1,
                        None => {
                            diagnostics.filings_need_fiscal = true;
                            // A success note needs the books to confirm it was
                            // recorded. An unknown rejection or interrupted send
                            // already warrants a warning on journal evidence alone.
                            if effect.status != EffectStatus::Succeeded {
                                diagnostics.unknown_filings += 1;
                            }
                        }
                    }
                } else {
                    match self.journal_authority_outcome(&run, effect) {
                        Ok(Some(AuthorityOutcome::OutcomeUnknown { .. })) => {
                            diagnostics.unknown_filings += 1;
                        }
                        Ok(_) => {}
                        Err(_) => diagnostics.unclassified_filings += 1,
                    }
                }
            }
        }
        Ok(diagnostics)
    }

    /// `run migrate` — record a workflow-version migration so the Run resumes
    /// under this engine's version (`candidate.md §9`).
    pub fn migrate(&self, run_id: &str) -> Result<RunView, ProcessError> {
        let journal = self.open_journal(run_id)?;
        let _lease = self.acquire_lease(run_id)?;
        let f = fold(run_id, &journal.read_all()?)?;
        let target_version = self.expected_version(&f.workflow).ok_or_else(|| {
            ProcessError::InvalidAnswer(format!(
                "run migrate has no version of workflow {} to move run {run_id} to; {}",
                f.workflow,
                own_commands_hint(&f.workflow)
            ))
        })?;
        if f.effective_version == target_version {
            return Err(ProcessError::InvalidAnswer(format!(
                "run {run_id} already at version {target_version}"
            )));
        }
        journal.append(EventPayload::WorkflowMigrated {
            from_version: f.effective_version.clone(),
            to_version: target_version,
        })?;
        Ok(fold(run_id, &journal.read_all()?)?.to_view())
    }

    // --- internals --------------------------------------------------------

    /// F13 gate (candidate.md §4 `OPEN_OBLIGATION`): a period with an open
    /// obligation (e.g. an RF1-created "ajopäiväkirja puuttuu") cannot be closed
    /// until it is resolved. The obligation lives in process state and survives the
    /// Run that created it, so this bites even though a different Run opened it.
    fn refuse_open_obligations(&self, period: &PeriodId) -> Result<(), ProcessError> {
        let open = self.obligations().open_for_period(period)?;
        if open.is_empty() {
            return Ok(());
        }
        let ids: Vec<&str> = open.iter().map(|o| o.id.as_str()).collect();
        Err(ProcessError::OpenObligation(format!(
            "period {period} has {} open obligation(s) [{}] — resolve them before closing",
            open.len(),
            ids.join(", ")
        )))
    }

    fn open_close_gate(
        &self,
        journal: &journal::Journal,
        period: &PeriodId,
    ) -> Result<(), ProcessError> {
        let ledger = Ledger::open(&self.home)?;
        let content = self.close_period_content(&ledger, period)?;
        let snapshot_hash = self.snapshot_hash(&ledger, period, Some(&content.content_hash()))?;
        journal.append(EventPayload::GateOpened {
            gate_id: GATE_APPROVE_CLOSE.to_string(),
            gate_kind: "Approval".to_string(),
            snapshot_hash,
        })?;
        Ok(())
    }

    fn run_seal(
        &self,
        journal: &journal::Journal,
        run_id: &str,
        period: &PeriodId,
    ) -> Result<(), ProcessError> {
        let ledger = Ledger::open(&self.home)?;
        // Re-derive authority from authoritative fiscal state (never from memory).
        let auth = ledger.acquire_authority(period, run_id)?;
        journal.append(EventPayload::EffectExecuting {
            effect_key: EFFECT_SEAL.to_string(),
        })?;
        match ledger.seal_period(period, &auth, ACTOR) {
            Ok(_) => {
                journal.append(EventPayload::EffectSucceeded {
                    effect_key: EFFECT_SEAL.to_string(),
                    note: format!("period {period} → Sealed"),
                })?;
                Ok(())
            }
            Err(e) => {
                journal.append(EventPayload::EffectRejected {
                    effect_key: EFFECT_SEAL.to_string(),
                    error_code: e.error_code().to_string(),
                })?;
                Err(e.into())
            }
        }
    }

    /// `RejectClose(Closing→Open)` after `ApproveClose` was answered `reject`.
    /// Idempotent, so `answer` and `resume` share it: when fiscal no longer shows
    /// the period Closing under this run, the edge has already committed (only the
    /// owner can move a Closing period, and this run's gate can no longer approve
    /// a seal), so the effect is reconciled to fiscal instead of retried.
    fn run_reject_close(
        &self,
        journal: &journal::Journal,
        run_id: &str,
        period: &PeriodId,
    ) -> Result<(), ProcessError> {
        let f = fold(run_id, &journal.read_all()?)?;
        if f.effect(EFFECT_REJECT).is_none() {
            journal.append(EventPayload::EffectPlanned {
                effect_key: EFFECT_REJECT.to_string(),
                effect_type: "RejectClose".to_string(),
            })?;
        }
        let ledger = Ledger::open(&self.home)?;
        let fiscal = ledger.period_view(period)?;
        if fiscal.state != PeriodState::Closing || fiscal.owning_run_id.as_deref() != Some(run_id) {
            journal.append(EventPayload::EffectReconciled {
                effect_key: EFFECT_REJECT.to_string(),
                note: format!(
                    "fiscal shows period {period} {} owned by {:?}, no longer Closing under this run — reconciled (fiscal wins)",
                    state_name(fiscal.state),
                    fiscal.owning_run_id
                ),
            })?;
            return Ok(());
        }
        let auth = ledger.acquire_authority(period, run_id)?;
        journal.append(EventPayload::EffectExecuting {
            effect_key: EFFECT_REJECT.to_string(),
        })?;
        match ledger.reject_close(period, &auth, ACTOR) {
            Ok(_) => {
                journal.append(EventPayload::EffectSucceeded {
                    effect_key: EFFECT_REJECT.to_string(),
                    note: format!("period {period} → Open (close rejected)"),
                })?;
                Ok(())
            }
            Err(e) => {
                journal.append(EventPayload::EffectRejected {
                    effect_key: EFFECT_REJECT.to_string(),
                    error_code: e.error_code().to_string(),
                })?;
                Err(e.into())
            }
        }
    }

    /// The `ApproveClose` snapshot hash: the period lock (state, owner, transition
    /// head, chart version) and the hash of the close content the gate shows. The
    /// approval recomputes and compares it. `content_hash: None` is the hash a gate
    /// opened before the content existed bound, kept so such a Run can finish.
    fn snapshot_hash(
        &self,
        ledger: &Ledger,
        period: &PeriodId,
        content_hash: Option<&str>,
    ) -> Result<String, ProcessError> {
        let view = ledger.period_view(period)?;
        let chart_version = ledger.chart_version()?;
        let mut h = Sha256::new();
        for field in [
            view.period.as_str(),
            state_name(view.state),
            view.owning_run_id.as_deref().unwrap_or(""),
            &view.head_transition_hash,
            &chart_version,
        ]
        .into_iter()
        .chain(content_hash)
        {
            h.update((field.len() as u64).to_be_bytes());
            h.update(field.as_bytes());
        }
        Ok(hex::encode(h.finalize()))
    }

    fn period_of(&self, f: &Fold) -> Result<PeriodId, ProcessError> {
        PeriodId::parse(&f.period)
            .map_err(|e| ProcessError::JournalCorrupt(format!("bad period {:?}: {e}", f.period)))
    }

    /// The workflow version this engine's code implements for `workflow`. Each
    /// workflow pins its own definition hash; the close-period override
    /// (`open_with_version`) still drives the close-period mismatch test.
    /// `None` for a workflow the engine keeps no version for here (the
    /// Incomes Register workflows check their own) or does not know at all.
    fn expected_version(&self, workflow: &str) -> Option<String> {
        match workflow {
            "close-period" => Some(self.workflow_version.clone()),
            "file-vat" => Some(file_vat_workflow_version()),
            "run-payroll" => Some(payroll_workflow_version()),
            "capture-receipt" => Some(capture_receipt_workflow_version()),
            "hunt-receipts" => Some(hunt_receipts_workflow_version()),
            "close-year" => Some(close_year_workflow_version()),
            _ => None,
        }
    }

    /// Refuse a Run that is not of `workflow` (the one the calling command
    /// implements), then a Run started under a different version of it. Each
    /// command acts on its own workflow's journal shape and fiscal effects, so a
    /// Run id of another workflow is refused before anything is read or written.
    fn check_version(&self, f: &Fold, workflow: &str) -> Result<(), ProcessError> {
        if f.workflow != workflow {
            return Err(ProcessError::InvalidAnswer(format!(
                "run {} is a {} Run, not a {workflow} Run; {}",
                f.run_id,
                f.workflow,
                own_commands_hint(&f.workflow)
            )));
        }
        let expected = self.expected_version(workflow).ok_or_else(|| {
            ProcessError::JournalCorrupt(format!("no engine version for workflow {workflow}"))
        })?;
        if f.effective_version != expected {
            return Err(ProcessError::WorkflowVersionMismatch(format!(
                "run started under {}, engine is {expected} — run migrate --confirm to continue",
                f.effective_version
            )));
        }
        Ok(())
    }

    fn open_journal(&self, run_id: &str) -> Result<journal::Journal, ProcessError> {
        let dir = self.run_dir(run_id);
        let run_name = self.home_relative(&dir);
        let journal = journal::Journal::new(&dir);
        let exists = journal.exists().map_err(|error| match error {
            ProcessError::Store(message) => ProcessError::Store(format!("{run_name}: {message}")),
            other => other,
        })?;
        if exists {
            return Ok(journal);
        }
        // A refused lease can leave an empty directory, and opening the runs
        // directory in a file manager can add a dotfile such as `.DS_Store`.
        // Other files are evidence of Run state, not permission to assume no
        // dispatch happened.
        match fs::read_dir(&dir) {
            Ok(entries) => {
                for entry in entries {
                    let entry =
                        entry.map_err(|e| ProcessError::Store(format!("{run_name}: {e}")))?;
                    let name = entry.file_name();
                    let ignorable =
                        name == "lease" || name.to_str().is_some_and(|name| name.starts_with('.'));
                    if !ignorable {
                        return Err(ProcessError::JournalCorrupt(format!(
                            "Run {run_id} has state files but no journal in {run_name}; \
                             keep the directory as evidence. If a filing may have been sent, \
                             check OmaVero and resolve its outcome first, or restore the journal; \
                             if none was sent, move the directory out of process/runs (for example \
                             to a backup outside the company home) and try again"
                        )));
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(ProcessError::Store(format!("{run_name}: {e}"))),
        }
        Err(ProcessError::RunNotFound(run_id.to_string()))
    }

    /// Acquire an existing Run's exclusive lease (`candidate.md §4`, `RUN_LEASED`).
    /// The journal must already exist: a mistyped id must not leave a directory
    /// behind. A lease whose expiry has passed (a crashed driver) is stealable.
    /// Released on drop.
    fn acquire_lease(&self, run_id: &str) -> Result<LeaseGuard, ProcessError> {
        self.open_journal(run_id)?;
        let dir = self.run_dir(run_id);
        self.lease_dir(&dir, run_id)
    }

    /// Create a new Run's directory and acquire its lease. Only commands that
    /// start a Run call this.
    fn create_run_lease(&self, run_id: &str) -> Result<LeaseGuard, ProcessError> {
        let dir = self.run_dir(run_id);
        fs::create_dir_all(&dir).map_err(|e| ProcessError::Store(e.to_string()))?;
        self.lease_dir(&dir, run_id)
    }

    fn lease_dir(&self, dir: &Path, run_id: &str) -> Result<LeaseGuard, ProcessError> {
        let path = dir.join("lease");
        for _ in 0..2 {
            match OpenOptions::new().create_new(true).write(true).open(&path) {
                Ok(mut f) => {
                    let expires = Instant::now()
                        .checked_add(jiff::SignedDuration::from_secs(LEASE_TTL_SECS))
                        .expect("the lease expiry is representable");
                    let _ = writeln!(f, "{expires}");
                    let _ = f.sync_all();
                    return Ok(LeaseGuard { path });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    // Steal only if the existing lease has expired.
                    let stale = fs::read_to_string(&path)
                        .ok()
                        .and_then(|s| Instant::parse(s.trim()).ok().map(|t| t < Instant::now()))
                        .unwrap_or(false);
                    if stale {
                        let _ = fs::remove_file(&path);
                        continue;
                    }
                    return Err(ProcessError::RunLeased(format!(
                        "run {run_id} is leased by another driver"
                    )));
                }
                Err(e) => return Err(ProcessError::Store(e.to_string())),
            }
        }
        Err(ProcessError::RunLeased(format!(
            "run {run_id} lease contention did not settle"
        )))
    }
}

/// Releases the run lease when the driver's operation ends (or crashes/unwinds).
struct LeaseGuard {
    path: PathBuf,
}

impl Drop for LeaseGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// The current close-period workflow version = hash of its definition source
/// (`candidate.md §9`).
pub fn current_workflow_version() -> String {
    workflow_version_of(CLOSE_PERIOD_WORKFLOW)
}

/// The `file-vat` workflow version = hash of its definition source.
pub fn file_vat_workflow_version() -> String {
    workflow_version_of(FILE_VAT_WORKFLOW)
}

/// The `run-payroll` workflow version = hash of its definition source.
pub fn payroll_workflow_version() -> String {
    workflow_version_of(PAYROLL_WORKFLOW)
}

/// The `capture-receipt` workflow version = hash of its definition source.
pub fn capture_receipt_workflow_version() -> String {
    workflow_version_of(CAPTURE_RECEIPT_WORKFLOW)
}

/// The `hunt-receipts` workflow version = hash of its definition source.
pub fn hunt_receipts_workflow_version() -> String {
    workflow_version_of(HUNT_RECEIPTS_WORKFLOW)
}

/// The `close-year` workflow version = hash of its definition source (S6).
pub fn close_year_workflow_version() -> String {
    workflow_version_of(CLOSE_YEAR_WORKFLOW)
}

fn workflow_version_of(def: &str) -> String {
    let mut h = Sha256::new();
    h.update(def.as_bytes());
    format!("wf-{}", hex::encode(&h.finalize()[..8]))
}

/// Where a Run of `workflow` is continued, for a refusal that met it elsewhere.
fn own_commands_hint(workflow: &str) -> String {
    let family = match workflow {
        "close-period" => "run",
        "file-vat" | "run-payroll" | "capture-receipt" | "hunt-receipts" | "close-year"
        | "file-wage" => workflow,
        "file-wage-correction" => "file-wage correction",
        "file-employer-report" => "file-wage employer-report",
        _ => {
            return format!(
                "this aggountant does not know the {workflow} workflow; continue the Run \
                 with the aggountant version that started it"
            );
        }
    };
    format!("continue it with `aggountant {family}` commands")
}

fn git_commit() -> String {
    std::env::var("AGGOUNTANT_GIT_COMMIT").unwrap_or_else(|_| "unknown".to_string())
}

fn state_name(s: PeriodState) -> &'static str {
    match s {
        PeriodState::Open => "Open",
        PeriodState::Closing => "Closing",
        PeriodState::Sealed => "Sealed",
    }
}

fn new_run_id() -> String {
    new_run_id_with("cp")
}

/// Mint a run id with a workflow-specific prefix (`cp` = close-period, `fv` =
/// file-vat). See [`new_run_id`] for the collision-avoidance rationale.
fn new_run_id_with(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = RUN_COUNTER.fetch_add(1, Ordering::SeqCst);
    let pid = std::process::id();
    format!("{prefix}-{nanos:x}-{pid:x}-{n:x}")
}

mod file_wage;
pub use file_wage::{WagePreview, WagePreviewSensitive};
mod file_wage_correction;
pub use file_wage_correction::{
    WageCorrectionInput, WageCorrectionPreview, WageFiling, WageFilingKind, WageReportState,
    WageReportStatus,
};
mod file_employer_report;
pub use file_employer_report::{
    EmployerMonthState, EmployerMonthStatus, EmployerReportConfigured, EmployerReportInput,
    EmployerReportPreview, EmployerReportReceipt, EmployerReportRun, EmployerRunOutcome,
    FiledOutsideMonth, MissingEmployerMonth, MissingEmployerReports, RegistrationCheck,
    RegistrationVerdict,
};
mod employer_report_history;
mod transcript_630;
pub use employer_report_history::{
    DataSource, EmployerRegistration, HeldMonth, RegisterPeriod, RegisterPeriodState,
    RegistrationComparison, TranscriptConflict, TranscriptConflictKind, TranscriptEvidence,
    TranscriptImport, TranscriptMonthRecord,
};

#[cfg(test)]
mod workflow_guard_tests {
    use super::*;

    /// A Run whose journal names `workflow` at `version` for an open 2026-Q1, as a
    /// newer or older aggountant might have left it.
    fn foreign_run(home: &Path, workflow: &str, version: &str) -> String {
        let run_id = new_run_id_with("xx");
        let engine = ProcessEngine::open(home);
        let journal = journal::Journal::new(&engine.run_dir(&run_id));
        journal
            .append(EventPayload::RunStarted {
                workflow: workflow.to_string(),
                workflow_version: version.to_string(),
                git_commit: "unknown".to_string(),
                policy_set: PolicySet::default().id,
                period: "2026-Q1".to_string(),
            })
            .unwrap();
        journal
            .append(EventPayload::EffectPlanned {
                effect_key: EFFECT_TRANSITION.to_string(),
                effect_type: "TransitionPeriod".to_string(),
            })
            .unwrap();
        run_id
    }

    fn untouched(home: &Path, run_id: &str, events: usize) {
        let q1 = PeriodId::parse("2026-Q1").unwrap();
        let view = Ledger::open(home).unwrap().period_view(&q1).unwrap();
        assert_eq!(view.state, PeriodState::Open);
        assert_eq!(view.owning_run_id, None);
        let engine = ProcessEngine::open(home);
        assert_eq!(engine.journal(run_id).unwrap().len(), events);
    }

    #[test]
    fn a_run_of_an_unknown_workflow_is_refused_with_an_actionable_error() {
        let home = tempfile::tempdir().unwrap();
        Ledger::init(home.path()).unwrap();
        // Even claiming the close-period version, the workflow name decides.
        let run_id = foreign_run(home.path(), "retired-workflow", &current_workflow_version());
        let engine = ProcessEngine::open(home.path());

        for err in [
            engine.resume(&run_id).unwrap_err(),
            engine
                .answer(&run_id, GATE_APPROVE_CLOSE, "approve")
                .unwrap_err(),
            engine.migrate(&run_id).unwrap_err(),
        ] {
            assert_eq!(err.error_code(), "INVALID_ANSWER", "{err}");
            assert!(
                err.to_string()
                    .contains("does not know the retired-workflow workflow"),
                "{err}"
            );
        }
        untouched(home.path(), &run_id, 2);
    }

    #[test]
    fn migrate_refuses_a_workflow_it_keeps_no_version_for() {
        // An Incomes Register Run checks its own version; `run migrate` used to move
        // it to the close-period version, which no command accepts.
        let home = tempfile::tempdir().unwrap();
        Ledger::init(home.path()).unwrap();
        let run_id = foreign_run(home.path(), "file-wage", "wf-0000000000000000");
        let engine = ProcessEngine::open(home.path());

        let err = engine.migrate(&run_id).unwrap_err();
        assert_eq!(err.error_code(), "INVALID_ANSWER", "{err}");
        assert!(err.to_string().contains("aggountant file-wage"), "{err}");
        let err = engine.resume(&run_id).unwrap_err();
        assert!(
            err.to_string()
                .contains("file-wage Run, not a close-period Run"),
            "{err}"
        );
        untouched(home.path(), &run_id, 2);
    }

    #[test]
    fn a_close_period_run_is_refused_by_every_other_workflows_commands() {
        use aggountant_broker::{Broker, Registry, Vault};
        let home = tempfile::tempdir().unwrap();
        Ledger::init(home.path()).unwrap();
        let run_id = foreign_run(home.path(), "close-period", &current_workflow_version());
        let engine = ProcessEngine::open(home.path());
        let broker = Broker::new(home.path(), Vault::new(), Registry::new());
        let clock = SystemClock;
        let id = run_id.as_str();
        let gate = GATE_APPROVE_CLOSE;

        let refusals: Vec<(&str, ProcessError)> = vec![
            (
                "capture-receipt",
                engine
                    .answer_capture_receipt(id, gate, "approve", &broker, &clock)
                    .unwrap_err(),
            ),
            (
                "capture-receipt",
                engine
                    .resume_capture_receipt(id, &broker, &clock)
                    .unwrap_err(),
            ),
            (
                "close-year",
                engine.seal_close_year_correction(id, "c1").unwrap_err(),
            ),
            (
                "close-year",
                engine.answer_close_year(id, gate, "approve").unwrap_err(),
            ),
            ("close-year", engine.resume_close_year(id).unwrap_err()),
            (
                "file-vat",
                engine
                    .answer_file_vat_seam(id, gate, "approve", &broker, Seam::None)
                    .unwrap_err(),
            ),
            (
                "file-vat",
                engine
                    .retry_file_vat_submit(id, "submit", &broker)
                    .unwrap_err(),
            ),
            ("file-vat", engine.resume_file_vat(id, &broker).unwrap_err()),
            (
                "file-vat",
                engine
                    .reconcile_file_vat_at(id, &broker, &clock)
                    .unwrap_err(),
            ),
            (
                "file-vat",
                engine
                    .leave_file_vat_payment_to_user(id, &broker)
                    .unwrap_err(),
            ),
            (
                "hunt-receipts",
                engine
                    .resume_hunt_receipts(id, &broker, &clock)
                    .unwrap_err(),
            ),
            (
                "hunt-receipts",
                engine.answer_hunt(id, gate, "approve").unwrap_err(),
            ),
            ("run-payroll", engine.resolve_errors(id, "e1").unwrap_err()),
            (
                "run-payroll",
                engine.answer_run_payroll(id, "approve", None).unwrap_err(),
            ),
            (
                "run-payroll",
                engine.handle_payment_failure(id, "e1", None).unwrap_err(),
            ),
            (
                "run-payroll",
                engine.resume_run_payroll(id, None).unwrap_err(),
            ),
        ];
        for (workflow, err) in refusals {
            assert_eq!(err.error_code(), "INVALID_ANSWER", "{workflow}: {err}");
            let text = err.to_string();
            assert!(
                text.contains(&format!("close-period Run, not a {workflow} Run"))
                    && text.contains("`aggountant run`"),
                "{text}"
            );
        }
        untouched(home.path(), &run_id, 2);
    }
}

#[cfg(test)]
mod run_list_tests {
    use super::*;

    /// Every derived status. `journal_for` matches on the status without a
    /// wildcard, so a new variant does not compile until it has a fixture here.
    const ALL_STATUSES: [RunStatus; 7] = [
        RunStatus::Running,
        RunStatus::AwaitingGate,
        RunStatus::Completed,
        RunStatus::Rejected,
        RunStatus::NeedsAttention,
        RunStatus::NotFiled,
        RunStatus::Waiting,
    ];

    fn started(workflow: &str, period: &str) -> EventPayload {
        EventPayload::RunStarted {
            workflow: workflow.to_string(),
            workflow_version: "wf-test".to_string(),
            git_commit: "unknown".to_string(),
            policy_set: PolicySet::default().id,
            period: period.to_string(),
        }
    }

    fn planned(key: &str) -> EventPayload {
        EventPayload::EffectPlanned {
            effect_key: key.to_string(),
            effect_type: "Test".to_string(),
        }
    }

    fn gate_opened() -> EventPayload {
        EventPayload::GateOpened {
            gate_id: GATE_APPROVE_CLOSE.to_string(),
            gate_kind: "Approval".to_string(),
            snapshot_hash: "0".repeat(64),
        }
    }

    /// The journal of a Run that derives to `status`.
    fn journal_for(status: RunStatus) -> Vec<EventPayload> {
        let key = EFFECT_TRANSITION.to_string();
        match status {
            RunStatus::Running => vec![started("close-period", "2026-01"), planned(&key)],
            RunStatus::AwaitingGate => vec![
                started("close-period", "2026-02"),
                planned(&key),
                EventPayload::EffectSucceeded {
                    effect_key: key.clone(),
                    note: String::new(),
                },
                gate_opened(),
            ],
            RunStatus::Completed => vec![
                started("close-period", "2026-03"),
                planned(&key),
                EventPayload::EffectSucceeded {
                    effect_key: key.clone(),
                    note: String::new(),
                },
            ],
            RunStatus::Rejected => vec![
                started("close-period", "2026-04"),
                gate_opened(),
                EventPayload::GateAnswered {
                    gate_id: GATE_APPROVE_CLOSE.to_string(),
                    answer: "reject".to_string(),
                },
            ],
            RunStatus::NeedsAttention => vec![
                started("close-period", "2026-05"),
                planned(&key),
                EventPayload::EffectRejected {
                    effect_key: key.clone(),
                    error_code: "TEST".to_string(),
                },
            ],
            RunStatus::NotFiled => vec![
                started("file-vat", "2026-06"),
                planned("reconcile"),
                planned("submit-filing"),
                planned("submit-payment"),
                EventPayload::EffectRejected {
                    effect_key: "reconcile".to_string(),
                    error_code: "VAT_ACCOUNTS_UNRECONCILED".to_string(),
                },
            ],
            RunStatus::Waiting => vec![
                started("close-period", "2026-07"),
                planned(&key),
                EventPayload::EffectWaiting {
                    effect_key: key.clone(),
                    resume_after_epoch_secs: 1,
                    reason: "quota".to_string(),
                },
            ],
        }
    }

    fn write_run(engine: &ProcessEngine, run_id: &str, events: Vec<EventPayload>) {
        let journal = journal::Journal::new(&engine.run_dir(run_id));
        for event in events {
            journal.append(event).unwrap();
        }
    }

    #[test]
    fn run_list_derives_the_same_status_as_run_show_for_every_status() {
        let home = tempfile::tempdir().unwrap();
        Ledger::init(home.path()).unwrap();
        let engine = ProcessEngine::open(home.path());
        for (i, status) in ALL_STATUSES.into_iter().enumerate() {
            write_run(&engine, &format!("run-{i}"), journal_for(status));
        }

        let entries = engine.list_entries().unwrap();
        assert_eq!(entries.len(), ALL_STATUSES.len());
        for (entry, expected) in entries.iter().zip(ALL_STATUSES) {
            let shown = engine.show(&entry.run_id).unwrap();
            let summary = entry.summary.as_ref().expect("a readable Run");
            assert_eq!(shown.status, expected, "fixture of {expected:?}");
            assert_eq!(summary.status, shown.status, "{}", entry.run_id);
            assert_eq!(summary.workflow, shown.workflow);
            assert_eq!(summary.workflow_version, shown.workflow_version);
            assert_eq!(summary.period, shown.period);
            let open_gate = shown
                .gates
                .iter()
                .find(|g| g.answered.is_none())
                .map(|g| g.gate_id.clone());
            assert_eq!(summary.open_gate_id, open_gate);
            assert_eq!(entry.is_open(), !expected.is_terminal());
            assert!(entry.error.is_none());
        }
        let awaiting = &entries[1];
        assert_eq!(
            awaiting.summary.as_ref().unwrap().open_gate_id.as_deref(),
            Some(GATE_APPROVE_CLOSE)
        );
        let open: Vec<RunStatus> = entries
            .iter()
            .filter(|e| e.is_open())
            .map(|e| e.summary.as_ref().unwrap().status)
            .collect();
        assert_eq!(
            open,
            [
                RunStatus::Running,
                RunStatus::AwaitingGate,
                RunStatus::NeedsAttention,
                RunStatus::Waiting
            ]
        );
    }

    #[test]
    fn a_mistyped_run_id_does_not_create_a_run_directory() {
        let home = tempfile::tempdir().unwrap();
        let engine = ProcessEngine::open(home.path());
        let id = "run-mistyped";
        for result in [
            engine.resume(id),
            engine.answer(id, "ApproveClose", "approve"),
            engine.migrate(id),
        ] {
            assert!(matches!(result, Err(ProcessError::RunNotFound(found)) if found == id));
        }
        assert!(!engine.run_dir(id).exists());
        assert!(engine.list_entries().unwrap().is_empty());
    }

    #[test]
    fn leasing_requires_an_existing_journal_and_creates_no_directory() {
        let home = tempfile::tempdir().unwrap();
        Ledger::init(home.path()).unwrap();
        let engine = ProcessEngine::open(home.path());
        let id = "fv-mistyped";
        assert!(matches!(
            engine.acquire_lease(id),
            Err(ProcessError::RunNotFound(found)) if found == id
        ));
        assert!(!engine.run_dir(id).exists());

        let dir = engine.run_dir("rp-0000-synthetic");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("payroll_intent.json"), b"{}").unwrap();
        assert!(matches!(
            engine.acquire_lease("rp-0000-synthetic"),
            Err(ProcessError::JournalCorrupt(_))
        ));
        assert!(!dir.join("lease").exists());
    }

    #[test]
    fn a_run_directory_without_journal_names_itself_and_dotfiles_are_ignored() {
        let home = tempfile::tempdir().unwrap();
        let engine = ProcessEngine::open(home.path());

        for (run_id, entries) in [
            ("rp-0000-lone-dotfile", vec![".DS_Store"]),
            ("rp-0000-lease-and-dotfile", vec!["lease", ".DS_Store"]),
        ] {
            let dir = engine.run_dir(run_id);
            fs::create_dir_all(&dir).unwrap();
            for entry in entries {
                fs::write(dir.join(entry), b"\n").unwrap();
            }
            assert!(engine.list().unwrap().is_empty(), "{run_id}");
            assert!(matches!(
                engine.show(run_id),
                Err(ProcessError::RunNotFound(_))
            ));
        }

        let dir = engine.run_dir("rp-0000-synthetic");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("payroll_intent.json"), b"{}").unwrap();
        assert_eq!(engine.list().unwrap(), ["rp-0000-synthetic"]);
        let error = engine.show("rp-0000-synthetic").unwrap_err();
        assert_eq!(error.error_code(), "JOURNAL_CORRUPT");
        let message = error.to_string();
        assert!(
            message.contains("process/runs/rp-0000-synthetic"),
            "{message}"
        );
        assert!(message.contains("evidence"), "{message}");
        assert!(
            message.contains("If a filing may have been sent"),
            "{message}"
        );
        assert!(message.contains("resolve its outcome first"), "{message}");
        assert!(
            message.contains("move the directory out of process/runs"),
            "{message}"
        );
    }

    #[test]
    fn an_unreadable_run_is_listed_with_the_error_run_show_gives_and_counts_as_open() {
        let home = tempfile::tempdir().unwrap();
        Ledger::init(home.path()).unwrap();
        let engine = ProcessEngine::open(home.path());
        write_run(&engine, "run-good", journal_for(RunStatus::Completed));
        // A journal event that does not parse, and a directory that is not a Run.
        let broken = engine.run_dir("run-broken").join("events");
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join("00000001.json"), b"{ not json").unwrap();
        fs::create_dir_all(engine.run_dir("run-empty")).unwrap();

        let entries = engine.list_entries().unwrap();
        let ids: Vec<&str> = entries.iter().map(|e| e.run_id.as_str()).collect();
        assert_eq!(ids, ["run-broken", "run-good"]);
        let entry = &entries[0];
        let shown = engine.show(&entry.run_id).unwrap_err();
        let error = entry.error.as_ref().expect("an unreadable Run");
        assert_eq!(error.error_code, "JOURNAL_CORRUPT");
        assert_eq!(error.error_code, shown.error_code());
        assert_eq!(error.message, shown.to_string());
        assert!(entry.summary.is_none());
        assert!(entry.is_open());
        assert!(!entries[1].is_open());

        let json = serde_json::to_value(&entries).unwrap();
        assert_eq!(json[1]["status"], "completed");
        assert_eq!(json[1]["open_gate_id"], serde_json::Value::Null);
        assert!(json[1].get("error").is_none());
        assert!(json[0].get("status").is_none());
        assert_eq!(json[0]["error"]["error_code"], "JOURNAL_CORRUPT");
    }
}
