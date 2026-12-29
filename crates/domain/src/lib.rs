//! # aggountant-domain (F4 minimal + F6 policy stub)
//!
//! Deterministic, I/O-free domain functions (`candidate.md §2`). The S1 light
//! path needs only enough Domain to assemble one voucher draft from structured
//! input — **no** ALV/payroll/depreciation calculation, no eligibility, no VAT
//! rate resolution (those are later slices). The Domain "never guesses"
//! (`candidate.md §2`): the agent proposes accounts and VAT codes; here we only
//! build and locally validate.
//!
//! Policy is stubbed to a `PolicySet` identifier (F6): S1 records which policy
//! set and chart version a voucher was sealed under, into provenance, without
//! resolving any rates.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use thiserror::Error;

use aggountant_model::{ModelError, Posting, VoucherDraft};

pub mod bank_days;
pub mod chart_edition;
pub mod closeyear;
pub mod consult;
pub mod eligibility;
pub mod expense_claim;
pub mod hourly_pay;
pub mod income_tax;
pub mod payroll;
pub mod payslip;
pub mod statements;
pub mod travel;
pub mod vat;
pub mod workplace;
pub mod year_document;

pub use chart_edition::{verify_additive_edition, verify_equivalent_edition_roles};
pub use closeyear::{
    accrual_voucher, compute_depreciation, depreciation_policy_version, depreciation_rate_table,
    depreciation_voucher, legacy_depreciation_line, legacy_depreciation_lines, plan_asset_year,
    AccrualInput, AssetInput, AssetRegister, AssetSource, AssetYear, DepreciationEdition,
    DepreciationLine, DepreciationMethod, DepreciationRateTable,
};
pub use consult::{
    disclosure_source_hash, Advice, ConsultQuestion, DisclosureFact, DisclosureSafe,
    KnowledgeCandidate,
};
pub use eligibility::{
    assess_purchase, ExpenseNature, PurchaseAssessment, PurchaseAssessmentInput,
};
pub use income_tax::{
    chart_account_rules, compute_income_tax, income_tax_rules_version, not_computed_message,
    validate_input_shape as validate_income_tax_input_shape, ChartIncomeTaxRules,
    GeneralAccountRule, GeneralAccountTreatment, HalfDeductibleAccountRule, HandBookedTax,
    IncomeTaxAccountRule, IncomeTaxComputation, IncomeTaxDifferenceInput, IncomeTaxDifferenceKind,
    IncomeTaxEffect, IncomeTaxEntry, IncomeTaxEntryKind, IncomeTaxInput, IncomeTaxLine,
    IncomeTaxLineKind, IncomeTaxLossInput, IncomeTaxMode, OwnershipChange, RoundingAssumption,
    RuleStatus, StatementIncomeTax,
};
pub use payroll::{
    build_payroll_voucher, compute_payslip, erillisilmoitus, palkkatieto_deadline,
    palkkatietoilmoitus, payroll_accounts, resolve_rates, resolve_tulolaji, validate_hetu,
    EmployeeIntent, PayrollIntent, Payslip, ResolvedRates, TaxCard, TulorekisteriReport,
};
pub use statements::{
    build_maturity_supplement, check_entered_comparison_against_opening,
    check_entered_comparison_result, compute_statements, compute_statements_with_comparison,
    entered_statement_comparison, kpa_policy, kpa_policy_for_chart, kpa_policy_version,
    kpa_policy_version_for_chart, retain_approved_zero_rows, statement_amount_str,
    statutory_policy_version, tase_erittelyt, verify_maturity_supplement, ComparisonFigures,
    KpaPolicy, KpaRow, Liitetiedot, MaturityPeriod, MaturitySchedule, MaturityScheduleEntry,
    MaturitySupplement, MaturitySupplementRow, MicroStatementRows, PmaCurrentBalance,
    PmaMaturityNotice, PmaRowPresentation, RowNature, StatementComparison, StatementKind,
    StatementPeriod, StatementProvenance, StatementRow, StatementSourceRef, Statements,
    TaseErittelyLine, TaseErittelyt, MATURITY_SCHEDULE_VERSION,
};
pub use year_document::{
    build_year_document, display_amount, format_eur, format_eur_unit, join_fi, render_draft,
    DocumentBlocker, DocumentComparison, DocumentComparisonKind, DocumentMaturityAccount,
    DocumentMaturityNotice, DocumentParagraph, DocumentPoint, DocumentPointStatus, DocumentRow,
    DocumentSummary, DocumentTaxStatus, DocumentWarning, MaturityPart, YearDocument,
};

pub use vat::{
    check_eu_sale_buyer_vat_id, check_no_eu_acquisition_code, check_vat_rate_class_mistag,
    check_vat_rate_class_mistag_with_role_table, check_voucher_vat_structure,
    check_zero_rated_sale_not_mixed, classify_vat_account_postings, compute_derived_vat_filing,
    compute_margin_vat, compute_vat_filing, derive_filing_figures,
    derive_filing_figures_with_role_table, derive_vat_figures, draft_deductible_vat,
    draft_deductible_vat_with_role_table, reconcile_vat_accounts, reconcile_verotili, reduces_vat,
    sum_vat_account_figures, sum_vat_account_figures_with_role_table, validate_eu_buyer_vat_id,
    vat_code_is_tax_bearing, vat_codes_on, vat_expand, vat_expand_lines_with_role_table,
    vat_expand_with_role_table, verify_vat_expansion, verify_vat_expansion_for_seal,
    verify_vat_expansion_for_seal_with_role_table, verify_vat_expansion_with_role_table,
    ChartSettlementAccounts, ChartVatAccount, ChartVatRoles, DerivedVatFigures, MarginCategory,
    MarginVat, MistagGuard, Reconciliation, ReverseChargeScope, SettlementAccountRoleTable,
    SettlementRolesMissing, TaxAccountSnapshot, VatAccountMovement, VatAccountPosting,
    VatAccountPostingClass, VatAccountReconciliation, VatAccountRole, VatAccountRoleTable,
    VatCodeOption, VatDirectionReconciliation, VatExpandInput, VatExpandLine, VatExpandLinesInput,
    VatFiling, VatFilingInput, VatRateEdition, VatRateTable, VatRecompute, VatReconciliationStatus,
    VatReturnField, VatReturnFieldRow, VatReturnFields, VatReturnFieldsError, VatRoleTag,
    VatTreatment, SOURCE_VAT_TOLERANCE,
};

#[derive(Debug, Error)]
pub enum DomainError {
    #[error("{0}")]
    Model(#[from] ModelError),
    /// A VAT filing mixed currencies or received a non-EUR / negative total (the
    /// S3 slice computes single-currency EUR filings only).
    #[error("VAT_CURRENCY: {0}")]
    VatCurrency(String),
    /// A sealed voucher's VAT code could not be classified/rate-resolved when
    /// deriving a period's filing aggregates (unknown direction prefix, unknown
    /// rate class, or no dated rate edition covers the document date).
    #[error("VAT_CODE: {0}")]
    VatCode(String),
    /// A draft voucher's VAT-tagged postings cancel to zero within one direction
    /// (gross base > 0 but net == 0) — the same-direction reverse-charge
    /// cancellation hole: both VAT lines tagged one direction, so self-assessed
    /// output VAT would later aggregate to a silent zero. Refused at record time
    /// (`build_draft`) before sealing. A per-voucher structural coherence
    /// violation, distinct from an unclassifiable code (`VAT_CODE`).
    #[error("VAT_STRUCTURE: {0}")]
    VatStructure(String),
    /// A draft voucher carries an EU-sale VAT code (`sales-eu-goods` /
    /// `sales-eu-services`, which zero-rate output VAT under AVL 72 b §) without a
    /// valid buyer VAT-ID registered in another EU member state. Refused at record
    /// time (`build_draft`) so a domestic sale cannot silently hide as a zero-rated
    /// intra-Community supply and under-declare its output VAT.
    #[error("VAT_BUYER_ID: {0}")]
    VatBuyerId(String),
    /// A VAT expansion names a rate class that does not belong to its treatment,
    /// for example `domestic-input` with the zero-rated EU-sale class `eu-goods`.
    /// Refused before the seal, because the pair would resolve to 0 % and seal a
    /// purchase with no VAT legs. The one admitted 0 % purchase is the exempt
    /// intra-Community goods acquisition (`reverse-charge`, `zero-rated`,
    /// `eu-goods`). The message names the treatment that fits.
    #[error("VAT_TREATMENT_CLASS_MISMATCH: {0}")]
    VatTreatmentClassMismatch(String),
    /// The VAT an invoice states differs from the figure derived from its amount
    /// and rate by more than permitted rounding (`SOURCE_VAT_TOLERANCE`). The
    /// message shows both figures and the difference.
    #[error("VAT_SOURCE_OUTSIDE_ROUNDING: {0}")]
    VatSourceOutsideRounding(String),
    /// The dated statutory rate table could not resolve an edition for a
    /// `payment_date`, or an edition holds a malformed percentage (must-spec #1).
    #[error("PAYROLL_RATES: {0}")]
    PayrollRates(String),
    #[error("{message}")]
    HourlyPay { code: &'static str, message: String },
    /// A tulolaji (income-type) code is not in the catalog data (must-spec #5).
    #[error("TULOLAJI: {0}")]
    Tulolaji(String),
    /// A HETU failed the format/checksum preflight (must-spec #2).
    #[error("INVALID_HETU: {0}")]
    Hetu(String),
    /// A payroll computation received invalid input (non-positive/non-EUR gross,
    /// out-of-range withholding, deductions exceeding gross).
    #[error("PAYROLL: {0}")]
    Payroll(String),
    /// A close-year depreciation/accrual computation failed (unknown asset class,
    /// unresolvable dated rate, non-EUR/negative base, or an un-bookable line).
    #[error("DEPRECIATION: {0}")]
    Depreciation(String),
    /// A close-year asset has no `asset_class`, so nothing computes its
    /// depreciation, and no `book_value_end` says what the year did to it.
    #[error("ASSET_BOOK_VALUE_END_REQUIRED: {0}")]
    AssetBookValueEndRequired(String),
    /// A close-year asset's `book_value_end` is not whole cents in EUR between
    /// zero and its `book_value_start`.
    #[error("ASSET_BOOK_VALUE_END_INVALID: {0}")]
    AssetBookValueEndInvalid(String),
    /// A close-year asset's depreciation is booked by the run, but the input
    /// omits the expense or accumulated-depreciation account it is booked to.
    #[error("ASSET_DEPRECIATION_ACCOUNTS_REQUIRED: {0}")]
    AssetDepreciationAccountsRequired(String),
    /// A close-year statement projection failed (an account with postings maps to no
    /// KPA row / is not in the chart, a foreign currency, or an invalid policy).
    #[error("STATEMENTS: {0}")]
    Statements(String),
    /// A year-end document draft cannot be rendered from a statement layout that
    /// lacks the PMA presentation, or from an older layout, without improvising.
    #[error("DOCUMENT_UNSUPPORTED: {0}")]
    DocumentUnsupported(String),
    /// A tax year has no confirmed corporate income tax rate in the bundled data.
    #[error("INCOME_TAX_RATE_UNCONFIRMED: {0}")]
    IncomeTaxRateUnconfirmed(String),
    /// A tax rule the computation needs has no confirmed edition for that year.
    #[error("INCOME_TAX_RULE_UNCONFIRMED: {0}")]
    IncomeTaxRuleUnconfirmed(String),
    /// The income tax computation needs an answer the books cannot give (a general
    /// account's non-deductible or tax-free share, or whether ownership changed).
    #[error("INCOME_TAX_INPUT_REQUIRED: {0}")]
    IncomeTaxInputRequired(String),
    /// The income tax input is malformed or contradicts the chart/rules.
    #[error("INCOME_TAX_INVALID: {0}")]
    IncomeTaxInvalid(String),
    /// The selected chart edition cannot carry the computed tax entry, or has no
    /// income-tax account rules.
    #[error("INCOME_TAX_UNAVAILABLE: {0}")]
    IncomeTaxUnavailable(String),
    /// A travel allowance computation received malformed or contradictory
    /// trip input (end before start, a drive outside the trip, a surcharge on
    /// a boat). A situation the rules do not settle is not this error but a
    /// refusal in the computed result.
    #[error("TRAVEL_INPUT_INVALID: {0}")]
    TravelInput(String),
}

impl DomainError {
    pub fn error_code(&self) -> &'static str {
        match self {
            DomainError::Model(e) => e.error_code(),
            DomainError::VatCurrency(_) => "VAT_CURRENCY",
            DomainError::VatCode(_) => "VAT_CODE",
            DomainError::VatStructure(_) => "VAT_STRUCTURE",
            DomainError::VatBuyerId(_) => "VAT_BUYER_ID",
            DomainError::VatTreatmentClassMismatch(_) => "VAT_TREATMENT_CLASS_MISMATCH",
            DomainError::VatSourceOutsideRounding(_) => "VAT_SOURCE_OUTSIDE_ROUNDING",
            DomainError::PayrollRates(_) => "PAYROLL_RATES",
            DomainError::HourlyPay { code, .. } => code,
            DomainError::Tulolaji(_) => "TULOLAJI",
            DomainError::Hetu(_) => "INVALID_HETU",
            DomainError::Payroll(_) => "PAYROLL",
            DomainError::Depreciation(_) => "DEPRECIATION",
            DomainError::AssetBookValueEndRequired(_) => "ASSET_BOOK_VALUE_END_REQUIRED",
            DomainError::AssetBookValueEndInvalid(_) => "ASSET_BOOK_VALUE_END_INVALID",
            DomainError::AssetDepreciationAccountsRequired(_) => {
                "ASSET_DEPRECIATION_ACCOUNTS_REQUIRED"
            }
            DomainError::Statements(_) => "STATEMENTS",
            DomainError::DocumentUnsupported(_) => "DOCUMENT_UNSUPPORTED",
            DomainError::IncomeTaxRateUnconfirmed(_) => "INCOME_TAX_RATE_UNCONFIRMED",
            DomainError::IncomeTaxRuleUnconfirmed(_) => "INCOME_TAX_RULE_UNCONFIRMED",
            DomainError::IncomeTaxInputRequired(_) => "INCOME_TAX_INPUT_REQUIRED",
            DomainError::IncomeTaxInvalid(_) => "INCOME_TAX_INVALID",
            DomainError::IncomeTaxUnavailable(_) => "INCOME_TAX_UNAVAILABLE",
            DomainError::TravelInput(_) => "TRAVEL_INPUT_INVALID",
        }
    }
}

/// Structured `voucher draft` input (CLI stdin JSON). Field-for-field the draft
/// shape; the postings deserialize through the Model layer's validating
/// newtypes, so malformed money/accounts/dates are rejected here already.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftInput {
    pub document_date: aggountant_model::Date,
    pub posting_date: aggountant_model::Date,
    pub description: String,
    pub postings: Vec<Posting>,
    #[serde(default)]
    pub attachment_ref: Option<aggountant_model::Hash>,
    /// The buyer's EU VAT-ID, required when any posting carries an EU-sale code
    /// (`sales-eu-goods` / `sales-eu-services`) — the AVL 72 b § condition for a
    /// zero-rated intra-Community supply. Optional in the wire shape (`None` for
    /// ordinary domestic/purchase vouchers); `build_draft` enforces its presence
    /// and format when an EU-sale code is present.
    #[serde(default)]
    pub buyer_vat_id: Option<String>,
    /// The already filed VAT period whose return this voucher corrects. The
    /// voucher is posted in a later, open period, but its VAT is counted in the
    /// named period's replacement return and left out of the return of the period
    /// it is posted in. Absent for every other voucher, including a small error
    /// corrected in the current period's return.
    #[serde(default)]
    pub corrects_vat_period: Option<aggountant_model::PeriodId>,
    /// True when the voucher records opening balances brought from another
    /// system rather than an event of the fiscal year.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub opening_balance: bool,
}

/// Assemble a validated `VoucherDraft` from structured input. Local invariants
/// (`Σ = 0`, `>= 2` postings, single currency) are enforced by `VoucherDraft::new`.
///
/// Also runs the F4 reverse-charge structural guard ([`check_voucher_vat_structure`])
/// **before** the draft can be sealed: a same-direction reverse-charge malformation
/// (both VAT lines tagged `sales-`/both `purchase-`, so the direction cancels to a
/// silent zero) is refused here at record time — never allowed to become immutable
/// ledger data, where it could neither be detected without bricking the aggregator
/// nor be edited out.
///
/// It also runs the AVL 72 b § EU-sale buyer-VAT-ID gate
/// ([`check_eu_sale_buyer_vat_id`]): a voucher tagged `sales-eu-goods` /
/// `sales-eu-services` (which zero-rate output VAT) is refused unless a buyer
/// VAT-ID from another EU member state is supplied, so a domestic sale cannot
/// silently masquerade as a zero-rated intra-Community supply, and refuses a
/// zero-rated or EU sale mixed with a purchase line
/// ([`check_zero_rated_sale_not_mixed`]), whose value the return would omit.
pub fn build_draft(input: DraftInput) -> Result<VoucherDraft, DomainError> {
    check_voucher_vat_structure(&input.postings)?;
    check_no_eu_acquisition_code(&input.postings)?;
    check_zero_rated_sale_not_mixed(&input.postings)?;
    let buyer_vat_id = check_eu_sale_buyer_vat_id(&input.postings, input.buyer_vat_id.as_deref())?;
    let draft = VoucherDraft::new(
        input.document_date,
        input.posting_date,
        input.description,
        input.postings,
        input.attachment_ref,
    )?;
    let draft = match buyer_vat_id {
        Some(buyer_vat_id) => draft.with_buyer_vat_id(buyer_vat_id)?,
        None => draft,
    };
    let draft = match input.corrects_vat_period {
        Some(period) => draft.with_corrects_vat_period(period)?,
        None => draft,
    };
    Ok(draft.with_opening_balance(input.opening_balance))
}

/// S1 policy stub (F6). A real `PolicySet` (candidate.md §7) is a map of
/// `PolicyKind -> PolicyRef` with content hashes and test vectors; S1 only needs
/// a stable identifier to stamp into provenance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicySet {
    pub id: String,
}

impl Default for PolicySet {
    fn default() -> Self {
        PolicySet {
            id: "fi.core.2026-01@stub".to_string(),
        }
    }
}

pub mod wage_report;
pub use wage_report::{
    report_deadline, travel_report_deadline, AllowanceCodes, TravelLine, WageCorrection,
    WageCorrectionAction, WageReport,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_draft_accepts_balanced_input() {
        let json = r#"{
            "document_date":"2026-03-14","posting_date":"2026-03-14",
            "description":"Hosting",
            "postings":[
                {"account":"7690","amount":{"amount":"124.00","currency":"EUR"},"side":"debit"},
                {"account":"1910","amount":{"amount":"124.00","currency":"EUR"},"side":"credit"}
            ]}"#;
        let input: DraftInput = serde_json::from_str(json).unwrap();
        let draft = build_draft(input).unwrap();
        assert_eq!(draft.postings().len(), 2);
        assert_eq!(draft.currency().as_str(), "EUR");
    }

    #[test]
    fn build_draft_propagates_model_error_code() {
        let json = r#"{
            "document_date":"2026-03-14","posting_date":"2026-03-14",
            "description":"bad",
            "postings":[
                {"account":"7690","amount":{"amount":"124.00","currency":"EUR"},"side":"debit"},
                {"account":"1910","amount":{"amount":"100.00","currency":"EUR"},"side":"credit"}
            ]}"#;
        let input: DraftInput = serde_json::from_str(json).unwrap();
        let err = build_draft(input).unwrap_err();
        assert_eq!(err.error_code(), "UNBALANCED_VOUCHER");
    }

    #[test]
    fn build_draft_refuses_same_direction_reverse_charge_before_sealing() {
        // F4 — a same-direction reverse-charge malformation (both VAT lines tagged
        // `purchase-`, so the purchase direction cancels to a silent zero) must be
        // refused at record time, before the draft can be sealed into the immutable
        // ledger where it could neither be detected without bricking the aggregator
        // nor edited out. The balanced 10000 debit/credit voucher is otherwise valid,
        // so only the structural guard rejects it.
        let json = r#"{
            "document_date":"2026-02-15","posting_date":"2026-02-15",
            "description":"EU reverse-charge acquisition (mistagged)",
            "postings":[
                {"account":"1763","amount":{"amount":"10000.00","currency":"EUR"},"side":"debit","vat_code":"purchase-domestic-standard"},
                {"account":"2939","amount":{"amount":"10000.00","currency":"EUR"},"side":"credit","vat_code":"purchase-domestic-standard"}
            ]}"#;
        let input: DraftInput = serde_json::from_str(json).unwrap();
        let err = build_draft(input).unwrap_err();
        assert_eq!(err.error_code(), "VAT_STRUCTURE");
    }

    #[test]
    fn build_draft_accepts_a_correct_reverse_charge() {
        // The well-formed reverse charge (output `sales-` on Credit, deductible
        // `purchase-` on Debit) passes the guard and builds normally.
        let json = r#"{
            "document_date":"2026-02-15","posting_date":"2026-02-15",
            "description":"EU reverse-charge acquisition",
            "postings":[
                {"account":"1763","amount":{"amount":"10000.00","currency":"EUR"},"side":"debit","vat_code":"purchase-domestic-standard"},
                {"account":"2939","amount":{"amount":"10000.00","currency":"EUR"},"side":"credit","vat_code":"sales-domestic-standard"}
            ]}"#;
        let input: DraftInput = serde_json::from_str(json).unwrap();
        let draft = build_draft(input).unwrap();
        assert_eq!(draft.postings().len(), 2);
    }

    #[test]
    fn build_draft_refuses_a_purchase_eu_zero_rated_acquisition() {
        // A `purchase-eu-goods` line would resolve to 0 %, but an intra-Community
        // acquisition must be reverse-charged — refused at record time.
        let json = r#"{
            "document_date":"2026-05-31","posting_date":"2026-05-31",
            "description":"EU acquisition mis-booked as zero-rated purchase",
            "postings":[
                {"account":"1763","amount":{"amount":"10000.00","currency":"EUR"},"side":"debit","vat_code":"purchase-eu-goods"},
                {"account":"2939","amount":{"amount":"10000.00","currency":"EUR"},"side":"credit"}
            ]}"#;
        let input: DraftInput = serde_json::from_str(json).unwrap();
        let err = build_draft(input).unwrap_err();
        assert_eq!(err.error_code(), "VAT_CODE");
    }

    #[test]
    fn build_draft_accepts_a_partial_deductibility_purchase() {
        // AVL 117 § — a car with 50 % private use: the VAT-coded line carries the full
        // base and the `-deduct50` marker; the deductible VAT (half) is derived later.
        // The voucher is a balanced, well-formed purchase, so it builds normally.
        let json = r#"{
            "document_date":"2026-02-15","posting_date":"2026-02-15",
            "description":"Company car (50 % private use)",
            "postings":[
                {"account":"7330","amount":{"amount":"10000.00","currency":"EUR"},"side":"debit","vat_code":"purchase-domestic-standard-deduct50"},
                {"account":"1910","amount":{"amount":"10000.00","currency":"EUR"},"side":"credit"}
            ]}"#;
        let input: DraftInput = serde_json::from_str(json).unwrap();
        let draft = build_draft(input).unwrap();
        assert_eq!(draft.postings().len(), 2);
    }

    #[test]
    fn build_draft_refuses_a_partial_deductibility_marker_on_a_sale() {
        // Output VAT on a sale is never fractional — a `sales-*-deduct*` code is
        // refused at record time so it can never be sealed.
        let json = r#"{
            "document_date":"2026-02-15","posting_date":"2026-02-15",
            "description":"sale with a nonsensical deduct marker",
            "postings":[
                {"account":"1910","amount":{"amount":"1000.00","currency":"EUR"},"side":"debit"},
                {"account":"3000","amount":{"amount":"1000.00","currency":"EUR"},"side":"credit","vat_code":"sales-domestic-standard-deduct50"}
            ]}"#;
        let input: DraftInput = serde_json::from_str(json).unwrap();
        let err = build_draft(input).unwrap_err();
        assert_eq!(err.error_code(), "VAT_CODE");
    }

    #[test]
    fn build_draft_refuses_eu_sale_without_a_buyer_vat_id() {
        // AVL 72 b § — a `sales-eu-goods` line zero-rates output VAT, so without a
        // buyer VAT-ID this is exactly a domestic sale masquerading as a zero-rated
        // intra-Community supply. The balanced voucher is otherwise valid, so only
        // the buyer-VAT-ID gate rejects it. No `buyer_vat_id` in the JSON.
        let json = r#"{
            "document_date":"2026-05-31","posting_date":"2026-05-31",
            "description":"EU goods sale (buyer VAT-ID missing)",
            "postings":[
                {"account":"1910","amount":{"amount":"10000.00","currency":"EUR"},"side":"debit"},
                {"account":"3000","amount":{"amount":"10000.00","currency":"EUR"},"side":"credit","vat_code":"sales-eu-goods"}
            ]}"#;
        let input: DraftInput = serde_json::from_str(json).unwrap();
        let err = build_draft(input).unwrap_err();
        assert_eq!(err.error_code(), "VAT_BUYER_ID");
    }

    #[test]
    fn build_draft_accepts_a_margin_scheme_sale() {
        // AVL 79 a–k § — a second-hand margin sale: the sales line carries the VAT-
        // inclusive margin (1255) tagged sales-margin-used-goods. The voucher is a
        // balanced, well-formed sale, so it builds; the extracted VAT is derived later.
        let json = r#"{
            "document_date":"2026-02-15","posting_date":"2026-02-15",
            "description":"Used-goods resale (margin scheme)",
            "postings":[
                {"account":"1910","amount":{"amount":"1255.00","currency":"EUR"},"side":"debit"},
                {"account":"3000","amount":{"amount":"1255.00","currency":"EUR"},"side":"credit","vat_code":"sales-margin-used-goods"}
            ]}"#;
        let input: DraftInput = serde_json::from_str(json).unwrap();
        let draft = build_draft(input).unwrap();
        assert_eq!(draft.postings().len(), 2);
    }

    #[test]
    fn build_draft_refuses_a_purchase_margin_code() {
        // The margin scheme is a reseller's output VAT; a purchase-margin-* code is
        // refused at record time before it can be sealed.
        let json = r#"{
            "document_date":"2026-02-15","posting_date":"2026-02-15",
            "description":"nonsensical purchase margin code",
            "postings":[
                {"account":"4000","amount":{"amount":"1255.00","currency":"EUR"},"side":"debit","vat_code":"purchase-margin-used-goods"},
                {"account":"1910","amount":{"amount":"1255.00","currency":"EUR"},"side":"credit"}
            ]}"#;
        let input: DraftInput = serde_json::from_str(json).unwrap();
        let err = build_draft(input).unwrap_err();
        assert_eq!(err.error_code(), "VAT_CODE");
    }

    #[test]
    fn build_draft_accepts_an_eu_sale_with_a_valid_buyer_vat_id() {
        // The same voucher with a valid other-member-state buyer VAT-ID builds.
        let json = r#"{
            "document_date":"2026-05-31","posting_date":"2026-05-31",
            "description":"EU goods sale to a Swedish buyer",
            "buyer_vat_id":"SE556677889901",
            "postings":[
                {"account":"1910","amount":{"amount":"10000.00","currency":"EUR"},"side":"debit"},
                {"account":"3000","amount":{"amount":"10000.00","currency":"EUR"},"side":"credit","vat_code":"sales-eu-goods"}
            ]}"#;
        let input: DraftInput = serde_json::from_str(json).unwrap();
        let draft = build_draft(input).unwrap();
        assert_eq!(draft.postings().len(), 2);
        assert_eq!(draft.buyer_vat_id(), Some("SE556677889901"));
    }

    #[test]
    fn build_draft_normalizes_the_persisted_buyer_vat_id() {
        let json = r#"{
            "document_date":"2026-05-31","posting_date":"2026-05-31",
            "description":"EU services sale to a Swedish buyer",
            "buyer_vat_id":"se 556677889901",
            "postings":[
                {"account":"1910","amount":{"amount":"10000.00","currency":"EUR"},"side":"debit"},
                {"account":"3000","amount":{"amount":"10000.00","currency":"EUR"},"side":"credit","vat_code":"sales-eu-services"}
            ]}"#;
        let draft = build_draft(serde_json::from_str(json).unwrap()).unwrap();
        assert_eq!(draft.buyer_vat_id(), Some("SE556677889901"));
    }

    #[test]
    fn build_draft_refuses_an_eu_sale_mixed_with_a_purchase_line() {
        // The return would leave the sale out of field 311 (a mixed voucher may be a
        // legacy self-assessed acquisition), so it is refused before it is sealed.
        let json = r#"{
            "document_date":"2026-05-31","posting_date":"2026-05-31",
            "description":"EU goods sale with a freight purchase",
            "buyer_vat_id":"SE556677889901",
            "postings":[
                {"account":"1910","amount":{"amount":"9960.00","currency":"EUR"},"side":"debit"},
                {"account":"4000","amount":{"amount":"40.00","currency":"EUR"},"side":"debit","vat_code":"purchase-domestic-standard"},
                {"account":"3000","amount":{"amount":"10000.00","currency":"EUR"},"side":"credit","vat_code":"sales-eu-goods"}
            ]}"#;
        let err = build_draft(serde_json::from_str(json).unwrap()).unwrap_err();
        assert_eq!(err.error_code(), "VAT_STRUCTURE");
    }
}
