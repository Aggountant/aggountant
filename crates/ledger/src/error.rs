//! Ledger errors with stable machine-readable codes (`candidate.md §4`,
//! "Aggregaatti + repository (Ledger)").

use thiserror::Error;

#[derive(Debug, Error)]
pub enum LedgerError {
    #[error("ACCOUNT_NOT_FOUND: {0}")]
    AccountNotFound(String),
    #[error("VOUCHER_NUMBER_TAKEN: {0}")]
    VoucherNumberTaken(String),
    /// A primitive referenced a voucher number that is not a live sealed voucher
    /// (e.g. `attribute_adjustment` on an unknown number). The dual of
    /// `VOUCHER_NUMBER_TAKEN`, which means the number is *already* sealed.
    #[error("VOUCHER_NOT_FOUND: {0}")]
    VoucherNotFound(String),
    /// A sealed-voucher read encountered non-canonical bytes or disagreement between
    /// the hash-bound body and duplicated store columns. This is source corruption,
    /// never caller input.
    #[error("VOUCHER_READ_CORRUPT: {0}")]
    VoucherReadCorrupt(String),
    /// A public voucher-read query violated its bounded filter contract.
    #[error("INVALID_VOUCHER_READ: {0}")]
    InvalidVoucherRead(String),
    #[error("HASH_CHAIN_BROKEN: {0}")]
    HashChainBroken(String),
    #[error("CAS_CONFLICT: {0}")]
    CasConflict(String),
    /// A write was refused because the target period is `Closing` and the caller
    /// presented no matching `ClosingAuthority` (ADR-6 §2, F5).
    #[error("PERIOD_CLOSING: {0}")]
    PeriodClosing(String),
    /// A write was refused because the target period is `Sealed` (ADR-6 §2, F5).
    #[error("PERIOD_SEALED: {0}")]
    PeriodSealed(String),
    /// A Closing-period write (or a period transition) was attempted with a
    /// `--run-id` or a `ClosingAuthority` that does not own the period — the
    /// capability check failed (`candidate.md §4`, ADR-6 fencing).
    #[error("VOUCHER_NOT_IN_RUN: {0}")]
    VoucherNotInRun(String),
    /// A period CAS transition (`TransitionPeriod`/`SealPeriod`/reopen) lost its
    /// race or failed its guard (wrong from-state, or reopen after filing) — the
    /// CAS matched 0 rows, so the transition is refused with no partial state
    /// (ADR-6 §2/§5).
    #[error("PERIOD_TRANSITION_CONFLICT: {0}")]
    PeriodTransitionConflict(String),
    /// A VAT return was requested for a period that is not `Sealed` (the RF3/B2
    /// precondition). Filing requires a sealed period.
    #[error("PERIOD_NOT_SEALED: {0}")]
    PeriodNotSealed(String),
    /// A voucher names a VAT period it corrects, but that period's return is not
    /// filed: before the filing a correction is posted into the period itself (or
    /// the closed period is reopened), so there is no filed return to correct.
    #[error("VAT_PERIOD_NOT_FILED: {0}")]
    VatPeriodNotFiled(String),
    #[error("ARTIFACT_NOT_FOUND: {0}")]
    ArtifactNotFound(String),
    /// A `natural_key` was reused with a different draft (`request_hash`
    /// mismatch) — a caller bug we refuse loudly rather than silently replay.
    #[error("IDEMPOTENCY_KEY_REUSE: {0}")]
    IdempotencyKeyReuse(String),
    /// The rejection could not be durably recorded, so we refuse to return a
    /// silent `Refused` (ADR-1 §Rejection log, guardrail 1).
    #[error("AUDIT_UNAVAILABLE: {0}")]
    AuditUnavailable(String),
    /// `aggountant init` was run against a home that already holds reference
    /// masterdata — refuse rather than clobber a diffable, review-gated tree.
    #[error("ALREADY_INITIALIZED: {0}")]
    AlreadyInitialized(String),
    /// A read touched a company home that has not been initialized yet
    /// (`aggountant init`).
    #[error("MASTERDATA_NOT_INITIALIZED: {0}")]
    MasterDataNotInitialized(String),
    /// The git-native reference masterdata failed its integrity cross-check
    /// (chart content and its content-hashed `chart_version` disagree).
    #[error("MASTERDATA_CORRUPT: {0}")]
    MasterDataCorrupt(String),
    /// A stateless approval was bound to one chart version, but another became active
    /// before the Ledger write boundary.
    #[error("CHART_VERSION_CHANGED: {0}")]
    ChartVersionChanged(String),
    /// An employee lookup (get/accumulate) found no record in the PII store (F7).
    /// A fiscal-year definition would change the year of something already
    /// recorded (issue `non-calendar-fiscal-year`).
    #[error("FISCAL_YEAR_CONFLICT: {0}")]
    FiscalYearConflict(String),
    /// A journal export range is not inside one fiscal year. The export is the
    /// statement view of one fiscal year, so a range across a year boundary has
    /// no single opening balance.
    #[error("EXPORT_RANGE_SPANS_FISCAL_YEARS: {0}")]
    ExportRangeSpansFiscalYears(String),
    #[error("EMPLOYEE_NOT_FOUND: {0}")]
    EmployeeNotFound(String),
    /// The claimant register refused a write or a snapshot (ADR-11 sections 1
    /// and 3); the Domain's own code (`REGULAR_WORKPLACE_UNKNOWN`, …) is kept.
    #[error("{0}")]
    Claimant(#[from] aggountant_domain::workplace::ClaimantRefusal),
    /// A statement/erittelyt projection folded for a close-package hash failed in the
    /// Domain layer (an unmapped account, a non-EUR posting, a kind/nature mismatch).
    /// Wraps the [`aggountant_domain::DomainError`] so its own stable code (`STATEMENTS`,
    /// `DEPRECIATION`, …) is preserved rather than flattened to a string.
    #[error("{0}")]
    Statements(#[from] aggountant_domain::DomainError),
    /// A value that must be a 64-char lowercase-hex sha256 digest — a bound
    /// `statements_hash`, or a close-package component hash — was malformed. A structural
    /// input-format failure, distinct from a store error or a projection failure.
    #[error("INVALID_HASH: {0}")]
    InvalidHash(String),
    /// The editable-voucher journal store is not enabled for this home.
    #[error("JOURNAL_NOT_ENABLED: {0}")]
    JournalNotEnabled(String),
    /// A trial-only command was run on a home that was not created as a trial.
    #[error("TRIAL_HOME_REQUIRED: {0}")]
    TrialHomeRequired(String),
    /// A home's trial marker is missing, malformed or disagrees with its store.
    #[error("TRIAL_HOME_INVALID: {0}")]
    TrialHomeInvalid(String),
    /// A command is deliberately not available on a trial home.
    #[error("TRIAL_UNSUPPORTED: {0}")]
    TrialUnsupported(String),
    /// A journal change request was malformed (missing request id, actor or reason).
    #[error("INVALID_CHANGE_REQUEST: {0}")]
    InvalidChangeRequest(String),
    /// A journal write named a base version that is no longer the voucher's current
    /// version (or a state change that its current state forbids).
    #[error("STALE_BASE_VERSION: {0}")]
    StaleBaseVersion(String),
    /// A journal change was refused because the voucher's current state does not
    /// allow that operation (for example restoring a voucher not voided standalone).
    #[error("VOUCHER_STATE_CONFLICT: {0}")]
    VoucherStateConflict(String),
    /// A journal change was approved from an older journal state, or its input
    /// changed after the dry run.
    #[error("CHANGE_PREPARATION_CHANGED: {0}")]
    ChangePreparationChanged(String),
    /// A structured correction named a target that is not currently live at the
    /// exact snapshot the correction bound.
    #[error("STALE_CORRECTION_TARGET: {0}")]
    StaleCorrectionTarget(String),
    /// A change to a voucher was refused because a live correction names it.
    #[error("CORRECTION_TARGET_PROTECTED: {0}")]
    CorrectionTargetProtected(String),
    /// A change to a voucher was refused because a process effect, obligation,
    /// attribution or other recorded dependency still relies on it.
    #[error("DEPENDENCY_PROTECTED: {0}")]
    DependencyProtected(String),
    /// A dry run needs an explicit statement of what happens to an open
    /// obligation or matched receipt before the change can apply.
    #[error("DEPENDENCY_STATEMENT_REQUIRED: {0}")]
    DependencyStatementRequired(String),
    /// A period close refused because its approval image was stale, its ordered
    /// membership or previous maximum differed, or numbering would overflow.
    #[error("NUMBER_ASSIGNMENT_CONFLICT: {0}")]
    NumberAssignmentConflict(String),
    /// A bank event link operation conflicts with the current link state (for
    /// example an entangled owner, an active event not dismissed, or a binding
    /// that cannot be reversed).
    #[error("BANK_LINK_CONFLICT: {0}")]
    BankLinkConflict(String),
    /// A bank matching decision named a voucher snapshot that is no longer the
    /// voucher's current version/content hash, or a leg that no longer matches.
    #[error("STALE_BANK_DECISION: {0}")]
    StaleBankDecision(String),
    /// Dismissal and reinstatement are human-only actions.
    #[error("BANK_HUMAN_ACTION_REQUIRED: {0}")]
    BankHumanActionRequired(String),
    /// A store is older than this binary and must be migrated explicitly by
    /// `aggountant home migrate` (which backs up and verifies the home first).
    #[error("STORE_MIGRATION_REQUIRED: {0}")]
    StoreMigrationRequired(String),
    /// Making the pre-migration backup of the company home failed; the home is
    /// unchanged.
    #[error("BACKUP_FAILED: {0}")]
    BackupFailed(String),
    /// The pre-migration backup did not open, match the source or verify its
    /// chain; the home is unchanged.
    #[error("BACKUP_UNVERIFIED: {0}")]
    BackupUnverified(String),
    /// An explicit store migration failed and rolled back; the old store remains
    /// usable and the verified backup is kept.
    #[error("STORE_MIGRATION_FAILED: {0}")]
    StoreMigrationFailed(String),
    #[error("WIRE: {0}")]
    Wire(#[from] aggountant_wire::WireError),
    #[error("MODEL: {0}")]
    Model(#[from] aggountant_model::ModelError),
    #[error("STORE: {0}")]
    Store(String),
}

impl LedgerError {
    pub fn error_code(&self) -> &'static str {
        match self {
            LedgerError::AccountNotFound(_) => "ACCOUNT_NOT_FOUND",
            LedgerError::VoucherNumberTaken(_) => "VOUCHER_NUMBER_TAKEN",
            LedgerError::VoucherNotFound(_) => "VOUCHER_NOT_FOUND",
            LedgerError::VoucherReadCorrupt(_) => "VOUCHER_READ_CORRUPT",
            LedgerError::InvalidVoucherRead(_) => "INVALID_VOUCHER_READ",
            LedgerError::HashChainBroken(_) => "HASH_CHAIN_BROKEN",
            LedgerError::CasConflict(_) => "CAS_CONFLICT",
            LedgerError::PeriodClosing(_) => "PERIOD_CLOSING",
            LedgerError::PeriodSealed(_) => "PERIOD_SEALED",
            LedgerError::VoucherNotInRun(_) => "VOUCHER_NOT_IN_RUN",
            LedgerError::PeriodTransitionConflict(_) => "PERIOD_TRANSITION_CONFLICT",
            LedgerError::PeriodNotSealed(_) => "PERIOD_NOT_SEALED",
            LedgerError::VatPeriodNotFiled(_) => "VAT_PERIOD_NOT_FILED",
            LedgerError::ArtifactNotFound(_) => "ARTIFACT_NOT_FOUND",
            LedgerError::IdempotencyKeyReuse(_) => "IDEMPOTENCY_KEY_REUSE",
            LedgerError::AuditUnavailable(_) => "AUDIT_UNAVAILABLE",
            LedgerError::AlreadyInitialized(_) => "ALREADY_INITIALIZED",
            LedgerError::MasterDataNotInitialized(_) => "MASTERDATA_NOT_INITIALIZED",
            LedgerError::MasterDataCorrupt(_) => "MASTERDATA_CORRUPT",
            LedgerError::ChartVersionChanged(_) => "CHART_VERSION_CHANGED",
            LedgerError::FiscalYearConflict(_) => "FISCAL_YEAR_CONFLICT",
            LedgerError::ExportRangeSpansFiscalYears(_) => "EXPORT_RANGE_SPANS_FISCAL_YEARS",
            LedgerError::EmployeeNotFound(_) => "EMPLOYEE_NOT_FOUND",
            LedgerError::Claimant(e) => e.error_code(),
            LedgerError::Statements(e) => e.error_code(),
            LedgerError::JournalNotEnabled(_) => "JOURNAL_NOT_ENABLED",
            LedgerError::TrialHomeRequired(_) => "TRIAL_HOME_REQUIRED",
            LedgerError::TrialHomeInvalid(_) => "TRIAL_HOME_INVALID",
            LedgerError::TrialUnsupported(_) => "TRIAL_UNSUPPORTED",
            LedgerError::InvalidChangeRequest(_) => "INVALID_CHANGE_REQUEST",
            LedgerError::StaleBaseVersion(_) => "STALE_BASE_VERSION",
            LedgerError::VoucherStateConflict(_) => "VOUCHER_STATE_CONFLICT",
            LedgerError::ChangePreparationChanged(_) => "CHANGE_PREPARATION_CHANGED",
            LedgerError::StaleCorrectionTarget(_) => "STALE_CORRECTION_TARGET",
            LedgerError::CorrectionTargetProtected(_) => "CORRECTION_TARGET_PROTECTED",
            LedgerError::DependencyProtected(_) => "DEPENDENCY_PROTECTED",
            LedgerError::DependencyStatementRequired(_) => "DEPENDENCY_STATEMENT_REQUIRED",
            LedgerError::NumberAssignmentConflict(_) => "NUMBER_ASSIGNMENT_CONFLICT",
            LedgerError::BankLinkConflict(_) => "BANK_LINK_CONFLICT",
            LedgerError::StaleBankDecision(_) => "STALE_BANK_DECISION",
            LedgerError::BankHumanActionRequired(_) => "BANK_HUMAN_ACTION_REQUIRED",
            LedgerError::StoreMigrationRequired(_) => "STORE_MIGRATION_REQUIRED",
            LedgerError::BackupFailed(_) => "BACKUP_FAILED",
            LedgerError::BackupUnverified(_) => "BACKUP_UNVERIFIED",
            LedgerError::StoreMigrationFailed(_) => "STORE_MIGRATION_FAILED",
            LedgerError::InvalidHash(_) => "INVALID_HASH",
            LedgerError::Wire(_) => "NON_CANONICAL_WIRE",
            LedgerError::Model(e) => e.error_code(),
            LedgerError::Store(_) => "STORE_ERROR",
        }
    }
}

impl From<rusqlite::Error> for LedgerError {
    fn from(e: rusqlite::Error) -> Self {
        LedgerError::Store(e.to_string())
    }
}
