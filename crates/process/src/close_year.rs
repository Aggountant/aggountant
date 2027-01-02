//! The **`close-year` Run** (RF6/S6, scenario D2) — the longest, branchiest firm
//! Run. It orchestrates the year-end close: precondition + must-seal gating,
//! deterministic poistot/jaksotukset (Domain), the statements-from-policy projection
//! over the sealed chain, four sequential human check-gates, the D7 pre-close
//! reclassifications, and the irreversible **`SealYear`** — with crash-resume at RF6
//! length and version-pin workflow migration (`s6-spec-ahead.md`,
//! `workflow-migration-options.md §4`).
//!
//! Shape (the `CLOSE_YEAR_WORKFLOW` definition):
//! `Precheck(subperiods Sealed + must-seal + D7 keys)` → `Compute(poistot/jaksotukset)`
//! → (D7 corrections sealed) → **`ApproveAdjustments`** (Approval) →
//! `Seal(adjustment vouchers)` → `Compute(statements)` → **`ApproveTaseErittelyt`**
//! (Approval) → **`ApproveLiitetiedot`** (Approval) → **`ApproveStatements`** (Preview,
//! binds the exact statement bytes) → `SealYear`.
//!
//! The year's selected twelve months (or four retained legacy quarters) are `Sealed`
//! before close-year starts, so year-end adjustments and D7 corrections are sealed
//! into the next open period through the ordinary seal path and then attributed to
//! the closing year (`Ledger::attribute_adjustment`). The statements are the
//! projection of the closing year's chain plus those attributed vouchers. Every Run
//! voucher is sealed and attributed before the statements are computed, and a Run
//! refuses to compute or bind statements while one of its vouchers is unattributed:
//! sealing the year with them missing would leave a sealed year with a wrong result.

mod document;
pub use document::{DocumentUpdate, DocumentUpdated};

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

use rust_decimal::Decimal;

use serde::{Deserialize, Serialize};

use aggountant_domain::{
    accrual_voucher, build_maturity_supplement, build_year_document, chart_account_rules,
    check_entered_comparison_against_opening, compute_depreciation, compute_income_tax,
    compute_statements, compute_statements_with_comparison, depreciation_policy_version,
    depreciation_rate_table, depreciation_voucher, entered_statement_comparison, join_fi,
    kpa_policy_for_chart, kpa_policy_version, kpa_policy_version_for_chart,
    legacy_depreciation_lines, not_computed_message, plan_asset_year, retain_approved_zero_rows,
    statutory_policy_version, tase_erittelyt, validate_income_tax_input_shape,
    verify_maturity_supplement, AccrualInput, AssetInput, AssetRegister, AssetSource,
    ChartIncomeTaxRules, ComparisonFigures, DepreciationLine, DocumentBlocker, DocumentPoint,
    DocumentWarning, IncomeTaxEntry, IncomeTaxInput, IncomeTaxMode, Liitetiedot, MaturitySchedule,
    MaturitySupplementRow, PolicySet, StatementComparison, StatementIncomeTax, StatementPeriod,
    StatementProvenance, Statements, TaseErittelyt, YearDocument,
};
use aggountant_ledger::{FiscalYearState, Ledger, PeriodState, VoucherView};
use aggountant_model::{
    AccountId, AccountKind, Currency, Date, Money, PeriodId, Posting, Side, VoucherDraft,
};

use crate::journal::{EventPayload, Journal};
use crate::{
    clock_today, fold, next_day, Clock, EffectStatus, Fold, ProcessEngine, ProcessError, RunStatus,
    RunView,
};

const EFFECT_COMPUTE_ADJ: &str = "compute-adjustments";
const EFFECT_SEAL_ADJ: &str = "seal-adjustments";
const EFFECT_COMPUTE_STMT: &str = "compute-statements";
const EFFECT_SEAL_YEAR: &str = "seal-year";
const GATE_APPROVE_ADJ: &str = "ApproveAdjustments";
const GATE_APPROVE_TE: &str = "ApproveTaseErittelyt";
const GATE_APPROVE_LT: &str = "ApproveLiitetiedot";
const GATE_APPROVE_STMT: &str = "ApproveStatements";
const ACTOR: &str = "process:close-year";
/// Marks a `seal-year` note whose archive write failed.
const ARCHIVE_NOT_WRITTEN: &str = "archive not written";

/// Warning codes shown by the year-end dry run and gates. They never block.
pub const WARNING_NEGATIVE_EQUITY: &str = "CLOSE_YEAR_NEGATIVE_EQUITY";
pub const WARNING_VAT_UNFILED: &str = "CLOSE_YEAR_VAT_UNFILED";
/// A carried asset whose depreciation is the user's own was not depreciated
/// this year (no stated value and no correction told the register about one).
pub const WARNING_ASSET_NOT_DEPRECIATED: &str = "CLOSE_YEAR_ASSET_NOT_DEPRECIATED";
/// Fixed-asset accounts outside the depreciation register hold balances; the
/// register comparison leaves them out.
pub const WARNING_ASSET_OUTSIDE_REGISTER: &str = "CLOSE_YEAR_ASSET_OUTSIDE_REGISTER";
/// Declaring the first fiscal year while balances already carry an earlier
/// year's result or retained earnings: a warning, not a blocker, so a mid-year
/// change of system remains possible while a forgotten comparison is visible.
pub const WARNING_FIRST_YEAR_PRIOR_RESULT: &str = "CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT";
/// Declaring the first fiscal year while the ledger holds an opening-balance
/// voucher dated in an earlier fiscal year: a warning because an opening
/// voucher on the last day before the first year is a documented way to start,
/// while non-opening earlier activity is refused as a false declaration.
pub const WARNING_FIRST_YEAR_PRIOR_ACTIVITY: &str = "CLOSE_YEAR_FIRST_YEAR_PRIOR_ACTIVITY";

/// Fixed-asset accounts that hold non-depreciable assets (advances and land);
/// the depreciation register cannot represent them, so the register check leaves
/// their balances out.
const NON_DEPRECIABLE_FIXED_ASSET_ACCOUNTS: [&str; 3] = ["1060", "1100", "1190"];

/// The effect key for one D7 correction (`correction:<id>`).
fn correction_effect_key(id: &str) -> String {
    format!("correction:{id}")
}

/// The ledger natural keys of the vouchers a close of `year` seals. They make a
/// repeated seal replay, also across Runs, and identify the vouchers that must be
/// attributed to `year`.
fn close_year_key_prefix(year: i32) -> String {
    format!("closeyear:{year}:")
}
fn depreciation_natural_key(year: i32, asset_id: &str) -> String {
    format!("{}dep:{asset_id}", close_year_key_prefix(year))
}
fn accrual_natural_key(year: i32, accrual_id: &str) -> String {
    format!("{}acc:{accrual_id}", close_year_key_prefix(year))
}
fn correction_natural_key(year: i32, correction_id: &str) -> String {
    format!("{}corr:{correction_id}", close_year_key_prefix(year))
}
fn tax_natural_key(year: i32) -> String {
    format!("{}tax", close_year_key_prefix(year))
}

fn income_tax_entry(income_tax: Option<&StatementIncomeTax>) -> Option<&IncomeTaxEntry> {
    match income_tax? {
        StatementIncomeTax::Computed(computation) => computation.proposed_entry.as_ref(),
        StatementIncomeTax::NotComputed { .. } => None,
    }
}

fn tax_voucher(
    entry: &IncomeTaxEntry,
    document_date: Date,
    posting_date: Date,
) -> Result<VoucherDraft, ProcessError> {
    let eur = Currency::new("EUR").expect("EUR is a valid currency");
    let amount: Decimal = entry.amount.parse().map_err(|_| {
        ProcessError::JournalCorrupt(format!(
            "unreadable income tax entry amount {:?}",
            entry.amount
        ))
    })?;
    let amount = Money::new(amount, eur);
    let postings = vec![
        Posting {
            account: AccountId::new(entry.debit_account.clone()).map_err(|e| {
                ProcessError::JournalCorrupt(format!("bad income tax debit account: {e}"))
            })?,
            amount: amount.clone(),
            side: Side::Debit,
            vat_code: None,
        },
        Posting {
            account: AccountId::new(entry.credit_account.clone()).map_err(|e| {
                ProcessError::JournalCorrupt(format!("bad income tax credit account: {e}"))
            })?,
            amount,
            side: Side::Credit,
            vat_code: None,
        },
    ];
    VoucherDraft::new(
        document_date,
        posting_date,
        entry.description.clone(),
        postings,
        None,
    )
    .map_err(|e| ProcessError::from(aggountant_ledger::LedgerError::from(e)))
}

/// A D7 pre-close reclassification (`voucher correct`): a balanced adjustment sealed
/// on its **own** approval (thin commit boundary), before `ApproveStatements`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorrectionInput {
    pub correction_id: String,
    pub description: String,
    pub debit_account: AccountId,
    pub credit_account: AccountId,
    pub amount: Money,
}

/// One row of the previous year's adopted financial statements entered in the
/// first year with the program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComparisonRowInput {
    pub row_id: String,
    pub amount: Money,
}

/// The previous year's figures as the close input declares them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ComparisonInput {
    /// The company's very first fiscal year: no previous year exists.
    #[serde(alias = "first_year")]
    FirstFiscalYear,
    /// The adopted financial statements of a previous year kept outside the
    /// program, entered row by row in the current statement layout.
    Entered {
        fiscal_year: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Date>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<Date>,
        rows: Vec<ComparisonRowInput>,
    },
}

/// Structured input for `close-year` (CLI stdin JSON).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CloseYearInput {
    pub year: i32,
    /// The previous fiscal year's figures. Omitted when the previous year is
    /// sealed in this program (its figures come from the ledger); required in
    /// the first year with the program (entered adopted statements) or when the
    /// company states explicitly that this is its first fiscal year.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison: Option<ComparisonInput>,
    /// Fixed assets that the previous sealed year's register does not carry, and
    /// carried ones restated with this year's `book_value_end`. A computed
    /// depreciation amount is never here; an asset the user depreciates themselves
    /// states its closing book value instead.
    #[serde(default)]
    pub assets: Vec<AssetInput>,
    /// Ids of carried assets that leave the register in this year (sold or
    /// scrapped), or that are given again in `assets` with other values. They are
    /// not depreciated by the Run unless given again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_assets: Vec<String>,
    /// Accruals to book (jaksotukset).
    #[serde(default)]
    pub accruals: Vec<AccrualInput>,
    /// D7 pre-close reclassifications, each sealed on its own approval.
    #[serde(default)]
    pub corrections: Vec<CorrectionInput>,
    /// The income tax computation or the choice to give the tax as a correction.
    /// Omitted on the second chart edition computes it from the books; omitted on
    /// an edition without income-tax accrual accounts states that it was not
    /// computed. Give `{"mode":"not_computed"}` to choose a correction instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub income_tax: Option<IncomeTaxInput>,
    /// The evidenced long-term portions of balances whose accounts cannot
    /// establish the split. It is supplemental display data, bound by the
    /// statements hash, not a change to any statement figure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maturity: Option<Box<MaturitySchedule>>,
}

/// Run-scoped state persisted so answer/resume re-derive the exact drafts + the
/// bound statement bytes (the Preview binding depends on this being durable).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CloseYearState {
    year: i32,
    policy_set: String,
    subperiods: Vec<String>,
    next_open_period: String,
    /// `YYYY-MM-DD` document date for the adjustments (fiscal-year end).
    doc_date: String,
    /// `YYYY-MM-DD` posting date for the adjustments (next open period).
    posting_date: String,
    input: CloseYearInput,
    /// The depreciation lines computed at start, which the `ApproveAdjustments` gate
    /// binds and `seal-adjustments` seals. Absent in a Run started before they were
    /// persisted; such a Run recomputes them from `input.assets`.
    #[serde(default)]
    depreciation: Option<Vec<DepreciationLine>>,
    /// The year's fixed-asset register planned at start: `ApproveAdjustments` binds
    /// it and `SealYear` stores it. Absent in a Run started before the register
    /// existed; such a Run plans it when it is needed.
    #[serde(default)]
    asset_register: Option<AssetRegister>,
    /// The computed statements, once `compute-statements` has run.
    statements: Option<Statements>,
    /// The tase-erittelyt built when `ApproveTaseErittelyt` opened: the gate's hash
    /// covers exactly these, `close-year show` shows them and the archive keeps them.
    #[serde(default)]
    tase_erittelyt: Option<TaseErittelyt>,
    /// The liitetiedot built when `ApproveLiitetiedot` opened (as above).
    #[serde(default)]
    liitetiedot: Option<Liitetiedot>,
    /// The income tax computation bound by `ApproveAdjustments` and carried into
    /// the statements and the archive, or the statement that it was not computed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    income_tax: Option<StatementIncomeTax>,
}

/// Read-only close-year facts used by the chart-change preflight.
#[derive(Debug, Clone)]
pub(crate) struct CloseYearPreflight {
    pub year: i32,
    pub posting_date: Date,
    pub archive_missing: bool,
}

/// One non-blocking warning about figures or state a reader should check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CloseYearWarning {
    pub code: String,
    pub message: String,
    /// The same in Finnish for the owner's year-end draft, without codes or
    /// account numbers.
    #[serde(skip)]
    pub owner_text: String,
}

/// The start of a `close-year` Run (the `RunView` plus the computed adjustment
/// preview a CLI echoes for the `ApproveAdjustments` gate).
#[derive(Debug, Clone, Serialize)]
pub struct CloseYearStart {
    #[serde(flatten)]
    pub run: RunView,
    pub depreciation: Vec<DepreciationLine>,
    /// The year's fixed assets: opening book value, depreciation and closing book
    /// value of each, and the assets removed.
    pub asset_register: AssetRegister,
    /// The sealed year whose register the carried assets open from, if any.
    pub opening_register_year: Option<i32>,
    /// Non-blocking findings about the year's figures or VAT filings.
    pub warnings: Vec<CloseYearWarning>,
    /// The income tax computation line by line, or the statement that the program
    /// did not compute it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub income_tax: Option<StatementIncomeTax>,
}

/// `close-year start --dry-run`: what a start with this input would compute, and
/// what would block it. Nothing is written.
#[derive(Debug, Clone, Serialize)]
pub struct CloseYearPreview {
    pub dry_run: bool,
    pub year: i32,
    /// True when `close-year start` with the same input would start a Run that can
    /// proceed past its first approval now (`blockers` is empty).
    pub would_start: bool,
    /// True when the dry run needed a previous-year comparison and the input did
    /// not give one: `statements` is then the current year's draft without a
    /// comparison column, and the start is blocked until the comparison is given.
    pub comparison_missing: bool,
    /// What blocks the start (same items `close-year start` reports).
    pub blockers: Vec<String>,
    pub opening_register_year: Option<i32>,
    pub asset_register: AssetRegister,
    pub depreciation: Vec<DepreciationLine>,
    pub accruals: Vec<AccrualInput>,
    pub corrections: Vec<CorrectionInput>,
    /// Non-blocking findings about the year's figures or VAT filings.
    pub warnings: Vec<CloseYearWarning>,
    /// The income tax computation line by line, or the statement that the program
    /// did not compute it, and the proposed tax entry when one is needed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub income_tax: Option<StatementIncomeTax>,
    /// The next open period the adjustments would be posted in, when there is one.
    pub adjustment_period: Option<String>,
    /// The income statement and balance sheet as they would be with this input's
    /// depreciation, accruals and corrections included, computed by the same
    /// projection the real run uses after sealing them. Absent when the opening
    /// position cannot yet be built (the previous year is still open).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statements: Option<Statements>,
    /// The maturity notice inside [`Self::statements`], kept at this level for
    /// callers that read the preview's notice without the full statements.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maturity_notice: Option<aggountant_domain::PmaMaturityNotice>,
    pub message: String,
}

/// `close-year document show`: the read-only year-end draft, its metadata and
/// rendered HTML. Nothing in the books, a run or the archive changes.
#[derive(Debug, Clone, Serialize)]
pub struct CloseYearDocument {
    pub year: i32,
    /// Current interview input revision, starting at zero.
    pub revision: u64,
    pub binding: String,
    pub comparison_missing: bool,
    pub statements_available: bool,
    /// The current blockers in the preview's stable ids (without the preview's own
    /// open-run blocker).
    pub blockers: Vec<String>,
    pub warnings: Vec<CloseYearWarning>,
    pub points: Vec<DocumentPoint>,
    pub stable_keys: Vec<String>,
    pub notes_available: bool,
    pub notes_message: String,
    pub next_action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    /// The complete structured draft view behind the HTML.
    pub document: YearDocument,
    /// The self-contained HTML draft; the caller decides where it goes.
    #[serde(skip)]
    pub html: String,
}

/// `close-year show`: the Run plus the content of its open gate, so an approval is
/// given on the exact content whose hash the gate recorded.
#[derive(Debug, Clone, Serialize)]
pub struct CloseYearShow {
    #[serde(flatten)]
    pub run: RunView,
    /// `None` when no gate is open (the Run is running, completed or rejected).
    pub open_gate: Option<CloseYearGateView>,
}

/// The open gate and what it binds. `content` hashed the way the gate hashes it
/// ([`GateContent::snapshot_hash`]) equals `snapshot_hash`; the view is refused
/// otherwise.
#[derive(Debug, Clone, Serialize)]
pub struct CloseYearGateView {
    pub gate_id: String,
    pub gate_kind: String,
    pub snapshot_hash: String,
    #[serde(flatten)]
    pub content: GateContent,
    /// For `ApproveAdjustments`: the Run's D7 corrections. They are outside the
    /// gate's hash (each is sealed on its own `seal-correction` call, all before the
    /// gate can be approved), but they are part of the year-end entries the user
    /// approves.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub corrections: Vec<CorrectionStatus>,
    /// Non-blocking findings about the year's figures or VAT filings.
    pub warnings: Vec<CloseYearWarning>,
}

/// One D7 correction and whether it is already sealed.
#[derive(Debug, Clone, Serialize)]
pub struct CorrectionStatus {
    #[serde(flatten)]
    pub correction: CorrectionInput,
    pub sealed: bool,
}

/// What to do next with a `close-year` Run: every close-year command returns it
/// beside the Run, so an agent follows `next_command` instead of inferring the next
/// step from the gate list. `message` names the open gate and what approving it
/// puts permanently into the books.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CloseYearNext {
    pub message: String,
    /// `None` when the Run has ended and nothing is left to do with it.
    pub next_command: Option<String>,
}

/// What a close-year command reports beside the Run: the result of `close-year
/// show` names the command that answers the open gate, every other command the
/// `close-year show` that displays the content to approve first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseYearNextFor {
    Show,
    Other,
}

/// What a close-year gate binds, one variant per gate.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", content = "content", rename_all = "snake_case")]
pub enum GateContent {
    /// `ApproveAdjustments`: the computed depreciation and the accruals.
    Adjustments(AdjustmentsContent),
    /// `ApproveTaseErittelyt`.
    TaseErittelyt(TaseErittelyt),
    /// `ApproveLiitetiedot`.
    Liitetiedot(Liitetiedot),
    /// `ApproveStatements` (Preview): the exact statement bytes `SealYear` seals.
    Statements(Box<Statements>),
}

/// The `ApproveAdjustments` content.
#[derive(Debug, Clone, Serialize)]
pub struct AdjustmentsContent {
    pub depreciation: Vec<DepreciationLine>,
    pub accruals: Vec<AccrualInput>,
    /// The year's fixed-asset register, which the year seal stores for the next
    /// close. Absent (and outside the hash) in a Run started before it existed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_register: Option<AssetRegister>,
    /// The income tax computation and proposed entry, bound by this approval with
    /// the other adjustments. Absent in a Run started before it existed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub income_tax: Option<StatementIncomeTax>,
}

impl GateContent {
    /// The gate's snapshot hash of this content: the one place each gate's hash is
    /// defined, used both when the gate opens and when its content is shown.
    pub fn snapshot_hash(&self) -> String {
        match self {
            Self::Adjustments(a) => adjustments_hash(
                &a.depreciation,
                &a.accruals,
                a.asset_register.as_ref(),
                a.income_tax.as_ref(),
            ),
            Self::TaseErittelyt(te) => te.statements_hash(),
            Self::Liitetiedot(lt) => lt.statements_hash(),
            Self::Statements(s) => s.statements_hash(),
        }
    }
}

impl ProcessEngine {
    fn close_year_state_path(&self, run_id: &str) -> PathBuf {
        self.run_dir(run_id).join("close_year_state.json")
    }

    fn write_close_year_state(
        &self,
        run_id: &str,
        state: &CloseYearState,
    ) -> Result<(), ProcessError> {
        let bytes =
            serde_json::to_vec_pretty(state).map_err(|e| ProcessError::Store(e.to_string()))?;
        let path = self.close_year_state_path(run_id);
        let tmp = path.with_extension("json.tmp");
        {
            let mut f = fs::File::create(&tmp).map_err(|e| ProcessError::Store(e.to_string()))?;
            f.write_all(&bytes)
                .map_err(|e| ProcessError::Store(e.to_string()))?;
            f.sync_all()
                .map_err(|e| ProcessError::Store(e.to_string()))?;
        }
        fs::rename(&tmp, &path).map_err(|e| ProcessError::Store(e.to_string()))?;
        Ok(())
    }

    fn read_close_year_state(&self, run_id: &str) -> Result<CloseYearState, ProcessError> {
        let bytes = fs::read(self.close_year_state_path(run_id))
            .map_err(|e| ProcessError::Store(format!("close-year state unreadable: {e}")))?;
        serde_json::from_slice(&bytes)
            .map_err(|e| ProcessError::JournalCorrupt(format!("close-year state corrupt: {e}")))
    }

    /// Read-only close-year facts for the chart-change preflight: statement and
    /// adjustment-posting dates plus whether a completed sealed year still lacks
    /// its archive.
    pub(crate) fn close_year_preflight(
        &self,
        run_id: &str,
    ) -> Result<CloseYearPreflight, ProcessError> {
        let state = self.read_close_year_state(run_id)?;
        let posting_date = parse_date(&state.posting_date)?;
        let archive_missing = !self.archive_path(state.year).is_file();
        Ok(CloseYearPreflight {
            year: state.year,
            posting_date,
            archive_missing,
        })
    }

    /// Every close-year voucher of `year` already in the books: attributed to the
    /// year or sealed under the year's key but not yet attributed.
    fn existing_close_year_vouchers(
        &self,
        ledger: &Ledger,
        year: i32,
    ) -> Result<BTreeMap<String, VoucherView>, ProcessError> {
        let prefix = close_year_key_prefix(year);
        let mut existing = BTreeMap::new();
        for attribution in ledger.adjustment_attributions_for_year(year)? {
            let view = ledger.voucher(attribution.voucher_number)?;
            let key = view.provenance.natural_key.clone();
            if key.starts_with(&prefix) {
                existing.insert(key, view);
            }
        }
        for (number, key) in ledger.unattributed_vouchers_with_key_prefix(&prefix)? {
            if let std::collections::btree_map::Entry::Vacant(entry) = existing.entry(key) {
                entry.insert(ledger.voucher(number)?);
            }
        }
        Ok(existing)
    }

    /// Keep an already sealed depreciation amount when its figures match an older
    /// build's calculation: the same plan without the last-year cent remainder,
    /// under truncation or the older half-up rounding. The sealed voucher is
    /// immutable; a new run must replay it and plan the register with its amount,
    /// while genuinely changed figures are still refused.
    fn reconcile_existing_depreciation(
        &self,
        ledger: &Ledger,
        fiscal_year: &aggountant_model::FiscalYear,
        input: &CloseYearInput,
        existing: &BTreeMap<String, VoucherView>,
        plan: &mut AssetPlan,
    ) -> Result<(), ProcessError> {
        let year = fiscal_year.year();
        let doc_date = fiscal_year.end();
        let opening = ledger.opening_asset_register(year)?;
        let mut legacy_inputs: BTreeMap<String, (AssetInput, bool)> = BTreeMap::new();
        for asset in &plan.register.assets {
            let given = input
                .assets
                .iter()
                .find(|given| given.asset_id == asset.asset_id);
            let stated = given.is_some_and(|given| given.book_value_end.is_some());
            let asset_class = match asset.source {
                AssetSource::Input => given
                    .and_then(|given| given.asset_class.clone())
                    .or_else(|| asset.asset_class.clone()),
                AssetSource::Carried => opening
                    .as_ref()
                    .and_then(|register| {
                        register
                            .assets
                            .iter()
                            .find(|prev| prev.asset_id == asset.asset_id)
                    })
                    .and_then(|prev| prev.asset_class.clone())
                    .or_else(|| asset.asset_class.clone())
                    .or_else(|| given.and_then(|given| given.asset_class.clone())),
            };
            let legacy_input = AssetInput {
                asset_id: asset.asset_id.clone(),
                asset_class,
                expense_account: asset.expense_account.clone(),
                accumulated_account: asset.accumulated_account.clone(),
                acquisition_cost: asset.acquisition_cost.clone(),
                book_value_start: asset.book_value_start.clone(),
                book_value_end: None,
            };
            legacy_inputs.insert(asset.asset_id.clone(), (legacy_input, stated));
        }
        for line in &mut plan.depreciation {
            let key = depreciation_natural_key(year, &line.asset_id);
            let Some(view) = existing.get(&key) else {
                continue;
            };
            let posting = view.body.posting_date();
            let fresh = depreciation_voucher(line, doc_date, posting).map_err(map_domain)?;
            if ledger.draft_request_hash(&fresh)? == view.provenance.request_hash {
                continue;
            }
            let Some((legacy_input, stated)) = legacy_inputs.get(&line.asset_id) else {
                continue;
            };
            let mut matched = None;
            for candidate in
                legacy_depreciation_lines(fiscal_year, legacy_input, depreciation_rate_table())
                    .map_err(map_domain)?
            {
                let draft =
                    depreciation_voucher(&candidate, doc_date, posting).map_err(map_domain)?;
                if ledger.draft_request_hash(&draft)? == view.provenance.request_hash {
                    matched = Some(candidate);
                    break;
                }
            }
            let Some(candidate) = matched else {
                continue;
            };
            *line = candidate;
            // An asset whose book_value_end the input stated keeps that value.
            if !*stated {
                if let Some(asset) = plan
                    .register
                    .assets
                    .iter_mut()
                    .find(|asset| asset.asset_id == line.asset_id)
                {
                    asset.depreciation = line.amount.clone();
                    asset.book_value_end = Money::new(
                        asset.book_value_start.amount() - line.amount.amount(),
                        line.amount.currency().clone(),
                    );
                }
            }
        }
        // A legacy amount can be 0.01 where the current calculation yields 0.00;
        // that line is absent from the fresh plan, so restore it from the
        // effective asset facts when it matches the sealed voucher.
        let mut restored = Vec::new();
        for asset in &mut plan.register.assets {
            if plan
                .depreciation
                .iter()
                .any(|line| line.asset_id == asset.asset_id)
            {
                continue;
            }
            let key = depreciation_natural_key(year, &asset.asset_id);
            let Some(view) = existing.get(&key) else {
                continue;
            };
            let Some((legacy_input, stated)) = legacy_inputs.get(&asset.asset_id) else {
                continue;
            };
            let posting = view.body.posting_date();
            let mut matched = None;
            for legacy in
                legacy_depreciation_lines(fiscal_year, legacy_input, depreciation_rate_table())
                    .map_err(map_domain)?
            {
                let draft = depreciation_voucher(&legacy, doc_date, posting).map_err(map_domain)?;
                if ledger.draft_request_hash(&draft)? == view.provenance.request_hash {
                    matched = Some(legacy);
                    break;
                }
            }
            let Some(legacy) = matched else {
                continue;
            };
            if !*stated {
                asset.depreciation = legacy.amount.clone();
                asset.book_value_end = Money::new(
                    asset.book_value_start.amount() - legacy.amount.amount(),
                    legacy.amount.currency().clone(),
                );
            }
            restored.push(legacy);
        }
        plan.depreciation.extend(restored);
        Ok(())
    }

    /// The currently open period where new adjustments and corrections belong, and
    /// its first day. Existing sealed vouchers keep their own posting dates, so a
    /// month closed after the gate opened does not strand a new run or an unsealed
    /// adjustment.
    fn current_adjustment_period(
        &self,
        ledger: &Ledger,
        state: &CloseYearState,
    ) -> Result<(PeriodId, Date), ProcessError> {
        let fiscal_year = ledger.fiscal_year(state.year)?;
        let subperiods: Vec<PeriodId> = state
            .subperiods
            .iter()
            .map(|p| PeriodId::parse(p))
            .collect::<Result<_, _>>()
            .map_err(|e| ProcessError::JournalCorrupt(format!("bad subperiod: {e}")))?;
        let next_open = adjustment_period(ledger, &fiscal_year, &subperiods)?;
        let posting_date = first_day_of_period(&next_open)?;
        Ok((next_open, posting_date))
    }

    /// Refuse a changed figure for an adjustment already sealed under the same
    /// natural key: a sealed voucher is immutable, and changing the input would
    /// otherwise fail later when the seal is replayed. A new adjustment is the way
    /// to record a difference.
    #[allow(clippy::too_many_arguments)]
    fn changed_sealed_adjustment(
        &self,
        ledger: &Ledger,
        fiscal_year: &aggountant_model::FiscalYear,
        input: &CloseYearInput,
        depreciation: &[DepreciationLine],
        income_tax: Option<&StatementIncomeTax>,
        doc_date: Date,
        existing: &BTreeMap<String, VoucherView>,
    ) -> Result<Option<String>, ProcessError> {
        let year = fiscal_year.year();
        let differs = |view: &VoucherView, draft: &VoucherDraft| -> Result<bool, ProcessError> {
            Ok(ledger.draft_request_hash(draft)? != view.provenance.request_hash)
        };
        for line in depreciation {
            let key = depreciation_natural_key(year, &line.asset_id);
            if let Some(view) = existing.get(&key) {
                let posting = view.body.posting_date();
                let draft = depreciation_voucher(line, doc_date, posting).map_err(map_domain)?;
                if differs(view, &draft)? {
                    return Ok(Some(changed_adjustment_message(year, &key, view.number)));
                }
            }
        }
        for accrual in &input.accruals {
            let key = accrual_natural_key(year, &accrual.accrual_id);
            if let Some(view) = existing.get(&key) {
                let posting = view.body.posting_date();
                let draft = accrual_voucher(accrual, doc_date, posting).map_err(map_domain)?;
                if differs(view, &draft)? {
                    return Ok(Some(changed_adjustment_message(year, &key, view.number)));
                }
            }
        }
        for correction in &input.corrections {
            let key = correction_natural_key(year, &correction.correction_id);
            if let Some(view) = existing.get(&key) {
                let posting = view.body.posting_date();
                let draft = build_correction_draft(correction, doc_date, posting)?;
                if differs(view, &draft)? {
                    return Ok(Some(changed_adjustment_message(year, &key, view.number)));
                }
            }
        }
        if let Some(entry) = income_tax_entry(income_tax) {
            let key = tax_natural_key(year);
            if let Some(view) = existing.get(&key) {
                let posting = view.body.posting_date();
                let draft = tax_voucher(entry, doc_date, posting)?;
                if differs(view, &draft)? {
                    return Ok(Some(changed_adjustment_message(year, &key, view.number)));
                }
            }
        }
        Ok(None)
    }

    /// Refuse when a planned voucher's figures differ from an already sealed one
    /// with the same key. Checked before a gate opens or while it is still open.
    fn assert_state_adjustments_unchanged(
        &self,
        state: &CloseYearState,
    ) -> Result<(), ProcessError> {
        let ledger = Ledger::open(&self.home)?;
        let fiscal_year = ledger.fiscal_year(state.year)?;
        let doc_date = parse_date(&state.doc_date)?;
        let depreciation = self.depreciation_lines(state)?;
        let existing = self.existing_close_year_vouchers(&ledger, state.year)?;
        if let Some(message) = self.changed_sealed_adjustment(
            &ledger,
            &fiscal_year,
            &state.input,
            &depreciation,
            state.income_tax.as_ref(),
            doc_date,
            &existing,
        )? {
            return Err(ProcessError::CloseYearAdjustmentChanged(message));
        }
        self.assert_income_tax_unchanged(state)
    }

    /// The year's accounts after this Run's planned adjustments, from the ledger's
    /// opening position, the year's sealed vouchers and only the planned vouchers
    /// not yet attributed (so an earlier run's replayed adjustment is neither
    /// double-counted nor omitted). `None` when the previous year is still open and
    /// the opening position cannot be built.
    fn projected_signed_balances(
        &self,
        ledger: &Ledger,
        year: i32,
        input: &CloseYearInput,
        depreciation: &[DepreciationLine],
        doc_date: Date,
        posting_date: Date,
    ) -> Result<Option<BTreeMap<String, Decimal>>, ProcessError> {
        let data = match ledger.fiscal_year_data(year) {
            Ok(data) => data,
            Err(aggountant_ledger::LedgerError::PeriodNotSealed(_)) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let attributed = self.attributed_natural_keys(year)?;
        let mut signed: BTreeMap<String, Decimal> = BTreeMap::new();
        if let Some(opening) = &data.opening_balance {
            add_posting_sum(&mut signed, opening.postings());
        }
        for voucher in &data.vouchers {
            add_posting_sum(&mut signed, voucher.postings());
        }
        for line in depreciation {
            let key = depreciation_natural_key(year, &line.asset_id);
            if !attributed.contains(&key) {
                let draft =
                    depreciation_voucher(line, doc_date, posting_date).map_err(map_domain)?;
                add_posting_sum(&mut signed, draft.postings());
            }
        }
        for accrual in &input.accruals {
            let key = accrual_natural_key(year, &accrual.accrual_id);
            if !attributed.contains(&key) {
                let draft = accrual_voucher(accrual, doc_date, posting_date).map_err(map_domain)?;
                add_posting_sum(&mut signed, draft.postings());
            }
        }
        for correction in &input.corrections {
            let key = correction_natural_key(year, &correction.correction_id);
            if !attributed.contains(&key) {
                let draft = build_correction_draft(correction, doc_date, posting_date)?;
                add_posting_sum(&mut signed, draft.postings());
            }
        }
        Ok(Some(signed))
    }

    /// The non-blocking findings for the year: negative equity, VAT periods not
    /// filed, an undepreciated carried asset and balances on fixed-asset accounts
    /// outside the register. The close may seal these figures because they can be
    /// correct.
    fn close_year_warnings_for(
        &self,
        ledger: &Ledger,
        subperiods: &[PeriodId],
        plan: &YearPlanInput<'_>,
        asset_register: Option<&AssetRegister>,
        income_tax: Option<&StatementIncomeTax>,
    ) -> Result<Vec<CloseYearWarning>, ProcessError> {
        let mut warnings = Vec::new();
        if matches!(
            plan.input.comparison,
            Some(ComparisonInput::FirstFiscalYear)
        ) {
            if let Ok(data) = ledger.fiscal_year_data(plan.fiscal_year.year()) {
                let mut candidates = BTreeSet::new();
                if let Some(account) =
                    ledger.chart_retained_earnings_account(&data.chart_version)?
                {
                    candidates.insert(account.as_str().to_string());
                }
                for id in ["2250", "2251"] {
                    if data.chart.iter().any(|account| account.id.as_str() == id) {
                        candidates.insert(id.to_string());
                    }
                }
                // Look at the opening evidence itself, not the closing net: a
                // later distribution or reversal must not erase the fact that
                // the opening balances carried an earlier result. An opening
                // balance already aggregates its postings; otherwise sum the
                // candidate postings within the first voucher touching each.
                let mut carried_amounts: BTreeMap<String, Decimal> = BTreeMap::new();
                if let Some(opening) = &data.opening_balance {
                    for posting in opening.postings() {
                        let id = posting.account.as_str();
                        let amount = posting.signed_amount();
                        if candidates.contains(id) && !amount.is_zero() {
                            *carried_amounts.entry(id.to_string()).or_default() += amount;
                        }
                    }
                } else {
                    let mut recorded = BTreeSet::new();
                    for voucher in &data.vouchers {
                        let mut in_voucher: BTreeMap<String, Decimal> = BTreeMap::new();
                        for posting in voucher.postings() {
                            let id = posting.account.as_str();
                            let amount = posting.signed_amount();
                            if candidates.contains(id) && !amount.is_zero() {
                                *in_voucher.entry(id.to_string()).or_default() += amount;
                            }
                        }
                        for (id, amount) in in_voucher {
                            if !amount.is_zero() && recorded.insert(id.clone()) {
                                carried_amounts.insert(id, amount);
                            }
                        }
                    }
                }
                let names: BTreeMap<&str, &str> = data
                    .chart
                    .iter()
                    .map(|account| (account.id.as_str(), account.name.as_str()))
                    .collect();
                let carried: Vec<String> = carried_amounts
                    .iter()
                    .map(|(id, amount)| {
                        format!(
                            "{} {} ({})",
                            id,
                            names.get(id.as_str()).copied().unwrap_or(""),
                            aggountant_domain::statement_amount_str(amount.abs())
                        )
                    })
                    .collect();
                if !carried.is_empty() {
                    let amounts: Vec<String> = carried_amounts
                        .iter()
                        .map(|(id, amount)| {
                            named_amount(
                                names.get(id.as_str()).copied().unwrap_or(id),
                                // As in equity: a carried loss is negative.
                                -*amount,
                            )
                        })
                        .collect();
                    warnings.push(CloseYearWarning {
                        code: WARNING_FIRST_YEAR_PRIOR_RESULT.to_string(),
                        message: format!(
                            "`comparison` declares fiscal year {} the company's first fiscal year, \
                             but the opening balances carry an earlier year's result or retained \
                             earnings on {}; a mid-year change of system in the first fiscal year \
                             is allowed, but otherwise give the previous year's adopted statement \
                             rows in `comparison` (kind `entered`) so the comparison column is not \
                             missing",
                            plan.fiscal_year.year(),
                            carried.join("; ")
                        ),
                        owner_text: format!(
                            "Tilikausi {} on merkitty yhtiön ensimmäiseksi, mutta kirjanpidossa on aiempien vuosien tulosta: {}. Jos yhtiöllä on ollut aiempi tilikausi, anna sen tilinpäätös agentille, niin edellisen vuoden luvut saadaan mukaan.",
                            plan.fiscal_year.year(),
                            join_fi(&amounts)
                        ),
                    });
                }
            }
            if !warnings
                .iter()
                .any(|warning| warning.code == WARNING_FIRST_YEAR_PRIOR_RESULT)
            {
                if let Ok(activity) = ledger.prior_fiscal_year_activity(plan.fiscal_year.year()) {
                    if activity.vouchers > 0 && activity.opening_only {
                        let earlier_year = activity
                            .earliest_fiscal_year
                            .map(|year| year.to_string())
                            .unwrap_or_else(|| "an earlier fiscal year".to_string());
                        let earlier_date = activity
                            .earliest_posting_date
                            .map(|date| date.to_string())
                            .unwrap_or_else(|| "an earlier date".to_string());
                        warnings.push(CloseYearWarning {
                            code: WARNING_FIRST_YEAR_PRIOR_ACTIVITY.to_string(),
                            message: format!(
                                "`comparison` declares fiscal year {} the company's first fiscal \
                                 year, but the ledger holds {} opening-balance voucher(s) dated \
                                 {earlier_date} in fiscal year {earlier_year}; an opening voucher \
                                 dated the last day before the first fiscal year is an allowed way \
                                 to start, but confirm this is the company's first fiscal year, or \
                                 give the previous year's adopted statement rows in `comparison` \
                                 (kind `entered`) so the comparison column is not missing",
                                plan.fiscal_year.year(),
                                activity.vouchers
                            ),
                            owner_text: format!(
                                "Tilikausi {} on merkitty yhtiön ensimmäiseksi, mutta avaavat saldot on kirjattu edelliselle tilikaudelle. Jos yhtiöllä on ollut aiempi tilikausi, anna sen tilinpäätös agentille, niin edellisen vuoden luvut saadaan mukaan.",
                                plan.fiscal_year.year()
                            ),
                        });
                    }
                }
            }
        }
        if let Some(register) = asset_register {
            for asset in &register.assets {
                if asset.source == AssetSource::Carried
                    && asset.asset_class.is_none()
                    && asset.depreciation.amount().is_zero()
                    && !asset.book_value_start.amount().is_zero()
                {
                    warnings.push(CloseYearWarning {
                        code: WARNING_ASSET_NOT_DEPRECIATED.to_string(),
                        message: format!(
                            "asset {:?} is carried at {} EUR with no asset_class and no \
                             depreciation was booked for it in fiscal year {}; if it should \
                             be depreciated, give it in `assets` with the carried figures and \
                             this year's `book_value_end`, and book the depreciation as a \
                             correction; if it was sold or scrapped, record the disposal and \
                             name it in `removed_assets`",
                            asset.asset_id,
                            aggountant_domain::statement_amount_str(asset.book_value_end.amount()),
                            plan.fiscal_year.year()
                        ),
                        owner_text: format!(
                            "Omaisuudesta ”{}” ei ole kirjattu poistoa, eli sen arvoa ei ole pienennetty tällä tilikaudella. Arvo kirjanpidossa on {}. Jos omaisuus on myyty tai romutettu, kerro siitä agentille.",
                            asset.asset_id,
                            aggountant_domain::format_eur_unit(asset.book_value_end.amount())
                        ),
                    });
                }
            }
        }
        if let Some(mut signed) = self.projected_signed_balances(
            ledger,
            plan.fiscal_year.year(),
            plan.input,
            plan.depreciation,
            plan.doc_date,
            plan.posting_date,
        )? {
            if let Some(entry) = income_tax_entry(income_tax) {
                let year = plan.fiscal_year.year();
                let attributed = self.attributed_natural_keys(year)?;
                if !attributed.contains(&tax_natural_key(year)) {
                    let draft = tax_voucher(entry, plan.doc_date, plan.posting_date)?;
                    add_posting_sum(&mut signed, draft.postings());
                }
            }
            let (_, chart) = ledger.chart_for_year(plan.fiscal_year.year())?;
            let kinds: BTreeMap<&str, AccountKind> =
                chart.iter().map(|a| (a.id.as_str(), a.kind)).collect();
            let mut equity = Decimal::ZERO;
            for (account, sum) in &signed {
                if let Some(AccountKind::Equity | AccountKind::Income | AccountKind::Expense) =
                    kinds.get(account.as_str())
                {
                    equity -= *sum;
                }
            }
            if equity < Decimal::ZERO {
                warnings.push(CloseYearWarning {
                    code: WARNING_NEGATIVE_EQUITY.to_string(),
                    message: format!(
                        "equity at the end of fiscal year {} is {} EUR (negative); check the \
                         figures, because the close can still be sealed with negative equity",
                        plan.fiscal_year.year(),
                        aggountant_domain::statement_amount_str(equity)
                    ),
                    owner_text: format!(
                        "Oma pääoma on miinuksella: {}. Tarkista ensin, että luvut ovat oikein. Jos ovat, hallituksen on selvitettävä heti, pitääkö osakepääoman menettämisestä tehdä ilmoitus kaupparekisteriin.",
                        aggountant_domain::format_eur_unit(equity)
                    ),
                });
            }
            let outside: Vec<(&aggountant_model::Account, Decimal)> = chart
                .iter()
                .filter(|account| {
                    account.kind == AccountKind::Asset
                        && is_fixed_asset_prefix(account.id.as_str())
                        && !is_fixed_asset_account(account.id.as_str())
                })
                .filter_map(|account| {
                    let balance = signed
                        .get(account.id.as_str())
                        .copied()
                        .unwrap_or(Decimal::ZERO);
                    (!balance.is_zero()).then_some((account, balance))
                })
                .collect();
            if !outside.is_empty() {
                let listed: Vec<String> = outside
                    .iter()
                    .map(|(account, balance)| {
                        format!(
                            "{} {} ({})",
                            account.id,
                            account.name,
                            aggountant_domain::statement_amount_str(*balance)
                        )
                    })
                    .collect();
                let named: Vec<String> = outside
                    .iter()
                    .map(|(account, balance)| named_amount(&account.name, *balance))
                    .collect();
                warnings.push(CloseYearWarning {
                    code: WARNING_ASSET_OUTSIDE_REGISTER.to_string(),
                    message: format!(
                        "fixed-asset accounts outside the depreciation register hold balances: \
                         {}; the register comparison leaves them out, so check that the balances \
                         belong on those accounts and disclose them in the notes before sealing",
                        listed.join("; ")
                    ),
                    owner_text: format!(
                        "Yhtiöllä on omaisuutta, josta ohjelma ei laske poistoja: {}. Tarkista, että summat ovat oikein ja että omaisuus on edelleen yhtiöllä. Kerro siitä myös liitetiedoissa.",
                        join_fi(&named)
                    ),
                });
            }
        }
        let mut earlier = Vec::new();
        let mut unfiled = Vec::new();
        let first_part = first_program_period(ledger, plan.fiscal_year.year())?;
        for period in subperiods {
            if !ledger.period_view(period)?.vat_filed {
                if first_part.is_some_and(|first| period.last_date() < first) {
                    earlier.push(period.clone());
                } else {
                    unfiled.push(period.clone());
                }
            }
        }
        if !earlier.is_empty() || !unfiled.is_empty() {
            warnings.push(vat_unfiled_warning(&earlier, &unfiled));
        }
        Ok(warnings)
    }

    fn state_warnings(
        &self,
        state: &CloseYearState,
    ) -> Result<Vec<CloseYearWarning>, ProcessError> {
        let ledger = Ledger::open(&self.home)?;
        let fiscal_year = ledger.fiscal_year(state.year)?;
        let subperiods: Vec<PeriodId> = state
            .subperiods
            .iter()
            .map(|p| {
                PeriodId::parse(p)
                    .map_err(|e| ProcessError::JournalCorrupt(format!("bad subperiod {p:?}: {e}")))
            })
            .collect::<Result<_, _>>()?;
        let depreciation = self.depreciation_lines(state)?;
        let doc_date = parse_date(&state.doc_date)?;
        let posting_date = parse_date(&state.posting_date)?;
        let plan = YearPlanInput {
            fiscal_year: &fiscal_year,
            input: &state.input,
            depreciation: &depreciation,
            doc_date,
            posting_date,
        };
        self.close_year_warnings_for(
            &ledger,
            &subperiods,
            &plan,
            state.asset_register.as_ref(),
            state.income_tax.as_ref(),
        )
    }

    /// Refuse a close whose fixed-asset register does not match the fixed-asset
    /// account balances after this Run's planned entries.
    fn asset_register_blocker(
        &self,
        ledger: &Ledger,
        plan: &YearPlanInput<'_>,
        register: &AssetRegister,
    ) -> Result<Option<String>, ProcessError> {
        let Some(signed) = self.projected_signed_balances(
            ledger,
            plan.fiscal_year.year(),
            plan.input,
            plan.depreciation,
            plan.doc_date,
            plan.posting_date,
        )?
        else {
            return Ok(None);
        };
        let (_, chart) = ledger.chart_for_year(plan.fiscal_year.year())?;
        let mut ids = BTreeSet::new();
        let mut names = BTreeMap::new();
        for account in &chart {
            let id = account.id.as_str();
            names.insert(id.to_string(), account.name.clone());
            if account.kind == AccountKind::Asset && is_fixed_asset_account(id) {
                ids.insert(id.to_string());
            }
        }
        for asset in &register.assets {
            if let Some(account) = &asset.accumulated_account {
                ids.insert(account.as_str().to_string());
            }
        }
        let mut ledger_total = Decimal::ZERO;
        let mut involved = Vec::new();
        for id in &ids {
            let balance = signed.get(id).copied().unwrap_or(Decimal::ZERO);
            ledger_total += balance;
            if !balance.is_zero() {
                involved.push((id.clone(), balance));
            }
        }
        let register_total: Decimal = register
            .assets
            .iter()
            .map(|asset| asset.book_value_end.amount())
            .sum();
        if ledger_total == register_total {
            return Ok(None);
        }
        let difference = ledger_total - register_total;
        let account_text = if involved.is_empty() {
            format!("[{}]", ids.into_iter().collect::<Vec<_>>().join(", "))
        } else {
            involved
                .into_iter()
                .map(|(id, balance)| {
                    format!(
                        "{} {} ({})",
                        id,
                        names.get(&id).map(String::as_str).unwrap_or(""),
                        aggountant_domain::statement_amount_str(balance)
                    )
                })
                .collect::<Vec<_>>()
                .join("; ")
        };
        let guidance = if register.assets.is_empty() {
            format!(
                "no asset register for fiscal year {} holds assets; give each depreciable \
                 fixed asset in `assets` with its book value at the start of the year (with \
                 asset_class to have its depreciation computed, or without asset_class and \
                 with book_value_end when you book its depreciation yourself); land, advances, \
                 investments and non-current receivables on 1060, 1100, 1190 and 12xx are \
                 outside the register and are left out, or check that the fixed-asset accounts \
                 belong in this close",
                plan.fiscal_year.year()
            )
        } else {
            "check that every asset in the register is in the books at its book value, that \
             every depreciable fixed asset in the books is in the register (land, advances, \
             investments and non-current receivables on 1060, 1100, 1190 and 12xx are outside \
             it), and that each disposal or scrapping is recorded and named in removed_assets; \
             an asset whose book value your own entries changed is given with book_value_end, \
             its book value at the end of the year"
                .to_string()
        };
        Ok(Some(format!(
            "asset-register-mismatch: fixed-asset accounts [{account_text}]: ledger balance {}, \
             register value {}, difference {}; {guidance}",
            aggountant_domain::statement_amount_str(ledger_total),
            aggountant_domain::statement_amount_str(register_total),
            aggountant_domain::statement_amount_str(difference)
        )))
    }

    fn state_asset_register_blocker(
        &self,
        state: &CloseYearState,
    ) -> Result<Option<String>, ProcessError> {
        let ledger = Ledger::open(&self.home)?;
        let fiscal_year = ledger.fiscal_year(state.year)?;
        let depreciation = self.depreciation_lines(state)?;
        let register = state.asset_register.clone().unwrap_or_default();
        let doc_date = parse_date(&state.doc_date)?;
        let posting_date = parse_date(&state.posting_date)?;
        let plan = YearPlanInput {
            fiscal_year: &fiscal_year,
            input: &state.input,
            depreciation: &depreciation,
            doc_date,
            posting_date,
        };
        self.asset_register_blocker(&ledger, &plan, &register)
    }

    /// Another open close-year run for `year`, with its id, status and open gate.
    fn open_close_year_run(
        &self,
        year: i32,
        last_period: Option<&str>,
    ) -> Result<Option<(String, String, Option<String>)>, ProcessError> {
        for entry in self.list_entries()? {
            if !entry.is_open() {
                continue;
            }
            let Some(summary) = &entry.summary else {
                continue;
            };
            if summary.workflow != "close-year" {
                continue;
            }
            let same_year = match self.read_close_year_state(&entry.run_id) {
                Ok(state) => state.year == year,
                Err(_) => last_period == Some(summary.period.as_str()),
            };
            if same_year {
                let status = serde_json::to_value(summary.status)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_else(|| format!("{:?}", summary.status));
                return Ok(Some((entry.run_id, status, summary.open_gate_id.clone())));
            }
        }
        Ok(None)
    }

    /// Plan the year's income tax from the account balances after this Run's
    /// depreciation, accruals and corrections. `NeedsInput` names a general
    /// account or ownership question the input has not answered; `Deferred` means
    /// the previous year is still open, so the opening position cannot be built
    /// yet (its own blocker stops the close).
    #[allow(clippy::too_many_arguments)]
    fn plan_income_tax(
        &self,
        ledger: &Ledger,
        fiscal_year: &aggountant_model::FiscalYear,
        input: &CloseYearInput,
        depreciation: &[DepreciationLine],
        doc_date: Date,
        posting_date: Date,
        ignore_program_tax_voucher: bool,
    ) -> Result<TaxPlanOutcome, ProcessError> {
        let year = fiscal_year.year();
        let (chart_version, chart) = ledger.chart_for_year(year)?;
        let rules = chart_account_rules(&chart_version);
        let explicit = input.income_tax.as_ref();
        let mode = match explicit.map(|i| i.mode) {
            Some(mode) => mode,
            None => {
                if rules.is_some_and(|r| r.supports_computed_entry()) {
                    IncomeTaxMode::Computed
                } else {
                    IncomeTaxMode::NotComputed
                }
            }
        };
        if mode == IncomeTaxMode::NotComputed {
            let supports = rules.is_some_and(|r| r.supports_computed_entry());
            return Ok(TaxPlanOutcome::Resolved(StatementIncomeTax::NotComputed {
                message: not_computed_message(&chart_version, supports),
            }));
        }
        let Some(rules) = rules else {
            return Err(ProcessError::Ledger(
                aggountant_ledger::LedgerError::from(
                    aggountant_domain::DomainError::IncomeTaxUnavailable(format!(
                        "chart edition {chart_version} has no income-tax account rules; give the tax as a correction"
                    )),
                ),
            ));
        };
        let input_tax = explicit.cloned().unwrap_or_default();
        validate_income_tax_input_shape(&input_tax)
            .map_err(|error| ProcessError::Ledger(aggountant_ledger::LedgerError::from(error)))?;
        let data = match ledger.fiscal_year_data(year) {
            Ok(data) => data,
            Err(aggountant_ledger::LedgerError::PeriodNotSealed(_)) => {
                return Ok(TaxPlanOutcome::Deferred)
            }
            Err(error) => return Err(error.into()),
        };
        let Some(mut signed) = self.projected_signed_balances(
            ledger,
            year,
            input,
            depreciation,
            doc_date,
            posting_date,
        )?
        else {
            return Ok(TaxPlanOutcome::Deferred);
        };
        // A tax voucher sealed by an earlier run for this year is either removed
        // (when verifying this run's own fresh computation after it was sealed)
        // or treated as an already-booked tax entry to compare against, never
        // as a prepayment and never as a second entry.
        let tax_key = tax_natural_key(year);
        let mut program_tax_numbers = BTreeSet::new();
        let mut program_tax_contribution = Decimal::ZERO;
        for attribution in ledger.adjustment_attributions_for_year(year)? {
            let view = ledger.voucher(attribution.voucher_number)?;
            if view.provenance.natural_key == tax_key {
                program_tax_numbers.insert(attribution.voucher_number);
                for posting in view.body.postings() {
                    if posting.account.as_str() == rules.tax_expense_account {
                        program_tax_contribution += posting.signed_amount();
                    }
                }
            }
        }
        if ignore_program_tax_voucher {
            for number in &program_tax_numbers {
                if let Ok(view) = ledger.voucher(*number) {
                    for posting in view.body.postings() {
                        *signed
                            .entry(posting.account.as_str().to_string())
                            .or_default() -= posting.signed_amount();
                    }
                }
            }
        }
        let attributed = self.attributed_natural_keys(year)?;
        let mut manual_tax: Option<Decimal> =
            if !ignore_program_tax_voucher && !program_tax_contribution.is_zero() {
                Some(program_tax_contribution)
            } else {
                None
            };
        for body in &data.vouchers {
            if program_tax_numbers.contains(&body.number()) {
                continue;
            }
            inspect_manual_tax_postings(body.postings(), rules, &mut manual_tax);
        }
        for line in depreciation {
            let key = depreciation_natural_key(year, &line.asset_id);
            if attributed.contains(&key) {
                continue;
            }
            let draft = depreciation_voucher(line, doc_date, posting_date).map_err(map_domain)?;
            inspect_manual_tax_postings(draft.postings(), rules, &mut manual_tax);
        }
        for accrual in &input.accruals {
            let key = accrual_natural_key(year, &accrual.accrual_id);
            if attributed.contains(&key) {
                continue;
            }
            let draft = accrual_voucher(accrual, doc_date, posting_date).map_err(map_domain)?;
            inspect_manual_tax_postings(draft.postings(), rules, &mut manual_tax);
        }
        for correction in &input.corrections {
            let key = correction_natural_key(year, &correction.correction_id);
            if attributed.contains(&key) {
                continue;
            }
            let draft = build_correction_draft(correction, doc_date, posting_date)?;
            inspect_manual_tax_postings(draft.postings(), rules, &mut manual_tax);
        }
        match compute_income_tax(
            fiscal_year.end().year(),
            &chart_version,
            &chart,
            &signed,
            &input_tax,
            manual_tax,
        ) {
            Ok(computation) => Ok(TaxPlanOutcome::Resolved(StatementIncomeTax::Computed(
                Box::new(computation),
            ))),
            Err(aggountant_domain::DomainError::IncomeTaxInputRequired(message)) => Ok(
                TaxPlanOutcome::NeedsInput(format!("income-tax-input-required: {message}")),
            ),
            Err(error) => Err(ProcessError::Ledger(aggountant_ledger::LedgerError::from(
                error,
            ))),
        }
    }

    /// Recompute the income tax from the current books and require it to equal
    /// the calculation the adjustments gate showed. A book change while the gate
    /// was open (for example a reopened period with a new expense) must not leave
    /// a stale tax figure to be sealed. Verification of a fresh run's own sealed
    /// tax voucher ignores that voucher, because the state's calculation was made
    /// before it was sealed; an earlier run's voucher stays part of the books.
    fn assert_income_tax_unchanged(&self, state: &CloseYearState) -> Result<(), ProcessError> {
        let Some(expected) = state.income_tax.as_ref() else {
            return Ok(());
        };
        let ledger = Ledger::open(&self.home)?;
        let fiscal_year = ledger.fiscal_year(state.year)?;
        let depreciation = self.depreciation_lines(state)?;
        let doc_date = parse_date(&state.doc_date)?;
        let posting_date = parse_date(&state.posting_date)?;
        let ignore_program_tax_voucher = matches!(
            expected,
            StatementIncomeTax::Computed(computation) if computation.proposed_entry.is_some()
        );
        let changed = || {
            ProcessError::CloseYearBlocked(format!(
                "close-year for {} is blocked: the income tax calculation no longer matches                  the books it was approved on (the books changed after the adjustments gate                  opened) — reject the open gate and start a new close-year run",
                state.year
            ))
        };
        match self.plan_income_tax(
            &ledger,
            &fiscal_year,
            &state.input,
            &depreciation,
            doc_date,
            posting_date,
            ignore_program_tax_voucher,
        )? {
            TaxPlanOutcome::Resolved(current) if &current == expected => Ok(()),
            TaxPlanOutcome::Resolved(_)
            | TaxPlanOutcome::NeedsInput(_)
            | TaxPlanOutcome::Deferred => Err(changed()),
        }
    }

    /// Start a `close-year` Run: check preconditions (all subperiods `Sealed`,
    /// must-seal, D7 keys), compute the poistot/jaksotukset, persist the plan, and
    /// park on the `ApproveAdjustments` gate.
    pub fn start_close_year(
        &self,
        input: &CloseYearInput,
        policy_set: &PolicySet,
    ) -> Result<CloseYearStart, ProcessError> {
        self.start_close_year_at(input, policy_set, self.clock.as_ref())
    }

    /// As [`start_close_year`], with an alias naming the injected clock.
    pub fn start_close_year_with_clock(
        &self,
        input: &CloseYearInput,
        policy_set: &PolicySet,
        clock: &dyn Clock,
    ) -> Result<CloseYearStart, ProcessError> {
        self.start_close_year_at(input, policy_set, clock)
    }

    /// As [`start_close_year`], with an explicit clock for today's date.
    pub fn start_close_year_at(
        &self,
        input: &CloseYearInput,
        policy_set: &PolicySet,
        clock: &dyn Clock,
    ) -> Result<CloseYearStart, ProcessError> {
        let year = input.year;
        let ledger = Ledger::open(&self.home)?;
        // The year's dates come from the company's fiscal calendar; `year` is the
        // calendar year the fiscal year ends in.
        let fiscal_year = ledger.fiscal_year(year)?;
        assert_not_sealed(&ledger, year)?;
        assert_input_ids(input)?;
        validate_comparison_early(&self.home, &ledger, &fiscal_year, input, &policy_set.id)?;
        let subperiods = ledger.year_close_periods(year)?;
        let last_period = subperiods.last().map(ToString::to_string);
        if let Some((run_id, status, gate)) =
            self.open_close_year_run(year, last_period.as_deref())?
        {
            return Err(ProcessError::CloseYearAlreadyOpen(open_run_message(
                year,
                &run_id,
                &status,
                gate.as_deref(),
            )));
        }
        let today = clock_today(clock)?;
        let mut assets = plan_assets(&ledger, &fiscal_year, input)?;
        let doc_date = fiscal_year.end();
        let existing = self.existing_close_year_vouchers(&ledger, year)?;
        self.reconcile_existing_depreciation(&ledger, &fiscal_year, input, &existing, &mut assets)?;
        let next_open_result = adjustment_period(&ledger, &fiscal_year, &subperiods);
        let placeholder_posting = match &next_open_result {
            Ok(period) => first_day_of_period(period)?,
            Err(_) => doc_date,
        };
        let mut blockers = self.close_year_blockers(&ledger, &fiscal_year, &subperiods, today)?;
        let plan = YearPlanInput {
            fiscal_year: &fiscal_year,
            input,
            depreciation: &assets.depreciation,
            doc_date,
            posting_date: placeholder_posting,
        };
        if let Some(blocker) = self.asset_register_blocker(&ledger, &plan, &assets.register)? {
            blockers.push(blocker);
        }
        let mut planned_income_tax = None;
        match self.plan_income_tax(
            &ledger,
            &fiscal_year,
            input,
            &assets.depreciation,
            doc_date,
            placeholder_posting,
            false,
        )? {
            TaxPlanOutcome::Resolved(tax) => planned_income_tax = Some(tax),
            TaxPlanOutcome::NeedsInput(blocker) => {
                blockers.push(blocker);
                planned_income_tax = Some(StatementIncomeTax::NotComputed {
                    message: "The program did not compute the income tax: give the answer the blocker names, or give the tax as a correction.".into(),
                });
            }
            TaxPlanOutcome::Deferred => {}
        }
        if let Some(message) = self.changed_sealed_adjustment(
            &ledger,
            &fiscal_year,
            input,
            &assets.depreciation,
            planned_income_tax.as_ref(),
            doc_date,
            &existing,
        )? {
            return Err(ProcessError::CloseYearAdjustmentChanged(message));
        }
        let next_open = match next_open_result {
            Ok(period) => Some(period),
            Err(ProcessError::CloseYearBlocked(message)) => {
                blockers.push(message);
                None
            }
            Err(error) => return Err(error),
        };
        let mut checked_state = None;
        if let Some(next_open) = &next_open {
            let state = build_state(
                input,
                policy_set,
                &fiscal_year,
                &subperiods,
                next_open,
                &assets,
                planned_income_tax.clone(),
            )?;
            if let Err(error) = self.assert_no_unplanned_close_year_vouchers(&state) {
                blockers.push(blocked_message(error)?);
            }
            checked_state = Some(state);
        }
        if !blockers.is_empty() {
            return Err(ProcessError::CloseYearBlocked(format!(
                "close-year for {year} is blocked by {} item(s): [{}]",
                blockers.len(),
                blockers.join(", ")
            )));
        }
        let state = checked_state.expect("a startable close has an adjustment period");
        if let Err(error) = self.project_year_statements(&state, true, false) {
            // A malformed maturity schedule is refused before a Run exists; other
            // statement refusals keep surfacing after the adjustments gate opens,
            // as before.
            if error.to_string().contains("maturity") {
                return Err(error);
            }
        }
        let posting_date = parse_date(&state.posting_date)?;
        let warning_plan = YearPlanInput {
            fiscal_year: &fiscal_year,
            input,
            depreciation: &assets.depreciation,
            doc_date,
            posting_date,
        };
        let warnings = self.close_year_warnings_for(
            &ledger,
            &subperiods,
            &warning_plan,
            Some(&assets.register),
            state.income_tax.as_ref(),
        )?;
        let AssetPlan {
            opening_register_year,
            register,
            depreciation,
        } = assets;

        let run_id = crate::new_run_id_with("cy");
        let run_dir = self.run_dir(&run_id);
        let _lease = self.create_run_lease(&run_id)?;
        let journal = Journal::new(&run_dir);

        self.write_close_year_state(&run_id, &state)?;

        journal.append(EventPayload::RunStarted {
            workflow: "close-year".to_string(),
            workflow_version: crate::close_year_workflow_version(),
            git_commit: crate::git_commit(),
            policy_set: policy_set.id.clone(),
            period: subperiods
                .last()
                .expect("a fiscal year has selected subperiods")
                .to_string(),
        })?;
        for (key, ty) in [
            (EFFECT_COMPUTE_ADJ.to_string(), "ComputeAdjustments"),
            (EFFECT_SEAL_ADJ.to_string(), "SealAdjustments"),
            (EFFECT_COMPUTE_STMT.to_string(), "ComputeStatements"),
            (EFFECT_SEAL_YEAR.to_string(), "SealYear"),
        ] {
            journal.append(EventPayload::EffectPlanned {
                effect_key: key,
                effect_type: ty.to_string(),
            })?;
        }
        // One planned effect per D7 correction, sealed on its own approval.
        for c in &input.corrections {
            journal.append(EventPayload::EffectPlanned {
                effect_key: correction_effect_key(&c.correction_id),
                effect_type: "VoucherCorrect".to_string(),
            })?;
        }

        journal.append(EventPayload::EffectExecuting {
            effect_key: EFFECT_COMPUTE_ADJ.to_string(),
        })?;
        journal.append(EventPayload::EffectSucceeded {
            effect_key: EFFECT_COMPUTE_ADJ.to_string(),
            note: format!(
                "{} depreciation line(s), {} accrual(s), {} correction(s)",
                depreciation.len(),
                input.accruals.len(),
                input.corrections.len()
            ),
        })?;
        journal.append(EventPayload::GateOpened {
            gate_id: GATE_APPROVE_ADJ.to_string(),
            gate_kind: "Approval".to_string(),
            snapshot_hash: GateContent::Adjustments(AdjustmentsContent {
                depreciation: depreciation.clone(),
                accruals: input.accruals.clone(),
                asset_register: Some(register.clone()),
                income_tax: state.income_tax.clone(),
            })
            .snapshot_hash(),
        })?;

        let run = fold(&run_id, &journal.read_all()?)?.to_view();
        Ok(CloseYearStart {
            run,
            depreciation,
            asset_register: register,
            opening_register_year,
            warnings,
            income_tax: state.income_tax.clone(),
        })
    }

    /// Read-only year-end draft from ordinary close input (before a Run exists).
    /// It uses the same dry-run projection as `close-year start --dry-run` and
    /// writes nothing.
    pub fn document_show_from_input(
        &self,
        input: &CloseYearInput,
        policy_set: &PolicySet,
    ) -> Result<CloseYearDocument, ProcessError> {
        self.document_show_from_input_at(input, policy_set, self.clock.as_ref())
    }

    /// As [`Self::document_show_from_input`], with an explicit clock.
    pub fn document_show_from_input_at(
        &self,
        input: &CloseYearInput,
        policy_set: &PolicySet,
        clock: &dyn Clock,
    ) -> Result<CloseYearDocument, ProcessError> {
        self.document_input_projection(input, policy_set, clock)?
            .show(&self.home)
    }

    fn document_input_projection(
        &self,
        input: &CloseYearInput,
        policy_set: &PolicySet,
        clock: &dyn Clock,
    ) -> Result<document::Projection, ProcessError> {
        let preview = self.preview_close_year_at(input, policy_set, clock)?;
        let ledger = Ledger::open(&self.home)?;
        let fiscal_year = ledger.fiscal_year(input.year)?;
        let blockers = self.document_blockers(&fiscal_year, &preview.blockers)?;
        let comparison_chart_version =
            comparison_chart_version(&ledger, preview.statements.as_ref())?;
        let (document, warnings) = finish_document(
            &fiscal_year,
            preview.statements.as_ref(),
            preview.comparison_missing,
            blockers,
            &preview.warnings,
            comparison_chart_version.as_deref(),
        )?;
        document::Projection::new(
            document,
            preview.statements,
            preview.blockers,
            warnings,
            None,
            &ledger,
            input,
            class_method_lines(preview.depreciation, Some(&preview.asset_register)),
            clock,
        )
    }

    /// Read-only year-end draft for a Run, before or at a gate. Before the
    /// statements snapshot is saved it uses the Run's saved input and the same
    /// projection with pending adjustments; afterwards it uses the saved snapshot
    /// and checks it against the books instead of previewing over approved amounts.
    pub fn document_show_from_run(&self, run_id: &str) -> Result<CloseYearDocument, ProcessError> {
        self.document_run_projection(run_id)?.show(&self.home)
    }

    fn document_run_projection(&self, run_id: &str) -> Result<document::Projection, ProcessError> {
        let state = self.read_close_year_state(run_id)?;
        let ledger = Ledger::open(&self.home)?;
        let fiscal_year = ledger.fiscal_year(state.year)?;
        let subperiods = ledger.year_close_periods(state.year)?;
        let today = clock_today(self.clock.as_ref())?;
        let mut raw_blockers =
            self.close_year_blockers(&ledger, &fiscal_year, &subperiods, today)?;
        let comparison_blocker =
            missing_comparison_blocker(&ledger, &fiscal_year, &state.input, &state.policy_set)?;
        let comparison_missing = comparison_blocker.is_some();
        if let Some(blocker) = comparison_blocker {
            raw_blockers.push(blocker);
        }
        let statements = if let Some(snapshot) = &state.statements {
            match self.project_year_statements(&state, false, false) {
                Ok(fresh) if fresh.statements_hash() == snapshot.statements_hash() => {
                    Some(snapshot.clone())
                }
                Ok(_) => {
                    raw_blockers.push(
                        "statements-stale: the books changed after this Run saved its statements snapshot; the draft shows the saved snapshot and the Run must be rejected and started again"
                            .to_string(),
                    );
                    Some(snapshot.clone())
                }
                Err(error) => {
                    raw_blockers.push(format!(
                        "statements-stale: the saved statements snapshot could not be checked against the books: {error}"
                    ));
                    Some(snapshot.clone())
                }
            }
        } else {
            match self.project_year_statements(&state, true, comparison_missing) {
                Ok(statements) => Some(statements),
                Err(ProcessError::Ledger(aggountant_ledger::LedgerError::PeriodNotSealed(_))) => {
                    None
                }
                Err(
                    error @ ProcessError::Ledger(aggountant_ledger::LedgerError::Statements(_)),
                ) => {
                    raw_blockers.push(format!("statements-refused: {error}"));
                    None
                }
                Err(error) => return Err(error),
            }
        };
        let depreciation = self.depreciation_lines(&state)?;
        let doc_date = parse_date(&state.doc_date)?;
        let posting_date = parse_date(&state.posting_date)?;
        let plan = YearPlanInput {
            fiscal_year: &fiscal_year,
            input: &state.input,
            depreciation: &depreciation,
            doc_date,
            posting_date,
        };
        let warnings = self.close_year_warnings_for(
            &ledger,
            &subperiods,
            &plan,
            state.asset_register.as_ref(),
            state.income_tax.as_ref(),
        )?;
        let blockers = self.document_blockers(&fiscal_year, &raw_blockers)?;
        let prior_chart_version = comparison_chart_version(&ledger, statements.as_ref())?;
        let (document, warnings) = finish_document(
            &fiscal_year,
            statements.as_ref(),
            comparison_missing,
            blockers,
            &warnings,
            prior_chart_version.as_deref(),
        )?;
        document::Projection::new(
            document,
            statements,
            raw_blockers,
            warnings,
            Some(run_id.to_string()),
            &ledger,
            &state.input,
            class_method_lines(depreciation, state.asset_register.as_ref()),
            self.clock.as_ref(),
        )
    }

    /// `close-year start --dry-run`: compute what a start with `input` would, and
    /// collect what would block it, without creating a Run or writing anything. A
    /// malformed input is an error here exactly as it is for the start.
    pub fn preview_close_year(
        &self,
        input: &CloseYearInput,
        policy_set: &PolicySet,
    ) -> Result<CloseYearPreview, ProcessError> {
        self.preview_close_year_at(input, policy_set, self.clock.as_ref())
    }

    /// As [`preview_close_year`], with an alias naming the injected clock.
    pub fn preview_close_year_with_clock(
        &self,
        input: &CloseYearInput,
        policy_set: &PolicySet,
        clock: &dyn Clock,
    ) -> Result<CloseYearPreview, ProcessError> {
        self.preview_close_year_at(input, policy_set, clock)
    }

    /// As [`preview_close_year`], with an explicit clock for today's date.
    pub fn preview_close_year_at(
        &self,
        input: &CloseYearInput,
        policy_set: &PolicySet,
        clock: &dyn Clock,
    ) -> Result<CloseYearPreview, ProcessError> {
        let year = input.year;
        let ledger = Ledger::open(&self.home)?;
        let fiscal_year = ledger.fiscal_year(year)?;
        assert_not_sealed(&ledger, year)?;
        assert_input_ids(input)?;
        let comparison_blocker =
            missing_comparison_blocker(&ledger, &fiscal_year, input, &policy_set.id)?;
        let comparison_missing = comparison_blocker.is_some();
        if !comparison_missing {
            validate_comparison_early(&self.home, &ledger, &fiscal_year, input, &policy_set.id)?;
        }
        let mut assets = plan_assets(&ledger, &fiscal_year, input)?;
        let subperiods = ledger.year_close_periods(year)?;
        let last_period = subperiods.last().map(ToString::to_string);
        let today = clock_today(clock)?;
        let mut blockers = self.close_year_blockers(&ledger, &fiscal_year, &subperiods, today)?;
        if let Some(blocker) = comparison_blocker {
            blockers.push(blocker);
        }
        if let Some((run_id, status, gate)) =
            self.open_close_year_run(year, last_period.as_deref())?
        {
            blockers.push(format!(
                "open-run:{run_id}: {}",
                open_run_message(year, &run_id, &status, gate.as_deref())
            ));
        }
        let doc_date = fiscal_year.end();
        let existing = self.existing_close_year_vouchers(&ledger, year)?;
        self.reconcile_existing_depreciation(&ledger, &fiscal_year, input, &existing, &mut assets)?;
        let next_open_result = adjustment_period(&ledger, &fiscal_year, &subperiods);
        let placeholder_posting = match &next_open_result {
            Ok(period) => first_day_of_period(period)?,
            Err(_) => doc_date,
        };
        let plan = YearPlanInput {
            fiscal_year: &fiscal_year,
            input,
            depreciation: &assets.depreciation,
            doc_date,
            posting_date: placeholder_posting,
        };
        if let Some(blocker) = self.asset_register_blocker(&ledger, &plan, &assets.register)? {
            blockers.push(blocker);
        }
        let mut planned_income_tax = None;
        match self.plan_income_tax(
            &ledger,
            &fiscal_year,
            input,
            &assets.depreciation,
            doc_date,
            placeholder_posting,
            false,
        )? {
            TaxPlanOutcome::Resolved(tax) => planned_income_tax = Some(tax),
            TaxPlanOutcome::NeedsInput(blocker) => {
                blockers.push(blocker);
                planned_income_tax = Some(StatementIncomeTax::NotComputed {
                    message: "The program did not compute the income tax: give the answer the blocker names, or give the tax as a correction.".into(),
                });
            }
            TaxPlanOutcome::Deferred => {}
        }
        if let Some(message) = self.changed_sealed_adjustment(
            &ledger,
            &fiscal_year,
            input,
            &assets.depreciation,
            planned_income_tax.as_ref(),
            doc_date,
            &existing,
        )? {
            blockers.push(format!("sealed-adjustment-changed: {message}"));
        }
        // The remaining checks need the period the adjustments would be posted in.
        let mut adjustment_period_id = None;
        let mut checked_state = None;
        match next_open_result {
            Ok(next_open) => {
                let state = build_state(
                    input,
                    policy_set,
                    &fiscal_year,
                    &subperiods,
                    &next_open,
                    &assets,
                    planned_income_tax.clone(),
                )?;
                if let Err(error) = self.assert_no_unplanned_close_year_vouchers(&state) {
                    blockers.push(blocked_message(error)?);
                }
                adjustment_period_id = Some(next_open.to_string());
                checked_state = Some(state);
            }
            Err(error) => blockers.push(blocked_message(error)?),
        }
        // The statements share the real run's projection, overlaying the planned
        // vouchers on the books in memory; a dry run can show them also before the
        // year can start (for example while months are still open) and never seals
        // a voucher to get them. Without an adjustment period the projection still
        // uses the closing year's effective date.
        let state = checked_state.unwrap_or_else(|| CloseYearState {
            year,
            policy_set: policy_set.id.clone(),
            subperiods: subperiods.iter().map(ToString::to_string).collect(),
            next_open_period: String::new(),
            doc_date: doc_date.to_string(),
            posting_date: placeholder_posting.to_string(),
            input: input.clone(),
            depreciation: Some(assets.depreciation.clone()),
            asset_register: Some(assets.register.clone()),
            statements: None,
            tase_erittelyt: None,
            liitetiedot: None,
            income_tax: planned_income_tax.clone(),
        });
        let mut maturity_notice = None;
        let statements = match self.project_year_statements(&state, true, comparison_missing) {
            Ok(statements) => {
                if !statements.balanced {
                    blockers.push(format!(
                        "statements-unbalanced: assets {} != equity+liabilities {}",
                        statements.assets_total, statements.equity_liabilities_total
                    ));
                }
                maturity_notice = statements.maturity_notice.clone();
                Some(statements)
            }
            // The opening position needs the previous year sealed; the blocker
            // already says so, and there are no statements to show yet.
            Err(ProcessError::Ledger(aggountant_ledger::LedgerError::PeriodNotSealed(_))) => None,
            // A figure the layout cannot classify is refused by name, as the real
            // run refuses it at the first approval.
            Err(error @ ProcessError::Ledger(aggountant_ledger::LedgerError::Statements(_))) => {
                blockers.push(format!("statements-refused: {error}"));
                None
            }
            Err(error) => return Err(error),
        };
        let warnings = self.close_year_warnings_for(
            &ledger,
            &subperiods,
            &plan,
            Some(&assets.register),
            state.income_tax.as_ref(),
        )?;
        let would_start = blockers.is_empty();
        let message = if would_start {
            format!(
                "dry run: nothing was written; `close-year start` with this input would \
                 start the close of {year} and open ApproveAdjustments on these figures"
            )
        } else {
            format!(
                "dry run: nothing was written; `close-year start` for {year} is blocked by \
                 {} item(s), listed in `blockers`",
                blockers.len()
            )
        };
        Ok(CloseYearPreview {
            dry_run: true,
            year,
            would_start,
            comparison_missing,
            blockers,
            opening_register_year: assets.opening_register_year,
            asset_register: assets.register,
            depreciation: assets.depreciation,
            accruals: input.accruals.clone(),
            corrections: input.corrections.clone(),
            warnings,
            income_tax: state.income_tax.clone(),
            adjustment_period: adjustment_period_id,
            statements,
            maturity_notice,
            message,
        })
    }

    /// What blocks a close of `fiscal_year` from starting, as stable ids.
    fn close_year_blockers(
        &self,
        ledger: &Ledger,
        fiscal_year: &aggountant_model::FiscalYear,
        subperiods: &[PeriodId],
        today: Date,
    ) -> Result<Vec<String>, ProcessError> {
        // Precondition B: every selected subperiod must be Sealed. Active monthly
        // years require all twelve months; untouched legacy years retain four quarters.
        let mut blockers = Vec::new();
        let last = fiscal_year.end();
        if today <= last {
            let next = next_day(last)?;
            blockers.push(format!(
                "year-not-ended: fiscal year {} ends {last} and cannot be closed before it has \
                 ended; closing is possible from {next}",
                fiscal_year.year()
            ));
        }
        let first_date = first_voucher_date(ledger, fiscal_year.year())?;
        let first_month = match first_date {
            Some(first) => Date::from_ymd(first.year(), first.month(), 1).ok(),
            None => None,
        };
        for p in subperiods {
            if ledger.period_view(p)?.state != PeriodState::Sealed {
                let empty_before = match first_month {
                    Some(first_month) => {
                        period_start_date(p).is_ok_and(|start| start < first_month)
                            && !period_has_voucher(ledger, fiscal_year.year(), p)?
                    }
                    None => false,
                };
                if empty_before {
                    blockers.push(format!(
                        "empty-subperiod-not-sealed:{p}: the empty month before the first voucher only has to be closed with `aggountant run start close-period --period {p}`"
                    ));
                } else {
                    blockers.push(format!("subperiod-not-sealed:{p}"));
                }
            }
        }
        // The previous fiscal year must be sealed (or be a boundary cut-over) before
        // this one is closed: the statements open from its closing position and the
        // assets from its register, and an open year can still change both. Checked
        // here so that it stops the start, not the statements after the adjustment
        // vouchers are already sealed.
        if let Err(aggountant_ledger::LedgerError::PeriodNotSealed(_)) =
            ledger.fiscal_year_data(fiscal_year.year())
        {
            let previous = ledger
                .fiscal_calendar()?
                .previous(fiscal_year)
                .map_err(aggountant_ledger::LedgerError::from)?;
            blockers.push(format!("previous-year-not-sealed:{}", previous.year()));
        }
        // Precondition C (must-seal, ADR-5): open obligations for any subperiod, and
        // unresolved (Pending) intake candidates dated within the year, block the close.
        let mut obligation_ids = std::collections::BTreeSet::new();
        for p in subperiods {
            for obligation in self.obligations().open_for_period(p)? {
                obligation_ids.insert(obligation.id);
            }
        }
        blockers.extend(
            obligation_ids
                .into_iter()
                .map(|id| format!("open-obligation:{id}")),
        );
        for c in crate::intake::Intake::open(&self.home).list()? {
            if c.status == crate::intake::MatchStatus::Pending
                && Date::parse(&c.date).is_ok_and(|date| fiscal_year.contains(date))
            {
                blockers.push(format!("unresolved-intake:{}", c.id));
            }
        }
        Ok(blockers)
    }

    /// Seal one D7 correction on its own approval (the thin commit boundary). The
    /// correction voucher seals into the next open period and is attributed to the
    /// closing year; the effect flips to `Succeeded`. Every correction is sealed
    /// before `ApproveAdjustments` is approved, and none after that gate is
    /// answered. Idempotent — a repeat is a no-op (the
    /// seal and the attribution replay).
    pub fn seal_close_year_correction(
        &self,
        run_id: &str,
        correction_id: &str,
    ) -> Result<RunView, ProcessError> {
        let _lease = self.acquire_lease(run_id)?;
        let journal = self.open_journal(run_id)?;
        let f = fold(run_id, &journal.read_all()?)?;
        self.check_version(&f, "close-year")?;
        let state = self.read_close_year_state(run_id)?;

        let key = correction_effect_key(correction_id);
        if f.effect(&key).is_none() {
            return Err(ProcessError::InvalidAnswer(format!(
                "run {run_id} has no correction {correction_id:?}"
            )));
        }
        if f.effect_succeeded(&key) {
            return Ok(f.to_view()); // already sealed
        }
        // A correction belongs to the year-end entries approved at
        // `ApproveAdjustments`, so it is sealed only while that gate waits for its
        // answer. Once the gate is answered (approved, or rejected and the Run
        // declined) a sealed correction would reach the year's result without any
        // gate having shown it.
        if f.gate(GATE_APPROVE_ADJ)
            .is_none_or(|gate| gate.answered.is_some())
        {
            return Err(ProcessError::GateNotOpen(format!(
                "correction {correction_id:?} of run {run_id} can only be sealed while \
                 {GATE_APPROVE_ADJ} is open and unanswered; start a new close-year run that \
                 includes it"
            )));
        }
        let correction = state
            .input
            .corrections
            .iter()
            .find(|c| c.correction_id == correction_id)
            .ok_or_else(|| {
                ProcessError::JournalCorrupt(format!("correction {correction_id} not in state"))
            })?;
        let doc_date = parse_date(&state.doc_date)?;
        let ledger = Ledger::open(&self.home)?;
        assert_year_open(&ledger, state.year)?;
        let natural_key = correction_natural_key(state.year, correction_id);
        let existing = self.existing_close_year_vouchers(&ledger, state.year)?;
        let existing_voucher = existing.get(&natural_key);
        let posting_date = match existing_voucher {
            Some(view) => view.body.posting_date(),
            None => self.current_adjustment_period(&ledger, &state)?.1,
        };
        let draft = build_correction_draft(correction, doc_date, posting_date)?;
        if let Some(view) = existing_voucher {
            if ledger.draft_request_hash(&draft)? != view.provenance.request_hash {
                return Err(ProcessError::CloseYearAdjustmentChanged(
                    changed_adjustment_message(state.year, &natural_key, view.number),
                ));
            }
        }

        journal.append(EventPayload::EffectExecuting {
            effect_key: key.clone(),
        })?;
        match seal_attributed(&ledger, &draft, natural_key, &state, run_id) {
            Ok(()) => {
                journal.append(EventPayload::EffectSucceeded {
                    effect_key: key,
                    note: format!(
                        "correction {correction_id} sealed to {posting_date} and attributed to {}",
                        state.year
                    ),
                })?;
            }
            Err(e) => {
                journal.append(EventPayload::EffectRejected {
                    effect_key: key,
                    error_code: e.error_code().to_string(),
                })?;
                return Err(e);
            }
        }
        Ok(fold(run_id, &journal.read_all()?)?.to_view())
    }

    /// Answer a `close-year` gate. `approve` advances to the next stage (sealing
    /// adjustments / computing statements / opening the next gate / `SealYear`);
    /// `reject` declines the close (the Run is Rejected).
    pub fn answer_close_year(
        &self,
        run_id: &str,
        gate_id: &str,
        answer: &str,
    ) -> Result<RunView, ProcessError> {
        let _lease = self.acquire_lease(run_id)?;
        let journal = self.open_journal(run_id)?;
        let f = fold(run_id, &journal.read_all()?)?;
        self.check_version(&f, "close-year")?;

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
                "{gate_id} accepts approve|reject, got {answer:?}"
            )));
        }

        // Preconditions that must hold BEFORE the answer is recorded (so a refusal
        // leaves the gate open for the operator to resolve, never a wedged Run).
        if answer == "approve" {
            // An approval moves the Run towards putting entries in the books and
            // sealing the year, which another Run may already have done.
            let state = self.read_close_year_state(run_id)?;
            let ledger = Ledger::open(&self.home)?;
            assert_year_open(&ledger, state.year)?;
            match gate_id {
                // The statements are computed right after this approval, so every
                // correction must already be in the books and attributed.
                GATE_APPROVE_ADJ => {
                    self.assert_corrections_sealed(&f)?;
                    self.assert_no_unplanned_close_year_vouchers(&state)?;
                    // A changed figure for an already sealed adjustment is refused
                    // while the gate is still open, never after the answer.
                    self.assert_state_adjustments_unchanged(&state)?;
                    if let Some(blocker) = self.state_asset_register_blocker(&state)? {
                        return Err(ProcessError::CloseYearBlocked(format!(
                            "close-year for {} is blocked: {blocker}",
                            state.year
                        )));
                    }
                    // An unsealed adjustment needs an open period to post into.
                    // Refuse while the gate can still be rejected.
                    let existing = self.existing_close_year_vouchers(&ledger, state.year)?;
                    let needs_new = self
                        .planned_natural_keys(&state)?
                        .iter()
                        .any(|key| !existing.contains_key(key));
                    if needs_new {
                        self.current_adjustment_period(&ledger, &state)?;
                    }
                    // Before the depreciation is sealed on it.
                    self.asset_register_to_seal(&state)?;
                    self.gate_view(run_id, &f, gate_id)?;
                    self.project_year_statements(&state, true, false)?;
                }
                // The approval is given on the shown content, so it is refused when
                // that content no longer hashes to what the gate recorded.
                GATE_APPROVE_TE | GATE_APPROVE_LT => {
                    self.gate_view(run_id, &f, gate_id)?;
                }
                GATE_APPROVE_STMT => self.assert_statements_binding(run_id, &f, gate_id)?,
                _ => {}
            }
        }

        journal.append(EventPayload::GateAnswered {
            gate_id: gate_id.to_string(),
            answer: answer.to_string(),
        })?;

        if answer == "approve" {
            match gate_id {
                GATE_APPROVE_ADJ => {
                    self.run_seal_adjustments(&journal, run_id)?;
                    self.run_compute_statements(&journal, run_id)?;
                    self.open_gate(&journal, run_id, GATE_APPROVE_TE, "Approval")?;
                }
                GATE_APPROVE_TE => {
                    self.open_gate(&journal, run_id, GATE_APPROVE_LT, "Approval")?;
                }
                GATE_APPROVE_LT => {
                    self.open_gate(&journal, run_id, GATE_APPROVE_STMT, "Preview")?;
                }
                GATE_APPROVE_STMT => {
                    self.run_seal_year(&journal, run_id)?;
                }
                other => return Err(ProcessError::GateNotOpen(format!("unknown gate {other}"))),
            }
        }

        Ok(fold(run_id, &journal.read_all()?)?.to_view())
    }

    /// `close-year show`: the Run and the content of its open gate (a pure read, no
    /// lease). The content is the value persisted when the gate opened (for a Run
    /// started before that, a fresh build); either way it is shown only when it hashes
    /// to the gate's recorded `snapshot_hash`.
    pub fn show_close_year(&self, run_id: &str) -> Result<CloseYearShow, ProcessError> {
        let journal = self.open_journal(run_id)?;
        let f = fold(run_id, &journal.read_all()?)?;
        let open_gate = match f.gates.iter().find(|g| g.answered.is_none()) {
            Some(gate) => Some(self.gate_view(run_id, &f, &gate.gate_id)?),
            None => None,
        };
        Ok(CloseYearShow {
            run: f.to_view(),
            open_gate,
        })
    }

    /// Resume an interrupted `close-year` Run: forward-drive any trailing automation
    /// left incomplete behind an already-answered gate (so a crash mid-stage cannot
    /// wedge the Run), reconcile `SealYear` to fiscal (fiscal wins) **only** when the
    /// sealed year matches this run's own statements, and otherwise return the
    /// parked-at-gate view (lands at the correct gate).
    pub fn resume_close_year(&self, run_id: &str) -> Result<RunView, ProcessError> {
        let _lease = self.acquire_lease(run_id)?;
        let journal = self.open_journal(run_id)?;
        let f = fold(run_id, &journal.read_all()?)?;
        self.check_version(&f, "close-year")?;
        let state = self.read_close_year_state(run_id)?;
        let ledger = Ledger::open(&self.home)?;
        let fy = ledger.fiscal_year_view(state.year)?;

        // Forward-drive the automation that trails each *approved* gate. Every step is
        // idempotent (effect-succeeded / gate-open guards + ledger natural-key replay),
        // so re-running after a crash mid-stage repairs a missing postcondition rather
        // than duplicating work — and un-wedges a Run whose gate was answered but whose
        // downstream effects never completed. Skip entirely once the year is sealed.
        if fy.state == FiscalYearState::Open {
            if f.gate_approved(GATE_APPROVE_ADJ)
                && (!f.effect_succeeded(EFFECT_SEAL_ADJ)
                    || !f.effect_succeeded(EFFECT_COMPUTE_STMT)
                    || f.gate(GATE_APPROVE_TE).is_none())
            {
                self.run_seal_adjustments(&journal, run_id)?;
                self.run_compute_statements(&journal, run_id)?;
                self.open_gate(&journal, run_id, GATE_APPROVE_TE, "Approval")?;
            }
            if f.gate_approved(GATE_APPROVE_TE) && f.gate(GATE_APPROVE_LT).is_none() {
                self.open_gate(&journal, run_id, GATE_APPROVE_LT, "Approval")?;
            }
            let f2 = fold(run_id, &journal.read_all()?)?;
            if f2.gate_approved(GATE_APPROVE_LT) && f2.gate(GATE_APPROVE_STMT).is_none() {
                self.open_gate(&journal, run_id, GATE_APPROVE_STMT, "Preview")?;
            }
        }

        let f3 = fold(run_id, &journal.read_all()?)?;
        let seal_done = f3.effect_succeeded(EFFECT_SEAL_YEAR);
        if !seal_done && fy.state == FiscalYearState::Sealed {
            // The year is sealed but this run did not record it. Adopt fiscal ONLY if
            // the sealed statements are this run's own — otherwise a *different* run
            // sealed the year (single-user sequential: an abandoned run then a fresh
            // one), and this run must not claim it or overwrite the authoritative
            // archive with different figures. Equal statements alone do not prove it:
            // another run's tase-erittelyt can differ behind the same statements, and
            // the archive would then be overwritten with this run's.
            let own_hash = state.statements.as_ref().map(|s| s.statements_hash());
            if fy.sealed_by_run_id.as_deref() == Some(run_id)
                && own_hash.is_some()
                && fy.statements_hash == own_hash
            {
                let note = self.seal_note(run_id, &state, "sealed by this run (reconciled)");
                journal.append(EventPayload::EffectReconciled {
                    effect_key: EFFECT_SEAL_YEAR.to_string(),
                    note,
                })?;
            } else {
                journal.append(EventPayload::EffectRejected {
                    effect_key: EFFECT_SEAL_YEAR.to_string(),
                    error_code: "SUPERSEDED_BY_ANOTHER_CLOSE".to_string(),
                })?;
            }
        } else if !seal_done
            && f3.gate_approved(GATE_APPROVE_STMT)
            && fy.state == FiscalYearState::Open
        {
            // Approve-then-crash: the statements were approved but SealYear did not
            // run. Complete it now; `run_seal_year` re-checks the Preview binding.
            self.run_seal_year(&journal, run_id)?;
        } else if seal_done
            && fy.sealed_by_run_id.as_deref() == Some(run_id)
            && !self.archive_path(state.year).is_file()
        {
            // The year was sealed by this run but its archive is missing (the write
            // after the seal failed). Rewriting it changes nothing in the books.
            self.write_archive_stub(run_id, &state).map_err(|e| {
                ProcessError::Store(format!(
                    "fiscal year {} is sealed, but its archive {} could not be written: {e}",
                    state.year,
                    self.archive_path(state.year).display()
                ))
            })?;
        }

        Ok(fold(run_id, &journal.read_all()?)?.to_view())
    }

    /// The next step of a `close-year` Run and what it puts permanently into the
    /// books (a read). See [`CloseYearNext`].
    pub fn close_year_next(
        &self,
        run_id: &str,
        reported_by: CloseYearNextFor,
    ) -> Result<CloseYearNext, ProcessError> {
        let f = fold(run_id, &self.open_journal(run_id)?.read_all()?)?;
        let state = self.read_close_year_state(run_id)?;
        let year = state.year;
        let resume = format!("aggountant close-year resume --run-id {run_id}");
        let show = format!("aggountant close-year show --run-id {run_id}");
        let next = |message: String, next_command: Option<String>| CloseYearNext {
            message,
            next_command,
        };
        let open_gate = f.gates.iter().find(|g| g.answered.is_none());

        if f.error_codes.get(EFFECT_SEAL_YEAR).map(String::as_str)
            == Some("SUPERSEDED_BY_ANOTHER_CLOSE")
        {
            let message = format!(
                "Another close-year run sealed fiscal year {year}; this run cannot seal or \
                 book anything more."
            );
            return Ok(match open_gate {
                Some(gate) => next(
                    format!("{message} Reject its open gate {} to end it.", gate.gate_id),
                    Some(answer_command(run_id, &gate.gate_id, "reject")),
                ),
                None => next(message, None),
            });
        }
        if let Some(gate) = open_gate {
            let gate_id = gate.gate_id.as_str();
            let unsealed: Vec<&str> = f
                .effects
                .iter()
                .filter(|e| {
                    e.effect_type == "VoucherCorrect" && e.status != EffectStatus::Succeeded
                })
                .filter_map(|e| e.key.strip_prefix("correction:"))
                .collect();
            let approval = gate_approval(gate_id, year);
            let corrections = if gate_id == GATE_APPROVE_ADJ && !unsealed.is_empty() {
                format!(
                    " First {} correction(s) must be sealed: [{}]. Each correction goes \
                     permanently into the books (a sealed voucher is corrected only by a \
                     new one) on its own `close-year seal-correction`, so seal one only \
                     after the user has approved it.",
                    unsealed.len(),
                    unsealed.join(", ")
                )
            } else {
                String::new()
            };
            let reject = "Reject ends the run; what it has already sealed stays in the books.";
            return Ok(match reported_by {
                CloseYearNextFor::Show => {
                    let (command, how) = match unsealed.first() {
                        Some(id) if gate_id == GATE_APPROVE_ADJ => (
                            format!(
                                "aggountant close-year seal-correction --run-id {run_id} \
                                 --correction {id}"
                            ),
                            "seal each correction the user approves, then answer the gate",
                        ),
                        // A quoted placeholder: run as it is, the command is refused
                        // (INVALID_ANSWER) instead of a shell reading `approve|reject`
                        // as a pipe and approving.
                        _ => (
                            answer_command(run_id, gate_id, "'<approve|reject>'"),
                            "answer after their decision, putting approve or reject in place \
                             of '<approve|reject>'",
                        ),
                    };
                    next(
                        format!(
                            "Open gate: {gate_id}. Show the user this content and {how}. \
                             {approval}{corrections} {reject}"
                        ),
                        Some(command),
                    )
                }
                CloseYearNextFor::Other => next(
                    format!(
                        "Open gate: {gate_id}. {approval}{corrections} Show its content to \
                         the user with `close-year show` before answering. {reject}"
                    ),
                    Some(show),
                ),
            });
        }
        Ok(match f.status() {
            RunStatus::Rejected => next(
                format!(
                    "The run was rejected and has ended; what it already sealed stays in the \
                     books. Start a new close-year run for {year} after fixing the input."
                ),
                None,
            ),
            RunStatus::Completed if !self.archive_path(year).is_file() => {
                let recorded = f
                    .notes
                    .get(EFFECT_SEAL_YEAR)
                    .filter(|note| note.contains(ARCHIVE_NOT_WRITTEN))
                    .map(|note| format!(" ({note})"))
                    .unwrap_or_default();
                next(
                    format!(
                        "Fiscal year {year} is sealed and the books are correct, but its archive \
                         {} is missing{recorded}. `close-year resume` writes it again.",
                        self.archive_path(year).display()
                    ),
                    Some(resume),
                )
            }
            RunStatus::Completed => next(
                format!(
                    "Fiscal year {year} is sealed. The approved statements, tase-erittelyt and \
                     liitetiedot are in {}.",
                    self.archive_path(year).display()
                ),
                None,
            ),
            // An interrupted stage, or a failed one that can be retried: resume drives
            // on from what the user already approved.
            _ => next(
                format!(
                    "The run stopped before reaching its next gate; `close-year resume` \
                     continues from what the user already approved (including sealing fiscal \
                     year {year} if ApproveStatements was approved)."
                ),
                Some(resume),
            ),
        })
    }

    // --- internals --------------------------------------------------------

    fn open_gate(
        &self,
        journal: &Journal,
        run_id: &str,
        gate_id: &str,
        kind: &str,
    ) -> Result<(), ProcessError> {
        // Idempotent (crash-repair): do not re-open an already-open gate.
        let f = fold(run_id, &journal.read_all()?)?;
        if f.gate(gate_id).is_some() {
            return Ok(());
        }
        let mut state = self.read_close_year_state(run_id)?;
        // Build the content once, persist it, and hash the persisted value: what the
        // user is later shown is what the gate bound. The state is written before the
        // gate opens, so a crash in between rebuilds it on resume.
        let snapshot_hash = match gate_id {
            GATE_APPROVE_TE => {
                let te = self.build_tase_erittelyt(&state)?;
                let hash = GateContent::TaseErittelyt(te.clone()).snapshot_hash();
                state.tase_erittelyt = Some(te);
                self.write_close_year_state(run_id, &state)?;
                hash
            }
            GATE_APPROVE_LT => {
                let lt = self.build_liitetiedot(&state)?;
                let hash = GateContent::Liitetiedot(lt.clone()).snapshot_hash();
                state.liitetiedot = Some(lt);
                self.write_close_year_state(run_id, &state)?;
                hash
            }
            GATE_APPROVE_STMT => {
                GateContent::Statements(Box::new(state.statements.clone().ok_or_else(|| {
                    ProcessError::JournalCorrupt(
                        "statements not computed before ApproveStatements".into(),
                    )
                })?))
                .snapshot_hash()
            }
            _ => String::new(),
        };
        journal.append(EventPayload::GateOpened {
            gate_id: gate_id.to_string(),
            gate_kind: kind.to_string(),
            snapshot_hash,
        })?;
        Ok(())
    }

    fn run_seal_adjustments(&self, journal: &Journal, run_id: &str) -> Result<(), ProcessError> {
        let f = fold(run_id, &journal.read_all()?)?;
        if f.effect_succeeded(EFFECT_SEAL_ADJ) {
            return Ok(());
        }
        // Seal only what was approved: a resume reaches this without the answer path's
        // check, and a Run started before the depreciation was persisted recomputes it.
        self.gate_view(run_id, &f, GATE_APPROVE_ADJ)?;
        let mut state = self.read_close_year_state(run_id)?;
        self.assert_income_tax_unchanged(&state)?;
        let doc_date = parse_date(&state.doc_date)?;
        let ledger = Ledger::open(&self.home)?;
        let existing = self.existing_close_year_vouchers(&ledger, state.year)?;
        let depreciation = self.depreciation_lines(&state)?;
        let mut planned: Vec<(String, VoucherDraft)> = Vec::new();
        let mut current: Option<(PeriodId, Date)> = None;
        let posting_for_new = |state: &CloseYearState,
                               ledger: &Ledger,
                               current: &mut Option<(PeriodId, Date)>|
         -> Result<Date, ProcessError> {
            if let Some((_, date)) = current {
                return Ok(*date);
            }
            let (period, date) = self.current_adjustment_period(ledger, state)?;
            *current = Some((period, date));
            Ok(date)
        };
        for line in &depreciation {
            let natural_key = depreciation_natural_key(state.year, &line.asset_id);
            let existing_voucher = existing.get(&natural_key);
            let posting_date = match existing_voucher {
                Some(view) => view.body.posting_date(),
                None => posting_for_new(&state, &ledger, &mut current)?,
            };
            let draft = depreciation_voucher(line, doc_date, posting_date).map_err(map_domain)?;
            if let Some(view) = existing_voucher {
                if ledger.draft_request_hash(&draft)? != view.provenance.request_hash {
                    return Err(ProcessError::CloseYearAdjustmentChanged(
                        changed_adjustment_message(state.year, &natural_key, view.number),
                    ));
                }
            }
            planned.push((natural_key, draft));
        }
        for a in &state.input.accruals {
            let natural_key = accrual_natural_key(state.year, &a.accrual_id);
            let existing_voucher = existing.get(&natural_key);
            let posting_date = match existing_voucher {
                Some(view) => view.body.posting_date(),
                None => posting_for_new(&state, &ledger, &mut current)?,
            };
            let draft = accrual_voucher(a, doc_date, posting_date).map_err(map_domain)?;
            if let Some(view) = existing_voucher {
                if ledger.draft_request_hash(&draft)? != view.provenance.request_hash {
                    return Err(ProcessError::CloseYearAdjustmentChanged(
                        changed_adjustment_message(state.year, &natural_key, view.number),
                    ));
                }
            }
            planned.push((natural_key, draft));
        }
        if let Some(entry) = income_tax_entry(state.income_tax.as_ref()) {
            let natural_key = tax_natural_key(state.year);
            let existing_voucher = existing.get(&natural_key);
            let posting_date = match existing_voucher {
                Some(view) => view.body.posting_date(),
                None => posting_for_new(&state, &ledger, &mut current)?,
            };
            let draft = tax_voucher(entry, doc_date, posting_date)?;
            if let Some(view) = existing_voucher {
                if ledger.draft_request_hash(&draft)? != view.provenance.request_hash {
                    return Err(ProcessError::CloseYearAdjustmentChanged(
                        changed_adjustment_message(state.year, &natural_key, view.number),
                    ));
                }
            }
            planned.push((natural_key, draft));
        }
        let existing_tax = if income_tax_entry(state.income_tax.as_ref()).is_none()
            && matches!(state.income_tax, Some(StatementIncomeTax::Computed(_)))
        {
            existing.get(&tax_natural_key(state.year))
        } else {
            None
        };
        if let Some((period, posting_date)) = current {
            let period_text = period.to_string();
            let date_text = posting_date.to_string();
            if state.next_open_period != period_text || state.posting_date != date_text {
                state.next_open_period = period_text;
                state.posting_date = date_text;
                self.write_close_year_state(run_id, &state)?;
            }
        }
        journal.append(EventPayload::EffectExecuting {
            effect_key: EFFECT_SEAL_ADJ.to_string(),
        })?;
        for (natural_key, draft) in &planned {
            seal_attributed(&ledger, draft, natural_key.clone(), &state, run_id)?;
        }
        if let Some(view) = existing_tax {
            assert_year_open(&ledger, state.year)?;
            ledger.attribute_adjustment(view.number, state.year, run_id, ACTOR)?;
        }
        journal.append(EventPayload::EffectSucceeded {
            effect_key: EFFECT_SEAL_ADJ.to_string(),
            note: format!(
                "{} adjustment voucher(s) sealed to {} and attributed to {}",
                planned.len(),
                state.next_open_period,
                state.year
            ),
        })?;
        Ok(())
    }

    fn run_compute_statements(&self, journal: &Journal, run_id: &str) -> Result<(), ProcessError> {
        let f = fold(run_id, &journal.read_all()?)?;
        if f.effect_succeeded(EFFECT_COMPUTE_STMT) {
            return Ok(());
        }
        let mut state = self.read_close_year_state(run_id)?;
        // No `assert_no_unplanned_close_year_vouchers` here: this runs after
        // `ApproveAdjustments` is answered, so refusing would leave a resumed Run with
        // no open gate to reject. The approval precondition and the statements
        // binding refuse such an entry while a gate is still open.
        self.assert_run_vouchers_attributed(&state)?;
        journal.append(EventPayload::EffectExecuting {
            effect_key: EFFECT_COMPUTE_STMT.to_string(),
        })?;
        let statements = self.compute_year_statements(&state)?;
        // A statement set whose balance-sheet identity fails is a corrupt/torn read —
        // never let it be approved and sealed. (Holds for any balanced double-entry
        // ledger, so `false` signals real corruption, not ordinary business data.)
        if !statements.balanced {
            journal.append(EventPayload::EffectRejected {
                effect_key: EFFECT_COMPUTE_STMT.to_string(),
                error_code: "STATEMENTS_UNBALANCED".to_string(),
            })?;
            return Err(ProcessError::JournalCorrupt(format!(
                "year {} statements do not balance (assets {} != equity+liabilities {}) — \
                 refusing to proceed",
                state.year, statements.assets_total, statements.equity_liabilities_total
            )));
        }
        state.statements = Some(statements.clone());
        self.write_close_year_state(run_id, &state)?;
        journal.append(EventPayload::EffectSucceeded {
            effect_key: EFFECT_COMPUTE_STMT.to_string(),
            note: format!(
                "statements computed (result {}, statements_hash {})",
                statements.result,
                &statements.statements_hash()[..16]
            ),
        })?;
        Ok(())
    }

    fn run_seal_year(&self, journal: &Journal, run_id: &str) -> Result<(), ProcessError> {
        let f = fold(run_id, &journal.read_all()?)?;
        if f.effect_succeeded(EFFECT_SEAL_YEAR) {
            return Ok(());
        }
        let state = self.read_close_year_state(run_id)?;
        let statements = state
            .statements
            .as_ref()
            .ok_or_else(|| ProcessError::JournalCorrupt("no statements to seal".into()))?;
        let statements_hash = statements.statements_hash();
        // Re-check the binding here, not only when the gate is answered: a resume
        // reaches this after an interrupted or failed seal, and by then another
        // close-year Run may have attributed a voucher that the approved statements
        // leave out.
        self.assert_statements_binding(run_id, &f, GATE_APPROVE_STMT)?;
        let asset_register = self.asset_register_to_seal(&state)?;
        journal.append(EventPayload::EffectExecuting {
            effect_key: EFFECT_SEAL_YEAR.to_string(),
        })?;
        let ledger = Ledger::open(&self.home)?;
        match ledger.seal_year(state.year, &statements_hash, &asset_register, run_id, ACTOR) {
            Ok(_) => {
                // The archive is written before the success is journalled so the note
                // records whether it was; a crash in between is reconciled on resume,
                // which writes the archive again.
                let note = self.seal_note(run_id, &state, "sealed");
                journal.append(EventPayload::EffectSucceeded {
                    effect_key: EFFECT_SEAL_YEAR.to_string(),
                    note,
                })?;
                Ok(())
            }
            Err(e) => {
                journal.append(EventPayload::EffectRejected {
                    effect_key: EFFECT_SEAL_YEAR.to_string(),
                    error_code: e.error_code().to_string(),
                })?;
                Err(e.into())
            }
        }
    }

    /// All D7 corrections must be sealed before `ApproveAdjustments` is approved,
    /// because the statements are computed right after it. Blocks with stable ids
    /// while any is unsealed.
    fn assert_corrections_sealed(&self, f: &Fold) -> Result<(), ProcessError> {
        let unsealed: Vec<String> = f
            .effects
            .iter()
            .filter(|e| e.effect_type == "VoucherCorrect" && e.status != EffectStatus::Succeeded)
            .map(|e| e.key.clone())
            .collect();
        if !unsealed.is_empty() {
            return Err(ProcessError::CloseYearBlocked(format!(
                "{GATE_APPROVE_ADJ} is blocked by {} unsealed correction(s): [{}]; seal \
                 each first with `aggountant close-year seal-correction --run-id {} \
                 --correction <id>`, where <id> follows `correction:`",
                unsealed.len(),
                unsealed.join(", "),
                f.run_id
            )));
        }
        Ok(())
    }

    /// The `ApproveStatements` Preview binding: recompute the statements from the
    /// sealed chain and from the persisted state, and require both hashes to equal
    /// the hash the gate bound, and the rebuilt tase-erittelyt and liitetiedot to
    /// equal their gates' hashes — the approval signs the exact statement bytes. A
    /// post-approval input change (or a tampered state file) recomputes differently
    /// and is refused (`s6-spec-ahead.md §3.3`).
    fn assert_statements_binding(
        &self,
        run_id: &str,
        f: &Fold,
        gate_id: &str,
    ) -> Result<(), ProcessError> {
        let gate = f
            .gate(gate_id)
            .ok_or_else(|| ProcessError::GateNotOpen(format!("gate {gate_id} not open")))?;
        let state = self.read_close_year_state(run_id)?;
        self.assert_run_vouchers_attributed(&state)?;
        self.assert_income_tax_unchanged(&state)?;
        let persisted = state
            .statements
            .as_ref()
            .ok_or_else(|| ProcessError::JournalCorrupt("no persisted statements".into()))?;
        if persisted.comparison.is_none() {
            return Err(ProcessError::JournalCorrupt(
                "ApproveStatements: the statements have no previous-year comparison and \
                 cannot be approved or sealed"
                    .into(),
            ));
        }
        let persisted_hash = persisted.statements_hash();
        let fresh = self.compute_year_statements(&state)?;
        let fresh_hash = fresh.statements_hash();
        if persisted_hash != gate.snapshot_hash || fresh_hash != gate.snapshot_hash {
            return Err(ProcessError::JournalCorrupt(format!(
                "ApproveStatements: the statements changed after approval was bound \
                 (bound {}, persisted {persisted_hash}, recomputed {fresh_hash}) — \
                 refusing to seal unapproved figures",
                gate.snapshot_hash
            )));
        }
        // The tase-erittelyt and liitetiedot are sealed into the archive as approved.
        // Equal statements do not imply equal breakdowns (a transfer between two
        // accounts on the same statement row changes only the breakdown), so each is
        // rebuilt from the current books and must still match its own approval. The
        // persisted value (what the archive writes) must match it too.
        for (gate_id, fresh, persisted) in [
            (
                GATE_APPROVE_TE,
                GateContent::TaseErittelyt(self.build_tase_erittelyt(&state)?),
                state.tase_erittelyt.clone().map(GateContent::TaseErittelyt),
            ),
            (
                GATE_APPROVE_LT,
                GateContent::Liitetiedot(self.build_liitetiedot(&state)?),
                state.liitetiedot.clone().map(GateContent::Liitetiedot),
            ),
        ] {
            let bound = f
                .gate(gate_id)
                .ok_or_else(|| ProcessError::JournalCorrupt(format!("{gate_id} never opened")))?;
            let fresh_hash = fresh.snapshot_hash();
            if fresh_hash != bound.snapshot_hash {
                return Err(ProcessError::JournalCorrupt(format!(
                    "{gate_id}: the books changed after it was approved (bound {}, \
                     recomputed {fresh_hash}) — refusing to seal unapproved content; start \
                     a new close-year run",
                    bound.snapshot_hash
                )));
            }
            if let Some(persisted_hash) = persisted.map(|p| p.snapshot_hash()) {
                if persisted_hash != bound.snapshot_hash {
                    return Err(ProcessError::JournalCorrupt(format!(
                        "{gate_id}: the run state no longer matches the approval (bound {}, \
                         persisted {persisted_hash}) — refusing to seal it",
                        bound.snapshot_hash
                    )));
                }
            }
        }
        // The year seal stores the register and refuses one that does not continue the
        // previous year's; refuse here, while the gate can still be rejected.
        self.asset_register_to_seal(&state)?;
        // Checked last so that a change the hashes above already catch is reported as
        // that change; an entry outside the plan that left every hash equal is still
        // one no gate showed.
        self.assert_no_unplanned_close_year_vouchers(&state)?;
        Ok(())
    }

    /// Refuse while a voucher this Run seals is not in the books attributed to the
    /// closing year. Statements computed then would leave it out, and `SealYear` would
    /// freeze that wrong result. Attribution happens right after each seal, so this
    /// only fires for a Run interrupted between the two (a resume or a repeated
    /// `seal-correction` completes it) or one started before attribution existed and
    /// carried over by `run migrate` (a new Run replays the seals and attributes them).
    fn assert_run_vouchers_attributed(&self, state: &CloseYearState) -> Result<(), ProcessError> {
        let year = state.year;
        let attributed = self.attributed_natural_keys(year)?;
        let missing: Vec<String> = self
            .planned_natural_keys(state)?
            .into_iter()
            .filter(|k| !attributed.contains(k))
            .collect();
        if !missing.is_empty() {
            return Err(ProcessError::CloseYearBlocked(format!(
                "close-year for {year} is blocked: {} voucher(s) of this run are not attributed \
                 to {year}, so its statements would leave them out: [{}] — resume the run, \
                 seal the listed correction(s), or start a new close-year run",
                missing.len(),
                missing.join(", ")
            )));
        }
        Ok(())
    }

    /// The converse of [`Self::assert_run_vouchers_attributed`]: refuse while a
    /// close-year voucher of the closing year is in the books but not in this Run's
    /// plan, typically one an earlier, abandoned close-year Run sealed. Two kinds:
    ///
    /// - attributed to the year: the statements include it, but the gates and the
    ///   liitetiedot are built from the plan, so the sealed notes would not match the
    ///   sealed result;
    /// - never attributed (that Run stopped between the seal and the attribution):
    ///   the statements leave it out, and once the year is sealed it can no longer
    ///   be attributed, so it would stay in the result of the year it was posted in.
    ///
    /// Including the same asset, accrual or correction in the input brings it into
    /// the plan; its seal replays by natural key and attributes it. Nothing here
    /// attributes a voucher this Run's gates did not show.
    fn assert_no_unplanned_close_year_vouchers(
        &self,
        state: &CloseYearState,
    ) -> Result<(), ProcessError> {
        let year = state.year;
        let planned = self.planned_natural_keys(state)?;
        let unplanned: Vec<String> = self
            .attributed_natural_keys(year)?
            .into_iter()
            .filter(|k| !planned.contains(k))
            .collect();
        let unattributed: Vec<String> = Ledger::open(&self.home)?
            .unattributed_vouchers_with_key_prefix(&close_year_key_prefix(year))?
            .into_iter()
            .filter(|(_, k)| !planned.contains(k))
            .map(|(number, k)| format!("{k} (voucher {number})"))
            .collect();
        if unplanned.is_empty() && unattributed.is_empty() {
            return Ok(());
        }
        let mut reasons = Vec::new();
        if !unplanned.is_empty() {
            reasons.push(format!(
                "{} voucher(s) already attributed to {year} by an earlier close-year run are \
                 not in this run's input, so its approvals and notes would not cover them: [{}]",
                unplanned.len(),
                unplanned.join(", ")
            ));
        }
        if !unattributed.is_empty() {
            reasons.push(format!(
                "{} close-year voucher(s) for {year} sealed by an earlier close-year run that \
                 stopped before attributing them are not in this run's input, so {year}'s \
                 statements would leave them out and the year they were posted in would \
                 carry them: [{}]",
                unattributed.len(),
                unattributed.join(", ")
            ));
        }
        Err(ProcessError::CloseYearBlocked(format!(
            "close-year for {year} is blocked: {} — start a close-year run whose input \
             includes the same asset, accrual or correction with the same figures (the key \
             names its kind and id; the voucher is then reused and attributed to {year}, \
             while different figures are refused when the adjustments are sealed); a tax \
             voucher sealed by an earlier run stays in the books, so rerun the close in \
             computed mode (which compares it) and correct any difference with a correction \
             rather than choosing not_computed; if the entry itself was wrong, include it \
             all the same and reverse it with a correction in that run, and for a \
             depreciation also give the asset's book_value_end (its book value at the end \
             of the year after your corrections); if the sealed depreciation came from a \
             lower mistyped book_value_start, give that old asset book_value_end 0.00 and \
             reverse it, and give the real asset under a new asset_id",
            reasons.join("; ")
        )))
    }

    /// The natural keys of every voucher this Run seals and attributes.
    fn planned_natural_keys(
        &self,
        state: &CloseYearState,
    ) -> Result<std::collections::BTreeSet<String>, ProcessError> {
        let year = state.year;
        let mut keys: std::collections::BTreeSet<String> = self
            .depreciation_lines(state)?
            .iter()
            .map(|line| depreciation_natural_key(year, &line.asset_id))
            .chain(
                state
                    .input
                    .accruals
                    .iter()
                    .map(|a| accrual_natural_key(year, &a.accrual_id)),
            )
            .chain(
                state
                    .input
                    .corrections
                    .iter()
                    .map(|c| correction_natural_key(year, &c.correction_id)),
            )
            .collect();
        let tax_key = tax_natural_key(year);
        let computed_mode = matches!(state.income_tax, Some(StatementIncomeTax::Computed(_)));
        let existing_tax_voucher = if income_tax_entry(state.income_tax.as_ref()).is_some() {
            true
        } else if computed_mode {
            let ledger = Ledger::open(&self.home)?;
            self.existing_close_year_vouchers(&ledger, year)?
                .contains_key(&tax_key)
        } else {
            false
        };
        if existing_tax_voucher {
            keys.insert(tax_key);
        }
        Ok(keys)
    }

    /// The natural keys of the vouchers attributed to `year` (only close-year Runs
    /// attribute vouchers).
    fn attributed_natural_keys(
        &self,
        year: i32,
    ) -> Result<std::collections::BTreeSet<String>, ProcessError> {
        let ledger = Ledger::open(&self.home)?;
        let mut attributed = std::collections::BTreeSet::new();
        for attribution in ledger.adjustment_attributions_for_year(year)? {
            attributed.insert(
                ledger
                    .voucher(attribution.voucher_number)?
                    .provenance
                    .natural_key,
            );
        }
        Ok(attributed)
    }

    /// Compute the statements deterministically from the sealed year chain + pinned
    /// KPA policy (the authoritative sealed-chain fold — Fork B).
    fn compute_year_statements(&self, state: &CloseYearState) -> Result<Statements, ProcessError> {
        let statements = self.project_year_statements(state, false, false)?;
        if statements.comparison.is_none() {
            return Err(ProcessError::JournalCorrupt(
                "statements were computed without the required previous-year comparison".into(),
            ));
        }
        Ok(statements)
    }

    fn project_year_statements(
        &self,
        state: &CloseYearState,
        include_pending_adjustments: bool,
        allow_missing_comparison: bool,
    ) -> Result<Statements, ProcessError> {
        let ledger = Ledger::open(&self.home)?;
        let mut data = ledger.fiscal_year_data(state.year)?;
        let chart = data.chart.clone();
        let provenance = statement_provenance(&ledger, state)?;
        if include_pending_adjustments {
            // Reject unclassifiable figures before recording the approval. A
            // refusal after approval would leave no gate at which to reject the
            // run. Unlike an actual approval, a dry run can include corrections
            // that are not yet sealed.
            let mut covered = std::collections::BTreeSet::new();
            for attribution in ledger.adjustment_attributions_for_year(state.year)? {
                covered.insert(
                    ledger
                        .voucher(attribution.voucher_number)?
                        .provenance
                        .natural_key,
                );
            }
            // Use the effective date directly, like the ledger's read projection
            // of sealed adjustments. These bodies are never sealed or displayed.
            let date = data.fiscal_year.end();
            let mut append = |key, draft: Result<_, ProcessError>| -> Result<(), ProcessError> {
                if !covered.contains(&key) {
                    data.vouchers.push(
                        aggountant_model::VoucherBody::from_draft(
                            &draft?,
                            1,
                            provenance.chart_version.clone(),
                        )
                        .map_err(|e| map_domain(e.into()))?,
                    );
                }
                Ok(())
            };
            for line in self.depreciation_lines(state)? {
                append(
                    depreciation_natural_key(state.year, &line.asset_id),
                    depreciation_voucher(&line, date, date).map_err(map_domain),
                )?;
            }
            for accrual in &state.input.accruals {
                append(
                    accrual_natural_key(state.year, &accrual.accrual_id),
                    accrual_voucher(accrual, date, date).map_err(map_domain),
                )?;
            }
            for correction in &state.input.corrections {
                append(
                    correction_natural_key(state.year, &correction.correction_id),
                    build_correction_draft(correction, date, date),
                )?;
            }
            if let Some(entry) = income_tax_entry(state.income_tax.as_ref()) {
                append(tax_natural_key(state.year), tax_voucher(entry, date, date))?;
            }
        }
        let comparison = if allow_missing_comparison {
            None
        } else {
            Some(resolve_comparison(
                &self.home,
                &ledger,
                &data.fiscal_year,
                data.opening_balance.as_ref(),
                &state.input,
                &state.policy_set,
            )?)
        };
        let mut statements = compute_statements_with_comparison(
            &data.fiscal_year,
            data.opening_balance.as_ref(),
            &data.vouchers,
            &chart,
            data.kpa_policy,
            provenance,
            comparison,
        )
        .map_err(|error| ProcessError::from(aggountant_ledger::LedgerError::from(error)))?;
        statements.income_tax = state.income_tax.clone();
        let prior_year = statements
            .comparison
            .as_ref()
            .and_then(|comparison| match comparison {
                StatementComparison::Sealed(figures)
                | StatementComparison::Reclassified(figures) => Some(figures.fiscal_year),
                _ => None,
            });
        let prior_rows = if let Some(prior_year) = prior_year {
            prior_maturity_rows(&self.home, &ledger, prior_year, &state.policy_set)?
        } else {
            Vec::new()
        };
        let prior_chart_version = if let Some(prior_year) = prior_year {
            Some(ledger.fiscal_year_data(prior_year)?.chart_version)
        } else {
            None
        };
        statements.maturity = build_maturity_supplement(
            &statements,
            state.input.maturity.as_deref(),
            &prior_rows,
            prior_chart_version.as_deref(),
        )
        .map_err(|error| ProcessError::from(aggountant_ledger::LedgerError::from(error)))?;
        Ok(statements)
    }

    /// Build the year's tase-erittelyt from the sealed chain (the one construction;
    /// `open_gate` persists the result and the archive writes the persisted value).
    fn build_tase_erittelyt(&self, state: &CloseYearState) -> Result<TaseErittelyt, ProcessError> {
        let ledger = Ledger::open(&self.home)?;
        let data = ledger.fiscal_year_data(state.year)?;
        let chart = &data.chart;
        tase_erittelyt(
            &data.fiscal_year,
            data.opening_balance.as_ref(),
            &data.vouchers,
            chart,
            statement_provenance(&ledger, state)?,
        )
        .map_err(map_domain)
    }

    /// The Run's depreciation lines: the ones computed at start and bound by
    /// `ApproveAdjustments`, or, for a Run started before they were persisted, a
    /// recomputation from the same inputs.
    fn depreciation_lines(
        &self,
        state: &CloseYearState,
    ) -> Result<Vec<DepreciationLine>, ProcessError> {
        if let Some(lines) = &state.depreciation {
            return Ok(lines.clone());
        }
        let ledger = Ledger::open(&self.home)?;
        compute_depreciation(
            &ledger.fiscal_year(state.year)?,
            &state.input.assets,
            depreciation_rate_table(),
        )
        .map_err(map_domain)
    }

    /// The fixed-asset register `SealYear` stores for this Run's year: the one
    /// planned at start, or, for a Run started before the register existed, one
    /// planned now from the same input. Refused when it no longer continues the
    /// previous year's register (that year was sealed after this Run started) or
    /// when planning it now gives other depreciation than the Run approved; the year
    /// would otherwise carry book values its own vouchers do not support.
    fn asset_register_to_seal(
        &self,
        state: &CloseYearState,
    ) -> Result<AssetRegister, ProcessError> {
        let year = state.year;
        let ledger = Ledger::open(&self.home)?;
        let stale = |why: String| {
            ProcessError::CloseYearBlocked(format!(
                "close-year for {year} is blocked: {why} — reject the open gate and start a \
                 new close-year run"
            ))
        };
        match &state.asset_register {
            Some(register) => {
                register
                    .check_continues(ledger.opening_asset_register(year)?.as_ref())
                    .map_err(|e| {
                        stale(format!(
                            "the run's asset register no longer continues the previous \
                             year's ({e})"
                        ))
                    })?;
                Ok(register.clone())
            }
            None => {
                let plan = plan_assets(&ledger, &ledger.fiscal_year(year)?, &state.input)?;
                if plan.depreciation != self.depreciation_lines(state)? {
                    return Err(stale(
                        "the previous year's asset register gives other depreciation than \
                         this run computed"
                            .to_string(),
                    ));
                }
                Ok(plan.register)
            }
        }
    }

    /// The content gate `gate_id` binds, checked against the hash the gate recorded.
    /// A persisted value that no longer matches is corrupt; a fresh build (a Run
    /// started before content was persisted) that no longer matches means the books
    /// changed after the gate opened, and the gate cannot be approved on it.
    fn gate_view(
        &self,
        run_id: &str,
        f: &Fold,
        gate_id: &str,
    ) -> Result<CloseYearGateView, ProcessError> {
        let gate = f
            .gate(gate_id)
            .ok_or_else(|| ProcessError::GateNotOpen(format!("gate {gate_id} not open")))?;
        let state = self.read_close_year_state(run_id)?;
        let mut corrections = Vec::new();
        let (content, persisted) = match gate_id {
            GATE_APPROVE_ADJ => {
                corrections = state
                    .input
                    .corrections
                    .iter()
                    .map(|c| CorrectionStatus {
                        correction: c.clone(),
                        sealed: f.effect_succeeded(&correction_effect_key(&c.correction_id)),
                    })
                    .collect();
                (
                    GateContent::Adjustments(AdjustmentsContent {
                        depreciation: self.depreciation_lines(&state)?,
                        accruals: state.input.accruals.clone(),
                        asset_register: state.asset_register.clone(),
                        income_tax: state.income_tax.clone(),
                    }),
                    state.depreciation.is_some(),
                )
            }
            GATE_APPROVE_TE => match &state.tase_erittelyt {
                Some(te) => (GateContent::TaseErittelyt(te.clone()), true),
                None => (
                    GateContent::TaseErittelyt(self.build_tase_erittelyt(&state)?),
                    false,
                ),
            },
            GATE_APPROVE_LT => match &state.liitetiedot {
                Some(lt) => (GateContent::Liitetiedot(lt.clone()), true),
                None => (
                    GateContent::Liitetiedot(self.build_liitetiedot(&state)?),
                    false,
                ),
            },
            GATE_APPROVE_STMT => (
                GateContent::Statements(Box::new(state.statements.clone().ok_or_else(|| {
                    ProcessError::JournalCorrupt("no persisted statements".into())
                })?)),
                true,
            ),
            other => return Err(ProcessError::GateNotOpen(format!("unknown gate {other}"))),
        };
        let hash = content.snapshot_hash();
        if hash != gate.snapshot_hash {
            let message = format!(
                "{gate_id}: the content no longer matches the hash the gate bound (bound {}, \
                 now {hash})",
                gate.snapshot_hash
            );
            return Err(if persisted {
                ProcessError::JournalCorrupt(format!(
                    "{message} — the run state was changed; refusing to show or approve it"
                ))
            } else {
                ProcessError::CloseYearBlocked(format!(
                    "{message} — the books changed after the gate opened; reject the gate \
                     and start a new close-year run"
                ))
            });
        }
        let warnings = self.state_warnings(&state)?;
        Ok(CloseYearGateView {
            gate_id: gate.gate_id.clone(),
            gate_kind: gate.gate_kind.clone(),
            snapshot_hash: gate.snapshot_hash.clone(),
            content,
            corrections,
            warnings,
        })
    }

    /// The determined parts of `liitetiedot`: one depreciation note per asset class
    /// actually depreciated, derived from the pinned policy (Fork F).
    fn build_liitetiedot(&self, state: &CloseYearState) -> Result<Liitetiedot, ProcessError> {
        use std::collections::BTreeMap;
        let ledger = Ledger::open(&self.home)?;
        let depreciation = self.depreciation_lines(state)?;
        let mut notes: BTreeMap<String, aggountant_domain::statements::DepreciationNote> =
            BTreeMap::new();
        for line in class_method_lines(depreciation, state.asset_register.as_ref()) {
            notes.insert(
                line.asset_class.clone(),
                aggountant_domain::statements::DepreciationNote {
                    asset_class: line.asset_class.clone(),
                    // Stable string form (never the Debug derive — it would drift the
                    // liitetiedot hash on a variant rename / rustc upgrade).
                    method: line.method.as_str().to_string(),
                    rate_percent: line.rate_percent.clone(),
                },
            );
        }
        Ok(Liitetiedot {
            fiscal_year: state.year,
            depreciation_notes: notes.into_values().collect(),
            depreciation_policy_version: depreciation_policy_version().to_string(),
            narrative_pending: true,
            provenance: statement_provenance(&ledger, state)?,
        })
    }

    /// `<home>/archive/<year>/tilinpaatos.json`, the sealed year's archive.
    fn archive_path(&self, year: i32) -> PathBuf {
        self.home
            .join("archive")
            .join(year.to_string())
            .join("tilinpaatos.json")
    }

    /// Write the archive of a just-sealed year and return the `seal-year` note,
    /// which records a failed write. A failed write does not fail the seal: the
    /// year is sealed and the books are right; `close-year resume` rewrites it.
    fn seal_note(&self, run_id: &str, state: &CloseYearState, what: &str) -> String {
        match self.write_archive_stub(run_id, state) {
            Ok(()) => format!("fiscal year {} {what}", state.year),
            Err(e) => format!(
                "fiscal year {} {what}; {ARCHIVE_NOT_WRITTEN}: {e}",
                state.year
            ),
        }
    }

    /// Write the sealed statements + the approved tase-erittelyt + liitetiedot to the
    /// minimal **fiscal archive stub** (`<home>/archive/<year>/`, Fork C option b) on
    /// `SealYear`. A Run started before the gate content was persisted builds them
    /// afresh. The full portable `fiscal archive` command (F18/F19) is deferred;
    /// the rendition's hash is already covered by the `SealYear` transition.
    fn write_archive_stub(&self, run_id: &str, state: &CloseYearState) -> Result<(), ProcessError> {
        let statements = match &state.statements {
            Some(s) => s,
            None => return Ok(()),
        };
        let path = self.archive_path(state.year);
        let dir = path
            .parent()
            .expect("the archive file is inside a directory");
        fs::create_dir_all(dir).map_err(|e| ProcessError::Store(e.to_string()))?;
        let te = match &state.tase_erittelyt {
            Some(te) => te.clone(),
            None => self.build_tase_erittelyt(state)?,
        };
        let lt = match &state.liitetiedot {
            Some(lt) => lt.clone(),
            None => self.build_liitetiedot(state)?,
        };
        let bundle = serde_json::json!({
            "sealed_by_run": run_id,
            "statements": statements,
            "tase_erittelyt": te,
            "liitetiedot": lt,
            // A copy for the reader; the next close opens from the fiscal store's.
            "asset_register": Ledger::open(&self.home)?.asset_register(state.year)?,
        });
        let bytes =
            serde_json::to_vec_pretty(&bundle).map_err(|e| ProcessError::Store(e.to_string()))?;
        // Atomic durable write (temp → fsync → rename), matching the journal/state so
        // a crash mid-write never leaves a truncated archive.
        let tmp = path.with_extension("json.tmp");
        {
            let mut f = fs::File::create(&tmp).map_err(|e| ProcessError::Store(e.to_string()))?;
            f.write_all(&bytes)
                .map_err(|e| ProcessError::Store(e.to_string()))?;
            f.sync_all()
                .map_err(|e| ProcessError::Store(e.to_string()))?;
        }
        fs::rename(&tmp, &path).map_err(|e| ProcessError::Store(e.to_string()))?;
        Ok(())
    }
}

/// `close-year answer` for one gate.
fn answer_command(run_id: &str, gate_id: &str, answer: &str) -> String {
    format!("aggountant close-year answer --run-id {run_id} --gate {gate_id} --answer {answer}")
}

/// What approving a close-year gate does to the books.
fn gate_approval(gate_id: &str, year: i32) -> String {
    match gate_id {
        GATE_APPROVE_ADJ => "Approving it seals the depreciation and accrual vouchers \
            permanently into the books (a sealed voucher is corrected only by a new one) and \
            computes the statements."
            .to_string(),
        GATE_APPROVE_TE => "Approving it accepts the balance-sheet breakdowns \
            (tase-erittelyt); it seals nothing and opens ApproveLiitetiedot."
            .to_string(),
        GATE_APPROVE_LT => "Approving it accepts the notes (liitetiedot); it seals nothing \
            and opens ApproveStatements."
            .to_string(),
        GATE_APPROVE_STMT => format!(
            "Approving it seals fiscal year {year} with these statements: nothing can be \
             recorded in {year} afterwards, and this cannot be undone."
        ),
        other => format!("Gate {other} is not a close-year gate."),
    }
}

/// What planning the income tax produced for a start or dry run.
enum TaxPlanOutcome {
    Resolved(StatementIncomeTax),
    NeedsInput(String),
    Deferred,
}

/// Record the tax expense already booked by hand in one voucher or draft. A
/// prepayment is booked against a payment account; an entry against a liability
/// or a non-bank asset (for example the tax accrual or refund receivable) is a
/// hand-kept tax entry.
fn inspect_manual_tax_postings(
    postings: &[Posting],
    rules: &ChartIncomeTaxRules,
    manual_tax: &mut Option<Decimal>,
) {
    // A voucher that pays through a payment account is a prepayment or a
    // settlement of several taxes, even when it also touches an accrual account
    // (for example a bank payment covering last year's residual tax and this
    // year's prepayment in one voucher).
    if postings.iter().any(|posting| {
        rules
            .prepayment_counterpart_accounts
            .iter()
            .any(|candidate| candidate == posting.account.as_str())
    }) {
        return;
    }
    let mut tax_expense = Decimal::ZERO;
    let mut touches_tax = false;
    let mut manual_counterpart = false;
    for posting in postings {
        let account = posting.account.as_str();
        if account == rules.tax_expense_account {
            touches_tax = true;
            tax_expense += posting.signed_amount();
        } else {
            // A credit to the refund receivable together with a tax expense debit
            // is a set-off against a prepayment, not a hand-kept tax entry.
            let set_off = rules.tax_receivable_account.as_deref() == Some(account)
                && posting.signed_amount() < Decimal::ZERO;
            manual_counterpart |= !set_off
                && rules
                    .manual_tax_counterpart_accounts
                    .iter()
                    .any(|candidate| candidate == account);
        }
    }
    if touches_tax && manual_counterpart && !tax_expense.is_zero() {
        *manual_tax = Some(manual_tax.unwrap_or(Decimal::ZERO) + tax_expense);
    }
}

/// The year facts the projected balance, asset-register and warning checks share.
struct YearPlanInput<'a> {
    fiscal_year: &'a aggountant_model::FiscalYear,
    input: &'a CloseYearInput,
    depreciation: &'a [DepreciationLine],
    doc_date: Date,
    posting_date: Date,
}

/// The fixed assets of a closing year as a start plans them.
struct AssetPlan {
    opening_register_year: Option<i32>,
    register: AssetRegister,
    depreciation: Vec<DepreciationLine>,
}

/// Plan the year's assets: those the previous sealed year's register carries plus
/// the input's, and their depreciation (Domain). A bad asset class, a figure that
/// disagrees with the register, a missing or impossible `book_value_end`, or a
/// computed depreciation in a fiscal year that is not 12 months is refused here;
/// the caller must resolve it before the close can start.
fn plan_assets(
    ledger: &Ledger,
    fiscal_year: &aggountant_model::FiscalYear,
    input: &CloseYearInput,
) -> Result<AssetPlan, ProcessError> {
    let year = fiscal_year.year();
    let opening = ledger.opening_asset_register(year)?;
    let (register, depreciation) = plan_asset_year(
        fiscal_year,
        opening.as_ref(),
        &input.assets,
        &input.removed_assets,
        depreciation_rate_table(),
    )
    .map_err(|e| match e {
        // Malformed input keeps its own code; a blocker is something to settle.
        aggountant_domain::DomainError::AssetBookValueEndRequired(_)
        | aggountant_domain::DomainError::AssetBookValueEndInvalid(_)
        | aggountant_domain::DomainError::AssetDepreciationAccountsRequired(_) => {
            ProcessError::Ledger(e.into())
        }
        e => ProcessError::CloseYearBlocked(format!(
            "close-year for {year} is blocked: {}: {e}",
            e.error_code()
        )),
    })?;
    let opening_register_year = match opening {
        Some(_) => Some(
            ledger
                .fiscal_calendar()?
                .previous(fiscal_year)
                .map_err(aggountant_ledger::LedgerError::from)?
                .year(),
        ),
        None => None,
    };
    Ok(AssetPlan {
        opening_register_year,
        register,
        depreciation,
    })
}

/// Precondition: the year must not already be sealed (idempotent refusal).
fn assert_not_sealed(ledger: &Ledger, year: i32) -> Result<(), ProcessError> {
    if ledger.fiscal_year_view(year)?.state == FiscalYearState::Sealed {
        return Err(ProcessError::InvalidAnswer(format!(
            "fiscal year {year} is already sealed — SealYear is irreversible"
        )));
    }
    Ok(())
}

/// Ids become natural keys / effect keys — a duplicate would silently
/// idempotent-replay (dropping the second entry) or collide two effects. Reject
/// empty or duplicate ids up front.
fn assert_input_ids(input: &CloseYearInput) -> Result<(), ProcessError> {
    assert_unique_ids("asset_id", input.assets.iter().map(|a| a.asset_id.as_str()))?;
    assert_unique_ids(
        "removed_assets id",
        input.removed_assets.iter().map(String::as_str),
    )?;
    assert_unique_ids(
        "accrual_id",
        input.accruals.iter().map(|a| a.accrual_id.as_str()),
    )?;
    assert_unique_ids(
        "correction_id",
        input.corrections.iter().map(|c| c.correction_id.as_str()),
    )
}

/// The first open period of the next fiscal year, where the adjustments are posted.
/// A calendar target year owns its granularity once active; otherwise it continues
/// the closing year's mode (monthly books continue at January, legacy books at Q1).
/// A non-calendar fiscal year is closed by its months only.
fn adjustment_period(
    ledger: &Ledger,
    fiscal_year: &aggountant_model::FiscalYear,
    subperiods: &[PeriodId],
) -> Result<PeriodId, ProcessError> {
    let year = fiscal_year.year();
    // Compute the actual first open period in the next fiscal year for adjustments.
    // A calendar target year owns its granularity once active; otherwise it
    // continues the closing year's mode (monthly books continue at January, legacy
    // books at Q1). A non-calendar fiscal year is closed by its months only.
    let next_year = ledger
        .fiscal_calendar()?
        .next(fiscal_year)
        .map_err(aggountant_ledger::LedgerError::from)?;
    let target_year = next_year.year();
    let target_periods = if next_year.is_calendar_year() {
        let target_months = (1..=12)
            .map(|month| PeriodId::new_month(target_year, month))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| ProcessError::Store(format!("bad next-open year: {e}")))?;
        let target_quarters = (1..=4)
            .map(|quarter| PeriodId::new(target_year, quarter))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| ProcessError::Store(format!("bad next-open year: {e}")))?;
        let month_active = target_months.iter().try_fold(false, |active, period| {
            Ok::<_, ProcessError>(active || ledger.period_view(period)?.state != PeriodState::Open)
        })?;
        let quarter_active = target_quarters.iter().try_fold(false, |active, period| {
            Ok::<_, ProcessError>(active || ledger.period_view(period)?.state != PeriodState::Open)
        })?;
        if month_active && quarter_active {
            return Err(ProcessError::CloseYearBlocked(format!(
                "close-year for {year} is blocked: target year {target_year} has mixed active month and quarter coverage"
            )));
        }
        if month_active || (!quarter_active && subperiods.first().is_some_and(PeriodId::is_month)) {
            target_months
        } else {
            target_quarters
        }
    } else {
        next_year
            .month_periods()
            .map_err(|e| ProcessError::Store(format!("bad next-open year: {e}")))?
    };
    target_periods
        .into_iter()
        .find_map(|period| match ledger.period_view(&period) {
            Ok(view) if view.state == PeriodState::Open => Some(Ok(period)),
            Ok(_) => None,
            Err(error) => Some(Err(ProcessError::from(error))),
        })
        .transpose()?
        .ok_or_else(|| {
            ProcessError::CloseYearBlocked(format!(
                "close-year for {year} is blocked: target year {target_year} has no open adjustment period"
            ))
        })
}

fn first_day_of_period(period: &PeriodId) -> Result<Date, ProcessError> {
    Date::from_ymd(period.year(), u32::from(period.month_bounds().0), 1)
        .map_err(|e| ProcessError::Store(format!("bad period date: {e}")))
}

fn is_fixed_asset_prefix(id: &str) -> bool {
    let bytes = id.as_bytes();
    bytes.len() >= 2 && bytes[0] == b'1' && matches!(bytes[1], b'0'..=b'3')
}

fn is_fixed_asset_account(id: &str) -> bool {
    if NON_DEPRECIABLE_FIXED_ASSET_ACCOUNTS.contains(&id) {
        return false;
    }
    let bytes = id.as_bytes();
    bytes.len() >= 2 && bytes[0] == b'1' && matches!(bytes[1], b'0' | b'1' | b'3')
}

fn add_posting_sum(signed: &mut BTreeMap<String, Decimal>, postings: &[aggountant_model::Posting]) {
    for posting in postings {
        *signed
            .entry(posting.account.as_str().to_string())
            .or_default() += posting.signed_amount();
    }
}

fn changed_adjustment_message(year: i32, natural_key: &str, voucher_number: u64) -> String {
    format!(
        "close-year for {year} is blocked: {natural_key} is already sealed as voucher \
         {voucher_number} with different figures, and a sealed voucher cannot be changed. \
         Keep the sealed adjustment unchanged and add a new adjustment for the difference \
         (a new accrual or correction; for a depreciation, reverse it and book the right \
         amount as corrections, and state the asset's book_value_end; if the sealed \
         depreciation came from a lower mistyped book_value_start, give that old asset \
         book_value_end 0.00 and reverse it, and give the real asset under a new asset_id)"
    )
}

fn open_run_message(year: i32, run_id: &str, status: &str, open_gate: Option<&str>) -> String {
    let reject = match open_gate {
        Some(gate) => format!(
            "reject it with `aggountant close-year answer --run-id {run_id} --gate {gate} \
             --answer reject`"
        ),
        None => format!(
            "resume it (`aggountant close-year resume --run-id {run_id}`) and reject its open \
             gate"
        ),
    };
    format!(
        "fiscal year {year} already has an open close-year run {run_id} (status {status}); \
         continue it with `aggountant close-year show --run-id {run_id}` or `aggountant \
         close-year resume --run-id {run_id}`, or {reject}"
    )
}

/// Assemble the Run state of a start, validating that every adjustment and
/// correction draft assembles (fail fast).
fn build_state(
    input: &CloseYearInput,
    policy_set: &PolicySet,
    fiscal_year: &aggountant_model::FiscalYear,
    subperiods: &[PeriodId],
    next_open: &PeriodId,
    assets: &AssetPlan,
    income_tax: Option<StatementIncomeTax>,
) -> Result<CloseYearState, ProcessError> {
    let doc_date = fiscal_year.end();
    let posting_date = Date::from_ymd(next_open.year(), u32::from(next_open.month_bounds().0), 1)
        .map_err(|e| ProcessError::Store(format!("bad next-open date: {e}")))?;
    for line in &assets.depreciation {
        depreciation_voucher(line, doc_date, posting_date).map_err(map_domain)?;
    }
    for a in &input.accruals {
        accrual_voucher(a, doc_date, posting_date).map_err(map_domain)?;
    }
    for c in &input.corrections {
        build_correction_draft(c, doc_date, posting_date)?;
    }
    if let Some(entry) = income_tax_entry(income_tax.as_ref()) {
        tax_voucher(entry, doc_date, posting_date)?;
    }
    Ok(CloseYearState {
        year: input.year,
        policy_set: policy_set.id.clone(),
        subperiods: subperiods.iter().map(|p| p.to_string()).collect(),
        next_open_period: next_open.to_string(),
        doc_date: doc_date.to_string(),
        posting_date: posting_date.to_string(),
        input: input.clone(),
        depreciation: Some(assets.depreciation.clone()),
        asset_register: Some(assets.register.clone()),
        statements: None,
        tase_erittelyt: None,
        liitetiedot: None,
        income_tax,
    })
}

fn map_document_domain(error: aggountant_domain::DomainError) -> ProcessError {
    match error {
        aggountant_domain::DomainError::DocumentUnsupported(message) => {
            ProcessError::DocumentUnsupported(message)
        }
        other => map_domain(other),
    }
}

/// `Maa- ja vesialueet 18 400,00 €`.
fn named_amount(name: &str, amount: Decimal) -> String {
    format!("{name} {}", aggountant_domain::format_eur_unit(amount))
}

fn date_fi(date: Date) -> String {
    format!("{}.{}.{}", date.day(), date.month(), date.year())
}

/// First day of a period's first month.
fn period_start_date(period: &PeriodId) -> Result<Date, ProcessError> {
    let (first, _) = period.month_bounds();
    Date::from_ymd(period.year(), u32::from(first), 1)
        .map_err(|e| ProcessError::from(aggountant_ledger::LedgerError::from(e)))
}

/// The earliest voucher posting date in the fiscal year.
fn first_voucher_date(ledger: &Ledger, year: i32) -> Result<Option<Date>, ProcessError> {
    let data = match ledger.fiscal_year_data(year) {
        Ok(data) => data,
        Err(aggountant_ledger::LedgerError::PeriodNotSealed(_)) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    Ok(data.vouchers.iter().map(|v| v.posting_date()).min())
}

/// Whether any voucher in the fiscal year posts inside `period`.
fn period_has_voucher(ledger: &Ledger, year: i32, period: &PeriodId) -> Result<bool, ProcessError> {
    let data = match ledger.fiscal_year_data(year) {
        Ok(data) => data,
        Err(aggountant_ledger::LedgerError::PeriodNotSealed(_)) => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    let _ = ledger;
    Ok(data
        .vouchers
        .iter()
        .any(|v| period.contains(v.posting_date())))
}

/// First day of the first fiscal-year month that belongs to this program. Only a
/// confirmed opening voucher from another system establishes the boundary: an
/// opening dated on the old system's last day closes that month, while one dated
/// the first day opens this program's month. Discarded opening attempts (exact
/// reversals of an opening candidate) do not anchor it.
fn first_program_date_from(
    data: &aggountant_ledger::FiscalYearData,
    opening_candidates: Option<&BTreeSet<u64>>,
) -> Option<Date> {
    let mut openings: BTreeSet<u64> = opening_candidates.cloned().unwrap_or_default();
    if opening_candidates.is_none() {
        openings = data
            .vouchers
            .iter()
            .filter(|v| v.is_opening_balance())
            .map(|v| v.number())
            .collect();
    }
    if openings.is_empty() {
        return None;
    }
    let canceled = document::reversal_canceled(&data.vouchers, &openings);
    let surviving: BTreeSet<u64> = openings.difference(&canceled).copied().collect();
    let first = data
        .vouchers
        .iter()
        .filter(|v| surviving.contains(&v.number()))
        .min_by_key(|v| (v.posting_date(), v.number()))?;
    let date = first.posting_date();
    let (y, month) = if date.day() == 1 {
        (date.year(), date.month())
    } else if date.month() == 12 {
        (date.year() + 1, 1)
    } else {
        (date.year(), date.month() + 1)
    };
    Date::from_ymd(y, month, 1).ok()
}

fn first_program_period(ledger: &Ledger, year: i32) -> Result<Option<Date>, ProcessError> {
    let data = match ledger.fiscal_year_data(year) {
        Ok(data) => data,
        Err(aggountant_ledger::LedgerError::PeriodNotSealed(_)) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    Ok(first_program_date_from(&data, None))
}

/// Build the one non-blocking warning that separates periods belonging to the
/// earlier system from returns of this program that are really unfiled.
fn vat_unfiled_warning(earlier: &[PeriodId], unfiled: &[PeriodId]) -> CloseYearWarning {
    let earlier_names = vec![periods_fi(earlier)];
    let unfiled_names = vec![periods_fi(unfiled)];
    let mut message = String::new();
    if !earlier.is_empty() {
        message.push_str(&format!(
            "VAT returns for period(s) [{}] belong to the earlier system before the company's \
             first voucher in this program, so no filing in aggountant is expected for them",
            earlier
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !unfiled.is_empty() {
        if !message.is_empty() {
            message.push_str("; ");
        }
        message.push_str(&format!(
            "VAT return has not been filed for period(s) [{}]; the close can still \
             proceed, but file these returns or settle why they are unfiled",
            unfiled
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let owner_text = match (earlier.is_empty(), unfiled.is_empty()) {
        (true, _) => format!(
            "ALV-ilmoitus puuttuu {} {}. Jos ilmoitus on jo annettu muualla, kerro siitä agentille. Jos ei ole, selvitä agentin kanssa, pitääkö se vielä antaa.",
            if unfiled.len() == 1 { "kaudelta" } else { "kausilta" },
            join_fi(&unfiled_names)
        ),
        (false, true) => format!(
            "ALV-ilmoitukset {} kuuluvat aiempaan järjestelmään, eivätkä ne ole tämän kirjanpidon ilmoituksia. Niitä ei tarvitse antaa tässä ohjelmassa.",
            join_fi(&earlier_names)
        ),
        (false, false) => format!(
            "ALV-ilmoitukset {} kuuluvat aiempaan järjestelmään, eivätkä ne ole tämän kirjanpidon ilmoituksia. Tästä kirjanpidosta puuttuu ALV-ilmoitus {} {}. Jos ilmoitus on jo annettu muualla, kerro siitä agentille. Jos ei ole, selvitä agentin kanssa, pitääkö se vielä antaa.",
            join_fi(&earlier_names),
            if unfiled.len() == 1 { "kaudelta" } else { "kausilta" },
            join_fi(&unfiled_names)
        ),
    };
    CloseYearWarning {
        code: WARNING_VAT_UNFILED.to_string(),
        message,
        owner_text,
    }
}

/// `1–6/2026 ja 12/2026`. Contiguous months of the same year are one range.
fn periods_fi(periods: &[PeriodId]) -> String {
    let mut periods = periods.to_vec();
    periods.sort_by_key(|p| (p.year(), p.month_bounds().0));
    let mut parts: Vec<String> = Vec::new();
    let mut index = 0;
    while index < periods.len() {
        let period = &periods[index];
        if !period.is_month() {
            parts.push(period_fi(period));
            index += 1;
            continue;
        }
        let (start, _) = period.month_bounds();
        let mut end = start;
        let year = period.year();
        let mut next = index + 1;
        while next < periods.len() && periods[next].is_month() && periods[next].year() == year {
            let (month, _) = periods[next].month_bounds();
            if month == end + 1 {
                end = month;
                next += 1;
            } else {
                break;
            }
        }
        if start == end {
            parts.push(format!("{start}/{year}"));
        } else {
            parts.push(format!("{start}\u{2013}{end}/{year}"));
        }
        index = next;
    }
    join_fi(&parts)
}

/// A VAT or bookkeeping period as its dates, which need no explaining.
fn period_fi(period: &PeriodId) -> String {
    let (first, last) = period.month_bounds();
    if first == last {
        format!("{last}/{}", period.year())
    } else {
        // Word joiners keep the months on one line.
        format!("{first}\u{2060}–\u{2060}{last}/{}", period.year())
    }
}

impl ProcessEngine {
    /// The blockers as points the owner can read. What the program knows only in
    /// English or by an identifier stays in `blockers` for the agent. All open
    /// periods are one point.
    fn document_blockers(
        &self,
        fiscal_year: &aggountant_model::FiscalYear,
        raw: &[String],
    ) -> Result<Vec<DocumentBlocker>, ProcessError> {
        let candidates = crate::intake::Intake::open(&self.home).list()?;
        let obligations = self.obligations().list()?;
        let mut open_periods: Vec<(PeriodId, bool)> = Vec::new();
        let mut out = Vec::new();
        for blocker in raw.iter().filter(|b| !b.starts_with("open-run:")) {
            let (prefix, rest) = blocker.split_once(':').unwrap_or((blocker, ""));
            if prefix == "subperiod-not-sealed" || prefix == "empty-subperiod-not-sealed" {
                let token = rest.split([':', ' ']).next().unwrap_or(rest);
                if let Ok(period) = PeriodId::parse(token) {
                    open_periods.push((period, prefix == "empty-subperiod-not-sealed"));
                    continue;
                }
            }
            out.push(blocker_for_owner(
                blocker,
                fiscal_year,
                &candidates,
                &obligations,
            ));
        }
        if !open_periods.is_empty() {
            open_periods.sort_by_key(|(p, _)| (p.year(), p.month_bounds().0));
            let all: Vec<PeriodId> = open_periods.iter().map(|(p, _)| p.clone()).collect();
            let empty: Vec<PeriodId> = open_periods
                .iter()
                .filter(|(_, empty)| *empty)
                .map(|(p, _)| p.clone())
                .collect();
            let normal: Vec<PeriodId> = open_periods
                .iter()
                .filter(|(_, empty)| !*empty)
                .map(|(p, _)| p.clone())
                .collect();
            let detail = if empty.is_empty() {
                format!(
                    "Sulje kaudet {} komennolla `aggountant run start close-period --period <kausi>` ja hyväksy sulku. Kausi on suljettava, ennen kuin vuoden luvut ovat lopulliset.",
                    periods_fi(&normal)
                )
            } else if normal.is_empty() {
                format!(
                    "Kaudet {} ovat tyhjiä, koska kirjanpito alkaa vasta ensimmäisestä tositteesta. Ne vain suljetaan komennolla `aggountant run start close-period --period <kausi>` ja hyväksytään.",
                    periods_fi(&empty)
                )
            } else {
                format!(
                    "Sulje kaudet {} ja hyväksy sulku. Kausien {} kirjanpito on vielä kesken. Tyhjät kaudet {} vain suljetaan komennolla `aggountant run start close-period --period <kausi>`; kirjanpito alkaa vasta ensimmäisestä tositteesta.",
                    periods_fi(&all),
                    periods_fi(&normal),
                    periods_fi(&empty)
                )
            };
            out.insert(
                0,
                DocumentBlocker {
                    key: "subperiod-not-sealed".to_string(),
                    status: aggountant_domain::DocumentPointStatus::Tee,
                    title: format!("Kaudet {}", periods_fi(&all)),
                    detail,
                },
            );
        }
        Ok(out)
    }
}

fn blocker_for_owner(
    blocker: &str,
    fiscal_year: &aggountant_model::FiscalYear,
    candidates: &[crate::intake::MatchCandidate],
    obligations: &[crate::obligation::Obligation],
) -> DocumentBlocker {
    use aggountant_domain::DocumentPointStatus::{Puuttuu, Tarkista, Tee};
    let (prefix, rest) = blocker.split_once(':').unwrap_or((blocker, ""));
    // A blocker about one thing is keyed by that thing; the others by their kind.
    let (key, status, title, detail) = match prefix {
        "comparison-required" => (
            prefix,
            Puuttuu,
            "Edellisen tilikauden luvut".to_string(),
            "Tilinpäätöksessä on oltava rinnalla myös edellisen tilikauden luvut. Anna agentille edellinen tilinpäätös, tai kerro, jos tämä on yhtiön ensimmäinen tilikausi.".to_string(),
        ),
        "subperiod-not-sealed" => {
            let period = PeriodId::parse(rest).map_or_else(|_| rest.to_string(), |p| period_fi(&p));
            (
                blocker,
                Tee,
                format!("Kauden {period} kirjanpito on kesken"),
                "Kausi on suljettava, ennen kuin vuoden luvut ovat lopulliset.".to_string(),
            )
        }
        "previous-year-not-sealed" => (
            blocker,
            Tee,
            format!("Edellisen tilikauden {rest} tilinpäätös on kesken"),
            "Tämän tilikauden luvut jatkuvat siitä, mihin edellinen päättyi. Siksi edellinen tilikausi on päätettävä ensin.".to_string(),
        ),
        "year-not-ended" => (
            prefix,
            Tee,
            "Tilikausi ei ole vielä päättynyt".to_string(),
            format!(
                "Tilikausi päättyy {}. Tilinpäätöksen voi tehdä vasta sen jälkeen.",
                date_fi(fiscal_year.end())
            ),
        ),
        "open-obligation" => (
            blocker,
            Tee,
            "Kirjanpidossa on tekemätön tehtävä".to_string(),
            match obligations.iter().find(|obligation| obligation.id == rest) {
                Some(obligation) => format!(
                    "Agentti on merkinnyt muistiin: ”{}”. Tehtävä on hoidettava ensin.",
                    obligation.description
                ),
                None => "Agentti kertoo, mistä tehtävästä on kyse. Se on hoidettava ensin.".to_string(),
            },
        ),
        "unresolved-intake" => (
            blocker,
            Tee,
            "Tapahtuma odottaa kirjaamista".to_string(),
            match candidates.iter().find(|candidate| candidate.id == rest) {
                Some(candidate) => {
                    let amount = candidate.amount.parse::<Decimal>().map_or_else(
                        |_| candidate.amount.clone(),
                        aggountant_domain::format_eur_unit,
                    );
                    let date = Date::parse(&candidate.date)
                        .map_or_else(|_| candidate.date.clone(), date_fi);
                    format!(
                        "{}, {amount}, {date}. Tarkista löydetty kuitti ja kerro agentille, kuuluuko se tähän tapahtumaan.",
                        candidate.counterparty
                    )
                }
                None => "Agentti kertoo, mistä tapahtumasta on kyse.".to_string(),
            },
        ),
        "asset-register-mismatch" => (
            prefix,
            Tarkista,
            "Koneiden ja muun pitkäaikaisen omaisuuden arvo".to_string(),
            "Omaisuusluettelon yhteissumma on eri kuin kirjanpidossa. Käy omaisuus läpi agentin kanssa: puuttuuko luettelosta jotain, tai onko jotain myyty tai romutettu?".to_string(),
        ),
        "income-tax-input-required" => (
            prefix,
            Puuttuu,
            "Tieto tuloveron laskemista varten".to_string(),
            "Agentti kysyy sinulta, mitä veron laskemiseen vielä tarvitaan.".to_string(),
        ),
        "sealed-adjustment-changed" => (
            prefix,
            Tarkista,
            "Tilinpäätöksen kirjaus, joka on jo tehty".to_string(),
            "Annetut tiedot poikkeavat kirjauksesta, joka on jo tehty lopullisesti. Käy ero läpi agentin kanssa.".to_string(),
        ),
        "statements-refused" => (
            prefix,
            Tee,
            "Lukuja ei voitu laskea".to_string(),
            "Ohjelma ei saanut tilinpäätöksen lukuja valmiiksi kirjanpidosta. Agentti näkee syyn ja ehdottaa korjausta.".to_string(),
        ),
        "statements-unbalanced" => (
            prefix,
            Tee,
            "Tase ei täsmää".to_string(),
            "Vastaavaa ja Vastattavaa ovat eri suuret. Agentin on etsittävä virhe ennen kuin lukuihin voi luottaa.".to_string(),
        ),
        "statements-stale" => (
            prefix,
            Tee,
            "Luvut voivat olla vanhentuneet".to_string(),
            "Luonnos näyttää aiemmin lasketut luvut, eivätkä ne vastaa kirjanpitoa tai niitä ei voitu tarkistaa. Agentin on aloitettava tilinpäätös uudelleen.".to_string(),
        ),
        _ => (
            prefix,
            Tarkista,
            "Asia, jonka agentti selvittää".to_string(),
            "Ohjelma löysi esteen, jota se ei osaa selittää tässä. Kysy siitä agentilta.".to_string(),
        ),
    };
    DocumentBlocker {
        key: key.to_string(),
        status,
        title,
        detail,
    }
}

/// The lines whose asset is depreciated by its class. A stated closing value
/// stores the asset without a class, so a line kept only to replay or reverse a
/// sealed voucher is not a class method actually depreciating the asset.
fn class_method_lines(
    lines: Vec<DepreciationLine>,
    register: Option<&AssetRegister>,
) -> Vec<DepreciationLine> {
    lines
        .into_iter()
        .filter(|line| {
            register.is_none_or(|register| {
                register
                    .assets
                    .iter()
                    .any(|a| a.asset_id == line.asset_id && a.asset_class.is_some())
            })
        })
        .collect()
}

fn comparison_chart_version(
    ledger: &Ledger,
    statements: Option<&Statements>,
) -> Result<Option<String>, ProcessError> {
    let Some(prior_year) = statements
        .and_then(|s| s.comparison.as_ref())
        .and_then(|c| match c {
            StatementComparison::Sealed(figures) | StatementComparison::Reclassified(figures) => {
                Some(figures.fiscal_year)
            }
            _ => None,
        })
    else {
        return Ok(None);
    };
    Ok(Some(ledger.fiscal_year_data(prior_year)?.chart_version))
}

fn finish_document(
    fiscal_year: &aggountant_model::FiscalYear,
    statements: Option<&Statements>,
    comparison_missing: bool,
    blockers: Vec<DocumentBlocker>,
    warnings: &[CloseYearWarning],
    comparison_chart_version: Option<&str>,
) -> Result<(YearDocument, Vec<CloseYearWarning>), ProcessError> {
    let document_warnings: Vec<DocumentWarning> = warnings
        .iter()
        .map(|warning| DocumentWarning {
            code: warning.code.clone(),
            message: warning.message.clone(),
            text: warning.owner_text.clone(),
        })
        .collect();
    let document = build_year_document(
        fiscal_year,
        statements,
        comparison_missing,
        blockers,
        document_warnings,
        comparison_chart_version,
    )
    .map_err(map_document_domain)?;
    Ok((document, warnings.to_vec()))
}

#[allow(clippy::too_many_arguments)]
fn document_view(
    document: YearDocument,
    raw_blockers: Vec<String>,
    warnings: Vec<CloseYearWarning>,
    comparison_missing: bool,
    run_id: Option<String>,
    revision: u64,
    binding: String,
) -> CloseYearDocument {
    let points = document.points.clone();
    let stable_keys = points.iter().map(|point| point.key.clone()).collect();
    let statements_available = document.statements_available;
    let next_action = if statements_available {
        "Show the owner the numbered questions. Record one answer with `aggountant close-year document update`, using this revision and binding, then show a fresh draft. Approval, place, date and signatures remain separate."
    } else {
        "No figures can be computed yet: settle what `blockers` names, then run `aggountant close-year document show` again with a new --output file."
    }
    .to_string();
    let html = document.render_html();
    CloseYearDocument {
        year: document.year,
        revision,
        binding,
        comparison_missing,
        statements_available,
        blockers: raw_blockers
            .into_iter()
            .filter(|blocker| !blocker.starts_with("open-run:"))
            .collect(),
        warnings,
        points,
        stable_keys,
        notes_available: document.notes_available,
        notes_message: document.notes_message.clone(),
        next_action,
        run_id,
        document,
        html,
    }
}

/// The message of a start-blocking refusal; any other error is returned as it is.
fn blocked_message(error: ProcessError) -> Result<String, ProcessError> {
    match error {
        ProcessError::CloseYearBlocked(message) => Ok(message),
        other => Err(other),
    }
}

/// The previous fiscal year from the calendar, if the calendar defines one.
fn previous_fiscal_year(
    ledger: &Ledger,
    fiscal_year: &aggountant_model::FiscalYear,
) -> Result<Option<aggountant_model::FiscalYear>, ProcessError> {
    match ledger.fiscal_calendar()?.previous(fiscal_year) {
        Ok(prior) => Ok(Some(prior)),
        Err(aggountant_model::ModelError::FiscalYearUndefined(_)) => Ok(None),
        Err(error) => Err(aggountant_ledger::LedgerError::from(error).into()),
    }
}

fn missing_comparison_message(prior: Option<&aggountant_model::FiscalYear>) -> String {
    let prior_label = prior
        .map(|p| format!("fiscal year {}", p.year()))
        .unwrap_or_else(|| "the previous fiscal year".to_string());
    format!(
        "comparison is required: {prior_label} is not sealed in aggountant. Give its \
         adopted statement rows in `comparison` (kind `entered`) or state \
         {{\"kind\":\"first_fiscal_year\"}} explicitly if this is the company's first \
         fiscal year"
    )
}

/// For the dry run only: a named blocker when the close needs a previous-year
/// comparison that the input omitted. A supplied comparison is validated by
/// `validate_comparison_early`; an open previous year is reported by its own
/// blocker instead.
fn sealed_prior_projection_error(
    ledger: &Ledger,
    prior: &aggountant_model::FiscalYear,
    policy_set: &str,
) -> Result<Option<String>, ProcessError> {
    let prior_data = ledger.fiscal_year_data(prior.year())?;
    let provenance = StatementProvenance {
        chart_version: prior_data.chart_version.clone(),
        policy_set: policy_set.to_string(),
        kpa_policy_version: statutory_policy_version().to_string(),
    };
    match compute_statements(
        &prior_data.fiscal_year,
        prior_data.opening_balance.as_ref(),
        &prior_data.vouchers,
        &prior_data.chart,
        prior_data.kpa_policy,
        provenance,
    ) {
        Ok(_) => Ok(None),
        Err(aggountant_domain::DomainError::Statements(problem)) => Ok(Some(problem)),
        Err(error) => Err(aggountant_ledger::LedgerError::from(error).into()),
    }
}

fn missing_comparison_blocker(
    ledger: &Ledger,
    fiscal_year: &aggountant_model::FiscalYear,
    input: &CloseYearInput,
    policy_set: &str,
) -> Result<Option<String>, ProcessError> {
    if input.comparison.is_some() {
        return Ok(None);
    }
    match ledger.fiscal_year_data(fiscal_year.year()) {
        Ok(_) => {}
        Err(aggountant_ledger::LedgerError::PeriodNotSealed(_)) => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let prior = previous_fiscal_year(ledger, fiscal_year)?;
    let prior_sealed = match &prior {
        Some(prior) => ledger.fiscal_year_view(prior.year())?.state == FiscalYearState::Sealed,
        None => false,
    };
    if prior_sealed {
        let Some(prior) = prior else {
            return Ok(None);
        };
        if let Some(problem) = sealed_prior_projection_error(ledger, &prior, policy_set)? {
            return Ok(Some(format!(
                "comparison-required: previous fiscal year {} is sealed in aggountant but \
                 cannot be shown in the current statement layout ({problem}); give its \
                 adopted statement rows in `comparison` (kind `entered`, fiscal_year {})",
                prior.year(),
                prior.year()
            )));
        }
        return Ok(None);
    }
    Ok(Some(format!(
        "comparison-required: {}",
        missing_comparison_message(prior.as_ref())
    )))
}

/// Resolve an `entered` comparison for a previous year kept outside the program
/// (or a sealed year the current layout cannot project), including its row, date,
/// balance and opening checks when opening evidence exists.
#[allow(clippy::too_many_arguments)]
fn resolve_entered_comparison(
    ledger: &Ledger,
    fiscal_year: &aggountant_model::FiscalYear,
    prior: Option<&aggountant_model::FiscalYear>,
    opening_balance: Option<&aggountant_model::OpeningBalance>,
    entered_year: i32,
    start: Option<Date>,
    end: Option<Date>,
    rows: &[ComparisonRowInput],
    policy_set: &str,
) -> Result<StatementComparison, ProcessError> {
    use aggountant_domain::DomainError;
    let statement_error = |message: String| -> ProcessError {
        ProcessError::Ledger(aggountant_ledger::LedgerError::Statements(
            DomainError::Statements(message),
        ))
    };
    if entered_year >= fiscal_year.year() {
        return Err(statement_error(format!(
            "comparison fiscal_year {entered_year} must precede the closing fiscal year {}",
            fiscal_year.year()
        )));
    }
    if let Some(prior) = prior {
        if entered_year != prior.year() {
            return Err(statement_error(format!(
                "comparison fiscal_year {entered_year} is not the previous fiscal year {}",
                prior.year()
            )));
        }
    }
    if let Some(opening) = opening_balance {
        if entered_year != opening.source().prior_year() {
            return Err(statement_error(format!(
                "comparison fiscal_year {entered_year} disagrees with the opening balances' \
                 prior year {}",
                opening.source().prior_year()
            )));
        }
    }
    let prior_fiscal_year = match (start, end) {
        (Some(start), Some(end)) => {
            let year = aggountant_model::FiscalYear::new(start, end).map_err(|error| {
                statement_error(format!(
                    "comparison dates {start}..{end} are not a fiscal year: {error}"
                ))
            })?;
            if year.year() != entered_year {
                return Err(statement_error(format!(
                    "comparison dates {start}..{end} end in fiscal year {}, not {entered_year}",
                    year.year()
                )));
            }
            year
        }
        (None, None) => *prior.ok_or_else(|| {
            statement_error(format!(
                "comparison for fiscal year {entered_year} needs start and end dates \
                 because the fiscal calendar has no previous fiscal year to take them from"
            ))
        })?,
        _ => {
            return Err(statement_error(
                "comparison start and end must be given together".to_string(),
            ));
        }
    };
    if let Some(established) = prior {
        if *established != prior_fiscal_year {
            return Err(statement_error(format!(
                "comparison dates {}..{} disagree with the previous fiscal year {} in the \
                 fiscal calendar ({}..{}); give that year's actual dates",
                prior_fiscal_year.start(),
                prior_fiscal_year.end(),
                established.year(),
                established.start(),
                established.end()
            )));
        }
    }
    if next_day(prior_fiscal_year.end())? != fiscal_year.start() {
        return Err(statement_error(format!(
            "comparison dates {}..{} must end the day before the closing fiscal year {} \
             starts {}; the comparison must be the immediately preceding fiscal year",
            prior_fiscal_year.start(),
            prior_fiscal_year.end(),
            fiscal_year.year(),
            fiscal_year.start()
        )));
    }
    let period = (!prior_fiscal_year.is_calendar_year()).then(|| StatementPeriod {
        start: prior_fiscal_year.start(),
        end: prior_fiscal_year.end(),
    });
    let eur = aggountant_model::Currency::new("EUR").expect("EUR is a valid currency");
    let mut entered_rows = Vec::with_capacity(rows.len());
    for row in rows {
        if row.amount.currency() != &eur {
            return Err(statement_error(format!(
                "comparison row {} is {}, but statements are EUR-only",
                row.row_id,
                row.amount.currency()
            )));
        }
        if row.amount.amount().scale() > 2 {
            return Err(statement_error(format!(
                "comparison row {} amount {} has more than two decimal places",
                row.row_id,
                row.amount.amount_str()
            )));
        }
        entered_rows.push((row.row_id.clone(), row.amount.amount()));
    }
    let mut comparison = entered_statement_comparison(entered_year, period, &entered_rows)
        .map_err(aggountant_ledger::LedgerError::from)?;
    let (chart_version, chart) = ledger.chart_for_year(fiscal_year.year())?;
    let policy = kpa_policy_for_chart(&chart_version);
    let provenance = StatementProvenance {
        chart_version,
        policy_set: policy_set.to_string(),
        kpa_policy_version: statutory_policy_version().to_string(),
    };
    let inline_opening = if opening_balance.is_none() {
        ledger
            .opening_voucher_inside_year(fiscal_year.year())?
            .into_iter()
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let expected_opening = compute_statements(
        fiscal_year,
        opening_balance,
        &inline_opening,
        &chart,
        policy,
        provenance,
    )
    .map_err(aggountant_ledger::LedgerError::from)?;
    if opening_balance.is_some()
        || !inline_opening.is_empty()
        || ledger.has_prior_activity(fiscal_year.year())?
    {
        check_entered_comparison_against_opening(&comparison, &expected_opening)
            .map_err(aggountant_ledger::LedgerError::from)?;
    } else {
        aggountant_domain::check_entered_comparison_result(&comparison)
            .map_err(aggountant_ledger::LedgerError::from)?;
        if let StatementComparison::Entered(figures) = &mut comparison {
            figures.message = Some(
                "There was no earlier-year activity in aggountant, so the entered comparison \
                 was checked to add up, balance and agree its result with equity, but could \
                 not be checked against opening balances."
                    .to_string(),
            );
        }
    }
    Ok(comparison)
}

/// A `first_fiscal_year` declaration is refused when the ledger holds earlier
/// fiscal-year activity that is more than the company's own opening balance at
/// the start. An earlier opening-only cut-over is allowed to pass (with a
/// warning) because it is a documented way to start books.
fn false_first_fiscal_year_message(
    ledger: &Ledger,
    fiscal_year: &aggountant_model::FiscalYear,
) -> Result<Option<String>, ProcessError> {
    let activity = ledger.prior_fiscal_year_activity(fiscal_year.year())?;
    if activity.vouchers == 0 || activity.opening_only {
        return Ok(None);
    }
    let earlier_year = activity
        .earliest_fiscal_year
        .map(|year| year.to_string())
        .unwrap_or_else(|| "an earlier fiscal year".to_string());
    let earlier_date = activity
        .earliest_posting_date
        .map(|date| date.to_string())
        .unwrap_or_else(|| "an earlier date".to_string());
    Ok(Some(format!(
        "`comparison` declares fiscal year {} the company's first fiscal year, but the ledger \
         holds {} voucher(s) in fiscal year {earlier_year}, earliest dated {earlier_date}, which \
         is more than the company's own opening balance at the start; give the previous year's \
         adopted statement rows in `comparison` (kind `entered`) instead, or close the earlier \
         fiscal year first",
        fiscal_year.year(),
        activity.vouchers
    )))
}

/// Validate the comparison input at start and in the dry run before a run is
/// created, so a missing or inconsistent comparison is refused by row rather
/// than surfacing only at a late gate. A still-open previous year with real
/// activity is already reported by `previous-year-not-sealed`; its statements
/// cannot be built yet, so comparison resolution waits for that blocker.
fn validate_comparison_early(
    home: &std::path::Path,
    ledger: &Ledger,
    fiscal_year: &aggountant_model::FiscalYear,
    input: &CloseYearInput,
    policy_set: &str,
) -> Result<(), ProcessError> {
    match ledger.fiscal_year_data(fiscal_year.year()) {
        Ok(data) => {
            resolve_comparison(
                home,
                ledger,
                fiscal_year,
                data.opening_balance.as_ref(),
                input,
                policy_set,
            )?;
            Ok(())
        }
        Err(aggountant_ledger::LedgerError::PeriodNotSealed(_)) => {
            if matches!(&input.comparison, Some(ComparisonInput::FirstFiscalYear)) {
                if let Some(message) = false_first_fiscal_year_message(ledger, fiscal_year)? {
                    return Err(ProcessError::Ledger(
                        aggountant_ledger::LedgerError::Statements(
                            aggountant_domain::DomainError::Statements(message),
                        ),
                    ));
                }
            }
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

/// Resolve the previous year's comparison for a close: from the ledger when
/// the previous year is sealed, from the entered adopted statements when it was
/// kept elsewhere, or explicitly none for the company's first fiscal year.
/// Missing input is never treated as a first fiscal year.
fn resolve_comparison(
    home: &std::path::Path,
    ledger: &Ledger,
    fiscal_year: &aggountant_model::FiscalYear,
    opening_balance: Option<&aggountant_model::OpeningBalance>,
    input: &CloseYearInput,
    policy_set: &str,
) -> Result<StatementComparison, ProcessError> {
    use aggountant_domain::DomainError;
    let statement_error = |message: String| -> ProcessError {
        ProcessError::Ledger(aggountant_ledger::LedgerError::Statements(
            DomainError::Statements(message),
        ))
    };
    let prior = match ledger.fiscal_calendar()?.previous(fiscal_year) {
        Ok(prior) => Some(prior),
        Err(aggountant_model::ModelError::FiscalYearUndefined(_)) => None,
        Err(error) => return Err(aggountant_ledger::LedgerError::from(error).into()),
    };
    let prior_sealed = match &prior {
        Some(prior) => ledger.fiscal_year_view(prior.year())?.state == FiscalYearState::Sealed,
        None => false,
    };
    if prior_sealed {
        let prior = prior.expect("prior_sealed implies a prior fiscal year");
        let prior_data = ledger.fiscal_year_data(prior.year())?;
        // The previous year's comparison uses the chart selected for that year,
        // never the closing year's selection or a global latest chart.
        let chart = &prior_data.chart;
        let chart_version = prior_data.chart_version.clone();
        let prior_kpa_policy = prior_data.kpa_policy;
        let provenance = StatementProvenance {
            chart_version: chart_version.clone(),
            policy_set: policy_set.to_string(),
            kpa_policy_version: statutory_policy_version().to_string(),
        };
        let mut prior_statements = match compute_statements(
            &prior_data.fiscal_year,
            prior_data.opening_balance.as_ref(),
            &prior_data.vouchers,
            chart,
            prior_kpa_policy,
            provenance,
        ) {
            Ok(statements) => {
                if let Some(comparison) = &input.comparison {
                    return Err(statement_error(format!(
                        "previous fiscal year {} is sealed in aggountant, so its comparison \
                         comes from the ledger; remove `comparison` (given {comparison:?})",
                        prior.year()
                    )));
                }
                statements
            }
            Err(aggountant_domain::DomainError::Statements(problem)) => {
                if let Some(ComparisonInput::Entered {
                    fiscal_year: entered_year,
                    start,
                    end,
                    rows,
                }) = &input.comparison
                {
                    return resolve_entered_comparison(
                        ledger,
                        fiscal_year,
                        Some(&prior),
                        opening_balance,
                        *entered_year,
                        *start,
                        *end,
                        rows,
                        policy_set,
                    );
                }
                return Err(statement_error(format!(
                    "previous fiscal year {} is sealed in aggountant, but its figures cannot \
                     be shown in the current statement layout: {problem}. Give its adopted \
                     statement rows in `comparison` with kind `entered` and fiscal_year {}; \
                     that comparison is checked against the opening balances.",
                    prior.year(),
                    prior.year()
                )));
            }
            Err(error) => return Err(aggountant_ledger::LedgerError::from(error).into()),
        };
        let prior_view = ledger.fiscal_year_view(prior.year())?;
        let sealed_hash = prior_view.statements_hash;
        let approved = sealed_hash.as_deref().and_then(|hash| {
            prior_approved_statements(
                home,
                prior.year(),
                prior_view.sealed_by_run_id.as_deref(),
                hash,
            )
        });
        let mut reclassified = false;
        if let Some(sealed_hash) = &sealed_hash {
            if prior_statements.statements_hash() != *sealed_hash {
                // The previous year may have been sealed under the earlier KPA layout.
                // Try its layout with the provenance the archive or its run state
                // records, when present, and with the current/provenance defaults. An
                // archived or run-state provenance stamped with the earlier layout also
                // settles it.
                let legacy_version = kpa_policy_version().to_string();
                let earlier_kpa = |chart: &str, kpa: &str| {
                    kpa != statutory_policy_version()
                        && (kpa == legacy_version || kpa == kpa_policy_version_for_chart(chart))
                };
                let mut provenances: Vec<(String, String, String)> = Vec::new();
                if let Some(p) = prior_archive_provenance(home, prior.year()) {
                    provenances.push(p);
                }
                if let Some(run_id) = prior_view.sealed_by_run_id.as_deref() {
                    if let Some(p) = prior_run_provenance(home, run_id) {
                        provenances.push(p);
                    }
                }
                for (chart, _, kpa) in &provenances {
                    if earlier_kpa(chart, kpa) {
                        reclassified = true;
                    }
                }
                let mut candidates: Vec<(String, String)> = provenances
                    .into_iter()
                    .map(|(chart, policy, _)| (chart, policy))
                    .collect();
                candidates.push((chart_version.clone(), policy_set.to_string()));
                candidates.push((chart_version.clone(), PolicySet::default().id));
                if !reclassified {
                    for (candidate_chart, candidate_policy) in candidates {
                        for version in [
                            kpa_policy_version_for_chart(&candidate_chart).to_string(),
                            legacy_version.clone(),
                        ] {
                            let legacy_provenance = StatementProvenance {
                                chart_version: candidate_chart.clone(),
                                policy_set: candidate_policy.clone(),
                                kpa_policy_version: version,
                            };
                            if let Ok(legacy) = compute_statements(
                                &prior_data.fiscal_year,
                                prior_data.opening_balance.as_ref(),
                                &prior_data.vouchers,
                                chart,
                                prior_kpa_policy,
                                legacy_provenance,
                            ) {
                                if legacy.statements_hash() == *sealed_hash {
                                    reclassified = true;
                                    break;
                                }
                            }
                        }
                        if reclassified {
                            break;
                        }
                    }
                }
            }
        }
        if let Some(approved) = &approved {
            retain_approved_zero_rows(&mut prior_statements, approved);
        }
        let mut figures = ComparisonFigures::from_statements(&prior_statements, None);
        if reclassified {
            figures.message = Some(format!(
                "The previous fiscal year {} was sealed with an earlier statement layout; \
                 this comparison is reclassified account by account in the current layout. \
                 The sealed statements of {} are unchanged.",
                prior.year(),
                prior.year()
            ));
            return Ok(StatementComparison::Reclassified(figures));
        }
        return Ok(StatementComparison::Sealed(figures));
    }
    match &input.comparison {
        None => Err(statement_error(missing_comparison_message(prior.as_ref()))),
        Some(ComparisonInput::FirstFiscalYear) => {
            if let Some(message) = false_first_fiscal_year_message(ledger, fiscal_year)? {
                return Err(statement_error(message));
            }
            // A mid-year change of system can legitimately declare the first
            // fiscal year while its opening balances carry earlier equity; the
            // warning names those accounts without blocking the close.
            Ok(StatementComparison::FirstFiscalYear {
                message: format!(
                    "Fiscal year {} is the company's first fiscal year; there is no previous \
                     year to compare.",
                    fiscal_year.year()
                ),
            })
        }
        Some(ComparisonInput::Entered {
            fiscal_year: entered_year,
            start,
            end,
            rows,
        }) => resolve_entered_comparison(
            ledger,
            fiscal_year,
            prior.as_ref(),
            opening_balance,
            *entered_year,
            *start,
            *end,
            rows,
            policy_set,
        ),
    }
}

/// The provenance stored in the previous year's archive, when that archive is
/// present. Used only to recognise an earlier statement layout; the figures
/// themselves always come from the ledger.
fn prior_archive_provenance(home: &std::path::Path, year: i32) -> Option<(String, String, String)> {
    let path = home
        .join("archive")
        .join(year.to_string())
        .join("tilinpaatos.json");
    let bytes = fs::read(path).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let statements = value.get("statements")?;
    provenance_tuple(statements)
}

fn prior_run_provenance(home: &std::path::Path, run_id: &str) -> Option<(String, String, String)> {
    let path = home
        .join("process/runs")
        .join(run_id)
        .join("close_year_state.json");
    let bytes = fs::read(path).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    provenance_tuple(value.get("statements")?)
}

/// The verified maturity supplement rows of a sealed previous year, converted to
/// the current close's entered-period rows. An archive that disagrees with the
/// sealed statements hash is refused rather than trusted.
fn prior_maturity_rows(
    home: &std::path::Path,
    ledger: &Ledger,
    prior_year: i32,
    policy_set: &str,
) -> Result<Vec<MaturitySupplementRow>, ProcessError> {
    let view = ledger.fiscal_year_view(prior_year)?;
    if view.state != FiscalYearState::Sealed {
        return Ok(Vec::new());
    }
    let Some(sealed_hash) = view.statements_hash else {
        return Ok(Vec::new());
    };
    let archive_path = home
        .join("archive")
        .join(prior_year.to_string())
        .join("tilinpaatos.json");
    let statements = if archive_path.exists() {
        let bytes = fs::read(&archive_path).map_err(|e| {
            ProcessError::JournalCorrupt(format!(
                "cannot read prior year archive {}: {e}",
                archive_path.display()
            ))
        })?;
        let bundle: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| {
            ProcessError::JournalCorrupt(format!(
                "cannot read prior year archive {}: {e}",
                archive_path.display()
            ))
        })?;
        let statements_value = bundle.get("statements").ok_or_else(|| {
            ProcessError::JournalCorrupt(format!(
                "prior year archive {} has no statements",
                archive_path.display()
            ))
        })?;
        let statements: Statements =
            serde_json::from_value(statements_value.clone()).map_err(|e| {
                ProcessError::JournalCorrupt(format!(
                    "prior year archive statements are unreadable: {e}"
                ))
            })?;
        Some(statements)
    } else if let Some(run_id) = view.sealed_by_run_id.as_deref() {
        let state_path = home
            .join("process/runs")
            .join(run_id)
            .join("close_year_state.json");
        if state_path.exists() {
            let bytes = fs::read(&state_path).map_err(|e| {
                ProcessError::JournalCorrupt(format!(
                    "cannot read sealing run state {}: {e}",
                    state_path.display()
                ))
            })?;
            let state: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| {
                ProcessError::JournalCorrupt(format!(
                    "sealing run state {} is unreadable: {e}",
                    state_path.display()
                ))
            })?;
            let statements_value = state.get("statements").ok_or_else(|| {
                ProcessError::JournalCorrupt(format!(
                    "sealing run state {} has no statements",
                    state_path.display()
                ))
            })?;
            let statements: Statements =
                serde_json::from_value(statements_value.clone()).map_err(|e| {
                    ProcessError::JournalCorrupt(format!(
                        "sealing run statements are unreadable: {e}"
                    ))
                })?;
            Some(statements)
        } else {
            None
        }
    } else {
        None
    };
    let statements = match statements {
        Some(statements) => {
            if statements.statements_hash() != sealed_hash {
                return Err(ProcessError::JournalCorrupt(format!(
                    "prior year archive or run state statements do not match sealed fiscal year {prior_year}"
                )));
            }
            statements
        }
        None => {
            let data = ledger.fiscal_year_data(prior_year)?;
            let mut matched = false;
            for kpa in [
                statutory_policy_version().to_string(),
                kpa_policy_version().to_string(),
                kpa_policy_version_for_chart(&data.chart_version).to_string(),
            ] {
                for policy in [policy_set.to_string(), PolicySet::default().id] {
                    let provenance = StatementProvenance {
                        chart_version: data.chart_version.clone(),
                        policy_set: policy,
                        kpa_policy_version: kpa.clone(),
                    };
                    if let Ok(statement) = compute_statements(
                        &data.fiscal_year,
                        data.opening_balance.as_ref(),
                        &data.vouchers,
                        &data.chart,
                        data.kpa_policy,
                        provenance,
                    ) {
                        if statement.statements_hash() == sealed_hash {
                            matched = true;
                            break;
                        }
                    }
                }
                if matched {
                    break;
                }
            }
            if !matched {
                return Err(ProcessError::JournalCorrupt(format!(
                    "sealed fiscal year {prior_year} has a maturity classification whose approved statements cannot be recovered: its archive and sealing run state are missing or unreadable"
                )));
            }
            return Ok(Vec::new());
        }
    };
    let Some(supplement) = statements.maturity.as_ref() else {
        return Ok(Vec::new());
    };
    verify_maturity_supplement(&statements, supplement)
        .map_err(|error| ProcessError::from(aggountant_ledger::LedgerError::from(error)))
}

/// The previous year's approved statements, when the archive or run state still
/// holds bytes that hash to the sealed statements hash. Only the row shape is
/// used later, to keep approved zero counterpart rows in the next comparison.
fn prior_approved_statements(
    home: &std::path::Path,
    year: i32,
    run_id: Option<&str>,
    sealed_hash: &str,
) -> Option<Statements> {
    let mut candidates = Vec::new();
    let archive = home
        .join("archive")
        .join(year.to_string())
        .join("tilinpaatos.json");
    if let Ok(bytes) = fs::read(archive) {
        if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
            if let Some(statements) = value.get("statements") {
                candidates.push(statements.clone());
            }
        }
    }
    if let Some(run_id) = run_id {
        let path = home
            .join("process/runs")
            .join(run_id)
            .join("close_year_state.json");
        if let Ok(bytes) = fs::read(path) {
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                if let Some(statements) = value.get("statements") {
                    candidates.push(statements.clone());
                }
            }
        }
    }
    for value in candidates {
        if let Ok(statements) = serde_json::from_value::<Statements>(value) {
            if statements.statements_hash() == sealed_hash {
                return Some(statements);
            }
        }
    }
    None
}

fn provenance_tuple(statements: &serde_json::Value) -> Option<(String, String, String)> {
    let provenance = statements.get("provenance")?;
    Some((
        provenance.get("chart_version")?.as_str()?.to_string(),
        provenance.get("policy_set")?.as_str()?.to_string(),
        provenance.get("kpa_policy_version")?.as_str()?.to_string(),
    ))
}

/// An already computed close retains its layout even when the binary has a
/// newer default. Every projection in the close must use that same context.
fn statement_provenance(
    ledger: &Ledger,
    state: &CloseYearState,
) -> Result<StatementProvenance, ProcessError> {
    let chart_version = ledger.chart_for_year(state.year)?.0;
    if let Some(statements) = &state.statements {
        if statements.provenance.chart_version != chart_version
            || statements.provenance.policy_set != state.policy_set
        {
            return Err(ProcessError::JournalCorrupt(
                "the close cannot be recomputed under a different chart or policy set".into(),
            ));
        }
        return Ok(statements.provenance.clone());
    }
    Ok(StatementProvenance {
        chart_version,
        policy_set: state.policy_set.clone(),
        kpa_policy_version: statutory_policy_version().to_string(),
    })
}

/// Refuse once `year` is sealed. Another Run may have sealed it while this one
/// waited at a gate; the ledger would still accept this Run's voucher into the next
/// year's open period but refuse to attribute it to the sealed year, leaving a
/// closing-year entry in the next year's result. Such a Run can only be rejected.
fn assert_year_open(ledger: &Ledger, year: i32) -> Result<(), ProcessError> {
    let fy = ledger.fiscal_year_view(year)?;
    if fy.state == FiscalYearState::Sealed {
        let by = fy
            .sealed_by_run_id
            .map(|run| format!(" by run {run}"))
            .unwrap_or_default();
        return Err(ProcessError::CloseYearBlocked(format!(
            "fiscal year {year} is already sealed{by}; this run can no longer put entries in \
             the books or seal the year — reject its open gate"
        )));
    }
    Ok(())
}

/// A close adjustment may post for the next open year under one chart edition
/// and be attributed to a closing year under another. Every account must exist
/// with the same kind in both charts before sealing; a B-only account cannot be
/// attributed to A.
fn check_adjustment_accounts_against_both_charts(
    ledger: &Ledger,
    draft: &aggountant_model::VoucherDraft,
    target_year: i32,
) -> Result<(), ProcessError> {
    let (posting_version, posting_accounts) = ledger.chart_on(draft.posting_date())?;
    let (target_version, target_accounts) = ledger.chart_for_year(target_year)?;
    let posting_kinds: BTreeMap<&str, AccountKind> = posting_accounts
        .iter()
        .map(|account| (account.id.as_str(), account.kind))
        .collect();
    let target_kinds: BTreeMap<&str, AccountKind> = target_accounts
        .iter()
        .map(|account| (account.id.as_str(), account.kind))
        .collect();
    for posting in draft.postings() {
        let account = posting.account.as_str();
        let posting_kind = posting_kinds.get(account).ok_or_else(|| {
            aggountant_ledger::LedgerError::AccountNotFound(format!(
                "adjustment account {account} is absent from posting date {}'s chart {posting_version}",
                draft.posting_date()
            ))
        })?;
        let target_kind = target_kinds.get(account).ok_or_else(|| {
            aggountant_ledger::LedgerError::AccountNotFound(format!(
                "adjustment account {account} is absent from target fiscal year {target_year}'s chart {target_version}; a chart-only account cannot be attributed to this year"
            ))
        })?;
        if posting_kind != target_kind {
            return Err(aggountant_ledger::LedgerError::AccountNotFound(format!(
                "adjustment account {account} is {posting_kind:?} in posting chart {posting_version} and {target_kind:?} in target chart {target_version}"
            ))
            .into());
        }
    }
    Ok(())
}

/// Seal one Run voucher into the next open period and attribute it to the closing
/// year. Both steps replay on a repeat (the seal by natural key, the attribution
/// by voucher and year), so a Run interrupted between them completes on retry.
/// Nothing is sealed once the year is sealed ([`assert_year_open`]).
fn seal_attributed(
    ledger: &Ledger,
    draft: &aggountant_model::VoucherDraft,
    natural_key: String,
    state: &CloseYearState,
    run_id: &str,
) -> Result<(), ProcessError> {
    assert_year_open(ledger, state.year)?;
    check_adjustment_accounts_against_both_charts(ledger, draft, state.year)?;
    let sealed = ledger.seal(
        draft,
        &aggountant_ledger::SealRequest {
            natural_key,
            actor: ACTOR.to_string(),
            policy_set: PolicySet {
                id: state.policy_set.clone(),
            },
        },
    )?;
    ledger.attribute_adjustment(sealed.number, state.year, run_id, ACTOR)?;
    Ok(())
}

/// Build a balanced D7 correction voucher (`voucher correct`): debit/credit the
/// named accounts, into the next open period.
fn build_correction_draft(
    c: &CorrectionInput,
    document_date: Date,
    posting_date: Date,
) -> Result<aggountant_model::VoucherDraft, ProcessError> {
    use aggountant_model::{Currency, Posting, Side};
    if c.debit_account == c.credit_account {
        return Err(ProcessError::InvalidAnswer(format!(
            "correction {} debits and credits the same account {}",
            c.correction_id, c.debit_account
        )));
    }
    // EUR-only in this slice (mirrors the accrual/depreciation constraint); a foreign
    // correction would not fold into the EUR statements.
    let eur = Currency::new("EUR").expect("EUR is a valid currency code");
    if c.amount.currency() != &eur {
        return Err(ProcessError::InvalidAnswer(format!(
            "correction {} is {}, but close-year corrections are EUR-only",
            c.correction_id,
            c.amount.currency()
        )));
    }
    let postings = vec![
        Posting {
            account: c.debit_account.clone(),
            amount: c.amount.clone(),
            side: Side::Debit,
            vat_code: None,
        },
        Posting {
            account: c.credit_account.clone(),
            amount: c.amount.clone(),
            side: Side::Credit,
            vat_code: None,
        },
    ];
    aggountant_model::VoucherDraft::new(
        document_date,
        posting_date,
        format!("Oikaisu (D7): {}", c.description),
        postings,
        None,
    )
    .map_err(|e| ProcessError::from(aggountant_ledger::LedgerError::from(e)))
}

/// The `ApproveAdjustments` snapshot hash — binds the review to the exact computed
/// poistot/jaksotukset that are shown (an Approval gate, informational binding).
fn adjustments_hash(
    depreciation: &[DepreciationLine],
    accruals: &[AccrualInput],
    asset_register: Option<&AssetRegister>,
    income_tax: Option<&StatementIncomeTax>,
) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(serde_json::to_vec(depreciation).unwrap_or_default());
    h.update(serde_json::to_vec(accruals).unwrap_or_default());
    // Only when present, so a gate opened before the register existed keeps its hash.
    if let Some(register) = asset_register {
        h.update(serde_json::to_vec(register).unwrap_or_default());
    }
    if let Some(income_tax) = income_tax {
        h.update(serde_json::to_vec(income_tax).unwrap_or_default());
    }
    hex::encode(h.finalize())
}

/// Reject empty or duplicate ids in an input list (they become natural/effect keys).
fn assert_unique_ids<'a>(
    what: &str,
    ids: impl Iterator<Item = &'a str>,
) -> Result<(), ProcessError> {
    let mut seen = std::collections::BTreeSet::new();
    for id in ids {
        if id.trim().is_empty() {
            return Err(ProcessError::InvalidAnswer(format!(
                "{what} must not be empty"
            )));
        }
        if !seen.insert(id) {
            return Err(ProcessError::InvalidAnswer(format!(
                "duplicate {what} {id:?} — ids must be unique within a close-year run"
            )));
        }
    }
    Ok(())
}

fn parse_date(s: &str) -> Result<Date, ProcessError> {
    Date::parse(s).map_err(|e| ProcessError::JournalCorrupt(format!("bad date {s:?}: {e}")))
}

pub(crate) fn map_domain(e: aggountant_domain::DomainError) -> ProcessError {
    match e {
        aggountant_domain::DomainError::Model(m) => {
            ProcessError::Ledger(aggountant_ledger::LedgerError::Model(m))
        }
        other => ProcessError::Store(format!("{}: {other}", other.error_code())),
    }
}
