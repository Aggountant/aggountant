//! Process-engine errors with stable machine-readable codes (`candidate.md §4`
//! "Prosessi (Process)"). Ledger errors pass through transparently so a caller
//! branching on `error_code` sees the underlying fiscal code (e.g.
//! `PERIOD_TRANSITION_CONFLICT`, `VOUCHER_NOT_IN_RUN`).

use thiserror::Error;

use aggountant_ledger::LedgerError;

#[derive(Debug, Error)]
pub enum ProcessError {
    /// The run directory does not exist (`run show`/`resume` on an unknown id).
    #[error("RUN_NOT_FOUND: {0}")]
    RunNotFound(String),
    /// Resume/answer refused because the run was started under a different
    /// workflow version (`candidate.md §9`). The user may `run migrate --confirm`.
    #[error("WORKFLOW_VERSION_MISMATCH: {0}")]
    WorkflowVersionMismatch(String),
    /// Another driver holds the run's lease (`candidate.md §4`, `RUN_LEASED`).
    #[error("RUN_LEASED: {0}")]
    RunLeased(String),
    /// The referenced gate is not open (never opened, or already answered).
    #[error("GATE_NOT_OPEN: {0}")]
    GateNotOpen(String),
    /// The gate answer was not one of the accepted values for its kind.
    #[error("INVALID_ANSWER: {0}")]
    InvalidAnswer(String),
    /// A legacy payroll run cannot start or recompute without confirmed rates.
    #[error("{0}")]
    PayrollRates(aggountant_domain::DomainError),
    /// The run's journal is internally inconsistent (a corrupt/forged event
    /// chain, or a fold that cannot be reconciled).
    #[error("JOURNAL_CORRUPT: {0}")]
    JournalCorrupt(String),
    /// The VAT figures supplied to `file-vat` disagree with the aggregates
    /// derived from the period's sealed vouchers (issue
    /// `vat-figures-from-sealed-ledger`). The filing is refused: the approval must
    /// bind to figures the ledger itself can reproduce, not unverified input.
    #[error("VAT_FIGURES_MISMATCH: {0}")]
    VatFiguresMismatch(String),
    /// A VAT status read failed (network, credential, readiness or response failure).
    /// This does not tell us whether the authority already has a return.
    #[error("VAT_STATUS_UNKNOWN: {0}")]
    VatStatusUnknown(String),
    /// The pre-dispatch status read refused the approved proposal; it was not sent.
    #[error("VAT_FILING_NOT_FILEABLE: {0}")]
    VatFilingNotFileable(String),
    /// A VAT return for the period may already have been accepted (an earlier
    /// filing's outcome is unknown, or its dispatch was interrupted), so nothing may
    /// send it again until the Tax Administration has answered.
    #[error("VAT_FILING_UNRESOLVED: {0}")]
    VatFilingUnresolved(String),
    /// A prior send may already have reached the recipient.
    #[error("OUTBOX_DISPATCH_BLOCKED: {0}")]
    OutboxDispatchBlocked(String),
    /// A VAT payment approval or retry on a route that has no bank payment
    /// adapter (the direct Vero.fi route). Refused before anything is recorded;
    /// the user pays the tax, and `file-vat user-pays` records that.
    #[error("VAT_PAYMENT_ROUTE_UNAVAILABLE: {0}")]
    VatPaymentRouteUnavailable(String),
    /// The period's VAT accounts carry untagged postings the return would leave out
    /// (issue `vat-untagged-posting-omitted`). The filing is refused before anything
    /// is sent unless the operator acknowledges exactly those vouchers with a reason.
    #[error("VAT_ACCOUNTS_UNRECONCILED: {0}")]
    VatAccountsUnreconciled(String),
    /// A reconciliation acknowledgement that does not name exactly the vouchers with
    /// untagged VAT-account postings, gives no reason, or has nothing to acknowledge.
    #[error("VAT_RECONCILIATION_ACK_MISMATCH: {0}")]
    VatReconciliationAckMismatch(String),
    /// `capture-receipt`'s approved draft would record a deductible input-VAT
    /// amount different from the deterministic eligibility assessment. The payload
    /// is never rewritten after approval; the caller must start a new Run with a
    /// corrected draft.
    #[error("CAPTURE_VAT_MISMATCH: {0}")]
    CaptureVatMismatch(String),
    /// An ordinary capture omitted or blanked a source fact required to make a
    /// treatment proposal reviewable.
    #[error("CAPTURE_FACT_REQUIRED: {0}")]
    CaptureFactRequired(String),
    /// The proposal explicitly says facts are unresolved; never coerce that to NoVat.
    #[error("CAPTURE_CLARIFICATION_REQUIRED: {0}")]
    CaptureClarificationRequired(String),
    /// The proposal names a treatment outside the ordinary capture slice.
    #[error("CAPTURE_UNSUPPORTED_TREATMENT: {0}")]
    CaptureUnsupportedTreatment(String),
    /// The proposal names a VAT rate class the dated rate table does not know.
    #[error("CAPTURE_VAT_CLASS_UNKNOWN: {0}")]
    CaptureVatClassUnknown(String),
    /// The approved stateless preparation binding no longer matches the projection.
    #[error("CAPTURE_PREPARATION_CHANGED: {0}")]
    CapturePreparationChanged(String),
    /// Recording a receipt with neither an attachment nor an explicit statement
    /// that it has none: a sealed voucher cannot gain its evidence later.
    #[error("CAPTURE_ATTACHMENT_REQUIRED: {0}")]
    CaptureAttachmentRequired(String),
    /// The input gives an attachment and also states that there is none.
    #[error("CAPTURE_ATTACHMENT_CONFLICT: {0}")]
    CaptureAttachmentConflict(String),
    /// A multi-line receipt's lines do not pair up: `source.lines` and
    /// `proposal.lines` must both be given with the same number (at least two) of
    /// entries, and then without the single-amount `proposal.net_account` and
    /// `proposal.vat`.
    #[error("CAPTURE_LINES_MISMATCH: {0}")]
    CaptureLinesMismatch(String),
    /// A receipt's stated total (`source.amount` or `source.vat`) is not what its
    /// lines add up to. The message shows both and the difference.
    #[error("CAPTURE_SOURCE_TOTAL_MISMATCH: {0}")]
    CaptureSourceTotalMismatch(String),
    /// A fiscal effect failed; the Ledger's own code is preserved.
    #[error("{0}")]
    Ledger(#[from] LedgerError),
    /// A chart-edition activation or rollback was refused (or its publication
    /// outcome is uncertain): stable code, offending id, reason and next action.
    #[error("{0}")]
    ChartChange(#[from] aggountant_ledger::ChartChangeError),
    /// A company-knowledge write or query is malformed or inconsistent.
    #[error("INVALID_KNOWLEDGE: {0}")]
    InvalidKnowledge(String),
    /// The requested company-local fact or revision does not exist.
    #[error("KNOWLEDGE_NOT_FOUND: {0}")]
    KnowledgeNotFound(String),
    /// Persisted company-knowledge history is malformed or inconsistent.
    #[error("KNOWLEDGE_HISTORY_CORRUPT: {0}")]
    KnowledgeHistoryCorrupt(String),
    /// A local I/O or serialization failure in the git-native process store.
    #[error("PROCESS_STORE: {0}")]
    Store(String),
    /// A `close-period` was refused because the period has an open obligation (F13,
    /// `candidate.md §4` process invariant `OPEN_OBLIGATION`). The driver must resolve
    /// the obligation first (e.g. supply the missing ajopäiväkirja).
    #[error("OPEN_OBLIGATION: {0}")]
    OpenObligation(String),
    /// `ApproveClose` was answered `approve`, but what its gate showed has changed
    /// since it opened (an earlier period's entries, an obligation, the chart). The
    /// close is rejected and started again so the user approves current content.
    #[error("CLOSE_CONTENT_CHANGED: {0}")]
    CloseContentChanged(String),
    /// A `close-year` step was refused because a precondition is unmet: a subperiod is
    /// not `Sealed`, must-seal intake/obligations are unresolved, or a D7 correction is
    /// unsealed. The message lists the blockers with stable ids (S6, ADR-5).
    #[error("CLOSE_YEAR_BLOCKED: {0}")]
    CloseYearBlocked(String),
    /// A period was closed before its last day had passed.
    #[error("PERIOD_NOT_ENDED: {0}")]
    PeriodNotEnded(String),
    /// The year-end document draft cannot be rendered from this statement
    /// layout or presentation without improvising.
    #[error("DOCUMENT_UNSUPPORTED: {0}")]
    DocumentUnsupported(String),
    #[error("DOCUMENT_STALE: {0}")]
    DocumentStale(String),
    #[error("DOCUMENT_ANSWER: {0}")]
    DocumentAnswer(String),
    /// Another close-year Run for the same fiscal year is still open.
    #[error("CLOSE_YEAR_ALREADY_OPEN: {0}")]
    CloseYearAlreadyOpen(String),
    /// A new close-year Run would change the figures of an adjustment already
    /// sealed under the same natural key.
    #[error("CLOSE_YEAR_ADJUSTMENT_CHANGED: {0}")]
    CloseYearAdjustmentChanged(String),
    /// An Incomes Register filing (the employer's separate report, or a correction
    /// of a travel report) was refused before anything was sent, or its status
    /// could not be settled. `code` is the machine-readable reason.
    #[error("{code}: {message}")]
    IncomesRegister { code: &'static str, message: String },
    /// The company's Tax Administration payment details (payee account and
    /// references) are invalid, missing or disagree with the input.
    #[error("{code}: {message}")]
    TaxPayments { code: &'static str, message: String },
}

impl From<aggountant_broker::BrokerError> for ProcessError {
    fn from(error: aggountant_broker::BrokerError) -> Self {
        match error {
            aggountant_broker::BrokerError::DispatchBlocked(detail) => {
                Self::OutboxDispatchBlocked(detail)
            }
            other => Self::Store(other.to_string()),
        }
    }
}

impl ProcessError {
    pub fn error_code(&self) -> &'static str {
        match self {
            ProcessError::RunNotFound(_) => "RUN_NOT_FOUND",
            ProcessError::WorkflowVersionMismatch(_) => "WORKFLOW_VERSION_MISMATCH",
            ProcessError::RunLeased(_) => "RUN_LEASED",
            ProcessError::GateNotOpen(_) => "GATE_NOT_OPEN",
            ProcessError::InvalidAnswer(_) => "INVALID_ANSWER",
            ProcessError::PayrollRates(e) => e.error_code(),
            ProcessError::JournalCorrupt(_) => "JOURNAL_CORRUPT",
            ProcessError::VatFiguresMismatch(_) => "VAT_FIGURES_MISMATCH",
            ProcessError::VatStatusUnknown(_) => "VAT_STATUS_UNKNOWN",
            ProcessError::VatFilingNotFileable(_) => "VAT_FILING_NOT_FILEABLE",
            ProcessError::VatFilingUnresolved(_) => "VAT_FILING_UNRESOLVED",
            ProcessError::OutboxDispatchBlocked(_) => "OUTBOX_DISPATCH_BLOCKED",
            ProcessError::VatPaymentRouteUnavailable(_) => "VAT_PAYMENT_ROUTE_UNAVAILABLE",
            ProcessError::VatAccountsUnreconciled(_) => "VAT_ACCOUNTS_UNRECONCILED",
            ProcessError::VatReconciliationAckMismatch(_) => "VAT_RECONCILIATION_ACK_MISMATCH",
            ProcessError::CaptureVatMismatch(_) => "CAPTURE_VAT_MISMATCH",
            ProcessError::CaptureFactRequired(_) => "CAPTURE_FACT_REQUIRED",
            ProcessError::CaptureClarificationRequired(_) => "CAPTURE_CLARIFICATION_REQUIRED",
            ProcessError::CaptureUnsupportedTreatment(_) => "CAPTURE_UNSUPPORTED_TREATMENT",
            ProcessError::CaptureVatClassUnknown(_) => "CAPTURE_VAT_CLASS_UNKNOWN",
            ProcessError::CapturePreparationChanged(_) => "CAPTURE_PREPARATION_CHANGED",
            ProcessError::CaptureAttachmentRequired(_) => "CAPTURE_ATTACHMENT_REQUIRED",
            ProcessError::CaptureAttachmentConflict(_) => "CAPTURE_ATTACHMENT_CONFLICT",
            ProcessError::CaptureLinesMismatch(_) => "CAPTURE_LINES_MISMATCH",
            ProcessError::CaptureSourceTotalMismatch(_) => "CAPTURE_SOURCE_TOTAL_MISMATCH",
            ProcessError::InvalidKnowledge(_) => "INVALID_KNOWLEDGE",
            ProcessError::KnowledgeNotFound(_) => "KNOWLEDGE_NOT_FOUND",
            ProcessError::KnowledgeHistoryCorrupt(_) => "KNOWLEDGE_HISTORY_CORRUPT",
            ProcessError::Ledger(e) => e.error_code(),
            ProcessError::ChartChange(e) => e.code,
            ProcessError::Store(_) => "PROCESS_STORE",
            ProcessError::OpenObligation(_) => "OPEN_OBLIGATION",
            ProcessError::CloseContentChanged(_) => "CLOSE_CONTENT_CHANGED",
            ProcessError::CloseYearBlocked(_) => "CLOSE_YEAR_BLOCKED",
            ProcessError::PeriodNotEnded(_) => "PERIOD_NOT_ENDED",
            ProcessError::DocumentUnsupported(_) => "DOCUMENT_UNSUPPORTED",
            ProcessError::DocumentStale(_) => "DOCUMENT_STALE",
            ProcessError::DocumentAnswer(_) => "DOCUMENT_ANSWER",
            ProcessError::CloseYearAlreadyOpen(_) => "CLOSE_YEAR_ALREADY_OPEN",
            ProcessError::CloseYearAdjustmentChanged(_) => "CLOSE_YEAR_ADJUSTMENT_CHANGED",
            ProcessError::IncomesRegister { code, .. } => code,
            ProcessError::TaxPayments { code, .. } => code,
        }
    }

    /// Error family for the CLI's `error_kind` field: a `system` error is an
    /// infrastructure failure (exit 2); everything else is a `user`/logic error.
    pub fn kind(&self) -> &'static str {
        match self {
            ProcessError::Store(_)
            | ProcessError::VatStatusUnknown(_)
            | ProcessError::IncomesRegister {
                code: "EMPLOYER_REPORT_STATUS_UNKNOWN" | "WAGE_CORRECTION_STATUS_UNKNOWN",
                ..
            }
            | ProcessError::KnowledgeHistoryCorrupt(_)
            | ProcessError::ChartChange(aggountant_ledger::ChartChangeError {
                code: "CHART_PUBLISH_UNCERTAIN",
                ..
            })
            | ProcessError::Ledger(
                LedgerError::AuditUnavailable(_)
                | LedgerError::Store(_)
                | LedgerError::ChartChange(aggountant_ledger::ChartChangeError {
                    code: "CHART_PUBLISH_UNCERTAIN",
                    ..
                }),
            ) => "system",
            _ => "user",
        }
    }
}
