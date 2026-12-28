//! # aggountant-ledger (F5)
//!
//! The **single** ledger write-port (`candidate.md §2/§4`). Both the CLI
//! primitive (`voucher seal`) and — in later slices — the workflow effect
//! (`Effect::RecordVoucher`) call this one service. There is no second write
//! path to the store: the storage ports (`store` module) are `pub(crate)` and
//! never leak outside this crate (F16).
//!
//! S1 responsibilities: masterdata reads (chart, F7), artifact blob writes (F8),
//! a validating dry-run, and the atomic seal (gapless CAS numbering + hash-chain
//! advance + idempotency + provenance + rejection log, on SQLite per ADR-1).
//! Out of scope: periods/period-state, Runs, gates, VAT calculation.

#![forbid(unsafe_code)]

mod bank_event;
mod claimant;
mod employee;
mod error;
mod journal_export;
mod period;
mod reports;
mod snapshot;
mod store;
mod voucher_read;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

use rust_decimal::Decimal;
use serde::Serialize;
use sha2::{Digest, Sha256};

use aggountant_domain::{
    compute_statements, kpa_policy, kpa_policy_version, tase_erittelyt, AssetRegister, PolicySet,
    StatementProvenance,
};
use aggountant_model::{
    Account, AccountId, AccountKind, Currency, Date, FiscalCalendar, FiscalYear, Hash, Instant,
    Money, OpeningBalance, OpeningBalanceSource, PeriodId, Posting, Side, VoucherBody,
    VoucherDraft,
};

pub use bank_event::{
    BankBatch, BankBatchReport, BankEntryFacts, BankEventBooking, BankEventConflict,
    BankEventConflictCode, BankEventEntry, BankEventOutcome, BankEventResult,
    BankSourceObservation, CandidateEvidence, LegacyBankIdentity, LegacyBankVoucher,
    UnbookedBankEvent, DATE_TOLERANCE_DAYS,
};
pub use claimant::ClaimantHistory;
pub use employee::EmployeeState;
pub use error::LedgerError;
pub use journal_export::{
    render_hledger, JournalAccount, JournalExport, JournalFormat, JournalOpening, JournalPosting,
    JournalRange, JournalTransaction,
};
pub use period::{
    AdjustmentAttributionView, ClosingAuthority, FilingAuthority, FiscalYearDefinitionView,
    FiscalYearState, FiscalYearView, ManualVatFilingEvidence, PeriodState, PeriodView,
    ReplacementAuthority, VatFilingEvidence, VatFilingReceipt, VatFilingRecord,
};
pub use reports::{
    render_monthly_report_html, BalanceSection, IncomeSection, MonthlyReportOptions,
    MonthlyReportSections, MonthlyStatementsReport, ReportAccount, ReportCompleteness,
    ReportProvenance, ReportRow, ReportSourceRef, ReportStatus, ReportVoucherSource,
    MONTHLY_REPORT_SCHEMA_VERSION,
};
pub use snapshot::BookSnapshot;
#[doc(hidden)]
pub use snapshot::{read_operation_counts, reset_read_operation_counts, ReadOperationCounts};
pub use store::git_masterdata::{MasterdataUpgrade, UpgradeItem, UpgradeResource, UpgradeState};
pub use store::journal_verifier::JournalVerifyReport;
pub use store::migrations::{StoreMigrationApplied, StoreMigrationPlan, StoreMigrationStep};
pub use store::read_only::{inspect_store_read_only, StoreInspection, StoreInspectionError};
pub use store::voucher_journal::voucher_journal_bank::{
    BankExceptionRequest, JournalBankChangeResult, JournalBankEventView, JournalBankObservationView,
};
pub use store::voucher_journal::{
    AttachEvidenceRequest, CreateVoucherRequest, EditVoucherRequest, EditableVouchersGate,
    JournalChangeResult, JournalChangesetChange, JournalChangesetOpView, JournalChangesetSummary,
    JournalChangesetView, JournalCorrectionTarget, JournalDocumentView, JournalEntryState,
    JournalEvidenceView, JournalHistoryEvent, JournalReversalInfo, JournalSlotView, JournalState,
    JournalVoucherDetail, JournalVoucherEvent, JournalVoucherHistoryView, JournalVoucherView,
    MergeVoucherRequest, RebookVoucherRequest, SplitVoucherRequest, UndoChangesetRequest,
    VoidVoucherRequest, VoucherChangeActor, VoucherChangeMeta, VoucherEntryBodyView,
};
pub use store::voucher_numbering::{
    JournalNumberEvent, JournalNumberSeriesEntry, JournalPeriodChangeResult, PeriodCloseApproval,
    PeriodCloseMember, PeriodClosePreview, PeriodClosePreviewMember,
};
pub use store::voucher_process::{
    CreateProcessVoucherRequest, DependencyDisposition, JournalDependencyView, JournalKeyLookup,
    MatchedReceiptDisposition, ObligationDisposition, ProcessBinding, ProcessDependencyKind,
    ProcessDependencySpec, ProcessVoucherResult,
};
pub use store::voucher_year::{JournalAttributionOutcome, JournalAttributionRequest};
pub use voucher_read::{
    VoucherListQuery, VoucherListView, VoucherProvenanceView, VoucherSummary, VoucherView,
};

use store::fs_artifact::FsArtifactStore;
use store::git_masterdata::GitMasterDataRefStore;
use store::sqlite_fiscal::SqliteFiscalStore;
use store::sqlite_fiscal::{
    attribution_hash, fiscal_year_transition_hash, period_transition_hash, rejection_hash,
};
use store::sqlite_pii::SqlitePiiStore;
use store::{
    ArtifactStore, AttributionRequest, AttributionResult, BuiltVoucher, CommitResult,
    DefinitionResult, EmployeeStore, FiscalStore, FiscalYearDefinitionRequest,
    FiscalYearTransitionRequest, MasterDataRefStore, PeriodGate, PeriodRow, RejectionRecord,
    StoredAttribution, StoredFiscalYearTransition, StoredPeriodTransition, StoredProvenance,
    StoredVoucher, TransitionRequest,
};

fn eur() -> Currency {
    Currency::new("EUR").expect("EUR is a valid currency code")
}

/// Before/after VAT return figures for one affected period in a change preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalVatFigures {
    pub sales_vat: String,
    pub purchase_vat: String,
    pub net_vat: String,
    pub return_fields: Vec<aggountant_domain::VatReturnFieldRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalVatImpact {
    pub period: String,
    pub before: JournalVatFigures,
    pub after: JournalVatFigures,
    pub changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalMonthImpact {
    pub period: String,
    pub before_result: String,
    pub after_result: String,
    pub changed: bool,
}

/// The figures a voucher change would move, computed from the current live
/// entries and the preview's fresh output entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalChangeImpact {
    pub vat: Vec<JournalVatImpact>,
    pub months: Vec<JournalMonthImpact>,
}

/// A guarded journal change request used by the trial CLI: the apply checks
/// the approved state head inside the writer lock after validating the target.
pub enum JournalChangeRequest<'a> {
    Edit {
        request: &'a EditVoucherRequest,
        dependencies: &'a DependencyDisposition,
    },
    Split {
        request: &'a SplitVoucherRequest,
        dependencies: &'a DependencyDisposition,
    },
    Merge {
        request: &'a MergeVoucherRequest,
        dependencies: &'a DependencyDisposition,
    },
    Void {
        request: &'a VoidVoucherRequest,
        dependencies: &'a DependencyDisposition,
    },
    Undo {
        request: &'a UndoChangesetRequest,
    },
    Rebook {
        request: &'a RebookVoucherRequest,
    },
    AttachEvidence {
        request: &'a AttachEvidenceRequest,
    },
}

const STATEMENT_ACCOUNT_ROLES_JSON: &str = include_str!("../data/statement-account-roles.json");

fn statement_account_roles_hash() -> Hash {
    Hash::parse_hex(&sha256_hex(STATEMENT_ACCOUNT_ROLES_JSON.as_bytes()))
        .expect("sha256_hex produces a model hash")
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StatementAccountRolesFile {
    schema_version: u32,
    charts: Vec<StatementAccountRoles>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StatementAccountRoles {
    chart_version: String,
    retained_earnings_account: AccountId,
}

/// Resolve the retained-earnings semantic role from versioned policy data. The
/// account number is never a Ledger constant, and an unknown chart fails closed.
fn retained_earnings_account(
    chart_version: &str,
    chart: &[Account],
) -> Result<AccountId, LedgerError> {
    static ROLES: OnceLock<StatementAccountRolesFile> = OnceLock::new();
    let roles = ROLES.get_or_init(|| {
        serde_json::from_str(STATEMENT_ACCOUNT_ROLES_JSON)
            .expect("bundled statement account roles parse")
    });
    if roles.schema_version != 1 {
        return Err(LedgerError::MasterDataCorrupt(format!(
            "unsupported statement account-role schema {}",
            roles.schema_version
        )));
    }
    let mut seen = std::collections::BTreeSet::new();
    for entry in &roles.charts {
        if !seen.insert(entry.chart_version.as_str()) {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "duplicate retained-earnings role snapshot for {:?}",
                entry.chart_version
            )));
        }
    }
    let role = roles
        .charts
        .iter()
        .find(|entry| entry.chart_version == chart_version)
        .ok_or_else(|| {
            LedgerError::MasterDataCorrupt(format!(
                "chart_version {chart_version:?} has no retained-earnings role snapshot"
            ))
        })?;
    match chart
        .iter()
        .find(|account| account.id == role.retained_earnings_account)
    {
        Some(account) if account.kind == AccountKind::Equity => {
            Ok(role.retained_earnings_account.clone())
        }
        Some(account) => Err(LedgerError::MasterDataCorrupt(format!(
            "retained-earnings role account {} must be equity, got {:?}",
            account.id, account.kind
        ))),
        None => Err(LedgerError::MasterDataCorrupt(format!(
            "retained-earnings role account {} is absent from chart_version {chart_version}",
            role.retained_earnings_account
        ))),
    }
}

/// Exact domain-separation prefix bytes for the close-package hash pre-image (issue
/// `closeyear-statement-completeness`): the label, a NUL, the format version, a NUL.
/// Specified as literal bytes (not split between a `&str` and a separate update) so any
/// re-implementation can reproduce the digest. Bumping `v1` deliberately re-keys every
/// package hash so a format change can never silently alias an old one.
const CLOSE_PACKAGE_HASH_PREFIX: &[u8] = b"aggountant-close-package\x00v1\x00";

/// The load-bearing component labels, in fixed pre-image order. These bytes enter the
/// hash, so renaming one (e.g. `tase_erittelyt` → `tase-erittelyt`) silently re-keys
/// every package hash — treat a change here as deliberately as bumping the version.
const CLOSE_PACKAGE_COMPONENTS: [&str; 3] = ["statements", "tase_erittelyt", "liitetiedot"];

/// True iff `hash` is a 64-char lowercase-hex sha256 digest — the shape every bound
/// `statements_hash` and every close-package component hash must have.
fn is_sha256_hex(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Compose the three deterministic close-package component hashes — the financial
/// statements (`tuloslaskelma` + `tase`), the `tase-erittelyt`, and the determined
/// `liitetiedot` — into the single **close-package hash** a `SealYear` should bind
/// (issue `closeyear-statement-completeness`, part 3).
///
/// `seal_year` today binds only the statements hash, so a sealed year does not attest
/// the erittelyt or the notes it was closed with. This composition is the canonical
/// pre-image that folds all three under one sha256, owned by the write-port that binds
/// it into the hash-chained year-lock event. Properties:
///
/// - **Domain-separated:** the fixed prefix means a package hash is not a pre-image of
///   any bare component hash (structural aliasing is impossible; equal *outputs* remain
///   possible only under a sha256 collision, assumed infeasible).
/// - **Unambiguous:** the component count (3) and labels are fixed and each digest is a
///   fixed 64 bytes, so the mapping from the three inputs to the pre-image is injective;
///   the `name=hash\0` framing keeps it injective if a component is ever made
///   variable-length (NUL never appears in a validated hex digest).
/// - **Order-fixed & tamper-evident:** the order is (statements, erittelyt,
///   liitetiedot); changing any component is expected to change the package hash.
///
/// Each component must be a 64-char lowercase-hex sha256 digest (e.g.
/// [`Statements::statements_hash`](aggountant_domain::Statements) and the sibling
/// component hashes); a malformed component is refused (`INVALID_HASH`) rather than
/// folded, so the package hash is meaningful.
pub fn close_package_hash(
    statements_hash: &str,
    tase_erittelyt_hash: &str,
    liitetiedot_hash: &str,
) -> Result<String, LedgerError> {
    let hashes = [statements_hash, tase_erittelyt_hash, liitetiedot_hash];
    let mut hasher = Sha256::new();
    hasher.update(CLOSE_PACKAGE_HASH_PREFIX);
    for (name, hash) in CLOSE_PACKAGE_COMPONENTS.iter().zip(hashes) {
        if !is_sha256_hex(hash) {
            return Err(LedgerError::InvalidHash(format!(
                "close_package_hash: {name} component must be 64 lowercase hex chars, got {hash:?}"
            )));
        }
        hasher.update(name.as_bytes());
        hasher.update(b"=");
        hasher.update(hash.as_bytes());
        hasher.update([0u8]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Build-time commit description used for sealing provenance. The workspace build
/// script obtains this with `git describe --always --dirty --long`; source archives without
/// git metadata degrade explicitly to `unknown-no-git`.
pub const SOFTWARE_VERSION: &str = env!("AGGOUNTANT_SOFTWARE_VERSION");

/// The fiscal store schema version (`PRAGMA user_version`) this binary migrates
/// a home to; a home written at a newer version is refused.
pub const FISCAL_STORE_SCHEMA_VERSION: i32 = store::sqlite_fiscal::SCHEMA_VERSION;
/// The gated editable-voucher journal schema version (R2; enabled only through
/// [`EditableVouchersGate::Enabled`] until R8).
pub const EDITABLE_VOUCHERS_SCHEMA_VERSION: i32 = store::voucher_journal::SCHEMA_VERSION;

/// The personal-data store schema version this binary migrates a home to; a
/// home written at a newer version is refused.
pub const PII_STORE_SCHEMA_VERSION: i32 = store::sqlite_pii::SCHEMA_VERSION;

/// Inputs a caller supplies to `seal` beyond the draft itself.
pub struct SealRequest {
    /// Source-based idempotency key (`candidate.md §3`), e.g.
    /// `<company>:<artifact_hash>`. Must not change across a safe retry.
    pub natural_key: String,
    /// Who is sealing (recorded in provenance).
    pub actor: String,
    /// Policy set stamped into provenance (F6 stub).
    pub policy_set: PolicySet,
}

/// A sealed fiscal record, as returned to the CLI (`--json`).
#[derive(Debug, Clone, Serialize)]
pub struct SealedVoucher {
    pub number: u64,
    /// Stable journal voucher ID on a gate-on home; absent on legacy v9 homes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voucher_id: Option<String>,
    /// Journal voucher version on a gate-on home.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voucher_version: Option<u64>,
    pub hash: String,
    pub prev_hash: String,
    pub chart_version: String,
    pub policy_set: String,
    /// Commit description of the binary that originally sealed this voucher.
    pub software_version: String,
    /// Fingerprint of source-event facts supplied before voucher projection.
    /// `None` identifies legacy and direct seals that did not carry a source event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_fingerprint: Option<String>,
    pub natural_key: String,
    pub actor: String,
    pub sealed_at: String,
    /// True when this was an idempotent replay of a prior seal (same `natural_key`).
    pub replayed: bool,
    /// On a journal home, the original entry's state (`live` or `void`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entry_state: Option<String>,
    /// On a journal home, the live slot numbers of the document after the call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_numbers: Option<Vec<u64>>,
}

impl SealedVoucher {
    fn from_stored(v: StoredVoucher, replayed: bool) -> Self {
        SealedVoucher {
            number: v.number,
            voucher_id: None,
            voucher_version: None,
            hash: v.hash.to_hex(),
            prev_hash: v.prev_hash.to_hex(),
            chart_version: v.chart_version,
            policy_set: v.provenance.policy_set,
            software_version: v.provenance.software_version,
            source_fingerprint: v.provenance.source_fingerprint,
            natural_key: v.provenance.natural_key,
            actor: v.provenance.actor,
            sealed_at: v.sealed_at,
            replayed,
            entry_state: None,
            current_numbers: None,
        }
    }
}

/// Result of the `validate` dry-run. Deliberately carries **no** number
/// prediction — `would_allocate` is a TOCTOU trap (`candidate.md §5`).
#[derive(Debug, Clone, Serialize)]
pub struct ValidationReport {
    pub ok: bool,
    pub chart_version: String,
    pub posting_count: usize,
    pub currency: String,
    pub attachment_present: bool,
    /// Things worth knowing that do not stop a seal (see [`ValidationWarning`]).
    pub warnings: Vec<ValidationWarning>,
}

/// A non-refusing finding of the `validate` dry-run, told apart by `code`:
///
/// - `VAT_POSTING_UNTAGGED`: a posting on a VAT-role account that neither a
///   `vat_code` nor a generated VAT leg covers and that does not look like a VAT
///   payment or clearing. `file-vat` refuses a period that still contains one, but
///   existing books and imports contain such postings, so sealing is allowed.
///   Carries `posting_index` and `account`.
/// - `NATURAL_KEY_ALREADY_SEALED`: the seal envelope's `natural_key` already
///   sealed this same content, so `seal` will replay that voucher and write
///   nothing new. Carries `voucher_number`.
#[derive(Debug, Clone, Serialize)]
pub struct ValidationWarning {
    pub code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub posting_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voucher_number: Option<u64>,
    pub message: String,
}

/// One contiguous voucher-number span sealed by the same software build.
///
/// `verify --json` reports ranges rather than repeating the same revision for
/// every voucher, so output scales with build transitions instead of ledger size.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SoftwareVersionSpan {
    pub first_number: u64,
    pub last_number: u64,
    pub software_version: String,
}

/// One consistent set of first-class inputs to a fiscal-year projection.
#[derive(Debug, Clone)]
pub struct FiscalYearData {
    /// The fiscal year's dates, from the company's fiscal calendar.
    pub fiscal_year: FiscalYear,
    pub opening_balance: Option<OpeningBalance>,
    /// Projection-only voucher views. Attributed adjustments may be re-dated into
    /// their statement year; use [`Ledger::year_vouchers`] for original sealed bodies.
    pub vouchers: Vec<VoucherBody>,
}

/// The close-year voucher keys read from one snapshot: natural keys already
/// attributed to the year, and `(number, natural key)` rows under the run's
/// prefix with no attribution.
#[derive(Debug)]
pub struct CloseYearVoucherKeys {
    pub attributed: std::collections::BTreeSet<String>,
    pub unattributed: Vec<(u64, String)>,
}

/// Result of `verify` — a full chain walk.
#[derive(Debug, Clone, Serialize)]
pub struct VerifyReport {
    pub ok: bool,
    /// Entries in the voucher chain. On a trial home this includes retired and
    /// reversal entries; on an ordinary home it equals the live vouchers.
    pub voucher_count: u64,
    /// Live vouchers, counted separately from retired entries and reversals.
    pub live_voucher_count: u64,
    pub head_number: u64,
    pub head_hash: String,
    /// Build-provenance ranges read from outside the fiscal hash preimage.
    pub software_version_spans: Vec<SoftwareVersionSpan>,
    /// Number of periods whose `fold(period_transition) == period` check passed
    /// (ADR-6 §1, F18).
    pub period_count: u64,
    /// Number of fiscal years whose `fold(fiscal_year_transition) == fiscal_year`
    /// check passed (S6).
    pub fiscal_year_count: u64,
    /// Number of effective-year attribution events whose hash chain verified (issue
    /// `closeyear-adjustment-attribution`).
    pub attribution_count: u64,
}

/// Project an authoritative `fiscal_year` row into the public read view (S6).
fn row_to_year_view(row: store::FiscalYearRow, fiscal_year: &FiscalYear) -> FiscalYearView {
    FiscalYearView {
        year: row.year,
        start: fiscal_year.start(),
        end: fiscal_year.end(),
        months: fiscal_year.months(),
        state: row.state,
        statements_hash: row.statements_hash,
        sealed_by_run_id: row.owning_run_id,
        head_seq: row.head_seq,
        head_hash: row.head_hash.to_hex(),
    }
}

/// Project a stored attribution event into the public read view (issue
/// `closeyear-adjustment-attribution`).
fn attribution_to_view(row: StoredAttribution, replayed: bool) -> AdjustmentAttributionView {
    AdjustmentAttributionView {
        voucher_number: row.voucher_number,
        effective_year: row.effective_year,
        owning_run_id: row.run_id,
        actor: row.actor,
        recorded_at: row.ts,
        replayed,
    }
}

/// Project an authoritative `period` row into the public read view (ADR-6 §6).
fn row_to_view(row: PeriodRow) -> PeriodView {
    PeriodView {
        period: row.period_id,
        state: row.state,
        owning_run_id: row.owning_run_id,
        vat_filed: row.vat_filed,
        head_transition_seq: row.head_seq,
        head_transition_hash: row.head_hash.to_hex(),
    }
}

pub struct Ledger {
    fiscal: SqliteFiscalStore,
    artifact: FsArtifactStore,
    masterdata: GitMasterDataRefStore,
    /// The erasable encrypted PII store (F7 employees). Distinct boundary from the
    /// git-native reference masterdata.
    pii: SqlitePiiStore,
}

/// One live entry resolved from a proposal natural key.
#[derive(Debug, Clone, Serialize)]
pub struct ProposalEntryView {
    pub id: String,
    pub document_id: String,
    pub slot_id: String,
    pub number: u64,
    pub version: u64,
    pub content_hash: String,
}

/// A proposal key's current binding: the original entry and the document's
/// current live entries.
#[derive(Debug, Clone, Serialize)]
pub struct ProposalKeyView {
    pub key: String,
    pub original_entry_id: String,
    pub document_id: String,
    pub current_entries: Vec<ProposalEntryView>,
    pub retired: bool,
}

/// The reference and fiscal data needed to prepare vouchers without write access.
pub struct VoucherProposalContext {
    pub chart: Vec<Account>,
    pub chart_version: String,
    pub vat_roles: aggountant_domain::ChartVatRoles,
    pub calendar: FiscalCalendar,
    fiscal: SqliteFiscalStore,
}

impl VoucherProposalContext {
    /// The original binding and current live entries under a natural key.
    pub fn sealed_key(&self, natural_key: &str) -> Result<Option<ProposalKeyView>, LedgerError> {
        if self.fiscal.is_journal() {
            let guard = self.fiscal.conn.lock().unwrap();
            let state = store::voucher_process::proposal_key_state(&guard, natural_key)?;
            return Ok(state.map(|s| ProposalKeyView {
                key: natural_key.to_string(),
                original_entry_id: s.original_entry_id,
                document_id: s.document_id,
                current_entries: s
                    .current_entries
                    .into_iter()
                    .map(|e| ProposalEntryView {
                        id: e.id,
                        document_id: e.document_id,
                        slot_id: e.slot_id,
                        number: e.number,
                        version: e.version,
                        content_hash: e.content_hash,
                    })
                    .collect(),
                retired: s.retired,
            }));
        }
        Ok(self
            .fiscal
            .read_voucher_by_natural_key(natural_key)?
            .map(|v| ProposalKeyView {
                key: natural_key.to_string(),
                original_entry_id: String::new(),
                document_id: String::new(),
                current_entries: vec![ProposalEntryView {
                    id: String::new(),
                    document_id: String::new(),
                    slot_id: String::new(),
                    number: v.number,
                    version: 0,
                    content_hash: v.hash.to_hex(),
                }],
                retired: false,
            }))
    }

    /// Read the voucher number currently live under this key, if any.
    pub fn sealed_number(&self, natural_key: &str) -> Result<Option<u64>, LedgerError> {
        if self.fiscal.is_journal() {
            let guard = self.fiscal.conn.lock().unwrap();
            let state = store::voucher_process::proposal_key_state(&guard, natural_key)?;
            return Ok(state.and_then(|s| s.current_entries.first().map(|e| e.number)));
        }
        Ok(self
            .fiscal
            .read_voucher_by_natural_key(natural_key)?
            .map(|v| v.number))
    }

    /// Check the same key and posting gate as a bare seal. `Some` is the
    /// existing live voucher number on exact replay; `None` means it needs sealing.
    pub fn check_seal(
        &self,
        draft: &VoucherDraft,
        natural_key: &str,
    ) -> Result<Option<u64>, LedgerError> {
        if self.fiscal.is_journal() {
            let state = {
                let guard = self.fiscal.conn.lock().unwrap();
                store::voucher_process::proposal_key_state(&guard, natural_key)?
            };
            let Some(state) = state else {
                let gate = store::PeriodGate {
                    posting_date: draft.posting_date(),
                    authority: None,
                    corrects_vat_period: draft.corrects_vat_period(),
                };
                return match store::FiscalStore::posting_gate_refusal(&self.fiscal, &gate)? {
                    Some(refusal) => Err(refusal),
                    None => Ok(None),
                };
            };
            let incoming = voucher_request_hash(draft)?;
            let original = voucher_request_hash(&state.original_draft)?;
            let current = state
                .current_entries
                .first()
                .map(|e| format!("{} ({})", e.id, e.number))
                .unwrap_or_else(|| "none".to_string());
            if incoming != original {
                return Err(LedgerError::IdempotencyKeyReuse(format!(
                    "natural_key {natural_key:?} already sealed document {} (current live \
                     entries: {current}) with different content; use a fresh natural_key for \
                     a new voucher",
                    state.document_id
                )));
            }
            if let Some(fingerprint) = &state.source_fingerprint {
                return Err(LedgerError::IdempotencyKeyReuse(format!(
                    "natural_key {natural_key:?} already sealed document {} from a source \
                     event (source fingerprint {fingerprint:?}; current live entries: {current}); \
                     do not seal it again under a new natural_key",
                    state.document_id
                )));
            }
            if state.current_entries.is_empty() {
                return Err(LedgerError::IdempotencyKeyReuse(format!(
                    "natural_key {natural_key:?} already sealed document {}, whose current live \
                     entries are none (retired); do not post it again",
                    state.document_id
                )));
            }
            return Ok(state.current_entries.first().map(|e| e.number));
        }
        seal_replay_or_check_period(&self.fiscal, draft, natural_key)
    }
}

fn seal_replay_or_check_period(
    fiscal: &impl FiscalStore,
    draft: &VoucherDraft,
    natural_key: &str,
) -> Result<Option<u64>, LedgerError> {
    let Some(existing) = fiscal.read_voucher_by_natural_key(natural_key)? else {
        let gate = PeriodGate {
            posting_date: draft.posting_date(),
            authority: None,
            corrects_vat_period: draft.corrects_vat_period(),
        };
        return match fiscal.posting_gate_refusal(&gate)? {
            Some(refusal) => Err(refusal),
            None => Ok(None),
        };
    };
    let request_hash = voucher_request_hash(draft)?;
    let number = existing.number;
    // Mirrors `commit`: a source-bound key conflicts with a fingerprint-less seal.
    if existing.provenance.request_hash != request_hash {
        return Err(LedgerError::IdempotencyKeyReuse(format!(
            "natural_key {natural_key:?} already sealed voucher #{number} with different \
             content (existing request_hash {}, incoming {request_hash}); `voucher seal` \
             would refuse this input. Use a new natural_key for a new voucher, or correct \
             #{number} with a new voucher that refers to it",
            existing.provenance.request_hash
        )));
    }
    if let Some(fingerprint) = &existing.provenance.source_fingerprint {
        return Err(LedgerError::IdempotencyKeyReuse(format!(
            "natural_key {natural_key:?} already sealed voucher #{number} from a source \
             event (source fingerprint {fingerprint:?}) with this same content, so the \
             voucher is already in the books; `voucher seal` would refuse this input. Do \
             not seal it again under a new natural_key"
        )));
    }
    Ok(Some(number))
}

fn voucher_request_hash(draft: &VoucherDraft) -> Result<String, LedgerError> {
    Ok(sha256_hex(&aggountant_wire::canonical_bytes(draft)?))
}

/// Legacy validation bodies cannot carry the structured correction target.
/// Strip it only for the local VAT-expansion check; the journal body keeps it.
fn validation_draft_without_corrects(draft: &VoucherDraft) -> Result<VoucherDraft, LedgerError> {
    if draft.corrects().is_none() {
        return Ok(draft.clone());
    }
    let mut value = serde_json::to_value(draft).map_err(|e| LedgerError::Store(e.to_string()))?;
    if let Some(obj) = value.as_object_mut() {
        obj.remove("corrects");
    }
    serde_json::from_value(value).map_err(|e| LedgerError::Store(e.to_string()))
}

/// Narrow fiscal reader for diagnostics, with no migrations, write API, or
/// dependency on the artifact, masterdata or PII stores.
pub struct FiscalInspection(SqliteFiscalStore);

impl FiscalInspection {
    /// Use a connection that the caller has opened without write access or
    /// SQLite recovery. The caller is responsible for a consistent snapshot.
    pub fn from_connection(conn: rusqlite::Connection) -> Result<Self, LedgerError> {
        if !conn.is_readonly("main")? {
            return Err(LedgerError::Store(
                "diagnostic connection must be read-only".into(),
            ));
        }
        Ok(Self(SqliteFiscalStore::from_connection(conn)))
    }

    pub fn verify(&self) -> Result<VerifyReport, LedgerError> {
        if self.0.is_journal() {
            let path = self.0.checkpoint_path.clone().and_then(|p| {
                p.to_string_lossy()
                    .strip_suffix(".journal-checkpoint")
                    .map(std::path::PathBuf::from)
            });
            let guard = self.0.conn.lock().unwrap();
            let report = store::journal_verifier::verify_journal(&guard, path.as_deref())?;
            return Ok(VerifyReport {
                ok: true,
                voucher_count: report.voucher_count,
                live_voucher_count: report.live_count,
                head_number: report.changeset_seq,
                head_hash: report.changeset_head,
                software_version_spans: Vec::new(),
                period_count: 0,
                fiscal_year_count: 0,
                attribution_count: 0,
            });
        }
        let snapshot = self.0.verification_snapshot()?;
        Ledger::verify_snapshot(&snapshot)
    }

    pub fn vat_filing_count(&self, period: &PeriodId) -> Result<usize, LedgerError> {
        Ok(self.0.period_filings(&period.to_string())?.len())
    }
}

/// The path of the fiscal database within a company home (no I/O).
pub fn fiscal_path(home: &Path) -> std::path::PathBuf {
    home.join("fiscal.sqlite")
}

/// Name of the explicit trial-home marker file written by `aggountant init
/// --trial`. Its absence is the normal (non-trial) home; its presence is the
/// only way a CLI command opens the editable-voucher journal for a person.
pub const TRIAL_MARKER_FILE: &str = "trial.json";

pub fn trial_marker_path(home: &Path) -> std::path::PathBuf {
    home.join(TRIAL_MARKER_FILE)
}

/// Whether `home` carries a valid trial marker. A missing marker is `false`; a
/// malformed marker is refused rather than treated as either kind of home.
pub fn trial_marker_state(home: &Path) -> Result<bool, LedgerError> {
    let path = trial_marker_path(home);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(LedgerError::TrialHomeInvalid(format!(
                "trial marker {} could not be read: {error}",
                path.display()
            )))
        }
    };
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| {
        LedgerError::TrialHomeInvalid(format!(
            "trial marker {} is not valid JSON: {error}",
            path.display()
        ))
    })?;
    if value
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
        != Some(1)
        || value.get("trial").and_then(serde_json::Value::as_str) != Some("editable-vouchers")
    {
        return Err(LedgerError::TrialHomeInvalid(format!(
            "trial marker {} must declare schema_version 1 and trial \"editable-vouchers\"",
            path.display()
        )));
    }
    Ok(true)
}

/// Write the trial marker into a freshly initialized trial home. Refuses an
/// existing marker so a normal home can never be turned into a trial one.
pub fn write_trial_marker(home: &Path) -> Result<(), LedgerError> {
    let path = trial_marker_path(home);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|error| {
            LedgerError::TrialHomeInvalid(format!(
                "cannot write trial marker {}: {error}",
                path.display()
            ))
        })?;
    use std::io::Write as _;
    file.write_all(b"{\n  \"schema_version\": 1,\n  \"trial\": \"editable-vouchers\"\n}\n")
        .map_err(|error| {
            LedgerError::TrialHomeInvalid(format!(
                "cannot write trial marker {}: {error}",
                path.display()
            ))
        })?;
    file.sync_all().map_err(|error| {
        LedgerError::TrialHomeInvalid(format!(
            "cannot sync trial marker {}: {error}",
            path.display()
        ))
    })?;
    Ok(())
}

/// Canonical digest of a caller-supplied change document (the dry-run approval
/// hash). Uses the same canonical JSON encoding as the journal writer.
pub fn journal_request_digest(value: &serde_json::Value) -> Result<String, LedgerError> {
    Ok(sha256_hex(&store::voucher_journal::canonical_json(value)?))
}

/// The fiscal store schema version and application table count, read through
/// the non-mutating inspection shared by doctor and the library opening paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FiscalSchemaProbe {
    pub version: i32,
    pub table_count: i64,
}

/// Read the fiscal schema version without writing to the home. `Ok(None)` means
/// the fiscal database is absent.
pub fn inspect_fiscal_schema(
    home: &Path,
) -> Result<Option<FiscalSchemaProbe>, StoreInspectionError> {
    let path = fiscal_path(home);
    inspect_store_read_only(
        home,
        &path,
        true,
        |conn| -> Result<_, StoreInspectionError> { schema_probe(&conn) },
    )
    .map(|inspection| inspection.map(|i| i.value))
}

pub(crate) fn schema_probe(
    conn: &rusqlite::Connection,
) -> Result<FiscalSchemaProbe, StoreInspectionError> {
    let version: i32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|_| StoreInspectionError::Unreadable)?;
    let table_count: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master \
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            [],
            |row| row.get(0),
        )
        .map_err(|_| StoreInspectionError::Unreadable)?;
    Ok(FiscalSchemaProbe {
        version,
        table_count,
    })
}

/// The path of the encrypted PII store within a company home (no I/O).
pub fn pii_path(home: &Path) -> std::path::PathBuf {
    home.join("masterdata").join("pii.sqlite")
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// The git-native reference masterdata is meant to be committed, but it lives in
/// the same home as the fiscal SQLite DB, the artifact blobs and (future) the
/// erasable PII store — none of which may ever land in git (GDPR / large blobs).
/// Write a `.gitignore` at the home root so `git add .` in the home commits the
/// reviewable chart but not the sensitive stores. Best-effort and idempotent: we
/// never overwrite an existing `.gitignore` (the operator may have curated it).
fn write_home_gitignore(home: &Path) {
    let path = home.join(".gitignore");
    if path.exists() {
        return;
    }
    let body = "\
# aggountant company home — commit `masterdata/reference/` (git-native chart),
# never the fiscal DB, artifact blobs, or the erasable PII store.
/fiscal.sqlite
/fiscal.sqlite-*
/fiscal.sqlite.journal-*
/artifacts/
/masterdata/pii.sqlite
/masterdata/pii.sqlite-*
";
    let _ = std::fs::write(path, body);
}

impl Ledger {
    /// Bootstrap a company home: create the fiscal DB + artifact store, and
    /// **write** the git-native reference masterdata tree (chart of accounts +
    /// account kinds + content-hashed `chart_version`) as diffable plaintext.
    ///
    /// This is the masterdata WRITE path (`aggountant init`). It is safe to re-run:
    /// if the home already holds reference masterdata it fails with
    /// `ALREADY_INITIALIZED` rather than clobbering the (possibly hand-curated,
    /// git-tracked) chart.
    pub fn init(home: &Path) -> Result<Ledger, LedgerError> {
        std::fs::create_dir_all(home).map_err(|e| LedgerError::Store(e.to_string()))?;
        // Masterdata init is the refuse-to-clobber gate — do it FIRST, so a
        // re-init against an existing home fails before we create any fiscal /
        // artifact state (no partial-home litter on refusal).
        let masterdata = GitMasterDataRefStore::init(&home.join("masterdata"))?;
        write_home_gitignore(home);
        let fiscal = SqliteFiscalStore::open(&fiscal_path(home))?;
        let artifact = FsArtifactStore::open(&home.join("artifacts"))?;
        let pii = SqlitePiiStore::open(&pii_path(home))?;
        Ok(Ledger {
            fiscal,
            artifact,
            masterdata,
            pii,
        })
    }

    /// Take the masterdata a newer binary needs into an existing home: plan
    /// (`apply == false`, writes nothing) or add the missing bundled chart
    /// snapshots, VAT role metadata and settlement roles. The only existing file it
    /// rewrites is a VAT role file still byte-identical to an earlier release's,
    /// which the bundled table only extends with reverse-charge targets; it never
    /// changes the active chart, so vouchers sealed under older masterdata verify
    /// as before. Touches only `masterdata/reference/`, and works on a home that
    /// [`Ledger::open`] refuses for lack of that masterdata.
    pub fn upgrade_masterdata(home: &Path, apply: bool) -> Result<MasterdataUpgrade, LedgerError> {
        GitMasterDataRefStore::upgrade(&home.join("masterdata"), apply)
    }

    /// The fiscal schema steps this binary would apply to a store at
    /// `current_version`. `has_application_tables` marks a pre-framework home
    /// (`user_version == 0` with tables), which is refused rather than adopted.
    /// A newer or negative version is refused as on open.
    pub fn fiscal_migration_plan(
        current_version: i32,
        has_application_tables: bool,
    ) -> Result<StoreMigrationPlan, LedgerError> {
        store::sqlite_fiscal::migration_plan(current_version, has_application_tables)
    }

    /// Check a fiscal schema version read by a read-only inspector, refusing an
    /// older store with `STORE_MIGRATION_REQUIRED` and keeping the downgrade,
    /// negative and pre-framework refusals. A fresh empty store is allowed.
    pub fn ensure_fiscal_store_current(
        current_version: i32,
        has_application_tables: bool,
    ) -> Result<(), LedgerError> {
        store::sqlite_fiscal::require_current(current_version, has_application_tables)
    }

    /// Choose the backup directory path for an explicit fiscal migration. It
    /// must be outside the home; without `backup_dir` it is a new sibling of
    /// the home. No I/O beyond reading metadata and directories.
    pub fn migration_backup_path(
        home: &Path,
        backup_dir: Option<&Path>,
        from_version: i32,
        to_version: i32,
    ) -> Result<std::path::PathBuf, LedgerError> {
        store::migrations::backup_destination(home, backup_dir, from_version, to_version)
    }

    /// Back up and verify the whole company home before an explicit fiscal
    /// migration. Returns the verified backup directory.
    pub fn backup_home_for_migration(
        home: &Path,
        backup_dir: Option<&Path>,
        from_version: i32,
        to_version: i32,
    ) -> Result<std::path::PathBuf, LedgerError> {
        store::migrations::backup_home_for_migration(home, backup_dir, from_version, to_version)
    }

    /// Explicitly migrate the fiscal store after the caller has taken and
    /// verified the home backup. One transaction, foreign keys off, foreign-key
    /// and voucher-chain verification before the version stamp. A failure
    /// rolls back and leaves the old store usable.
    pub fn migrate_fiscal_store(home: &Path) -> Result<StoreMigrationApplied, LedgerError> {
        store::sqlite_fiscal::migrate_store(&fiscal_path(home))
    }

    /// Open an already-initialized company home for reading + sealing. The
    /// git-native reference masterdata is loaded read-only (no seeding side
    /// effect — the WRITE path is `init`); a home that was never initialized
    /// fails with `MASTERDATA_NOT_INITIALIZED`. Cheap to open many times against
    /// the same `home` — the concurrency test relies on independent connections
    /// racing on the fiscal file.
    pub fn open(home: &Path) -> Result<Ledger, LedgerError> {
        Self::open_with_gate(home, EditableVouchersGate::Disabled)
    }

    /// Bootstrap a company home with the editable-voucher journal only when the
    /// gate is enabled; the disabled path is exactly [`Ledger::init`].
    pub fn init_with_gate(home: &Path, gate: EditableVouchersGate) -> Result<Ledger, LedgerError> {
        if gate == EditableVouchersGate::Disabled {
            return Self::init(home);
        }
        std::fs::create_dir_all(home).map_err(|e| LedgerError::Store(e.to_string()))?;
        let masterdata = GitMasterDataRefStore::init(&home.join("masterdata"))?;
        write_home_gitignore(home);
        let fiscal = store::voucher_journal::open_or_init_journal(&fiscal_path(home))?;
        let artifact = FsArtifactStore::open(&home.join("artifacts"))?;
        let pii = SqlitePiiStore::open(&pii_path(home))?;
        Ok(Ledger {
            fiscal,
            artifact,
            masterdata,
            pii,
        })
    }

    /// Open an already-initialized home, choosing the gated journal store only
    /// when `gate` is enabled. A gate-off home is untouched by the gate-on path.
    pub fn open_with_gate(home: &Path, gate: EditableVouchersGate) -> Result<Ledger, LedgerError> {
        std::fs::create_dir_all(home).map_err(|e| LedgerError::Store(e.to_string()))?;
        let fiscal = if gate == EditableVouchersGate::Enabled {
            store::voucher_journal::open_or_init_journal(&fiscal_path(home))?
        } else {
            SqliteFiscalStore::open(&fiscal_path(home))?
        };
        let artifact = FsArtifactStore::open(&home.join("artifacts"))?;
        let masterdata = GitMasterDataRefStore::open(&home.join("masterdata"))?;
        let pii = SqlitePiiStore::open(&pii_path(home))?;
        Ok(Ledger {
            fiscal,
            artifact,
            masterdata,
            pii,
        })
    }

    /// Open an existing home in whichever store it already uses: a legacy v9
    /// home keeps the gate-off path; an existing journal home is opened with the
    /// journal reader enabled. This never migrates or creates a journal store.
    pub fn open_existing(home: &Path) -> Result<Ledger, LedgerError> {
        let probe = Self::probe_existing(home)?;
        if probe.is_some_and(|p| p.version == EDITABLE_VOUCHERS_SCHEMA_VERSION) {
            Self::open_with_gate(home, EditableVouchersGate::Enabled)
        } else {
            Self::open(home)
        }
    }

    fn probe_existing(home: &Path) -> Result<Option<FiscalSchemaProbe>, LedgerError> {
        inspect_fiscal_schema(home)
            .map_err(|error| LedgerError::Store(format!("cannot inspect fiscal schema: {error:?}")))
    }

    /// Whether this ledger handle uses the gated editable-voucher journal store.
    pub fn journal_enabled(&self) -> bool {
        self.fiscal.is_journal()
    }

    fn require_journal(&self) -> Result<(), LedgerError> {
        if self.fiscal.is_journal() {
            Ok(())
        } else {
            Err(LedgerError::JournalNotEnabled(
                "this home uses the legacy fiscal store; open it with the editable-voucher \
                 gate enabled to use the journal writer"
                    .into(),
            ))
        }
    }

    /// Create a voucher (document + slot) through the one journal writer. The
    /// entry ID and document ID are generated inside the writer lock and the
    /// new slot gets the next number of the series at posting.
    pub fn create_voucher(
        &self,
        req: &CreateVoucherRequest,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.create_voucher_inner(req, None)
    }

    /// Create a voucher in a `Closing` period on behalf of the close owner.
    pub fn create_voucher_with_authority(
        &self,
        req: &CreateVoucherRequest,
        authority: &ClosingAuthority,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.create_voucher_inner(req, Some(authority))
    }

    fn create_voucher_inner(
        &self,
        req: &CreateVoucherRequest,
        authority: Option<&ClosingAuthority>,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let chart_version = self.masterdata.chart_version()?;
        let validate =
            |draft: &VoucherDraft, policy: &str, chart: &str| -> Result<(), LedgerError> {
                if self.masterdata.chart_version()? != chart {
                    return Err(LedgerError::ChartVersionChanged(format!(
                    "active chart version changed from {chart:?} while preparing the journal write"
                )));
                }
                self.check_seal_content(draft, policy, chart, None)
            };
        let change = store::voucher_journal::JournalInternalChange::Create {
            change: &req.change,
            draft: &req.draft,
            natural_keys: &req.natural_keys,
            producer: &req.producer,
            policy_set: &req.policy_set,
            source_fingerprint: req.source_fingerprint.as_deref(),
            chart_version: &chart_version,
            closing_authority: authority,
            process: None,
        };
        store::voucher_journal::apply_change(&self.fiscal, change, &validate)
    }

    /// Create a voucher on behalf of a process effect, recording producer, run
    /// key, exact snapshot, pending state and dependencies in the same changeset.
    pub fn create_process_voucher(
        &self,
        req: &CreateProcessVoucherRequest,
    ) -> Result<ProcessVoucherResult, LedgerError> {
        self.require_journal()?;
        let chart_version = self.masterdata.chart_version()?;
        let validate =
            |draft: &VoucherDraft, policy: &str, chart: &str| -> Result<(), LedgerError> {
                if self.masterdata.chart_version()? != chart {
                    return Err(LedgerError::ChartVersionChanged(format!(
                    "active chart version changed from {chart:?} while preparing the journal write"
                )));
                }
                self.check_seal_content(draft, policy, chart, None)
            };
        let change = store::voucher_journal::JournalInternalChange::Create {
            change: &req.change,
            draft: &req.draft,
            natural_keys: &req.natural_keys,
            producer: &req.producer,
            policy_set: &req.policy_set,
            source_fingerprint: req.source_fingerprint.as_deref(),
            chart_version: &chart_version,
            closing_authority: None,
            process: Some(&req.binding),
        };
        let result = store::voucher_journal::apply_change(&self.fiscal, change, &validate)?;
        let lookup = self
            .journal_lookup_key(&req.binding.resume_key)?
            .ok_or_else(|| {
                LedgerError::Store(format!(
                    "process key {:?} was not found after its create",
                    req.binding.resume_key
                ))
            })?;
        Ok(ProcessVoucherResult {
            changeset_seq: result.changeset_seq,
            changeset_hash: result.changeset_hash,
            request_id: result.request_id,
            replayed: result.replayed || result.created.is_empty(),
            posted: !result.replayed && !result.created.is_empty(),
            original: lookup.original,
            current_entries: lookup.current_entries,
            retired: lookup.retired,
        })
    }

    /// Mark the process effect rows of a run/effect completed. An already
    /// completed call replays the recorded changeset.
    pub fn complete_process_effect(
        &self,
        change: &VoucherChangeMeta,
        run_id: &str,
        effect_key: &str,
        resume_key: Option<&str>,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let validate = |_draft: &VoucherDraft, _policy: &str, _chart: &str| Ok(());
        let internal = store::voucher_journal::JournalInternalChange::CompleteProcess {
            change,
            run_id,
            effect_key,
            resume_key,
        };
        store::voucher_journal::apply_change(&self.fiscal, internal, &validate)
    }

    /// Release one open process dependency (an obligation that was resolved).
    pub fn release_process_dependency(
        &self,
        change: &VoucherChangeMeta,
        dependency_id: &str,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let validate = |_draft: &VoucherDraft, _policy: &str, _chart: &str| Ok(());
        let internal = store::voucher_journal::JournalInternalChange::ReleaseDependency {
            change,
            dependency_id,
        };
        store::voucher_journal::apply_change(&self.fiscal, internal, &validate)
    }

    /// Resolve a natural key to the original entry and the document's current
    /// live entries, after edits, splits and voids.
    pub fn journal_lookup_key(&self, key: &str) -> Result<Option<JournalKeyLookup>, LedgerError> {
        self.require_journal()?;
        let path = self.fiscal.require_journal_path()?;
        let _file_lock = store::voucher_journal::JournalLock::acquire(&path)?;
        let mut guard = self.fiscal.conn.lock().unwrap();
        store::voucher_journal::recover_checkpoint(&guard, &path)?;
        let tx = guard.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
        let found = store::voucher_process::lookup_key(&tx, key)?;
        tx.commit()?;
        Ok(found)
    }

    /// One dependency row by id on a journal home.
    pub fn journal_dependency(
        &self,
        dep_id: &str,
    ) -> Result<Option<JournalDependencyView>, LedgerError> {
        self.require_journal()?;
        let path = self.fiscal.require_journal_path()?;
        let _file_lock = store::voucher_journal::JournalLock::acquire(&path)?;
        let mut guard = self.fiscal.conn.lock().unwrap();
        store::voucher_journal::recover_checkpoint(&guard, &path)?;
        let tx = guard.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
        let found = store::voucher_process::read_dependency_row(&tx, dep_id)?.map(|row| row.view());
        tx.commit()?;
        Ok(found)
    }

    /// All dependency rows on a journal home, sorted by id.
    pub fn list_journal_dependencies(&self) -> Result<Vec<JournalDependencyView>, LedgerError> {
        self.require_journal()?;
        let path = self.fiscal.require_journal_path()?;
        let _file_lock = store::voucher_journal::JournalLock::acquire(&path)?;
        let mut guard = self.fiscal.conn.lock().unwrap();
        store::voucher_journal::recover_checkpoint(&guard, &path)?;
        let tx = guard.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
        let rows = store::voucher_process::list_dependency_rows(&tx)?
            .into_iter()
            .map(|row| row.view())
            .collect();
        tx.commit()?;
        Ok(rows)
    }

    /// Edit a live entry 1→1: reverse the old entry and post a fresh entry in
    /// the same slot, document and number.
    pub fn edit_voucher(
        &self,
        req: &EditVoucherRequest,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.edit_voucher_inner(req, None, &DependencyDisposition::default())
    }

    pub fn edit_voucher_with_authority(
        &self,
        req: &EditVoucherRequest,
        authority: &ClosingAuthority,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.edit_voucher_inner(req, Some(authority), &DependencyDisposition::default())
    }

    /// Edit a live entry with an explicit statement of what happens to its
    /// open obligations and matched receipts.
    pub fn edit_voucher_with_dependencies(
        &self,
        req: &EditVoucherRequest,
        dependencies: &DependencyDisposition,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.edit_voucher_inner(req, None, dependencies)
    }

    fn edit_voucher_inner(
        &self,
        req: &EditVoucherRequest,
        authority: Option<&ClosingAuthority>,
        dependencies: &DependencyDisposition,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let chart_version = self.masterdata.chart_version()?;
        let validate =
            |draft: &VoucherDraft, policy: &str, chart: &str| -> Result<(), LedgerError> {
                if self.masterdata.chart_version()? != chart {
                    return Err(LedgerError::ChartVersionChanged(format!(
                    "active chart version changed from {chart:?} while preparing the journal write"
                )));
                }
                self.check_seal_content(draft, policy, chart, None)
            };
        let change = store::voucher_journal::JournalInternalChange::Edit {
            change: &req.change,
            snapshot: &req.snapshot,
            draft: &req.draft,
            policy_set: &req.policy_set,
            chart_version: &chart_version,
            closing_authority: authority,
            dependencies,
        };
        store::voucher_journal::apply_change(&self.fiscal, change, &validate)
    }

    /// Split a live entry into several fresh entries in the same document; the
    /// draft at `continuing_index` stays in the old slot and keeps its number.
    pub fn split_voucher(
        &self,
        req: &SplitVoucherRequest,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.split_voucher_inner(req, None, &DependencyDisposition::default())
    }

    pub fn split_voucher_with_authority(
        &self,
        req: &SplitVoucherRequest,
        authority: &ClosingAuthority,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.split_voucher_inner(req, Some(authority), &DependencyDisposition::default())
    }

    /// Split a live entry, naming the output part that carries its dependencies.
    pub fn split_voucher_with_dependencies(
        &self,
        req: &SplitVoucherRequest,
        dependencies: &DependencyDisposition,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.split_voucher_inner(req, None, dependencies)
    }

    fn split_voucher_inner(
        &self,
        req: &SplitVoucherRequest,
        authority: Option<&ClosingAuthority>,
        dependencies: &DependencyDisposition,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let chart_version = self.masterdata.chart_version()?;
        let validate =
            |draft: &VoucherDraft, policy: &str, chart: &str| -> Result<(), LedgerError> {
                if self.masterdata.chart_version()? != chart {
                    return Err(LedgerError::ChartVersionChanged(format!(
                    "active chart version changed from {chart:?} while preparing the journal write"
                )));
                }
                self.check_seal_content(draft, policy, chart, None)
            };
        let change = store::voucher_journal::JournalInternalChange::Split {
            change: &req.change,
            snapshot: &req.snapshot,
            drafts: &req.drafts,
            continuing_index: req.continuing_index,
            policy_set: &req.policy_set,
            chart_version: &chart_version,
            closing_authority: authority,
            dependencies,
        };
        store::voucher_journal::apply_change(&self.fiscal, change, &validate)
    }

    /// Merge several live entries of one document into one fresh entry in the
    /// explicitly named survivor slot.
    pub fn merge_vouchers(
        &self,
        req: &MergeVoucherRequest,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.merge_vouchers_inner(req, None, &DependencyDisposition::default())
    }

    pub fn merge_vouchers_with_authority(
        &self,
        req: &MergeVoucherRequest,
        authority: &ClosingAuthority,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.merge_vouchers_inner(req, Some(authority), &DependencyDisposition::default())
    }

    /// Merge live entries with an explicit statement of what happens to their
    /// open obligations and matched receipts.
    pub fn merge_vouchers_with_dependencies(
        &self,
        req: &MergeVoucherRequest,
        dependencies: &DependencyDisposition,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.merge_vouchers_inner(req, None, dependencies)
    }

    fn merge_vouchers_inner(
        &self,
        req: &MergeVoucherRequest,
        authority: Option<&ClosingAuthority>,
        dependencies: &DependencyDisposition,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let chart_version = self.masterdata.chart_version()?;
        let validate =
            |draft: &VoucherDraft, policy: &str, chart: &str| -> Result<(), LedgerError> {
                if self.masterdata.chart_version()? != chart {
                    return Err(LedgerError::ChartVersionChanged(format!(
                    "active chart version changed from {chart:?} while preparing the journal write"
                )));
                }
                self.check_seal_content(draft, policy, chart, None)
            };
        let change = store::voucher_journal::JournalInternalChange::Merge {
            change: &req.change,
            snapshots: &req.snapshots,
            survivor_entry_id: &req.survivor_entry_id,
            draft: &req.draft,
            policy_set: &req.policy_set,
            chart_version: &chart_version,
            closing_authority: authority,
            dependencies,
        };
        store::voucher_journal::apply_change(&self.fiscal, change, &validate)
    }

    /// Void a live entry 1→0: reverse it and retire its slot.
    pub fn void_voucher(
        &self,
        req: &VoidVoucherRequest,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.void_voucher_inner(req, &DependencyDisposition::default())
    }

    /// Void a live entry with an explicit statement of what happens to its open
    /// obligation (ends with the voucher) and matched receipt (unmatched or
    /// discarded, with a reason).
    pub fn void_voucher_with_dependencies(
        &self,
        req: &VoidVoucherRequest,
        dependencies: &DependencyDisposition,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.void_voucher_inner(req, dependencies)
    }

    fn void_voucher_inner(
        &self,
        req: &VoidVoucherRequest,
        dependencies: &DependencyDisposition,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let validate = |_draft: &VoucherDraft, _policy: &str, _chart: &str| Ok(());
        let change = store::voucher_journal::JournalInternalChange::Void {
            change: &req.change,
            snapshot: &req.snapshot,
            dependencies,
        };
        store::voucher_journal::apply_change(&self.fiscal, change, &validate)
    }

    /// Undo a voucher changeset by reversing its current outputs and recreating
    /// every prior input as a fresh entry.
    pub fn undo_changeset(
        &self,
        req: &UndoChangesetRequest,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let validate = |_draft: &VoucherDraft, _policy: &str, _chart: &str| Ok(());
        let change = store::voucher_journal::JournalInternalChange::Undo {
            change: &req.change,
            target_changeset_seq: req.target_changeset_seq,
            target_changeset_hash: &req.target_changeset_hash,
        };
        store::voucher_journal::apply_change(&self.fiscal, change, &validate)
    }

    /// Rebook a still-effective stand-alone void's missing part in an eligible
    /// open period, against the unchanged document and approved siblings.
    pub fn rebook_voucher(
        &self,
        req: &RebookVoucherRequest,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let chart_version = self.masterdata.chart_version()?;
        let validate =
            |draft: &VoucherDraft, policy: &str, chart: &str| -> Result<(), LedgerError> {
                if self.masterdata.chart_version()? != chart {
                    return Err(LedgerError::ChartVersionChanged(format!(
                    "active chart version changed from {chart:?} while preparing the journal write"
                )));
                }
                self.check_seal_content(draft, policy, chart, None)
            };
        let change = store::voucher_journal::JournalInternalChange::Rebook {
            change: &req.change,
            retired: &req.retired,
            siblings: &req.siblings,
            draft: &req.draft,
            missing_amount: &req.missing_amount,
            policy_set: &req.policy_set,
            chart_version: &chart_version,
        };
        store::voucher_journal::apply_change(&self.fiscal, change, &validate)
    }

    /// Append later supporting evidence against an exact document and entry
    /// snapshot without changing amounts, versions or original evidence.
    pub fn attach_evidence(
        &self,
        req: &AttachEvidenceRequest,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let validate = |_draft: &VoucherDraft, _policy: &str, _chart: &str| Ok(());
        let change = store::voucher_journal::JournalInternalChange::AttachEvidence {
            change: &req.change,
            document_id: &req.document_id,
            entry: &req.entry,
            evidence_hash: &req.evidence_hash,
            reference: &req.reference,
        };
        store::voucher_journal::apply_change(&self.fiscal, change, &validate)
    }

    /// Dry-run an edit: validate and build the changeset inside a rolled-back
    /// savepoint; writes no changeset, rejection or checkpoint.
    pub fn preview_edit_voucher(
        &self,
        req: &EditVoucherRequest,
        dependencies: &DependencyDisposition,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let chart_version = self.masterdata.chart_version()?;
        let validate =
            |draft: &VoucherDraft, policy: &str, chart: &str| -> Result<(), LedgerError> {
                if self.masterdata.chart_version()? != chart {
                    return Err(LedgerError::ChartVersionChanged(format!(
                    "active chart version changed from {chart:?} while preparing the journal write"
                )));
                }
                self.check_seal_content(draft, policy, chart, None)
            };
        let change = store::voucher_journal::JournalInternalChange::Edit {
            change: &req.change,
            snapshot: &req.snapshot,
            draft: &req.draft,
            policy_set: &req.policy_set,
            chart_version: &chart_version,
            closing_authority: None,
            dependencies,
        };
        store::voucher_journal::preview_change(&self.fiscal, change, &validate)
    }

    pub fn preview_split_voucher(
        &self,
        req: &SplitVoucherRequest,
        dependencies: &DependencyDisposition,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let chart_version = self.masterdata.chart_version()?;
        let validate =
            |draft: &VoucherDraft, policy: &str, chart: &str| -> Result<(), LedgerError> {
                if self.masterdata.chart_version()? != chart {
                    return Err(LedgerError::ChartVersionChanged(format!(
                    "active chart version changed from {chart:?} while preparing the journal write"
                )));
                }
                self.check_seal_content(draft, policy, chart, None)
            };
        let change = store::voucher_journal::JournalInternalChange::Split {
            change: &req.change,
            snapshot: &req.snapshot,
            drafts: &req.drafts,
            continuing_index: req.continuing_index,
            policy_set: &req.policy_set,
            chart_version: &chart_version,
            closing_authority: None,
            dependencies,
        };
        store::voucher_journal::preview_change(&self.fiscal, change, &validate)
    }

    pub fn preview_merge_vouchers(
        &self,
        req: &MergeVoucherRequest,
        dependencies: &DependencyDisposition,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let chart_version = self.masterdata.chart_version()?;
        let validate =
            |draft: &VoucherDraft, policy: &str, chart: &str| -> Result<(), LedgerError> {
                if self.masterdata.chart_version()? != chart {
                    return Err(LedgerError::ChartVersionChanged(format!(
                    "active chart version changed from {chart:?} while preparing the journal write"
                )));
                }
                self.check_seal_content(draft, policy, chart, None)
            };
        let change = store::voucher_journal::JournalInternalChange::Merge {
            change: &req.change,
            snapshots: &req.snapshots,
            survivor_entry_id: &req.survivor_entry_id,
            draft: &req.draft,
            policy_set: &req.policy_set,
            chart_version: &chart_version,
            closing_authority: None,
            dependencies,
        };
        store::voucher_journal::preview_change(&self.fiscal, change, &validate)
    }

    pub fn preview_void_voucher(
        &self,
        req: &VoidVoucherRequest,
        dependencies: &DependencyDisposition,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let validate = |_draft: &VoucherDraft, _policy: &str, _chart: &str| Ok(());
        let change = store::voucher_journal::JournalInternalChange::Void {
            change: &req.change,
            snapshot: &req.snapshot,
            dependencies,
        };
        store::voucher_journal::preview_change(&self.fiscal, change, &validate)
    }

    pub fn preview_undo_changeset(
        &self,
        req: &UndoChangesetRequest,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let validate = |_draft: &VoucherDraft, _policy: &str, _chart: &str| Ok(());
        let change = store::voucher_journal::JournalInternalChange::Undo {
            change: &req.change,
            target_changeset_seq: req.target_changeset_seq,
            target_changeset_hash: &req.target_changeset_hash,
        };
        store::voucher_journal::preview_change(&self.fiscal, change, &validate)
    }

    pub fn preview_rebook_voucher(
        &self,
        req: &RebookVoucherRequest,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let chart_version = self.masterdata.chart_version()?;
        let validate =
            |draft: &VoucherDraft, policy: &str, chart: &str| -> Result<(), LedgerError> {
                if self.masterdata.chart_version()? != chart {
                    return Err(LedgerError::ChartVersionChanged(format!(
                    "active chart version changed from {chart:?} while preparing the journal write"
                )));
                }
                self.check_seal_content(draft, policy, chart, None)
            };
        let change = store::voucher_journal::JournalInternalChange::Rebook {
            change: &req.change,
            retired: &req.retired,
            siblings: &req.siblings,
            draft: &req.draft,
            missing_amount: &req.missing_amount,
            policy_set: &req.policy_set,
            chart_version: &chart_version,
        };
        store::voucher_journal::preview_change(&self.fiscal, change, &validate)
    }

    pub fn preview_attach_evidence(
        &self,
        req: &AttachEvidenceRequest,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let validate = |_draft: &VoucherDraft, _policy: &str, _chart: &str| Ok(());
        let change = store::voucher_journal::JournalInternalChange::AttachEvidence {
            change: &req.change,
            document_id: &req.document_id,
            entry: &req.entry,
            evidence_hash: &req.evidence_hash,
            reference: &req.reference,
        };
        store::voucher_journal::preview_change(&self.fiscal, change, &validate)
    }

    /// Compute the VAT and month-result impact of a previewed change from the
    /// current live entries and the preview's output entries.
    pub fn journal_change_impact(
        &self,
        preview: &JournalChangeResult,
    ) -> Result<JournalChangeImpact, LedgerError> {
        self.require_journal()?;
        let before_views = self.list_journal_live()?;
        let mut touched_slots: BTreeSet<String> = BTreeSet::new();
        for view in preview.retired.iter().chain(preview.created.iter()) {
            if let Some(slot_id) = &view.slot_id {
                touched_slots.insert(slot_id.clone());
            }
        }
        let mut after_views: Vec<JournalVoucherView> = before_views
            .iter()
            .filter(|view| {
                view.slot_id
                    .as_ref()
                    .is_none_or(|slot| !touched_slots.contains(slot))
            })
            .cloned()
            .collect();
        for view in &preview.created {
            after_views.push(view.clone());
        }
        let mut affected_vat: BTreeSet<PeriodId> = BTreeSet::new();
        let mut affected_months: BTreeSet<PeriodId> = BTreeSet::new();
        for view in preview.retired.iter().chain(preview.created.iter()) {
            let VoucherEntryBodyView::Ordinary(body) = &view.body else {
                continue;
            };
            affected_vat.insert(
                body.corrects_vat_period()
                    .cloned()
                    .unwrap_or_else(|| PeriodId::month_containing(body.posting_date())),
            );
            affected_months.insert(PeriodId::month_containing(body.posting_date()));
        }
        let chart = self.chart_list(None)?;
        let chart_version = self.chart_version()?;
        let policy_set = aggountant_domain::PolicySet::default().id;
        let provenance = StatementProvenance {
            chart_version: chart_version.clone(),
            policy_set: policy_set.clone(),
            kpa_policy_version: aggountant_domain::kpa_policy_version().to_string(),
        };
        let to_bodies = |views: &[JournalVoucherView]| -> Result<Vec<VoucherBody>, LedgerError> {
            let mut ordered: Vec<&JournalVoucherView> = views.iter().collect();
            ordered.sort_by_key(|view| view.number.unwrap_or(u64::MAX));
            let mut out = Vec::with_capacity(ordered.len());
            for view in ordered {
                let VoucherEntryBodyView::Ordinary(body) = &view.body else {
                    continue;
                };
                let draft = validation_draft_without_corrects(&body.draft())?;
                let number = view.number.unwrap_or(1);
                out.push(VoucherBody::from_draft(
                    &draft,
                    number,
                    body.chart_version().to_string(),
                )?);
            }
            Ok(out)
        };
        let before_bodies = to_bodies(&before_views)?;
        let after_bodies = to_bodies(&after_views)?;
        let mut vat = Vec::new();
        for period in affected_vat {
            let before = self.vat_figures_for(&period, &before_bodies)?;
            let after = self.vat_figures_for(&period, &after_bodies)?;
            let changed = before != after;
            vat.push(JournalVatImpact {
                period: period.to_string(),
                before,
                after,
                changed,
            });
        }
        let calendar = self.fiscal_calendar()?;
        let mut months = Vec::new();
        for period in affected_months {
            let (first_month, _) = period.month_bounds();
            let first = Date::from_ymd(period.year(), first_month.into(), 1)?;
            let fiscal_year = calendar.year_of(first)?;
            let month_bodies = |bodies: &[VoucherBody]| -> Vec<VoucherBody> {
                bodies
                    .iter()
                    .filter(|body| period.contains(body.posting_date()))
                    .cloned()
                    .collect()
            };
            let before_month = month_bodies(&before_bodies);
            let after_month = month_bodies(&after_bodies);
            let before_stmt = compute_statements(
                &fiscal_year,
                None,
                &before_month,
                &chart,
                kpa_policy(),
                provenance.clone(),
            )?;
            let after_stmt = compute_statements(
                &fiscal_year,
                None,
                &after_month,
                &chart,
                kpa_policy(),
                provenance.clone(),
            )?;
            let changed = before_stmt.result != after_stmt.result;
            months.push(JournalMonthImpact {
                period: period.to_string(),
                before_result: before_stmt.result,
                after_result: after_stmt.result,
                changed,
            });
        }
        Ok(JournalChangeImpact { vat, months })
    }

    fn vat_figures_for(
        &self,
        period: &PeriodId,
        bodies: &[VoucherBody],
    ) -> Result<JournalVatFigures, LedgerError> {
        let figures = self.derive_vat_filing_figures(period, bodies)?;
        let filing = aggountant_domain::compute_derived_vat_filing(&figures)?;
        Ok(JournalVatFigures {
            sales_vat: filing.sales_vat.amount_str(),
            purchase_vat: filing.purchase_vat.amount_str(),
            net_vat: filing.net_vat.amount_str(),
            return_fields: filing.fields.rows(),
        })
    }

    /// The journal's current append-only state head.
    pub fn journal_state(&self) -> Result<JournalState, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::read_journal_state(&self.fiscal)
    }

    /// Whether a changeset with this request id is already recorded.
    pub fn journal_request_exists(&self, request_id: &str) -> Result<bool, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::journal_request_exists(&self.fiscal, request_id)
    }

    /// Apply a journal change with an optional approved state head. The head is
    /// checked inside the writer lock after target validation so a stale target
    /// keeps its specific refusal; an already recorded request replays first.
    pub fn apply_journal_change_guarded(
        &self,
        request: JournalChangeRequest<'_>,
        expected_state: Option<&JournalState>,
    ) -> Result<JournalChangeResult, LedgerError> {
        self.require_journal()?;
        let chart_version = self.masterdata.chart_version()?;
        let validate =
            |draft: &VoucherDraft, policy: &str, chart: &str| -> Result<(), LedgerError> {
                if self.masterdata.chart_version()? != chart {
                    return Err(LedgerError::ChartVersionChanged(format!(
                    "active chart version changed from {chart:?} while preparing the journal write"
                )));
                }
                self.check_seal_content(draft, policy, chart, None)
            };
        let no_validate = |_draft: &VoucherDraft, _policy: &str, _chart: &str| Ok(());
        let (change, validates) = match request {
            JournalChangeRequest::Edit {
                request,
                dependencies,
            } => (
                store::voucher_journal::JournalInternalChange::Edit {
                    change: &request.change,
                    snapshot: &request.snapshot,
                    draft: &request.draft,
                    policy_set: &request.policy_set,
                    chart_version: &chart_version,
                    closing_authority: None,
                    dependencies,
                },
                true,
            ),
            JournalChangeRequest::Split {
                request,
                dependencies,
            } => (
                store::voucher_journal::JournalInternalChange::Split {
                    change: &request.change,
                    snapshot: &request.snapshot,
                    drafts: &request.drafts,
                    continuing_index: request.continuing_index,
                    policy_set: &request.policy_set,
                    chart_version: &chart_version,
                    closing_authority: None,
                    dependencies,
                },
                true,
            ),
            JournalChangeRequest::Merge {
                request,
                dependencies,
            } => (
                store::voucher_journal::JournalInternalChange::Merge {
                    change: &request.change,
                    snapshots: &request.snapshots,
                    survivor_entry_id: &request.survivor_entry_id,
                    draft: &request.draft,
                    policy_set: &request.policy_set,
                    chart_version: &chart_version,
                    closing_authority: None,
                    dependencies,
                },
                true,
            ),
            JournalChangeRequest::Void {
                request,
                dependencies,
            } => (
                store::voucher_journal::JournalInternalChange::Void {
                    change: &request.change,
                    snapshot: &request.snapshot,
                    dependencies,
                },
                false,
            ),
            JournalChangeRequest::Undo { request } => (
                store::voucher_journal::JournalInternalChange::Undo {
                    change: &request.change,
                    target_changeset_seq: request.target_changeset_seq,
                    target_changeset_hash: &request.target_changeset_hash,
                },
                false,
            ),
            JournalChangeRequest::Rebook { request } => (
                store::voucher_journal::JournalInternalChange::Rebook {
                    change: &request.change,
                    retired: &request.retired,
                    siblings: &request.siblings,
                    draft: &request.draft,
                    missing_amount: &request.missing_amount,
                    policy_set: &request.policy_set,
                    chart_version: &chart_version,
                },
                true,
            ),
            JournalChangeRequest::AttachEvidence { request } => (
                store::voucher_journal::JournalInternalChange::AttachEvidence {
                    change: &request.change,
                    document_id: &request.document_id,
                    entry: &request.entry,
                    evidence_hash: &request.evidence_hash,
                    reference: &request.reference,
                },
                false,
            ),
        };
        if validates {
            store::voucher_journal::apply_change_guarded(
                &self.fiscal,
                change,
                &validate,
                expected_state,
            )
        } else {
            store::voucher_journal::apply_change_guarded(
                &self.fiscal,
                change,
                &no_validate,
                expected_state,
            )
        }
    }

    /// Read every changeset (optionally the latest `limit`) as summaries.
    pub fn journal_changesets(
        &self,
        limit: Option<usize>,
    ) -> Result<Vec<JournalChangesetSummary>, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::journal_changesets(&self.fiscal, limit)
    }

    /// Read one changeset with its operations.
    pub fn journal_changeset(&self, seq: u64) -> Result<JournalChangesetView, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::journal_changeset(&self.fiscal, seq)
    }

    /// Resolve a voucher number, full ID or unique v- prefix to its slot,
    /// document, reversal and history navigation.
    pub fn journal_voucher_detail(
        &self,
        selector: &str,
    ) -> Result<JournalVoucherDetail, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::read_voucher_detail(&self.fiscal, selector)
    }

    pub fn journal_voucher_history_detail(
        &self,
        selector: &str,
    ) -> Result<JournalVoucherHistoryView, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::read_voucher_history_detail(&self.fiscal, selector)
    }

    /// Read one entry (live, void or reversal) by full ID.
    pub fn journal_voucher(
        &self,
        id: &aggountant_model::VoucherId,
    ) -> Result<Option<JournalVoucherView>, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::read_voucher_by_id(&self.fiscal, id)
    }

    /// All live entries in the journal store, in creation order.
    pub fn list_journal_live(&self) -> Result<Vec<JournalVoucherView>, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::list_vouchers(&self.fiscal, true)
    }

    /// All entries including void and reversal history, in creation order.
    pub fn list_journal_history(&self) -> Result<Vec<JournalVoucherView>, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::list_vouchers(&self.fiscal, false)
    }

    /// One entry's change history in changeset order.
    pub fn journal_history(
        &self,
        id: &aggountant_model::VoucherId,
    ) -> Result<Vec<JournalVoucherEvent>, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::voucher_history(&self.fiscal, id)
    }

    /// All current entries and evidence of one permanent document.
    pub fn journal_document(
        &self,
        document_id: &aggountant_model::DocumentId,
    ) -> Result<Option<JournalDocumentView>, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::read_document(&self.fiscal, document_id)
    }

    /// Current slot view by slot ID.
    pub fn journal_slot(
        &self,
        slot_id: &aggountant_model::SlotId,
    ) -> Result<Option<JournalSlotView>, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::read_slot_view(&self.fiscal, slot_id)
    }

    pub fn journal_slot_number_history(
        &self,
        slot_id: &aggountant_model::SlotId,
    ) -> Result<Vec<JournalNumberEvent>, LedgerError> {
        self.require_journal()?;
        store::voucher_numbering::slot_number_history(&self.fiscal, slot_id.as_str())
    }

    pub fn journal_number_history(
        &self,
        number: u64,
    ) -> Result<Vec<JournalNumberEvent>, LedgerError> {
        self.require_journal()?;
        store::voucher_numbering::number_history(&self.fiscal, number)
    }

    pub fn journal_number_series(&self) -> Result<Vec<JournalNumberSeriesEntry>, LedgerError> {
        self.require_journal()?;
        store::voucher_numbering::number_series(&self.fiscal)
    }

    /// Ordered live membership with snapshots and numbers for closing one period.
    pub fn period_close_preview(
        &self,
        period: &PeriodId,
    ) -> Result<PeriodClosePreview, LedgerError> {
        self.require_journal()?;
        store::voucher_numbering::period_close_preview(&self.fiscal, period)
    }

    /// Complete signed effect stream over every accepted journal entry
    /// (ordinary live/void and reversals) plus the live originals alone. A
    /// consumer adding all stream rows gets the live net; returns, field
    /// presence and source lists use `live` alone.
    pub fn journal_signed_effects(
        &self,
    ) -> Result<aggountant_domain::SignedEffectStream, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::collect_signed_effects(
            &self.fiscal,
            self.masterdata.vat_roles(),
            false,
        )
    }

    /// Signed effects of live ordinary originals alone.
    pub fn journal_live_signed_effects(
        &self,
    ) -> Result<aggountant_domain::SignedEffectStream, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::collect_signed_effects(
            &self.fiscal,
            self.masterdata.vat_roles(),
            true,
        )
    }

    /// Approval binding for a `Closing → Sealed` close: period predecessor and
    /// ordered live `(slot, entry snapshot, number)`.
    pub fn period_close_approval(
        &self,
        period: &PeriodId,
    ) -> Result<PeriodCloseApproval, LedgerError> {
        self.require_journal()?;
        store::voucher_numbering::period_close_approval(&self.fiscal, period)
    }

    /// Seal a Closing period on a journal home with the caller's approval. The
    /// close binds the exact ordered live membership atomically; no number is
    /// allocated, changed or released.
    pub fn seal_period_with_approval(
        &self,
        period: &PeriodId,
        authority: &ClosingAuthority,
        approval: &PeriodCloseApproval,
        change: &VoucherChangeMeta,
    ) -> Result<JournalPeriodChangeResult, LedgerError> {
        self.check_authority_period(period, authority)?;
        self.require_journal()?;
        store::voucher_numbering::seal_period_with_approval_request(
            &self.fiscal,
            period,
            authority,
            approval,
            change,
        )
    }

    /// Independently verify the journal store's content, changesets, replay,
    /// registry, keys, links, rejection log and checkpoint.
    pub fn verify_journal(&self) -> Result<JournalVerifyReport, LedgerError> {
        self.require_journal()?;
        store::voucher_journal::verify_journal_store(&self.fiscal)
    }

    /// Read the active chart and fiscal calendar for an offline voucher proposal,
    /// without running store migrations, seeding masterdata or opening the PII store.
    pub fn voucher_proposal_context(home: &Path) -> Result<VoucherProposalContext, LedgerError> {
        let masterdata = GitMasterDataRefStore::open(&home.join("masterdata"))?;
        let fiscal = SqliteFiscalStore::open_read_only(&home.join("fiscal.sqlite"))?;
        let chart_version = masterdata.chart_version()?;
        let vat_roles = masterdata.vat_roles().resolve(&chart_version)?.clone();
        Ok(VoucherProposalContext {
            chart: masterdata.list_accounts()?,
            chart_version,
            vat_roles,
            calendar: fiscal.fiscal_calendar()?,
            fiscal,
        })
    }

    /// Verify that the PII store's tables can be read without loading any rows.
    pub fn check_pii_snapshot(conn: &rusqlite::Connection) -> Result<(), LedgerError> {
        SqlitePiiStore::check_snapshot(conn)
    }

    /// Validate the active chart and VAT roles using the ordinary masterdata reader.
    pub fn check_masterdata(home: &Path) -> Result<(), LedgerError> {
        GitMasterDataRefStore::open(&home.join("masterdata")).map(|_| ())
    }

    // --- F7 employee master-data (PII-isolated, encrypted store) ----------

    /// Insert or replace an employee's master data (F7 mutation). PII lands only in
    /// the encrypted store, never in git.
    pub fn upsert_employee(&self, state: &EmployeeState) -> Result<(), LedgerError> {
        self.pii.upsert(state)
    }

    /// Read an employee's master data. `EMPLOYEE_NOT_FOUND` if unknown — the
    /// durable master-data read the RF4 Run performs at every effect (M4).
    pub fn get_employee(&self, employee_id: &str) -> Result<EmployeeState, LedgerError> {
        self.pii
            .get(employee_id)?
            .ok_or_else(|| LedgerError::EmployeeNotFound(employee_id.to_string()))
    }

    /// List known employee ids (non-PII).
    pub fn list_employees(&self) -> Result<Vec<String>, LedgerError> {
        self.pii.list_ids()
    }

    /// Record an employee's earnings for `tax_year` **once per `natural_key`** and
    /// return the new year-to-date gross **for that tax year** (the RF4 record effect
    /// calls this with the pay run's tax year + natural key once the voucher seals).
    /// Year-scoped: a 2027 pay run accumulates on its own year, never onto 2026.
    /// Idempotent: a retry with the same key is a no-op, so a crash between the seal
    /// and the advance can neither double- nor under-count.
    pub fn accumulate_ytd(
        &self,
        employee_id: &str,
        tax_year: i32,
        natural_key: &str,
        add: &Money,
    ) -> Result<Money, LedgerError> {
        self.pii
            .accumulate_ytd(employee_id, tax_year, natural_key, add)
    }

    /// An employee's year-to-date gross for `tax_year`, derived from the earnings
    /// ledger (zero for a year with no recorded earnings). `EMPLOYEE_NOT_FOUND` if the
    /// employee is unknown.
    pub fn ytd_gross(&self, employee_id: &str, tax_year: i32) -> Result<Money, LedgerError> {
        self.pii.ytd_gross(employee_id, tax_year)
    }

    /// List the chart of accounts (F7 read). `_at` is accepted for the
    /// `chart list --active-at` surface; S1 has a single chart version.
    pub fn chart_list(
        &self,
        _at: Option<aggountant_model::Date>,
    ) -> Result<Vec<Account>, LedgerError> {
        self.masterdata.list_accounts()
    }

    pub fn chart_version(&self) -> Result<String, LedgerError> {
        self.masterdata.chart_version()
    }

    /// The exact company-chart VAT role table loaded from git-native masterdata.
    pub fn vat_role_table(&self) -> &aggountant_domain::VatAccountRoleTable {
        self.masterdata.vat_roles()
    }

    /// The bank and tax accounts VAT is paid and refunded through, by exact chart
    /// version; empty in a home whose masterdata has no settlement role file.
    pub fn settlement_role_table(&self) -> &aggountant_domain::SettlementAccountRoleTable {
        self.masterdata.settlement_roles()
    }

    /// Derive period VAT figures under the exact company-chart role snapshots loaded
    /// from git-native masterdata. Unknown, inactive, or incomplete roles fail closed.
    pub fn derive_vat_filing_figures(
        &self,
        period: &aggountant_model::PeriodId,
        vouchers: &[VoucherBody],
    ) -> Result<aggountant_domain::DerivedVatFigures, LedgerError> {
        Ok(aggountant_domain::derive_filing_figures_with_role_table(
            period,
            vouchers,
            self.masterdata.vat_roles(),
        )?)
    }

    /// Project one approved draft exactly as filing will read it after this ledger seals
    /// it under the active company chart.
    pub fn draft_deductible_vat(
        &self,
        draft: &VoucherDraft,
        chart_version: &str,
    ) -> Result<Money, LedgerError> {
        Ok(aggountant_domain::draft_deductible_vat_with_role_table(
            draft,
            chart_version,
            self.masterdata.vat_roles(),
        )?)
    }

    /// Store an artifact blob (F8), returning its content address (`sha256`).
    pub fn attach_artifact(&self, plaintext: &[u8]) -> Result<Hash, LedgerError> {
        self.artifact.put(plaintext)
    }

    /// Whether an artifact with this content address is stored.
    pub fn artifact_exists(&self, addr: &Hash) -> Result<bool, LedgerError> {
        self.artifact.exists(addr)
    }

    /// The sealed vouchers whose attachment is one of `wanted`, by attachment,
    /// in one pass over the fiscal store: an expense-claim draft asks it for
    /// every receipt it holds, to find a receipt that is already booked.
    pub fn vouchers_attaching(
        &self,
        wanted: &std::collections::BTreeSet<Hash>,
    ) -> Result<std::collections::BTreeMap<Hash, Vec<u64>>, LedgerError> {
        let mut found: std::collections::BTreeMap<Hash, Vec<u64>> = Default::default();
        if wanted.is_empty() {
            return Ok(found);
        }
        if self.fiscal.is_journal() {
            let path = self.fiscal.require_journal_path()?;
            let _file_lock = store::voucher_journal::JournalLock::acquire(&path)?;
            let mut guard = self.fiscal.conn.lock().unwrap();
            store::voucher_journal::recover_checkpoint(&guard, &path)?;
            let tx = guard.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
            let mut rows_by_doc: std::collections::BTreeMap<String, Vec<(u64, String, u64)>> =
                Default::default();
            {
                let mut stmt = tx.prepare(
                    "SELECT r.id, r.document_id, s.number, r.content_seq
                     FROM voucher_registry r
                     JOIN voucher_slot s ON s.slot_id = r.slot_id
                     WHERE r.state = 'live'
                     ORDER BY r.document_id, s.number, r.id",
                )?;
                let rows = stmt
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, i64>(2)? as u64,
                            r.get::<_, i64>(3)? as u64,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                for (entry_id, document_id, number, content_seq) in rows {
                    rows_by_doc.entry(document_id).or_default().push((
                        number,
                        entry_id,
                        content_seq,
                    ));
                }
            }
            for (_document_id, parts) in rows_by_doc {
                let mut matched: std::collections::BTreeSet<Hash> = Default::default();
                for (_number, entry_id, content_seq) in &parts {
                    let content = store::voucher_journal::read_content_opt(&tx, *content_seq)?
                        .ok_or_else(|| {
                            LedgerError::Store(format!(
                                "registry {entry_id} points at missing content {content_seq}"
                            ))
                        })?;
                    let body = store::voucher_journal::read_v2_body(&content)?;
                    if let Some(hash) = body.draft().attachment_ref() {
                        if wanted.contains(&hash) {
                            matched.insert(hash);
                        }
                    }
                    for evidence in store::voucher_journal::read_evidence_for_entry(&tx, entry_id)?
                    {
                        if let Ok(hash) = Hash::parse_hex(&evidence.evidence_hash) {
                            if wanted.contains(&hash) {
                                matched.insert(hash);
                            }
                        }
                    }
                }
                if !matched.is_empty() {
                    for hash in matched {
                        let numbers = found.entry(hash).or_default();
                        for (number, _, _) in &parts {
                            if !numbers.contains(number) {
                                numbers.push(*number);
                            }
                        }
                        numbers.sort_unstable();
                    }
                }
            }
            tx.commit()?;
            return Ok(found);
        }
        let snapshot = self.fiscal.verification_snapshot()?;
        for stored in &snapshot.vouchers {
            let view = voucher_read::decode_view(stored)?;
            if let Some(hash) = view.body.attachment_ref().filter(|h| wanted.contains(h)) {
                found.entry(hash).or_default().push(view.number);
            }
        }
        Ok(found)
    }

    /// The content address [`Self::attach_artifact`] would return for these bytes,
    /// computed without storing them, so a preview can show and bind the exact
    /// draft a later seal attaches.
    pub fn artifact_address(&self, plaintext: &[u8]) -> Hash {
        store::fs_artifact::content_address(plaintext)
    }

    /// Dry-run validation (Ledger, no write): every posting account exists in the
    /// resolved chart version, and any referenced attachment is present.
    pub fn validate(&self, draft: &VoucherDraft) -> Result<ValidationReport, LedgerError> {
        let chart_version = self.masterdata.chart_version()?;
        for p in draft.postings() {
            if !self.masterdata.account_exists(&p.account)? {
                return Err(LedgerError::AccountNotFound(format!(
                    "account {} not in chart_version {}",
                    p.account, chart_version
                )));
            }
        }
        // F25 record-time mistag guard: refuse a generic band VAT code on an account
        // whose supply has a dedicated rate-class treatment that diverges on this date.
        aggountant_domain::check_vat_rate_class_mistag_with_role_table(
            self.masterdata.vat_roles(),
            &chart_version,
            draft.document_date(),
            draft.postings(),
        )?;
        if let Some(attachment) = draft.attachment_ref() {
            if !self.artifact.exists(&attachment)? {
                return Err(LedgerError::ArtifactNotFound(attachment.to_hex()));
            }
        }
        let warnings = self.untagged_vat_warnings(draft, &chart_version)?;
        Ok(ValidationReport {
            ok: true,
            chart_version,
            posting_count: draft.postings().len(),
            currency: draft.currency().as_str().to_string(),
            attachment_present: draft.attachment_ref().is_some(),
            warnings,
        })
    }

    /// Whether sealing `draft` from a source event under `natural_key` would replay
    /// an existing voucher: the key already sealed the same request with the same
    /// source fingerprint. Read-only; a caller uses it to let an exact retry of a
    /// voucher sealed under an earlier rule through to the replay.
    pub fn source_seal_would_replay(
        &self,
        draft: &VoucherDraft,
        natural_key: &str,
        source_fingerprint: &str,
    ) -> Result<bool, LedgerError> {
        if self.fiscal.is_journal() {
            let state = {
                let guard = self.fiscal.conn.lock().unwrap();
                store::voucher_process::proposal_key_state(&guard, natural_key)?
            };
            let Some(state) = state else {
                return Ok(false);
            };
            let incoming = self.draft_request_hash(draft)?;
            let original = voucher_request_hash(&state.original_draft)?;
            return Ok(incoming == original
                && state.source_fingerprint.as_deref() == Some(source_fingerprint));
        }
        let Some(existing) = self.fiscal.read_voucher_by_natural_key(natural_key)? else {
            return Ok(false);
        };
        Ok(
            existing.provenance.request_hash == self.draft_request_hash(draft)?
                && existing.provenance.source_fingerprint.as_deref() == Some(source_fingerprint),
        )
    }

    /// Dry-run of `seal(draft, natural_key)` as the `voucher seal` command issues
    /// it (no source fingerprint, no closing authority): [`Self::validate`], then
    /// the checks `commit` makes, in its order. A key that already sealed the same
    /// request is a `NATURAL_KEY_ALREADY_SEALED` warning, because the seal replays
    /// harmlessly (even into a period closed since); a key bound to different
    /// content is refused with `IDEMPOTENCY_KEY_REUSE`. An unused key is checked
    /// against the fiscal calendar and period state. Nothing is written, not even a
    /// rejection record: a dry-run is not a refused write.
    pub fn validate_seal(
        &self,
        draft: &VoucherDraft,
        natural_key: &str,
    ) -> Result<ValidationReport, LedgerError> {
        let mut report = self.validate(draft)?;
        let existing_number = if self.fiscal.is_journal() {
            let state = {
                let guard = self.fiscal.conn.lock().unwrap();
                store::voucher_process::proposal_key_state(&guard, natural_key)?
            };
            match state {
                None => {
                    let gate = PeriodGate {
                        posting_date: draft.posting_date(),
                        authority: None,
                        corrects_vat_period: draft.corrects_vat_period(),
                    };
                    if let Some(refusal) = self.fiscal.posting_gate_refusal(&gate)? {
                        return Err(refusal);
                    }
                    None
                }
                Some(state) => {
                    let request_hash = voucher_request_hash(draft)?;
                    let existing_request = voucher_request_hash(&state.original_draft)?;
                    let current = state
                        .current_entries
                        .first()
                        .map(|e| format!("{} ({})", e.id, e.number))
                        .unwrap_or_else(|| "none".to_string());
                    if existing_request != request_hash {
                        return Err(LedgerError::IdempotencyKeyReuse(format!(
                            "natural_key {natural_key:?} already sealed document {} (current live                              entries: {current}) with different content; use a fresh natural_key                              for a new voucher",
                            state.document_id
                        )));
                    }
                    if let Some(fingerprint) = &state.source_fingerprint {
                        return Err(LedgerError::IdempotencyKeyReuse(format!(
                            "natural_key {natural_key:?} already sealed document {} from a source                              event (source fingerprint {fingerprint:?}; current live entries:                              {current}); do not seal it again under a new natural_key",
                            state.document_id
                        )));
                    }
                    if state.current_entries.is_empty() {
                        return Err(LedgerError::IdempotencyKeyReuse(format!(
                            "natural_key {natural_key:?} already sealed document {}, whose current                              live entries are none (retired); do not post it again",
                            state.document_id
                        )));
                    }
                    state.current_entries.first().map(|e| e.number)
                }
            }
        } else {
            seal_replay_or_check_period(&self.fiscal, draft, natural_key)?
        };
        let Some(number) = existing_number else {
            return Ok(report);
        };
        report.warnings.push(ValidationWarning {
            code: "NATURAL_KEY_ALREADY_SEALED",
            posting_index: None,
            account: None,
            voucher_number: Some(number),
            message: format!(
                "natural_key {natural_key:?} already sealed voucher #{number} with this same \
                 content; `voucher seal` will return that voucher with replayed=true and \
                 write nothing new"
            ),
        });
        Ok(report)
    }

    fn untagged_vat_warnings(
        &self,
        draft: &VoucherDraft,
        chart_version: &str,
    ) -> Result<Vec<ValidationWarning>, LedgerError> {
        // A chart without VAT roles has no VAT accounts to warn about.
        let Ok(roles) = self.masterdata.vat_roles().resolve(chart_version) else {
            return Ok(Vec::new());
        };
        let kinds: std::collections::HashMap<String, aggountant_model::AccountKind> = self
            .masterdata
            .list_accounts()?
            .into_iter()
            .map(|account| (account.id.as_str().to_string(), account.kind))
            .collect();
        // Checked as the body sealing would produce. A draft whose VAT code cannot be
        // resolved gets no warning here; deriving the return refuses it loudly.
        let body = VoucherBody::from_draft(draft, 1, chart_version.to_string())?;
        let settlement = self.masterdata.settlement_roles().resolve(chart_version);
        let Ok(classified) = aggountant_domain::classify_vat_account_postings(
            &body,
            roles,
            settlement,
            &|account: &str| kinds.get(account).copied(),
        ) else {
            return Ok(Vec::new());
        };
        Ok(classified
            .into_iter()
            .filter(|(_, _, class)| *class == aggountant_domain::VatAccountPostingClass::Untagged)
            .map(|(index, direction, _)| {
                let posting = &draft.postings()[index];
                let account = posting.account.as_str().to_string();
                // Without settlement roles a VAT payment or refund is flagged too, and
                // a VAT code on its base line would be wrong advice for it.
                let advice = if settlement.is_none()
                    && aggountant_domain::reduces_vat(direction, posting.side)
                {
                    format!(
                        "Chart {chart_version} has no settlement-account roles, so a VAT \
                         payment or refund cannot be told apart from a correction: run \
                         `aggountant home upgrade` (bundled chart) or give the bank and tax \
                         accounts the role in the company's own settlement-account-roles.json. \
                         A VAT payment or refund is then acknowledged at filing."
                    )
                } else {
                    "Put the VAT code on the line whose amount is the VAT base.".to_string()
                };
                ValidationWarning {
                    code: "VAT_POSTING_UNTAGGED",
                    posting_index: Some(index),
                    message: format!(
                        "posting {index} on VAT account {account} has no VAT code on this \
                         voucher; the VAT return will leave it out. {advice}"
                    ),
                    account: Some(account),
                    voucher_number: None,
                }
            })
            .collect())
    }

    /// The canonical request identity Ledger uses for idempotency comparisons.
    /// A stateless approval binds this value instead of inventing a second draft codec.
    pub fn draft_request_hash(&self, draft: &VoucherDraft) -> Result<String, LedgerError> {
        voucher_request_hash(draft)
    }

    /// Seal a voucher: the atomic Ledger commit (F5). Refused writes are logged
    /// (O-25) before the error is returned (ADR-1 guardrail 1). Idempotent on
    /// `natural_key` — a repeat seal replays the existing voucher.
    pub fn seal(
        &self,
        draft: &VoucherDraft,
        req: &SealRequest,
    ) -> Result<SealedVoucher, LedgerError> {
        self.seal_with_provenance(draft, req, None, None, None)
    }

    /// Seal a voucher originating from an external source event.
    ///
    /// The source fingerprint is compared independently from the projected draft's
    /// `request_hash`. Reusing a `natural_key` with changed source facts is refused
    /// even when assignment overrides make the resulting voucher byte-identical.
    /// Exact retries replay normally. The fingerprint is provenance metadata and is
    /// deliberately outside the fiscal hash preimage.
    pub fn seal_with_source_fingerprint(
        &self,
        draft: &VoucherDraft,
        req: &SealRequest,
        source_fingerprint: &str,
    ) -> Result<SealedVoucher, LedgerError> {
        self.seal_with_provenance(draft, req, None, Some(source_fingerprint), None)
    }

    /// Seal source-bound content only if the active chart still equals the version an
    /// external stateless approval covered. The check happens inside the Ledger write
    /// boundary; changed masterdata cannot silently produce a different approved body.
    pub fn seal_with_source_fingerprint_at_chart(
        &self,
        draft: &VoucherDraft,
        req: &SealRequest,
        source_fingerprint: &str,
        expected_chart_version: &str,
    ) -> Result<SealedVoucher, LedgerError> {
        self.seal_with_provenance(
            draft,
            req,
            None,
            Some(source_fingerprint),
            Some(expected_chart_version),
        )
    }

    /// Seal a voucher on behalf of a close-run, presenting its `ClosingAuthority`
    /// (ADR-6 §2). The period gate accepts a Closing-period write **only** when
    /// the token owns the period; a bare `--run-id` cannot reach this path (the
    /// token is non-serialisable and un-forgeable). Ordinary seals call
    /// [`Ledger::seal`], which passes `None`.
    pub fn seal_with_authority(
        &self,
        draft: &VoucherDraft,
        req: &SealRequest,
        authority: Option<&ClosingAuthority>,
    ) -> Result<SealedVoucher, LedgerError> {
        self.seal_with_provenance(draft, req, authority, None, None)
    }

    fn seal_with_provenance(
        &self,
        draft: &VoucherDraft,
        req: &SealRequest,
        authority: Option<&ClosingAuthority>,
        source_fingerprint: Option<&str>,
        expected_chart_version: Option<&str>,
    ) -> Result<SealedVoucher, LedgerError> {
        if self.fiscal.is_journal() {
            return self.seal_journal(
                draft,
                req,
                authority,
                source_fingerprint,
                expected_chart_version,
            );
        }
        let chart_version = self.masterdata.chart_version()?;
        let request_hash = self.draft_request_hash(draft)?;
        if expected_chart_version.is_some_and(|expected| expected != chart_version) {
            let err = LedgerError::ChartVersionChanged(format!(
                "approved chart_version {:?}, active chart_version {:?}",
                expected_chart_version.expect("checked Some"),
                chart_version
            ));
            return Err(self.refuse(err, &request_hash, req));
        }

        // Pre-commit validation. A failure here is a *refused write* → rejection
        // log, then surface the error (never a silent refusal).
        if let Err(err) = self.check_seal_content(draft, &req.policy_set.id, &chart_version, None) {
            return Err(self.refuse(err, &request_hash, req));
        }

        let provenance = StoredProvenance {
            actor: req.actor.clone(),
            natural_key: req.natural_key.clone(),
            request_hash: request_hash.clone(),
            source_fingerprint: source_fingerprint.map(str::to_owned),
            policy_set: req.policy_set.id.clone(),
            software_version: SOFTWARE_VERSION.to_string(),
            chart_version: chart_version.clone(),
            // Attempt time (not commit-order): captured before the writer lock.
            sealed_at: Instant::now().to_string(),
            sent_hash: None,
        };

        // The pure build step, invoked inside the fiscal transaction.
        let build = |number: u64, prev: &Hash| -> Result<BuiltVoucher, LedgerError> {
            let body = VoucherBody::from_draft(draft, number, chart_version.clone())?;
            let (canonical, hash) = aggountant_wire::seal_voucher(prev, &body)?;
            Ok(BuiltVoucher {
                body,
                canonical,
                hash,
            })
        };

        // A date may be governed by either its canonical month or a retained legacy
        // quarter. The store checks both rows in the seal transaction (ADR-6 §2).
        let gate = PeriodGate {
            posting_date: draft.posting_date(),
            authority,
            corrects_vat_period: draft.corrects_vat_period(),
        };

        match self.fiscal.commit(&provenance, &gate, &build)? {
            CommitResult::Sealed(v) => Ok(SealedVoucher::from_stored(v, false)),
            CommitResult::Replayed(v) => Ok(SealedVoucher::from_stored(v, true)),
            // The period-gate refusal was already recorded inside the fiscal
            // transaction (ADR-6 §2); surface it without a second rejection write.
            CommitResult::Refused(err) => Err(err),
            CommitResult::Conflict(c) => {
                // Same natural_key, changed projected or source content: refuse and
                // retain an audit record rather than silently replaying stale facts.
                let err = if c.source_conflict && c.existing_request_hash == request_hash {
                    LedgerError::IdempotencyKeyReuse(format!(
                        "natural_key {:?} already sealed voucher #{} with source fingerprint \
                         {:?}, incoming {:?}; projected voucher content is unchanged",
                        req.natural_key,
                        c.existing.number,
                        c.existing.provenance.source_fingerprint,
                        c.incoming_source_fingerprint
                    ))
                } else {
                    LedgerError::IdempotencyKeyReuse(format!(
                        "natural_key {:?} already sealed voucher #{} with a different \
                         request_hash (existing {}, incoming {request_hash})",
                        req.natural_key, c.existing.number, c.existing_request_hash
                    ))
                };
                Err(self.refuse(err, &request_hash, req))
            }
        }
    }

    fn seal_journal(
        &self,
        draft: &VoucherDraft,
        req: &SealRequest,
        authority: Option<&ClosingAuthority>,
        source_fingerprint: Option<&str>,
        expected_chart_version: Option<&str>,
    ) -> Result<SealedVoucher, LedgerError> {
        let chart_version = self.masterdata.chart_version()?;
        let request_hash = self.draft_request_hash(draft)?;
        if let Some(expected) = expected_chart_version {
            if expected != chart_version {
                let err = LedgerError::ChartVersionChanged(format!(
                    "approved chart_version {:?}, active chart_version {:?}",
                    expected, chart_version
                ));
                return Err(self.refuse_as(err, &request_hash, &req.actor));
            }
        }
        if let Err(err) = self.check_seal_content(draft, &req.policy_set.id, &chart_version, None) {
            return Err(self.refuse_as(err, &request_hash, &req.actor));
        }
        let key_material = format!(
            "seal\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
            req.natural_key,
            request_hash,
            source_fingerprint.unwrap_or(""),
            expected_chart_version.unwrap_or(""),
            req.actor
        );
        let digest = sha256_hex(key_material.as_bytes());
        let meta = VoucherChangeMeta {
            request_id: format!("seal-{}", &digest[..32]),
            actor: VoucherChangeActor {
                kind: "cli".into(),
                id: req.actor.clone(),
            },
            principal: req.actor.clone(),
            reason: format!("seal voucher under {}", req.natural_key),
        };
        let create = CreateVoucherRequest {
            change: meta,
            draft: draft.clone(),
            natural_keys: vec![req.natural_key.clone()],
            producer: "voucher".into(),
            policy_set: req.policy_set.clone(),
            source_fingerprint: source_fingerprint.map(str::to_owned),
        };
        let result = self.create_voucher_inner(&create, authority)?;
        let target = result
            .created
            .first()
            .or_else(|| result.entries.first())
            .or_else(|| result.retired.first())
            .ok_or_else(|| LedgerError::Store("journal seal returned no voucher entry".into()))?;
        let mut sealed = store::voucher_journal::read_sealed_voucher(&self.fiscal, &target.id)?
            .ok_or_else(|| {
                LedgerError::Store(format!(
                    "journal seal entry {} vanished from the store",
                    target.id
                ))
            })?;
        sealed.replayed = result.replayed;
        Ok(sealed)
    }

    /// The content checks a seal makes before its transaction: every account is
    /// in the chart, a VAT expansion matches the policy set and the role table, no
    /// VAT code is a rate-class mistag, and the attachment is stored (or is the
    /// `pending_artifact` the caller attaches before it seals).
    fn check_seal_content(
        &self,
        draft: &VoucherDraft,
        policy_set: &str,
        chart_version: &str,
        pending_artifact: Option<Hash>,
    ) -> Result<(), LedgerError> {
        for p in draft.postings() {
            if !self.masterdata.account_exists(&p.account)? {
                return Err(LedgerError::AccountNotFound(format!(
                    "account {} not in chart_version {}",
                    p.account, chart_version
                )));
            }
        }
        for expansion in draft.vat_expansions() {
            if expansion.policy_set() != policy_set {
                return Err(LedgerError::Model(
                    aggountant_model::ModelError::InvalidVatExpansion(format!(
                        "VAT expansion resolved policy_set {:?} differs from seal policy_set {:?}",
                        expansion.policy_set(),
                        policy_set
                    )),
                ));
            }
        }
        if !draft.vat_expansions().is_empty() {
            let candidate = VoucherBody::from_draft(
                &validation_draft_without_corrects(draft)?,
                1,
                chart_version.to_string(),
            )?;
            aggountant_domain::verify_vat_expansion_for_seal_with_role_table(
                &candidate,
                self.masterdata.vat_roles(),
            )
            .map_err(LedgerError::Statements)?;
        }
        // F25 record-time mistag guard: a generic band VAT code on an account whose
        // supply has a dedicated rate-class treatment that diverges on this date is a
        // refused write (logged, then surfaced — never a silent wrong-rate seal).
        aggountant_domain::check_vat_rate_class_mistag_with_role_table(
            self.masterdata.vat_roles(),
            chart_version,
            draft.document_date(),
            draft.postings(),
        )?;
        if let Some(attachment) = draft.attachment_ref() {
            if Some(attachment) != pending_artifact && !self.artifact.exists(&attachment)? {
                return Err(LedgerError::ArtifactNotFound(attachment.to_hex()));
            }
        }
        Ok(())
    }

    /// Record a refused write, then return the original error — or
    /// `AUDIT_UNAVAILABLE` if the rejection could not be persisted.
    fn refuse(&self, err: LedgerError, request_hash: &str, req: &SealRequest) -> LedgerError {
        self.refuse_as(err, request_hash, &req.actor)
    }

    fn refuse_as(&self, err: LedgerError, request_hash: &str, actor: &str) -> LedgerError {
        let rec = RejectionRecord {
            reason_code: err.error_code().to_string(),
            request_hash: request_hash.to_string(),
            actor: actor.to_string(),
            target: "fiscal:main".to_string(),
            note: err.to_string(),
        };
        self.record_refusal(err, &rec)
    }

    /// Persist `rec` for the refused write `err` and return `err`, or
    /// `AUDIT_UNAVAILABLE` if the record could not be written.
    fn record_refusal(&self, err: LedgerError, rec: &RejectionRecord) -> LedgerError {
        match self.fiscal.record_rejection(rec) {
            Ok(()) => err,
            Err(audit_err) => LedgerError::AuditUnavailable(format!(
                "failed to persist rejection for {}: {audit_err}",
                err.error_code()
            )),
        }
    }

    /// Record an attribution refusal caught in the Ledger layer (unknown voucher,
    /// or an effective year after the posting year) in the same append-only rejection
    /// log the store's in-lock refusals use, then return the original error — so
    /// *every* documented attribution guard is audited, not only the in-lock ones.
    fn refuse_attribution(
        &self,
        err: LedgerError,
        request_hash: &str,
        voucher_number: u64,
        actor: &str,
    ) -> LedgerError {
        let rec = RejectionRecord {
            reason_code: err.error_code().to_string(),
            request_hash: request_hash.to_string(),
            actor: actor.to_string(),
            target: format!("fiscal:attribution:{voucher_number}"),
            note: err.to_string(),
        };
        match self.fiscal.record_rejection(&rec) {
            Ok(()) => err,
            Err(audit_err) => LedgerError::AuditUnavailable(format!(
                "failed to persist rejection for {}: {audit_err}",
                err.error_code()
            )),
        }
    }

    pub fn rejection_count(&self) -> Result<u64, LedgerError> {
        self.fiscal.rejection_count()
    }

    /// The authoritative state of a period (`period show`; ADR-6 §6 derived view).
    /// A period that never transitioned reads back `Open` and unowned.
    pub fn period_view(&self, period: &PeriodId) -> Result<PeriodView, LedgerError> {
        Ok(row_to_view(self.fiscal.read_period(&period.to_string())?))
    }

    /// The sealed vouchers whose `posting_date` maps to `period` (ADR-6 §2 period
    /// mapping), strict-decoded from their canonical bytes. The read path for
    /// deriving a period's VAT aggregates (issue `vat-figures-from-sealed-ledger`):
    /// the figures a filing reports must be reproducible from the sealed ledger,
    /// not merely trusted from CLI input. Uses the same consistent snapshot as
    /// `verify`, so a concurrent seal cannot yield a torn read.
    pub fn period_vouchers(&self, period: &PeriodId) -> Result<Vec<VoucherBody>, LedgerError> {
        Ok(self.snapshot()?.period_vouchers(period))
    }

    /// The sealed vouchers whose VAT belongs to the return of `period`
    /// ([`VoucherBody::in_vat_period`]): the period's own vouchers that correct no
    /// earlier return, and the vouchers of later periods sealed as corrections to
    /// this one. This, not [`Ledger::period_vouchers`], is what a VAT return and
    /// its reconciliation are derived from.
    pub fn vat_period_vouchers(&self, period: &PeriodId) -> Result<Vec<VoucherBody>, LedgerError> {
        Ok(self.snapshot()?.vat_period_vouchers(period))
    }

    /// The vouchers sealed as corrections to `period`'s VAT return after `cutoff`.
    /// With the instant the return in force was fixed as the cutoff, these are the
    /// corrections no filing covers: the return in force is short of the books and
    /// a replacement return is due. The caller supplies the cutoff because the
    /// Ledger knows when a filing was recorded, not when its figures were fixed,
    /// and a filing can be recorded long after it was sent. Seal times are wall
    /// clock readings, so this is only for a filing that records nothing else
    /// about what it covered (a manual one): a stepped clock can misplace a
    /// correction sealed close to the cutoff.
    pub fn vat_corrections_sealed_after(
        &self,
        period: &PeriodId,
        cutoff: Instant,
    ) -> Result<Vec<u64>, LedgerError> {
        self.snapshot()?
            .vat_corrections_sealed_after(period, cutoff)
    }

    /// Read one sealed voucher from one consistent fiscal snapshot. The canonical
    /// body is strict-decoded and checked against the row number, duplicated chart
    /// version, stored hash and separate provenance metadata. This is a local record
    /// integrity check, not a claim that the full chain was verified.
    pub fn voucher(&self, number: u64) -> Result<VoucherView, LedgerError> {
        if number == 0 {
            return Err(LedgerError::InvalidVoucherRead(
                "voucher number must be a positive integer, got 0".into(),
            ));
        }
        if self.fiscal.is_journal() {
            return self.snapshot()?.voucher(number);
        }
        let stored = self.fiscal.read_voucher(number)?.ok_or_else(|| {
            LedgerError::VoucherNotFound(format!("no sealed voucher exists with number {number}"))
        })?;
        voucher_read::decode_view(&stored)
    }

    /// List sealed vouchers from one consistent fiscal snapshot, ordered by voucher
    /// number and bounded to at most 100 returned rows. Attachment and inclusive
    /// posting-date filters use AND semantics. Every stored voucher is strict-decoded
    /// before a result is returned, so corruption cannot become partial success.
    pub fn list_vouchers(&self, query: &VoucherListQuery) -> Result<VoucherListView, LedgerError> {
        voucher_read::validate_query(query)?;
        if self.fiscal.is_journal() {
            let mut entries = self.list_journal_live()?;
            entries.sort_by_key(|view| view.number.unwrap_or(u64::MAX));
            let mut matches = Vec::with_capacity(query.limit.saturating_add(1));
            for view in &entries {
                let VoucherEntryBodyView::Ordinary(body) = &view.body else {
                    continue;
                };
                let attachment_matches = query
                    .attachment_ref
                    .is_none_or(|wanted| body.attachment_ref() == Some(wanted));
                let date_matches = match (query.posting_from, query.posting_to) {
                    (Some(from), Some(to)) => {
                        let date = body.posting_date();
                        from <= date && date <= to
                    }
                    (None, None) => true,
                    _ => unreachable!("query validation requires paired date bounds"),
                };
                if attachment_matches && date_matches && matches.len() <= query.limit {
                    matches.push(VoucherSummary {
                        number: view.number.unwrap_or(0),
                        voucher_hash: view.content_hash.clone(),
                        document_date: body.document_date(),
                        posting_date: body.posting_date(),
                        attachment_ref: body.attachment_ref(),
                        match_status: "possible_source_match",
                    });
                }
            }
            let truncated = matches.len() > query.limit;
            matches.truncate(query.limit);
            return Ok(VoucherListView {
                count: matches.len(),
                truncated,
                order: "number_asc",
                vouchers: matches,
            });
        }
        let snapshot = self.fiscal.verification_snapshot()?;
        // `verification_snapshot` returns voucher rows in number ASC order.
        let mut matches = Vec::with_capacity(query.limit.saturating_add(1));
        for stored in &snapshot.vouchers {
            let view = voucher_read::decode_view(stored)?;
            let attachment_matches = query
                .attachment_ref
                .is_none_or(|wanted| view.body.attachment_ref() == Some(wanted));
            let date_matches = match (query.posting_from, query.posting_to) {
                (Some(from), Some(to)) => {
                    let date = view.body.posting_date();
                    from <= date && date <= to
                }
                (None, None) => true,
                _ => unreachable!("query validation requires paired date bounds"),
            };
            if attachment_matches && date_matches && matches.len() <= query.limit {
                // Retain only limit + 1 rows: the extra row proves truthful
                // truncation while the loop continues strict-decoding every stored
                // body so later corruption cannot become partial success.
                matches.push(VoucherSummary {
                    number: view.number,
                    voucher_hash: view.voucher_hash,
                    document_date: view.body.document_date(),
                    posting_date: view.body.posting_date(),
                    attachment_ref: view.body.attachment_ref(),
                    match_status: "possible_source_match",
                });
            }
        }
        let truncated = matches.len() > query.limit;
        matches.truncate(query.limit);
        Ok(VoucherListView {
            count: matches.len(),
            truncated,
            order: "number_asc",
            vouchers: matches,
        })
    }

    /// First-class statement inputs for `year`, read from one consistent fiscal
    /// snapshot. `vouchers` contains sealed vouchers only; opening balances are
    /// separate domain data and never consume an in-band voucher number.
    pub fn fiscal_year_data(&self, year: i32) -> Result<FiscalYearData, LedgerError> {
        let snapshot = self.snapshot()?;
        self.fiscal_year_data_in(&snapshot, year)
    }

    /// [`Ledger::fiscal_year_data`] from an already read snapshot, so a
    /// computation that also reads voucher identities or period state takes all
    /// of them from one read of the books.
    pub fn fiscal_year_data_in(
        &self,
        snapshot: &BookSnapshot,
        year: i32,
    ) -> Result<FiscalYearData, LedgerError> {
        let calendar = snapshot.calendar();
        let fiscal_year = calendar.year(year)?;
        let effective_of: BTreeMap<u64, i32> = snapshot
            .attributions()
            .iter()
            .map(|a| (a.voucher_number, a.effective_year))
            .collect();
        let chart = self.chart_list(None)?;
        let active_chart_version = self.chart_version()?;
        let active_kinds: BTreeMap<String, AccountKind> = chart
            .iter()
            .map(|account| (account.id.as_str().to_string(), account.kind))
            .collect();
        let mut kinds_by_version: BTreeMap<String, BTreeMap<String, AccountKind>> = BTreeMap::new();
        let mut retained_earnings: Option<AccountId> = None;

        let mut vouchers = Vec::new();
        let mut prior_signed: BTreeMap<String, Decimal> = BTreeMap::new();
        let mut has_prior = false;
        let mut prior_vouchers: Vec<PriorVoucher<'_>> = Vec::new();
        for (stored, body) in snapshot.voucher_entries() {
            let posting_year = calendar.year_of(body.posting_date())?.year();
            let statement_year = effective_of
                .get(&stored.number)
                .copied()
                .unwrap_or(posting_year);
            // Resolve every statement-relevant voucher under its pinned immutable
            // snapshot. Additive/rename-only chart evolution is safe; a retired or
            // re-kinded touched account needs ADR-8's explicit mapping boundary.
            let mut source_kinds = None;
            if statement_year <= year {
                if !kinds_by_version.contains_key(body.chart_version()) {
                    let snapshot = self.masterdata.list_accounts_at(body.chart_version())?;
                    kinds_by_version.insert(
                        body.chart_version().to_string(),
                        snapshot
                            .into_iter()
                            .map(|account| (account.id.as_str().to_string(), account.kind))
                            .collect(),
                    );
                }
                let pinned = &kinds_by_version[body.chart_version()];
                for posting in body.postings() {
                    let source = pinned.get(posting.account.as_str());
                    let target = active_kinds.get(posting.account.as_str());
                    if source != target || source.is_none() {
                        return Err(LedgerError::MasterDataCorrupt(format!(
                            "account {} used by voucher {} is {:?} under pinned chart {} and \
                             {:?} under active chart {}; an explicit ExternalCutover opening \
                             balance with account_mapping_hash and live_period is required",
                            posting.account,
                            body.number(),
                            source,
                            body.chart_version(),
                            target,
                            active_chart_version
                        )));
                    }
                }
                source_kinds = Some(pinned);
            }
            if statement_year == year {
                if posting_year == year {
                    vouchers.push(body.clone());
                } else {
                    vouchers.push(redate_into_year(body, &fiscal_year)?);
                }
            } else if statement_year < year {
                has_prior = true;
                // Resolve semantics from the exact immutable snapshot pinned by the
                // voucher. A chart boundary additionally requires ADR-8's explicit
                // account mapping / live-period OpeningBalance bridge; equal-looking
                // account numbers are never mapped implicitly.
                let source_kinds = source_kinds.expect("prior voucher resolved above");
                let mut balance_sheet_only = true;
                for posting in body.postings() {
                    if posting.amount.currency() != &eur() {
                        return Err(LedgerError::Store(format!(
                            "opening balances are EUR-only, but voucher {} posts {}",
                            body.number(),
                            posting.amount.currency()
                        )));
                    }
                    let account = posting.account.as_str();
                    let kind = source_kinds.get(account).ok_or_else(|| {
                        LedgerError::AccountNotFound(format!(
                            "account {account} from chart_version {} cannot be resolved",
                            body.chart_version()
                        ))
                    })?;
                    // Classification is intentionally made under the voucher's pinned
                    // chart version (the exact snapshot checked above), not inferred
                    // from account-number ranges.
                    match kind {
                        AccountKind::Asset | AccountKind::Liability | AccountKind::Equity => {
                            *prior_signed.entry(account.to_string()).or_default() +=
                                posting.signed_amount();
                        }
                        AccountKind::Income | AccountKind::Expense => {
                            balance_sheet_only = false;
                            let retained = match &retained_earnings {
                                Some(account) => account,
                                None => retained_earnings.insert(retained_earnings_account(
                                    &active_chart_version,
                                    &chart,
                                )?),
                            };
                            *prior_signed
                                .entry(retained.as_str().to_string())
                                .or_default() += posting.signed_amount();
                        }
                    }
                }
                prior_vouchers.push(PriorVoucher {
                    stored,
                    accounts: body
                        .postings()
                        .iter()
                        .map(|posting| posting.account.as_str().to_string())
                        .collect(),
                    posting_date: body.posting_date(),
                    attributed: statement_year != posting_year,
                    balance_sheet_only,
                });
            }
        }

        // State safety depends on prior authoritative activity, not its net amount:
        // an offsetting/unbalanced-later history must not bypass the Y-1 seal gate.
        let opening_source = if has_prior {
            // Labels can skip a value after an 18-month year: the prior year comes from
            // the calendar, never from `year - 1`.
            let prior_fiscal_year = calendar.previous(&fiscal_year)?;
            let prior_year = prior_fiscal_year.year();
            let prior = snapshot
                .fiscal_years()
                .iter()
                .find(|row| row.year == prior_year);
            Some(match prior {
                Some(prior) if prior.state == FiscalYearState::Sealed => {
                    OpeningBalanceSource::PriorFiscalYear {
                        prior_year,
                        source_head_hash: prior.head_hash,
                        role_policy_hash: statement_account_roles_hash(),
                    }
                }
                _ => match boundary_cutover(
                    snapshot.periods(),
                    &prior_fiscal_year,
                    &fiscal_year,
                    &prior_vouchers,
                    &active_chart_version,
                )? {
                    Some(source) => source,
                    None => {
                        let state = prior.map_or("Open", |row| row.state.as_str());
                        return Err(LedgerError::PeriodNotSealed(format!(
                            "fiscal year {prior_year} is {state} — SealYear is required before \
                             opening {year}; only opening-balance vouchers (balance-sheet \
                             accounts only, dated {}, in a year never kept in aggountant) \
                             open {year} without it",
                            prior_fiscal_year.end()
                        )));
                    }
                },
            })
        } else {
            None
        };

        let opening_balance = if prior_signed.values().all(Decimal::is_zero) {
            None
        } else {
            let mut postings = Vec::new();
            for (account, signed) in prior_signed {
                if signed.is_zero() {
                    continue;
                }
                let (side, amount) = if signed > Decimal::ZERO {
                    (Side::Debit, signed)
                } else {
                    (Side::Credit, -signed)
                };
                postings.push(Posting {
                    account: AccountId::new(&account)?,
                    amount: Money::new(amount, eur()),
                    side,
                    vat_code: None,
                });
            }
            let source = opening_source.expect("nonzero prior fold has prior activity");
            Some(OpeningBalance::new(year, postings, source)?)
        };

        Ok(FiscalYearData {
            fiscal_year,
            opening_balance,
            vouchers,
        })
    }

    /// Sealed vouchers whose statement year is `year`. Opening balances are no
    /// longer spoofed into this collection; call [`Ledger::fiscal_year_data`] when
    /// building statements.
    pub fn year_vouchers(&self, year: i32) -> Result<Vec<VoucherBody>, LedgerError> {
        self.snapshot()?.year_vouchers(year)
    }

    /// The authoritative fiscal-year state (`fiscal-year show`; S6). A year that
    /// never sealed reads back `Open`.
    pub fn fiscal_year_view(&self, year: i32) -> Result<FiscalYearView, LedgerError> {
        let fiscal_year = self.fiscal_year(year)?;
        Ok(row_to_year_view(
            self.fiscal.read_fiscal_year(year)?,
            &fiscal_year,
        ))
    }

    /// The company's fiscal calendar: calendar years unless fiscal years have been
    /// defined (issue `non-calendar-fiscal-year`).
    pub fn fiscal_calendar(&self) -> Result<FiscalCalendar, LedgerError> {
        self.fiscal.fiscal_calendar()
    }

    /// The fiscal year labelled `year` (the calendar year it ends in);
    /// `FISCAL_YEAR_UNDEFINED` if no fiscal year ends in that calendar year.
    pub fn fiscal_year(&self, year: i32) -> Result<FiscalYear, LedgerError> {
        Ok(self.fiscal_calendar()?.year(year)?)
    }

    /// The fiscal year containing `date`.
    pub fn fiscal_year_of(&self, date: Date) -> Result<FiscalYear, LedgerError> {
        Ok(self.fiscal_calendar()?.year_of(date)?)
    }

    /// Define one fiscal year (issue `non-calendar-fiscal-year`): the first year of a
    /// company whose year is not the calendar year, or a change of fiscal year. Years
    /// after it continue as 12-month years. Definitions are append-only, and one that
    /// would move a sealed voucher to another fiscal year or change the dates of a
    /// year with recorded state is refused (`FISCAL_YEAR_CONFLICT`). The length rule
    /// of kirjanpitolaki 1:4 (at most 18 months) is enforced by [`FiscalYear::new`].
    /// Repeating an identical definition replays.
    pub fn define_fiscal_year(
        &self,
        start: Date,
        end: Date,
        actor: &str,
    ) -> Result<FiscalYearDefinitionView, LedgerError> {
        let year = FiscalYear::new(start, end)?;
        let (calendar, replayed) =
            match self
                .fiscal
                .define_fiscal_year(&FiscalYearDefinitionRequest {
                    year,
                    actor: actor.to_string(),
                })? {
                DefinitionResult::Recorded(calendar) => (calendar, false),
                DefinitionResult::Replayed(calendar) => (calendar, true),
            };
        Ok(FiscalYearDefinitionView {
            year: year.year(),
            start: year.start(),
            end: year.end(),
            months: year.months(),
            next_start: calendar.next(&year)?.start(),
            replayed,
        })
    }

    /// The [`close_package_hash`] for `year`, with the two ledger-derivable components
    /// recomputed from the year's **sealed vouchers** — derived from the ledger, not
    /// trusted from caller input (the `vat-figures-from-sealed-ledger` principle) — and
    /// the non-derivable `liitetiedot` component supplied by the caller.
    ///
    /// `compute_statements` and `tase_erittelyt` fold the same `fiscal_year_data` the
    /// close-year Run projects (sealed vouchers + separate opening data); the determined
    /// `liitetiedot`, by contrast, fold process-held asset/depreciation inputs that are
    /// **not** in the sealed ledger, so their hash must be passed in. This is meant to be
    /// called **during the close-year Run** — after the year's vouchers are sealed but
    /// while the fiscal year is still `Open` — to produce the value `SealYear` binds, so
    /// a sealed year attests the full close package (statements + `tase-erittelyt` +
    /// `liitetiedot`), not the statements alone.
    ///
    /// **Reproducibility is conditional, not intrinsic.** The result is stable only for
    /// the *same sealed vouchers under the same context*: `policy_set` is caller-passed,
    /// `chart_version` is read live from the current masterdata, and `kpa_policy_version`
    /// is a compile-time constant. A chart edit, a different policy id, or a binary
    /// upgrade all change the hash. Pinning that context at seal time and re-deriving it
    /// on the `verify` path (which also needs the process-held `liitetiedot_hash`
    /// persisted) is the process-layer follow-up recorded on the issue — do **not** read
    /// this as "any future recomputation of a sealed year reproduces the bound bytes".
    ///
    /// `liitetiedot_hash` must be a 64-char lowercase-hex sha256 digest.
    pub fn close_package_hash_for_year(
        &self,
        year: i32,
        policy_set: &str,
        liitetiedot_hash: &str,
    ) -> Result<String, LedgerError> {
        // Reject a malformed notes hash up front, before the (comparatively expensive)
        // voucher fold — `close_package_hash` re-checks it as the last line of defense.
        if !is_sha256_hex(liitetiedot_hash) {
            return Err(LedgerError::InvalidHash(format!(
                "close_package_hash_for_year: liitetiedot_hash must be 64 lowercase hex chars, \
                 got {liitetiedot_hash:?}"
            )));
        }
        let data = self.fiscal_year_data(year)?;
        let chart = self.chart_list(None)?;
        let provenance = StatementProvenance {
            chart_version: self.chart_version()?,
            policy_set: policy_set.to_string(),
            kpa_policy_version: kpa_policy_version().to_string(),
        };
        // Domain projection failures propagate with their own code preserved (the
        // `LedgerError::Statements` variant wraps `DomainError`, not a flattened string).
        let statements = compute_statements(
            &data.fiscal_year,
            data.opening_balance.as_ref(),
            &data.vouchers,
            &chart,
            kpa_policy(),
            provenance.clone(),
        )?;
        let erittelyt = tase_erittelyt(
            &data.fiscal_year,
            data.opening_balance.as_ref(),
            &data.vouchers,
            &chart,
            provenance,
        )?;
        close_package_hash(
            &statements.statements_hash(),
            &erittelyt.statements_hash(),
            liitetiedot_hash,
        )
    }

    /// Canonical close coverage for fiscal year `year`. A calendar year keeps its
    /// existing rule: an active monthly row selects all twelve months; otherwise
    /// retained legacy years use four quarters. Reopened `Open` remnants do not select
    /// a mode, so a year can deliberately switch only after all old coverage has been
    /// reopened. A fiscal year that is not a calendar year is closed by its months
    /// only; active quarter coverage inside it is refused rather than mapped.
    pub fn year_close_periods(&self, year: i32) -> Result<Vec<PeriodId>, LedgerError> {
        let snapshot = self.fiscal.verification_snapshot()?;
        snapshot::year_close_periods_from(&snapshot.calendar, &snapshot.periods, year)
    }

    /// `Effect::SealYear` — lock the fiscal `year` (S6). Verifies (inside the writer
    /// lock) that every selected subperiod is `Sealed`, CAS the year `Open → Sealed`,
    /// binds the approved `statements_hash` into the hash-chained year-lock event, and
    /// advances the authoritative row. Irreversible: a second seal fails the CAS
    /// (`PERIOD_TRANSITION_CONFLICT`); an unsealed subperiod fails with
    /// `PERIOD_NOT_SEALED`. Atomic against a concurrent voucher/period write.
    ///
    /// `assets` is the year's fixed-asset register. It is stored in the same
    /// transaction, and the next year's close opens from it, so it must continue the
    /// previous sealed year's register ([`AssetRegister::check_continues`]): a
    /// carried asset opens at exactly the value the previous year closed it at.
    pub fn seal_year(
        &self,
        year: i32,
        statements_hash: &str,
        assets: &AssetRegister,
        run_id: &str,
        actor: &str,
    ) -> Result<FiscalYearView, LedgerError> {
        // Derive the exact first-class inputs before taking the irreversible year lock.
        // If prior authoritative activity exists, this enforces that Y-1 is already
        // Sealed; a later close can never bind an opening position that a prior reopen
        // or late attribution could still change.
        let _ = self.fiscal_year_data(year)?;

        // The bound hash must be a well-formed sha256 hex digest — a sealed year's
        // `statements_hash` is the "what was approved == what was sealed" anchor, so
        // an empty/malformed value would make the binding meaningless.
        if !is_sha256_hex(statements_hash) {
            return Err(LedgerError::InvalidHash(format!(
                "seal_year: statements_hash must be 64 lowercase hex chars, got {statements_hash:?}"
            )));
        }
        assets.check_continues(self.opening_asset_register(year)?.as_ref())?;
        let asset_register_json = serde_json::to_string(assets)
            .map_err(|e| LedgerError::Store(format!("asset register does not serialize: {e}")))?;
        let subperiods: Vec<String> = self
            .year_close_periods(year)?
            .into_iter()
            .map(|period| period.to_string())
            .collect();
        let row = self
            .fiscal
            .transition_fiscal_year(&FiscalYearTransitionRequest {
                year,
                from: FiscalYearState::Open,
                to: FiscalYearState::Sealed,
                required_sealed_periods: subperiods,
                statements_hash: Some(statements_hash.to_string()),
                asset_register_json: Some(asset_register_json),
                run_id: run_id.to_string(),
                actor: actor.to_string(),
            })?;
        Ok(row_to_year_view(row, &self.fiscal_year(year)?))
    }

    /// The fixed-asset register stored when `year` was sealed. `None` for an open
    /// year and for a year sealed before registers were stored.
    pub fn asset_register(&self, year: i32) -> Result<Option<AssetRegister>, LedgerError> {
        self.fiscal
            .read_asset_register_json(year)?
            .map(|json| {
                serde_json::from_str(&json).map_err(|e| {
                    LedgerError::Store(format!("asset register of {year} is unreadable: {e}"))
                })
            })
            .transpose()
    }

    /// The register the close of `year` opens its assets from: the previous fiscal
    /// year's, when that year was sealed with one. `None` means the home has no
    /// register for `year` to continue, and its close starts one from its input.
    pub fn opening_asset_register(&self, year: i32) -> Result<Option<AssetRegister>, LedgerError> {
        let calendar = self.fiscal_calendar()?;
        match calendar.previous(&calendar.year(year)?) {
            Ok(previous) => self.asset_register(previous.year()),
            // No fiscal year before the first defined one.
            Err(_) => Ok(None),
        }
    }

    /// Attribute a sealed voucher to the **statement year** its postings belong to
    /// (issue `closeyear-adjustment-attribution`). A year-end adjustment
    /// (poistot/jaksotukset/D7) posts to the *next open* period under A10 — the
    /// closing year's quarters are already Sealed — yet must affect the *closing*
    /// year's tuloslaskelma/tase. This binding is what makes `fiscal_year_data` (and
    /// therefore `compute_statements` / `close_package_hash_for_year`) fold the
    /// adjustment into the closing year rather than the calendar year it posts in.
    ///
    /// It is meant to be called **during the close-year Run**, after the adjustment
    /// voucher is sealed and *before* `seal_year` binds the statements — the target
    /// year must still be `Open`. Guards, each refused with an audited rejection:
    ///
    /// - the voucher must be sealed (`VOUCHER_NUMBER_TAKEN` if unknown — reusing the
    ///   "this number is not a live sealed voucher" code);
    /// - `effective_year` must not be *after* the voucher's posting year
    ///   (`PERIOD_TRANSITION_CONFLICT`) — an adjustment attributes an earlier or the
    ///   same statement year, never pulls a voucher into a future year's result;
    /// - neither the target year nor any later year may be `Sealed`
    ///   (`PERIOD_TRANSITION_CONFLICT`) — a sealed year's `statements_hash` is bound
    ///   and must not gain a late voucher or a changed opening;
    /// - attribution is immutable: re-attributing a voucher to a *different* year is
    ///   `IDEMPOTENCY_KEY_REUSE`, while a repeat to the *same* year replays.
    ///
    /// Under the single-user trusted model this takes a bare `run_id`/`actor` like
    /// [`Ledger::seal_year`] (no capability token); the reviewer-identity / signing
    /// question is a multi-user concern recorded in `multi-user-considerations`.
    pub fn attribute_adjustment(
        &self,
        voucher_number: u64,
        effective_year: i32,
        run_id: &str,
        actor: &str,
    ) -> Result<AdjustmentAttributionView, LedgerError> {
        if self.fiscal.is_journal() {
            return store::voucher_year::apply_attribution_number(
                &self.fiscal,
                voucher_number,
                effective_year,
                run_id,
                actor,
            );
        }
        // Deterministic audit key so a repeated refusal is distinguishable in the
        // append-only rejection log (bound into every rejection this call produces).
        let request_hash = sha256_hex(
            format!("attribution\0{voucher_number}\0{effective_year}\0{run_id}").as_bytes(),
        );
        // The voucher must be a live sealed record; read it to bound the effective
        // year by its posting year (a sealed voucher is immutable, so reading it
        // outside the attribute writer lock cannot race). A missing voucher is a
        // refused, audited write — not a bare error.
        let stored = match self.fiscal.read_voucher(voucher_number)? {
            Some(v) => v,
            None => {
                let err = LedgerError::VoucherNotFound(format!(
                    "cannot attribute voucher {voucher_number}: no such sealed voucher"
                ));
                return Err(self.refuse_attribution(err, &request_hash, voucher_number, actor));
            }
        };
        let body = aggountant_wire::decode_voucher_body(&stored.canonical)?;
        let posting_year = self.fiscal_year_of(body.posting_date())?.year();
        if effective_year > posting_year {
            let err = LedgerError::PeriodTransitionConflict(format!(
                "cannot attribute voucher {voucher_number} (posted in {posting_year}) to a later \
                 statement year {effective_year}: an adjustment belongs to an earlier or the same \
                 year, never a future one"
            ));
            return Err(self.refuse_attribution(err, &request_hash, voucher_number, actor));
        }
        // The target is a fiscal-year label; it must name a year that exists, or the
        // voucher would leave its own year's statements without entering any other.
        if let Err(error) = self.fiscal_year(effective_year) {
            return Err(self.refuse_attribution(error, &request_hash, voucher_number, actor));
        }
        let result = self.fiscal.attribute_adjustment(&AttributionRequest {
            voucher_number,
            effective_year,
            run_id: run_id.to_string(),
            actor: actor.to_string(),
            request_hash,
        })?;
        let (row, replayed) = match result {
            AttributionResult::Recorded(a) => (a, false),
            AttributionResult::Replayed(a) => (a, true),
        };
        Ok(attribution_to_view(row, replayed))
    }

    /// Attribute one exact live journal entry snapshot to a statement year.
    pub fn attribute_journal_voucher(
        &self,
        req: &JournalAttributionRequest,
    ) -> Result<JournalAttributionOutcome, LedgerError> {
        self.require_journal()?;
        store::voucher_year::apply_attribution_snapshot(&self.fiscal, req)
    }

    /// The statement year a voucher is attributed to, or `None` if it carries no
    /// attribution (its statement year is then its `posting_date` year). Read side of
    /// [`Ledger::attribute_adjustment`].
    pub fn adjustment_attribution(
        &self,
        voucher_number: u64,
    ) -> Result<Option<AdjustmentAttributionView>, LedgerError> {
        Ok(self
            .fiscal
            .verification_snapshot()?
            .attributions
            .into_iter()
            .find(|a| a.voucher_number == voucher_number)
            .map(|a| attribution_to_view(a, false)))
    }

    /// Every voucher attributed to statement `year`, in attribution order — the
    /// adjustments `fiscal_year_data(year)` folds in over and above the year's own
    /// posting-dated vouchers.
    pub fn adjustment_attributions_for_year(
        &self,
        year: i32,
    ) -> Result<Vec<AdjustmentAttributionView>, LedgerError> {
        Ok(self
            .fiscal
            .verification_snapshot()?
            .attributions
            .into_iter()
            .filter(|a| a.effective_year == year)
            .map(|a| attribution_to_view(a, false))
            .collect())
    }

    /// The natural keys of vouchers attributed to statement year `year`, and the
    /// `(number, natural key)` rows sealed under `prefix` with no attribution,
    /// read from one consistent snapshot. Each attributed voucher passes the same
    /// local record check `voucher(number)` makes, so a corrupt attributed voucher
    /// refuses here instead of being silently left out of the year's plan.
    pub fn close_year_voucher_keys(
        &self,
        year: i32,
        prefix: &str,
    ) -> Result<CloseYearVoucherKeys, LedgerError> {
        let snapshot = self.snapshot()?;
        snapshot.close_year_voucher_keys(year, prefix)
    }

    /// Sealed vouchers whose natural key starts with `prefix` and that carry no
    /// adjustment attribution, as `(voucher number, natural key)` in number order,
    /// read from one consistent fiscal snapshot. Lets a caller that seals and then
    /// attributes in two commits find a voucher whose attribution never happened.
    pub fn unattributed_vouchers_with_key_prefix(
        &self,
        prefix: &str,
    ) -> Result<Vec<(u64, String)>, LedgerError> {
        let snapshot = self.fiscal.verification_snapshot()?;
        let attributed: std::collections::BTreeSet<u64> = snapshot
            .attributions
            .iter()
            .map(|a| a.voucher_number)
            .collect();
        Ok(snapshot
            .vouchers
            .into_iter()
            .filter(|v| {
                v.provenance.natural_key.starts_with(prefix) && !attributed.contains(&v.number)
            })
            .map(|v| (v.number, v.provenance.natural_key))
            .collect())
    }

    /// `Effect::TransitionPeriod(Open → Closing)` — the first effect of a
    /// `close-period` Run (ADR-6 §2). Atomic CAS into the authoritative fiscal
    /// row in the seal's writer lock; binds the period to `run_id` and mints the
    /// non-serialisable [`ClosingAuthority`]. From this instant the Ledger refuses
    /// new vouchers into the period except against this token.
    pub fn begin_close(
        &self,
        period: &PeriodId,
        run_id: &str,
        actor: &str,
    ) -> Result<ClosingAuthority, LedgerError> {
        self.fiscal.transition_period(&TransitionRequest {
            period_id: period.to_string(),
            from: PeriodState::Open,
            to: PeriodState::Closing,
            run_id: run_id.to_string(),
            match_owner: false,
            require_unfiled: false,
            set_filed: false,
            replaces_filings: None,
            sent_hash: None,
            receipt_unique_identifier: None,
            receipt_accepted_timestamp: None,
            manual_channel: None,
            manual_evidence_ref: None,
            remote_status_evidence_ref: None,
            actor: actor.to_string(),
        })?;
        Ok(ClosingAuthority::mint(run_id.to_string(), period.clone()))
    }

    /// `Effect::SealPeriod(Closing → Sealed)` — locks the chain (ADR-6 §2). The
    /// presented `authority` must own the period; fiscal re-checks `owning_run_id`
    /// in the CAS, so a stale/foreign token is fenced (`VOUCHER_NOT_IN_RUN`).
    pub fn seal_period(
        &self,
        period: &PeriodId,
        authority: &ClosingAuthority,
        actor: &str,
    ) -> Result<PeriodView, LedgerError> {
        self.check_authority_period(period, authority)?;
        let row = self.fiscal.transition_period(&TransitionRequest {
            period_id: period.to_string(),
            from: PeriodState::Closing,
            to: PeriodState::Sealed,
            run_id: authority.run_id().to_string(),
            match_owner: true,
            require_unfiled: false,
            set_filed: false,
            replaces_filings: None,
            sent_hash: None,
            receipt_unique_identifier: None,
            receipt_accepted_timestamp: None,
            manual_channel: None,
            manual_evidence_ref: None,
            remote_status_evidence_ref: None,
            actor: actor.to_string(),
        })?;
        Ok(row_to_view(row))
    }

    /// `Closing → Open` — the owning close-run's rejection. A rejected close means
    /// "not ready yet": the period returns to `Open` so it takes vouchers again and
    /// a new close can start. Only the run that owns the Closing period can take
    /// this edge; fiscal re-checks `owning_run_id` in the CAS, so a stale or foreign
    /// token is fenced (`VOUCHER_NOT_IN_RUN`) and the refusal is logged. Vouchers
    /// sealed into the period while it was Closing stay sealed: they are ordinary
    /// vouchers of an Open period afterwards.
    pub fn reject_close(
        &self,
        period: &PeriodId,
        authority: &ClosingAuthority,
        actor: &str,
    ) -> Result<PeriodView, LedgerError> {
        self.check_authority_period(period, authority)?;
        let row = self.fiscal.transition_period(&TransitionRequest {
            period_id: period.to_string(),
            from: PeriodState::Closing,
            to: PeriodState::Open,
            run_id: authority.run_id().to_string(),
            match_owner: true,
            require_unfiled: true,
            set_filed: false,
            replaces_filings: None,
            sent_hash: None,
            receipt_unique_identifier: None,
            receipt_accepted_timestamp: None,
            manual_channel: None,
            manual_evidence_ref: None,
            remote_status_evidence_ref: None,
            actor: actor.to_string(),
        })?;
        Ok(row_to_view(row))
    }

    /// The ADR-6 §5 reopen exception: `Sealed → Open|Closing`, gated by
    /// `ClosingAuthority` and permitted **only before the VAT return is filed**.
    /// Serializes on the same writer lock; a stale token, a foreign run, or a
    /// filed period all fail the CAS and are refused with a rejection event.
    pub fn reopen_period(
        &self,
        period: &PeriodId,
        authority: &ClosingAuthority,
        target: PeriodState,
        actor: &str,
    ) -> Result<PeriodView, LedgerError> {
        if !matches!(target, PeriodState::Open | PeriodState::Closing) {
            return Err(LedgerError::PeriodTransitionConflict(format!(
                "reopen target must be Open or Closing, got {}",
                target.as_str()
            )));
        }
        self.check_authority_period(period, authority)?;
        let row = self.fiscal.transition_period(&TransitionRequest {
            period_id: period.to_string(),
            from: PeriodState::Sealed,
            to: target,
            run_id: authority.run_id().to_string(),
            match_owner: true,
            require_unfiled: true,
            set_filed: false,
            replaces_filings: None,
            sent_hash: None,
            receipt_unique_identifier: None,
            receipt_accepted_timestamp: None,
            manual_channel: None,
            manual_evidence_ref: None,
            remote_status_evidence_ref: None,
            actor: actor.to_string(),
        })?;
        Ok(row_to_view(row))
    }

    /// Re-acquire a period's `ClosingAuthority` from the authoritative fiscal
    /// state — the resume/gate-answer path (ADR-6 §3). Succeeds **only** for the
    /// run that fiscally owns the period while it is `Closing` or `Sealed`; the
    /// token is never reloaded from process memory (it is non-serialisable), it is
    /// re-derived from fiscal truth. A foreign run is fenced.
    ///
    /// **M2 caveat (surfaced, not yet decided):** the fence is string equality on
    /// `owning_run_id`, which `PeriodView` exposes and the process journal stores
    /// on disk — so at the *library* level a caller who reads the owning `run_id`
    /// can re-mint a token. At the *CLI* boundary the capability still holds (there
    /// is no `--run-id`→seal path). Whether the Ledger needs a fencing generation
    /// (`close_epoch`) or a persisted unguessable credential before the other five
    /// Runs are built is an explicit M2 question for the product owner.
    pub fn acquire_authority(
        &self,
        period: &PeriodId,
        run_id: &str,
    ) -> Result<ClosingAuthority, LedgerError> {
        let row = self.fiscal.read_period(&period.to_string())?;
        let owns = row.owning_run_id.as_deref() == Some(run_id);
        match row.state {
            PeriodState::Closing | PeriodState::Sealed if owns => {
                Ok(ClosingAuthority::mint(run_id.to_string(), period.clone()))
            }
            PeriodState::Closing | PeriodState::Sealed => {
                Err(LedgerError::VoucherNotInRun(format!(
                    "period {period} is owned by {:?}, not run {run_id}",
                    row.owning_run_id
                )))
            }
            PeriodState::Open => Err(LedgerError::PeriodTransitionConflict(format!(
                "period {period} is Open — no ClosingAuthority to acquire"
            ))),
        }
    }

    /// Mint a [`FilingAuthority`] for a `Sealed`, not-yet-filed period (S3/RF3).
    /// The `file-vat` Run acquires this before it records a filing — the capability
    /// half of "a bare `--run-id` is not an authority to file". Under the accepted
    /// trusted-local threat model (`closing-authority-fencing` (a)), any run may
    /// file a Sealed unfiled period (the filing run is legitimately *not* the close
    /// run that sealed it), so this does not pin `owning_run_id`; the guards that
    /// matter — `Sealed` and `!vat_filed` — are enforced here and re-checked in the
    /// filing CAS. A period that is Open/Closing, or already filed, is refused.
    pub fn acquire_filing_authority(
        &self,
        period: &PeriodId,
        run_id: &str,
    ) -> Result<FilingAuthority, LedgerError> {
        let snapshot = self.fiscal.verification_snapshot()?;
        for other in &snapshot.periods {
            if other.period_id == period.to_string() {
                continue;
            }
            let other_id = PeriodId::parse(&other.period_id).map_err(|error| {
                LedgerError::Store(format!(
                    "invalid period_id {:?} in fiscal store: {error}",
                    other.period_id
                ))
            })?;
            if period.overlaps(&other_id) && (other.state != PeriodState::Open || other.vat_filed) {
                return Err(LedgerError::PeriodTransitionConflict(format!(
                    "period {period} cannot be filed while overlapping period {} is {} (filed={})",
                    other.period_id,
                    other.state.as_str(),
                    other.vat_filed
                )));
            }
        }
        let row = self.fiscal.read_period(&period.to_string())?;
        match row.state {
            PeriodState::Sealed if !row.vat_filed => {
                Ok(FilingAuthority::mint(run_id.to_string(), period.clone()))
            }
            PeriodState::Sealed => Err(LedgerError::PeriodTransitionConflict(format!(
                "period {period} is already filed — filing is irreversible; a filed return \
                 is corrected with a replacement return (`file-vat replace`)"
            ))),
            other => Err(LedgerError::PeriodNotSealed(format!(
                "period {period} is {} — a VAT return can only be filed for a Sealed period",
                other.as_str()
            ))),
        }
    }

    /// Record a period's VAT filing as an **audited, hash-chained** event bound to
    /// the `sent_hash` of the submitted envelope (S3/RF3 — replaces S2's untracked
    /// `mark_vat_filed` stub). The filing self-edge (`Sealed→Sealed`, `vat_filed
    /// 0→1`) is appended to the same `period_transition` chain the seal uses and
    /// flips the flag in one writer lock, so the filing becomes untamperable history
    /// (`voucher verify` walks it; `fold(period_transition).vat_filed == row`). A
    /// second filing fails the `!vat_filed` CAS — **filing is irreversible**.
    pub fn file_vat(
        &self,
        period: &PeriodId,
        authority: &FilingAuthority,
        sent_hash: &str,
        actor: &str,
    ) -> Result<PeriodView, LedgerError> {
        if authority.period() != period {
            return Err(LedgerError::VoucherNotInRun(format!(
                "FilingAuthority is for period {}, not {period}",
                authority.period()
            )));
        }
        self.file_vat_inner(
            period,
            authority.run_id(),
            Some(sent_hash),
            None,
            None,
            actor,
        )
    }

    /// Record a complete HTTP 200 FileVATReturn receipt in the same immutable
    /// filing event as the approved payload hash.
    pub fn file_vat_with_receipt(
        &self,
        period: &PeriodId,
        authority: &FilingAuthority,
        sent_hash: &str,
        unique_identifier: &str,
        accepted_timestamp: &str,
        actor: &str,
    ) -> Result<PeriodView, LedgerError> {
        if authority.period() != period {
            return Err(LedgerError::VoucherNotInRun(format!(
                "FilingAuthority is for period {}, not {period}",
                authority.period()
            )));
        }
        if unique_identifier.trim().is_empty() || accepted_timestamp.trim().is_empty() {
            return Err(LedgerError::Store(
                "FileVATReturn receipt requires UniqueIdentifier and AcceptedTimestamp".into(),
            ));
        }
        self.file_vat_inner(
            period,
            authority.run_id(),
            Some(sent_hash),
            Some((unique_identifier, accepted_timestamp)),
            None,
            actor,
        )
    }

    /// Record an operator-completed electronic filing with explicit channel and
    /// non-secret evidence in the same irreversible filing event.
    pub fn file_vat_manually(
        &self,
        period: &PeriodId,
        authority: &FilingAuthority,
        channel: &str,
        evidence_ref: &str,
        remote_status_evidence_ref: Option<&str>,
        actor: &str,
    ) -> Result<PeriodView, LedgerError> {
        if authority.period() != period {
            return Err(LedgerError::VoucherNotInRun(format!(
                "FilingAuthority is for period {}, not {period}",
                authority.period()
            )));
        }
        if !matches!(channel, "omavero" | "ilmoitin") || evidence_ref.is_empty() {
            return Err(LedgerError::Store(
                "manual VAT filing requires channel omavero|ilmoitin and evidence_ref".into(),
            ));
        }
        self.file_vat_inner(
            period,
            authority.run_id(),
            None,
            None,
            Some((channel, evidence_ref, remote_status_evidence_ref)),
            actor,
        )
    }

    /// Shared filing CAS: `Sealed→Sealed`, `vat_filed 0→1`, one audited event. Maps
    /// a non-Sealed period to `PERIOD_NOT_SEALED` and an already-filed period to
    /// `PERIOD_TRANSITION_CONFLICT` (the irreversibility guard).
    fn file_vat_inner(
        &self,
        period: &PeriodId,
        run_id: &str,
        sent_hash: Option<&str>,
        receipt: Option<(&str, &str)>,
        manual: Option<(&str, &str, Option<&str>)>,
        actor: &str,
    ) -> Result<PeriodView, LedgerError> {
        let cur = self.fiscal.read_period(&period.to_string())?;
        if cur.state != PeriodState::Sealed {
            return Err(LedgerError::PeriodNotSealed(format!(
                "period {period} is {} — a VAT return can only be filed for a Sealed period",
                cur.state.as_str()
            )));
        }
        // Idempotent re-file (crash recovery): if the period is already filed with
        // the *same* `sent_hash`, replay the existing filing instead of a conflict —
        // so a crash between the broker success and this COMMIT can be retried
        // cleanly. A *different* sent_hash is still refused (filing is irreversible).
        if cur.vat_filed {
            let existing = self.fiscal.period_filings(&period.to_string())?.pop();
            return match existing {
                Some(stored) if stored.sent_hash.as_deref() == sent_hash => Ok(row_to_view(cur)),
                _ => Err(LedgerError::PeriodTransitionConflict(format!(
                    "period {period} is already filed with different bytes — filing is irreversible"
                ))),
            };
        }
        let row = self.fiscal.transition_period(&TransitionRequest {
            period_id: period.to_string(),
            from: PeriodState::Sealed,
            to: PeriodState::Sealed,
            run_id: run_id.to_string(),
            match_owner: false,
            require_unfiled: true,
            set_filed: true,
            replaces_filings: None,
            sent_hash: sent_hash.map(|s| s.to_string()),
            receipt_unique_identifier: receipt.map(|value| value.0.to_string()),
            receipt_accepted_timestamp: receipt.map(|value| value.1.to_string()),
            manual_channel: manual.map(|value| value.0.to_string()),
            manual_evidence_ref: manual.map(|value| value.1.to_string()),
            remote_status_evidence_ref: manual.and_then(|value| value.2.map(str::to_string)),
            actor: actor.to_string(),
        })?;
        Ok(row_to_view(row))
    }

    /// Mint a [`ReplacementAuthority`] for a period whose return is filed: the
    /// capability to record a replacement return, distinct from the first filing's
    /// [`FilingAuthority`] so that neither can stand in for the other. `replaces`
    /// is the number of filings the caller saw (the first return and every
    /// replacement so far); the recording CAS requires it to still hold, so a
    /// replacement prepared against an earlier state of the period is refused.
    pub fn acquire_replacement_authority(
        &self,
        period: &PeriodId,
        run_id: &str,
        replaces: usize,
    ) -> Result<ReplacementAuthority, LedgerError> {
        let row = self.fiscal.read_period(&period.to_string())?;
        if row.state != PeriodState::Sealed || !row.vat_filed {
            return Err(LedgerError::VatPeriodNotFiled(format!(
                "period {period} is {} with no VAT return filed; only a filed return is \
                 replaced (file the first return with `file-vat start`)",
                row.state.as_str()
            )));
        }
        let filings = self.fiscal.period_filings(&period.to_string())?.len();
        if filings != replaces {
            return Err(LedgerError::PeriodTransitionConflict(format!(
                "period {period} has {filings} recorded VAT filing(s), not the {replaces} this \
                 replacement was prepared against; preview the replacement again"
            )));
        }
        Ok(ReplacementAuthority::mint(
            run_id.to_string(),
            period.clone(),
            replaces as u64,
        ))
    }

    /// Record a replacement return as a further audited filing event of a filed
    /// period. Earlier filing events stay in the chain; the latest is in force.
    /// Idempotent: a replacement that is already the latest filing (the same
    /// `sent_hash` one filing after the one it replaced, or the same manual
    /// evidence reference) is replayed, not recorded again.
    pub fn replace_vat_filing(
        &self,
        period: &PeriodId,
        authority: &ReplacementAuthority,
        evidence: VatFilingEvidence<'_>,
        actor: &str,
    ) -> Result<PeriodView, LedgerError> {
        if authority.period() != period {
            return Err(LedgerError::VoucherNotInRun(format!(
                "ReplacementAuthority is for period {}, not {period}",
                authority.period()
            )));
        }
        let blank = |value: &str| value.trim().is_empty();
        let (sent_hash, receipt, manual) = match evidence {
            VatFilingEvidence::Receipt {
                sent_hash,
                unique_identifier,
                accepted_timestamp,
            } => {
                if blank(sent_hash) || blank(unique_identifier) || blank(accepted_timestamp) {
                    return Err(LedgerError::Store(
                        "a replacement receipt requires sent_hash, UniqueIdentifier and \
                         AcceptedTimestamp"
                            .into(),
                    ));
                }
                (
                    Some(sent_hash),
                    Some((unique_identifier, accepted_timestamp)),
                    None,
                )
            }
            VatFilingEvidence::Reconciled { sent_hash } => {
                if blank(sent_hash) {
                    return Err(LedgerError::Store(
                        "a reconciled replacement requires sent_hash".into(),
                    ));
                }
                (Some(sent_hash), None, None)
            }
            VatFilingEvidence::Manual {
                channel,
                evidence_ref,
                remote_status_evidence_ref,
            } => {
                if !matches!(channel, "omavero" | "ilmoitin") || evidence_ref.is_empty() {
                    return Err(LedgerError::Store(
                        "manual VAT filing requires channel omavero|ilmoitin and evidence_ref"
                            .into(),
                    ));
                }
                (
                    None,
                    None,
                    Some((channel, evidence_ref, remote_status_evidence_ref)),
                )
            }
        };
        // The same evidence as the filing in force is that filing again: a request
        // recorded after a crash, or a manual replacement entered twice. A manual
        // one is recognised by its evidence reference whatever the authority's
        // count, because the caller counts the filings at each call.
        let filings = self.fiscal.period_filings(&period.to_string())?;
        if let Some(last) = filings.last() {
            let same_request = sent_hash.is_some()
                && filings.len() as u64 == authority.replaces() + 1
                && last.sent_hash.as_deref() == sent_hash;
            let same_manual = filings.len() > 1
                && manual.is_some_and(|(channel, evidence_ref, _)| {
                    last.manual_channel.as_deref() == Some(channel)
                        && last.manual_evidence_ref.as_deref() == Some(evidence_ref)
                });
            if same_request || same_manual {
                return self.period_view(period);
            }
        }
        let row = self.fiscal.transition_period(&TransitionRequest {
            period_id: period.to_string(),
            from: PeriodState::Sealed,
            to: PeriodState::Sealed,
            run_id: authority.run_id().to_string(),
            match_owner: false,
            require_unfiled: false,
            set_filed: false,
            replaces_filings: Some(authority.replaces()),
            sent_hash: sent_hash.map(str::to_string),
            receipt_unique_identifier: receipt.map(|value| value.0.to_string()),
            receipt_accepted_timestamp: receipt.map(|value| value.1.to_string()),
            manual_channel: manual.map(|value| value.0.to_string()),
            manual_evidence_ref: manual.map(|value| value.1.to_string()),
            remote_status_evidence_ref: manual.and_then(|value| value.2.map(str::to_string)),
            actor: actor.to_string(),
        })?;
        Ok(row_to_view(row))
    }

    /// Every VAT filing recorded for the period, oldest first: the first return
    /// and each replacement. The last one is the return in force.
    pub fn vat_filings(&self, period: &PeriodId) -> Result<Vec<VatFilingRecord>, LedgerError> {
        Ok(self
            .fiscal
            .period_filings(&period.to_string())?
            .into_iter()
            .enumerate()
            .map(|(index, t)| VatFilingRecord {
                filing: index as u32 + 1,
                recorded_at: t.ts,
                run_id: t.owning_run_id,
                sent_hash: t.sent_hash,
                receipt: t
                    .receipt_unique_identifier
                    .zip(t.receipt_accepted_timestamp)
                    .map(|(unique_identifier, accepted_timestamp)| VatFilingReceipt {
                        unique_identifier,
                        accepted_timestamp,
                    }),
                manual: t.manual_channel.zip(t.manual_evidence_ref).map(
                    |(channel, evidence_ref)| ManualVatFilingEvidence {
                        channel,
                        evidence_ref,
                        remote_status_evidence_ref: t.remote_status_evidence_ref,
                    },
                ),
            })
            .collect())
    }

    /// The manual evidence of the return in force, when it was filed manually.
    pub fn manual_vat_filing_evidence(
        &self,
        period: &PeriodId,
    ) -> Result<Option<ManualVatFilingEvidence>, LedgerError> {
        Ok(self.vat_filings(period)?.pop().and_then(|f| f.manual))
    }

    /// The API receipt of the return in force, when it has one.
    pub fn vat_filing_receipt(
        &self,
        period: &PeriodId,
    ) -> Result<Option<VatFilingReceipt>, LedgerError> {
        Ok(self.vat_filings(period)?.pop().and_then(|f| f.receipt))
    }

    /// A `ClosingAuthority` is only valid for the period it was minted against.
    fn check_authority_period(
        &self,
        period: &PeriodId,
        authority: &ClosingAuthority,
    ) -> Result<(), LedgerError> {
        if authority.period() != period {
            return Err(LedgerError::VoucherNotInRun(format!(
                "ClosingAuthority is for period {}, not {period}",
                authority.period()
            )));
        }
        Ok(())
    }

    /// Full integrity walk (`voucher verify`). Reads a single consistent
    /// snapshot (so a concurrent seal cannot cause a spurious break), then
    /// checks: numbers gapless from 1; each voucher chains onto the previous
    /// hash; every record passes the strict byte-equality read path + chain-hash
    /// recompute (`ADR-2`); the decoded body's `number`/`chart_version` agree
    /// with the relational row; the stored `chain_head` matches the final
    /// voucher; and the append-only rejection log's own hash chain is intact.
    pub fn verify(&self) -> Result<VerifyReport, LedgerError> {
        if self.fiscal.is_journal() {
            let report = self.verify_journal()?;
            return Ok(VerifyReport {
                ok: true,
                voucher_count: report.voucher_count,
                live_voucher_count: report.live_count,
                head_number: report.changeset_seq,
                head_hash: report.changeset_head,
                software_version_spans: Vec::new(),
                period_count: report.period_count,
                fiscal_year_count: report.fiscal_year_count,
                attribution_count: report.attribution_count,
            });
        }
        let snapshot = self.fiscal.verification_snapshot()?;
        Self::verify_snapshot(&snapshot)
    }

    /// One consistent read of the books with every voucher decoded once.
    /// Local record checks only: this does not walk the hash chain. Callers
    /// that report an integrity claim use [`Self::verified_snapshot`].
    pub fn snapshot(&self) -> Result<BookSnapshot, LedgerError> {
        let snapshot = self.fiscal.verification_snapshot()?;
        let bodies = if self.fiscal.is_journal() {
            store::voucher_journal::project_live_bodies(&snapshot)?
        } else {
            snapshot
                .vouchers
                .iter()
                .map(|voucher| {
                    snapshot::record_voucher_decode();
                    Ok(aggountant_wire::decode_voucher_body(&voucher.canonical)?)
                })
                .collect::<Result<Vec<_>, LedgerError>>()?
        };
        Ok(BookSnapshot::new(snapshot, bodies))
    }

    /// One consistent read of the books with the whole hash chain verified and
    /// every voucher decoded once. Report, export, VAT preview and year
    /// statements compute from this value so all their voucher reads describe
    /// the same state of the books. Not cached: a fresh call reads afresh.
    pub fn verified_snapshot(&self) -> Result<BookSnapshot, LedgerError> {
        if self.fiscal.is_journal() {
            snapshot::record_snapshot_read();
            snapshot::record_chain_verification();
            let (snapshot, _report) =
                store::voucher_journal::verified_mapped_snapshot(&self.fiscal)?;
            let bodies = store::voucher_journal::project_live_bodies(&snapshot)?;
            return Ok(BookSnapshot::new(snapshot, bodies));
        }
        let snapshot = self.fiscal.verification_snapshot()?;
        let (_report, bodies) = Self::verify_snapshot_with_bodies(&snapshot)?;
        Ok(BookSnapshot::new(snapshot, bodies))
    }

    pub(crate) fn verify_snapshot(
        snapshot: &store::FiscalSnapshot,
    ) -> Result<VerifyReport, LedgerError> {
        Ok(Self::verify_snapshot_with_bodies(snapshot)?.0)
    }

    fn verify_snapshot_with_bodies(
        snapshot: &store::FiscalSnapshot,
    ) -> Result<(VerifyReport, Vec<VoucherBody>), LedgerError> {
        snapshot::record_chain_verification();
        let count = snapshot.vouchers.len() as u64;
        // The chain normally starts at voucher #1. A debug build may seed a fresh
        // test store at a different base; the head still pins that base, so a
        // leading gap or an inconsistent head is refused in every build.
        let first_expected = snapshot
            .head_number
            .checked_add(1)
            .and_then(|n| n.checked_sub(count))
            .ok_or_else(|| {
                LedgerError::HashChainBroken(format!(
                    "chain head number {} precedes voucher count {count}",
                    snapshot.head_number
                ))
            })?;
        let offset = store::sqlite_fiscal::test_number_offset();
        if first_expected != 1 && first_expected != 1 + offset {
            return Err(LedgerError::HashChainBroken(format!(
                "gap or out-of-order: expected first voucher number 1, got {first_expected}"
            )));
        }
        let mut decoded = Vec::with_capacity(snapshot.vouchers.len());
        let mut prev = Hash::zero();
        for (i, v) in snapshot.vouchers.iter().enumerate() {
            let expected_number = first_expected + (i as u64);
            if v.number != expected_number {
                return Err(LedgerError::HashChainBroken(format!(
                    "gap or out-of-order: expected number {expected_number}, got {}",
                    v.number
                )));
            }
            if v.prev_hash != prev {
                return Err(LedgerError::HashChainBroken(format!(
                    "voucher {} prev_hash does not match voucher {}'s hash",
                    v.number,
                    v.number.saturating_sub(1)
                )));
            }
            // Strict read path: re-encode byte-equal + recompute chain hash. The
            // returned body is authoritative — cross-check the mutable SQL
            // columns that duplicate hashed fields against it.
            snapshot::record_voucher_decode();
            let body = aggountant_wire::verify_voucher(&v.canonical, &prev, &v.hash)?;
            if body.number() != v.number {
                return Err(LedgerError::HashChainBroken(format!(
                    "row number {} holds a canonical body numbered {}",
                    v.number,
                    body.number()
                )));
            }
            if body.chart_version() != v.chart_version {
                return Err(LedgerError::HashChainBroken(format!(
                    "voucher {} chart_version column disagrees with the hashed body",
                    v.number
                )));
            }
            decoded.push(body);
            prev = v.hash;
        }

        // The materialized chain head must match the walked chain exactly.
        if snapshot.head_hash != prev {
            return Err(LedgerError::HashChainBroken(format!(
                "chain head hash {} != final voucher hash {}",
                snapshot.head_hash, prev
            )));
        }

        // Walk the append-only rejection log's own hash chain.
        let mut rej_prev = Hash::zero();
        for r in &snapshot.rejections {
            if r.prev_reject_hash != rej_prev {
                return Err(LedgerError::HashChainBroken(format!(
                    "rejection seq {} prev_reject_hash does not chain",
                    r.seq
                )));
            }
            let rec = RejectionRecord {
                reason_code: r.reason_code.clone(),
                request_hash: r.request_hash.clone(),
                actor: r.actor.clone(),
                target: r.target.clone(),
                note: r.note.clone(),
            };
            let recomputed = rejection_hash(&rej_prev, &rec, &r.ts);
            if recomputed != r.hash {
                return Err(LedgerError::HashChainBroken(format!(
                    "rejection seq {} hash mismatch (log tampered)",
                    r.seq
                )));
            }
            rej_prev = r.hash;
        }

        // ADR-6 §1 defense-in-depth: fold(period_transition) == period, per
        // period. Walk each period's own hash chain (genesis zero, prev ← last),
        // recompute every event hash, check from/to continuity, and compare the
        // folded terminal state to the materialized current-state row.
        let period_count = verify_periods(snapshot)?;

        // S6 defense-in-depth: fold(fiscal_year_transition) == fiscal_year, per year.
        let fiscal_year_count = verify_fiscal_years(snapshot)?;

        // Issue `closeyear-adjustment-attribution`: walk the attribution chain so a
        // tampered/reordered attribution (which would silently move a voucher between
        // statement years, changing a projected — and possibly sealed — result) fails
        // verification exactly as a tampered voucher or period transition does.
        let attribution_count = verify_attributions(snapshot, first_expected)?;

        let mut software_version_spans: Vec<SoftwareVersionSpan> = Vec::new();
        for voucher in &snapshot.vouchers {
            if let Some(last) = software_version_spans
                .last_mut()
                .filter(|span| span.software_version == voucher.provenance.software_version)
            {
                last.last_number = voucher.number;
            } else {
                software_version_spans.push(SoftwareVersionSpan {
                    first_number: voucher.number,
                    last_number: voucher.number,
                    software_version: voucher.provenance.software_version.clone(),
                });
            }
        }

        Ok((
            VerifyReport {
                ok: true,
                voucher_count: count,
                live_voucher_count: count,
                head_number: snapshot.head_number,
                head_hash: snapshot.head_hash.to_hex(),
                software_version_spans,
                period_count,
                fiscal_year_count,
                attribution_count,
            },
            decoded,
        ))
    }
}

/// A sealed voucher whose statement year precedes the year `fiscal_year_data` builds.
struct PriorVoucher<'a> {
    stored: &'a StoredVoucher,
    accounts: Vec<String>,
    posting_date: Date,
    attributed: bool,
    balance_sheet_only: bool,
}

/// The opening source for books that start at a fiscal-year boundary, or `None` when
/// the unsealed prior year holds anything but opening balances.
///
/// A company that moves to aggountant at the turn of its fiscal year records the old
/// system's closing position as an opening voucher dated that year's last day. That
/// year was kept elsewhere and can never be closed here, so requiring it to be Sealed
/// would block every statement of the first aggountant year. The prior year counts as
/// such a cut-over only when every prior voucher posts balance-sheet accounts only on
/// the prior year's last day, nothing lies further back, and no period up to that day
/// was ever closed (even if reopened since) or had VAT filed in aggountant. Any real activity (a result, an
/// earlier date, a closed period) keeps the SealYear requirement, because then the
/// prior year is a year aggountant kept and its closing position must be frozen first.
///
/// The source binds the chain hash of the last opening voucher, the opening vouchers'
/// chart and the identity mapping of the accounts they touch (their kinds were checked
/// equal under both charts by the caller), and the first month of `year` as the live
/// period.
fn boundary_cutover(
    periods: &[PeriodRow],
    prior_year: &FiscalYear,
    year: &FiscalYear,
    prior_vouchers: &[PriorVoucher<'_>],
    target_chart_version: &str,
) -> Result<Option<OpeningBalanceSource>, LedgerError> {
    let opening_only = prior_vouchers.iter().all(|voucher| {
        !voucher.attributed
            && voucher.balance_sheet_only
            && voucher.posting_date == prior_year.end()
    });
    if !opening_only {
        return Ok(None);
    }
    for row in periods {
        let period = PeriodId::parse(&row.period_id).map_err(|error| {
            LedgerError::Store(format!(
                "invalid period_id {:?} in fiscal store: {error}",
                row.period_id
            ))
        })?;
        let (first_month, _) = period.month_bounds();
        let period_start = Date::from_ymd(period.year(), first_month.into(), 1)?;
        // Any recorded transition, including a close later reopened, means the period
        // was operated here.
        let kept_here = row.head_seq > 0 || row.state != PeriodState::Open || row.vat_filed;
        if kept_here && period_start <= prior_year.end() {
            return Ok(None);
        }
    }
    let Some(last) = prior_vouchers
        .iter()
        .max_by_key(|voucher| voucher.stored.number)
    else {
        return Ok(None);
    };
    let source_chart_version = &last.stored.chart_version;
    if prior_vouchers
        .iter()
        .any(|voucher| &voucher.stored.chart_version != source_chart_version)
    {
        return Ok(None);
    }
    let accounts: std::collections::BTreeSet<&str> = prior_vouchers
        .iter()
        .flat_map(|voucher| voucher.accounts.iter().map(String::as_str))
        .collect();
    let mapping: Vec<[&str; 2]> = accounts
        .into_iter()
        .map(|account| [account, account])
        .collect();
    let mapping_json = serde_json::to_vec(&mapping).expect("account mapping serializes");
    Ok(Some(OpeningBalanceSource::ExternalCutover {
        prior_year: prior_year.year(),
        source_head_hash: last.stored.hash,
        source_chart_version: source_chart_version.clone(),
        target_chart_version: target_chart_version.to_string(),
        account_mapping_hash: Hash::parse_hex(&sha256_hex(&mapping_json))
            .expect("sha256_hex produces a model hash"),
        live_period: PeriodId::month_containing(year.start()),
    }))
}

/// Produce a projection-only copy of `body` whose **posting** date is moved to
/// the last day of `fiscal_year` (issue `closeyear-adjustment-attribution`). Used by `fiscal_year_data` to
/// present an attributed adjustment — sealed into a later period — so the Domain's
/// posting-year filter (`compute_statements` / `tase_erittelyt` key off `posting_date`
/// only) folds it into its statement year.
///
/// Only `posting_date` is rewritten; the real `document_date` is preserved (the domain
/// filter never reads it, and it is a legally meaningful field — the earlier version
/// rewrote both, needlessly falsifying it). The rest of the fold input (number,
/// postings, description, attachment, buyer VAT ID, chart_version) is carried through unchanged.
///
/// **Projection-only, load-bearing assumption:** the returned body is never stored or
/// re-sealed, and its recomputed canonical bytes / hash do **not** match the sealed
/// original — callers must treat `FiscalYearData::vouchers` as statement-projection input,
/// not a chain-authoritative record. The narrower rewrite depends on the Domain
/// projection filtering solely by `posting_date`; a future Domain change that inspected
/// dates otherwise would need the proper projection-wrapper design recorded on the issue.
fn redate_into_year(
    body: &VoucherBody,
    fiscal_year: &FiscalYear,
) -> Result<VoucherBody, LedgerError> {
    let posting = fiscal_year.end();
    let draft = VoucherDraft::new(
        body.document_date(),
        posting,
        body.description().to_string(),
        body.postings().to_vec(),
        body.attachment_ref(),
    )?;
    let draft = match body.buyer_vat_id() {
        Some(buyer_vat_id) => draft.with_buyer_vat_id(buyer_vat_id.to_string())?,
        None => draft,
    };
    Ok(VoucherBody::from_draft(
        &draft,
        body.number(),
        body.chart_version().to_string(),
    )?)
}

/// The issue `closeyear-adjustment-attribution` chain walk: the append-only
/// `adjustment_attribution` log is a single hash chain (genesis zero, `prev ← last`).
/// Recompute every event hash and check `prev_hash` continuity + strictly increasing
/// `seq`, and that each event references a sealed voucher exactly once. A tamper to
/// `effective_year` (silently reattributing a voucher, changing a projected result) or
/// any reordering breaks the chain. Returns the number of verified events.
fn verify_attributions(
    snapshot: &store::FiscalSnapshot,
    first_number: u64,
) -> Result<u64, LedgerError> {
    use std::collections::BTreeSet;

    let mut prev = Hash::zero();
    let mut seen: BTreeSet<u64> = BTreeSet::new();
    // Vouchers were already proven gapless from `first_number` to `head_number`
    // earlier in `verify`, so a valid `voucher_number` is exactly one in that
    // range — no per-number set needed.
    let head_number = snapshot.head_number;
    for (i, a) in snapshot.attributions.iter().enumerate() {
        // Contiguous logical height 1,2,3,… (a gap or reorder — including a deleted
        // interior/leading row — breaks this; matches the period/year transition chains).
        let expected_seq = (i as i64) + 1;
        if a.seq != expected_seq {
            return Err(LedgerError::HashChainBroken(format!(
                "attribution seq gap: expected {expected_seq}, got {}",
                a.seq
            )));
        }
        if a.prev_hash != prev {
            return Err(LedgerError::HashChainBroken(format!(
                "attribution seq {} prev_hash does not chain",
                a.seq
            )));
        }
        if !seen.insert(a.voucher_number) {
            return Err(LedgerError::HashChainBroken(format!(
                "attribution seq {} re-attributes voucher {} (attribution is immutable)",
                a.seq, a.voucher_number
            )));
        }
        if a.voucher_number < first_number || a.voucher_number > head_number {
            return Err(LedgerError::HashChainBroken(format!(
                "attribution seq {} references voucher {} which is not a sealed voucher",
                a.seq, a.voucher_number
            )));
        }
        let recomputed = attribution_hash(
            &prev,
            a.seq as u64,
            a.voucher_number,
            a.effective_year,
            &a.run_id,
            &a.actor,
            &a.ts,
        );
        if recomputed != a.hash {
            return Err(LedgerError::HashChainBroken(format!(
                "attribution seq {} hash mismatch (log tampered)",
                a.seq
            )));
        }
        prev = a.hash;
    }
    Ok(snapshot.attributions.len() as u64)
}

/// The legal edges of the fiscal-year state machine: `Open→Sealed` only (a year
/// seal is irreversible — nothing follows `Sealed`).
fn is_legal_year_edge(from: &str, to: &str) -> bool {
    matches!((from, to), ("Open", "Sealed"))
}

/// The S6 `fold(fiscal_year_transition) == fiscal_year` check. Returns the number of
/// verified years, or `HASH_CHAIN_BROKEN` on any divergence.
fn verify_fiscal_years(snapshot: &store::FiscalSnapshot) -> Result<u64, LedgerError> {
    use std::collections::BTreeMap;

    let mut by_year: BTreeMap<i32, Vec<&StoredFiscalYearTransition>> = BTreeMap::new();
    for t in &snapshot.fiscal_year_transitions {
        by_year.entry(t.year).or_default().push(t);
    }

    for (year, transitions) in &by_year {
        let mut prev = Hash::zero();
        let mut last_to = "Open";
        let mut folded_statements_hash: Option<String> = None;
        let mut folded_owner: Option<String> = None;
        for (i, t) in transitions.iter().enumerate() {
            let expected_seq = (i as u64) + 1;
            if t.year_seq != expected_seq {
                return Err(LedgerError::HashChainBroken(format!(
                    "fiscal year {year} transition seq gap: expected {expected_seq}, got {}",
                    t.year_seq
                )));
            }
            if t.from_state != last_to {
                return Err(LedgerError::HashChainBroken(format!(
                    "fiscal year {year} transition {} from_state {:?} does not follow {:?}",
                    t.year_seq, t.from_state, last_to
                )));
            }
            if !is_legal_year_edge(&t.from_state, &t.to_state) {
                return Err(LedgerError::HashChainBroken(format!(
                    "fiscal year {year} transition {} is an illegal edge {}→{}",
                    t.year_seq, t.from_state, t.to_state
                )));
            }
            if t.prev_hash != prev {
                return Err(LedgerError::HashChainBroken(format!(
                    "fiscal year {year} transition {} prev_hash does not chain",
                    t.year_seq
                )));
            }
            let recomputed = fiscal_year_transition_hash(
                &prev,
                t.year,
                t.year_seq,
                &t.from_state,
                &t.to_state,
                t.statements_hash.as_deref(),
                t.owning_run_id.as_deref(),
                &t.actor,
                &t.ts,
            );
            if recomputed != t.hash {
                return Err(LedgerError::HashChainBroken(format!(
                    "fiscal year {year} transition {} hash mismatch (log tampered)",
                    t.year_seq
                )));
            }
            folded_statements_hash = t.statements_hash.clone();
            folded_owner = t.owning_run_id.clone();
            prev = t.hash;
            last_to = &t.to_state;
        }

        let row = snapshot
            .fiscal_years
            .iter()
            .find(|y| y.year == *year)
            .ok_or_else(|| {
                LedgerError::HashChainBroken(format!(
                    "fiscal year {year} has a transition log but no current-state row"
                ))
            })?;
        if row.state.as_str() != last_to
            || row.head_seq != transitions.len() as u64
            || row.head_hash != prev
            || row.owning_run_id != folded_owner
            || row.statements_hash != folded_statements_hash
        {
            return Err(LedgerError::HashChainBroken(format!(
                "fiscal year {year} current-state row disagrees with fold(fiscal_year_transition)"
            )));
        }
    }

    for y in &snapshot.fiscal_years {
        if !by_year.contains_key(&y.year) {
            return Err(LedgerError::HashChainBroken(format!(
                "fiscal year {} has a current-state row but no transition log",
                y.year
            )));
        }
    }

    Ok(snapshot.fiscal_years.len() as u64)
}

/// The legal edges of the ADR-6 period state machine: the forward path
/// `Open→Closing→Sealed`, the rejected-close return edge `Closing→Open`, the reopen
/// return edge `Sealed→Open|Closing`, and the S3 VAT-filing self-edge
/// `Sealed→Sealed` (which flips `vat_filed`, not `state`). A binary older than the
/// `Closing→Open` edge reports a home that contains it as `HASH_CHAIN_BROKEN`.
fn is_legal_period_edge(from: &str, to: &str) -> bool {
    matches!(
        (from, to),
        ("Open", "Closing")
            | ("Closing", "Sealed")
            | ("Closing", "Open")
            | ("Sealed", "Open")
            | ("Sealed", "Closing")
            | ("Sealed", "Sealed")
    )
}

/// The ADR-6 `fold(period_transition) == period` check (F18). Returns the number
/// of verified periods, or `HASH_CHAIN_BROKEN` on any divergence.
fn verify_periods(snapshot: &store::FiscalSnapshot) -> Result<u64, LedgerError> {
    use std::collections::BTreeMap;

    let mut by_period: BTreeMap<&str, Vec<&StoredPeriodTransition>> = BTreeMap::new();
    for t in &snapshot.period_transitions {
        by_period.entry(t.period_id.as_str()).or_default().push(t);
    }

    for (pid, transitions) in &by_period {
        let mut prev = Hash::zero();
        let mut last_to = "Open"; // the implicit pre-history state
        let mut folded_filed = false;
        for (i, t) in transitions.iter().enumerate() {
            let expected_seq = (i as u64) + 1;
            if t.period_seq != expected_seq {
                return Err(LedgerError::HashChainBroken(format!(
                    "period {pid} transition seq gap: expected {expected_seq}, got {}",
                    t.period_seq
                )));
            }
            if t.from_state != last_to {
                return Err(LedgerError::HashChainBroken(format!(
                    "period {pid} transition {} from_state {:?} does not follow {:?}",
                    t.period_seq, t.from_state, last_to
                )));
            }
            // The chain must walk only legal edges of the ADR-6 state machine — a
            // well-chained but illegal edge (e.g. a forged Open→Sealed) must fail.
            if !is_legal_period_edge(&t.from_state, &t.to_state) {
                return Err(LedgerError::HashChainBroken(format!(
                    "period {pid} transition {} is an illegal edge {}→{}",
                    t.period_seq, t.from_state, t.to_state
                )));
            }
            // Filing is irreversible: only a further filing self-edge (a replacement
            // return) may follow a filing. Any other post-filing transition (e.g. a
            // reopen) is a broken chain.
            if folded_filed && !(t.from_state == "Sealed" && t.to_state == "Sealed") {
                return Err(LedgerError::HashChainBroken(format!(
                    "period {pid} transition {} follows an irreversible VAT filing",
                    t.period_seq
                )));
            }
            if t.prev_hash != prev {
                return Err(LedgerError::HashChainBroken(format!(
                    "period {pid} transition {} prev_hash does not chain",
                    t.period_seq
                )));
            }
            let recomputed = period_transition_hash(
                &prev,
                &t.period_id,
                t.period_seq,
                &t.from_state,
                &t.to_state,
                t.owning_run_id.as_deref(),
                t.sent_hash.as_deref(),
                t.receipt_unique_identifier.as_deref(),
                t.receipt_accepted_timestamp.as_deref(),
                t.manual_channel.as_deref(),
                t.manual_evidence_ref.as_deref(),
                t.remote_status_evidence_ref.as_deref(),
                &t.actor,
                &t.ts,
            );
            if recomputed != t.hash {
                return Err(LedgerError::HashChainBroken(format!(
                    "period {pid} transition {} hash mismatch (log tampered)",
                    t.period_seq
                )));
            }
            // A `Sealed→Sealed` self-edge is the VAT-filing event: it flips
            // `vat_filed`, not `state`. Folding it lets the row's `vat_filed` be
            // cross-checked, so a tamper that clears the flag to reopen a filed
            // period (the S2 gap) is now caught.
            if t.from_state == "Sealed" && t.to_state == "Sealed" {
                folded_filed = true;
            }
            prev = t.hash;
            last_to = &t.to_state;
        }

        // The folded terminal must equal the materialized row exactly.
        let row = snapshot
            .periods
            .iter()
            .find(|p| p.period_id == **pid)
            .ok_or_else(|| {
                LedgerError::HashChainBroken(format!(
                    "period {pid} has a transition log but no current-state row"
                ))
            })?;
        let folded_owner = transitions.last().and_then(|t| t.owning_run_id.clone());
        if row.state.as_str() != last_to
            || row.head_seq != transitions.len() as u64
            || row.head_hash != prev
            || row.owning_run_id != folded_owner
            || row.vat_filed != folded_filed
        {
            return Err(LedgerError::HashChainBroken(format!(
                "period {pid} current-state row disagrees with fold(period_transition)"
            )));
        }
    }

    // A materialized row must be backed by at least one transition.
    for p in &snapshot.periods {
        if !by_period.contains_key(p.period_id.as_str()) {
            return Err(LedgerError::HashChainBroken(format!(
                "period {} has a current-state row but no transition log",
                p.period_id
            )));
        }
    }

    Ok(snapshot.periods.len() as u64)
}
