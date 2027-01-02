//! Corporate income tax for the year close: taxable income from the year's
//! account balances and the closing tax entry.
//!
//! Rules and rates are data by tax year (`data/income-tax-rules.json`), and the
//! accounts each chart edition treats as non-deductible, half-deductible,
//! tax-free or general are data by exact chart version
//! (`data/income-tax-account-rules.json`). The Domain keeps the taxable income
//! to the cent and applies the one named rounding rule; it never invents a rule
//! or an account classification.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use aggountant_model::{Account, AccountId, AccountKind, Currency, Date, Money};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};

use crate::DomainError;

const RULES_JSON: &str = include_str!("../data/income-tax-rules.json");
const ACCOUNT_RULES_JSON: &str = include_str!("../data/income-tax-account-rules.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncomeTaxMode {
    #[default]
    Computed,
    #[serde(alias = "correction", alias = "manual")]
    NotComputed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnershipChange {
    /// No change of ownership of more than half occurred.
    None,
    /// Ownership changed and the losses are forfeited (TVL 122 §).
    Forfeited,
    /// Ownership changed and the Tax Administration granted permission to deduct them.
    PermissionGranted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncomeTaxDifferenceInput {
    pub kind: IncomeTaxDifferenceKind,
    pub amount: Money,
    /// The general account the difference belongs to, when the input answers a
    /// question about that account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountId>,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncomeTaxDifferenceKind {
    NonDeductible,
    TaxFreeIncome,
    DepreciationDifference,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncomeTaxLossInput {
    pub year: i32,
    pub amount: Money,
    /// Whether ownership changed by more than half for this loss year or a later
    /// year before this tax year (TVL 122 §). Asked because the program does not
    /// decide whether the loss is forfeited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ownership_change: Option<OwnershipChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncomeTaxInput {
    #[serde(default)]
    pub mode: IncomeTaxMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub differences: Vec<IncomeTaxDifferenceInput>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub losses: Vec<IncomeTaxLossInput>,
}

impl Default for IncomeTaxInput {
    fn default() -> Self {
        Self {
            mode: IncomeTaxMode::Computed,
            differences: Vec::new(),
            losses: Vec::new(),
        }
    }
}

impl IncomeTaxInput {
    pub fn not_computed() -> Self {
        Self {
            mode: IncomeTaxMode::NotComputed,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleStatus {
    Confirmed,
    Unconfirmed,
    Assumption,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct DatedPercentRule {
    tax_year_from: i32,
    tax_year_to: Option<i32>,
    percent: String,
    status: RuleStatus,
    source: String,
    reference: String,
    #[serde(default)]
    issued_on: Option<Date>,
    verified_on: Date,
}

impl DatedPercentRule {
    fn covers(&self, year: i32) -> bool {
        year >= self.tax_year_from && self.tax_year_to.is_none_or(|to| year <= to)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct DatedEntertainmentRule {
    tax_year_from: i32,
    tax_year_to: Option<i32>,
    nondeductible_percent: String,
    status: RuleStatus,
    source: String,
    reference: String,
    #[serde(default)]
    issued_on: Option<Date>,
    verified_on: Date,
}

impl DatedEntertainmentRule {
    fn covers(&self, year: i32) -> bool {
        year >= self.tax_year_from && self.tax_year_to.is_none_or(|to| year <= to)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct DatedLossRule {
    loss_year_from: i32,
    loss_year_to: Option<i32>,
    years: u32,
    status: RuleStatus,
    source: String,
    reference: String,
    #[serde(default)]
    issued_on: Option<Date>,
    verified_on: Date,
}

impl DatedLossRule {
    fn covers(&self, year: i32) -> bool {
        year >= self.loss_year_from && self.loss_year_to.is_none_or(|to| year <= to)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoundingRule {
    rule: String,
    status: RuleStatus,
    source: String,
    #[serde(default)]
    description: Option<String>,
    verified_on: Date,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesDocument {
    table: String,
    version: String,
    rounding: RoundingRule,
    corporate_rate: Vec<DatedPercentRule>,
    entertainment: Vec<DatedEntertainmentRule>,
    loss_carryforward: Vec<DatedLossRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncomeTaxAccountRule {
    pub account: String,
    pub rule: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HalfDeductibleAccountRule {
    pub account: String,
    pub rule_key: String,
    pub rule: String,
    pub source: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeneralAccountTreatment {
    NonDeductible,
    TaxFreeIncome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneralAccountRule {
    pub account: String,
    pub treatment: GeneralAccountTreatment,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChartIncomeTaxRules {
    pub chart_version: String,
    pub tax_expense_account: String,
    #[serde(default)]
    pub tax_liability_account: Option<String>,
    #[serde(default)]
    pub tax_receivable_account: Option<String>,
    pub prepayment_counterpart_accounts: Vec<String>,
    /// Accounts that identify a hand-booked closing tax entry against the tax
    /// expense account, such as the accrual liability and receivable and the
    /// general accrual accounts. An unrelated liability in a mixed prepayment
    /// voucher is not one of these.
    #[serde(default)]
    pub manual_tax_counterpart_accounts: Vec<String>,
    pub non_deductible_accounts: Vec<IncomeTaxAccountRule>,
    pub half_deductible_accounts: Vec<HalfDeductibleAccountRule>,
    pub tax_free_income_accounts: Vec<IncomeTaxAccountRule>,
    pub general_accounts: Vec<GeneralAccountRule>,
}

impl ChartIncomeTaxRules {
    pub fn supports_computed_entry(&self) -> bool {
        self.tax_liability_account.is_some() && self.tax_receivable_account.is_some()
    }

    pub fn general_rule(&self, account: &str) -> Option<&GeneralAccountRule> {
        self.general_accounts
            .iter()
            .find(|rule| rule.account == account)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountsDocument {
    table: String,
    version: String,
    charts: Vec<ChartIncomeTaxRules>,
}

fn rules_document() -> &'static RulesDocument {
    static RULES: OnceLock<RulesDocument> = OnceLock::new();
    RULES.get_or_init(|| {
        let document: RulesDocument =
            serde_json::from_str(RULES_JSON).expect("bundled income-tax-rules.json parses");
        validate_rules(&document).expect("bundled income-tax-rules.json is valid");
        document
    })
}

fn accounts_document() -> &'static AccountsDocument {
    static ACCOUNTS: OnceLock<AccountsDocument> = OnceLock::new();
    ACCOUNTS.get_or_init(|| {
        let document: AccountsDocument = serde_json::from_str(ACCOUNT_RULES_JSON)
            .expect("bundled income-tax-account-rules.json parses");
        validate_account_rules(&document).expect("bundled income-tax-account-rules.json is valid");
        document
    })
}

fn parse_percent(text: &str, what: &str) -> Result<Decimal, DomainError> {
    let percent: Decimal = text.parse().map_err(|_| {
        DomainError::IncomeTaxInvalid(format!("{what} has a malformed percent {text:?}"))
    })?;
    if percent < Decimal::ZERO || percent > Decimal::from(100) {
        return Err(DomainError::IncomeTaxInvalid(format!(
            "{what} percent {text} is outside 0–100"
        )));
    }
    Ok(percent)
}

fn check_ranges<T, F>(items: &[T], year_of: F, what: &str) -> Result<(), DomainError>
where
    F: Fn(&T) -> (i32, Option<i32>),
{
    let mut ranges: Vec<(i32, Option<i32>)> = items.iter().map(year_of).collect();
    ranges.sort_by_key(|(from, _)| *from);
    for (index, (from, to)) in ranges.iter().enumerate() {
        if to.is_some_and(|to| to < *from) {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "{what} has a year range ending before it starts"
            )));
        }
        if index > 0 {
            let (prev_from, prev_to) = ranges[index - 1];
            let overlaps = prev_to.is_none_or(|prev_to| prev_to >= *from)
                && prev_from <= to.unwrap_or(i32::MAX);
            if overlaps {
                return Err(DomainError::IncomeTaxInvalid(format!(
                    "{what} has overlapping tax-year editions"
                )));
            }
        }
    }
    Ok(())
}

fn validate_rules(document: &RulesDocument) -> Result<(), DomainError> {
    if document.table != "fi-income-tax-rules" || document.version.trim().is_empty() {
        return Err(DomainError::IncomeTaxInvalid(
            "income tax rules table name or version is invalid".into(),
        ));
    }
    if document.rounding.status != RuleStatus::Assumption {
        return Err(DomainError::IncomeTaxInvalid(format!(
            "the bundled income tax rounding rule must be marked as an assumption, not {:?}",
            document.rounding.status
        )));
    }
    if document.rounding.rule.trim().is_empty() {
        return Err(DomainError::IncomeTaxInvalid(
            "the bundled income tax rounding rule has no name".into(),
        ));
    }
    check_ranges(
        &document.corporate_rate,
        |r| (r.tax_year_from, r.tax_year_to),
        "corporate rate",
    )?;
    for rule in &document.corporate_rate {
        parse_percent(&rule.percent, "corporate rate")?;
        if rule.source.trim().is_empty() || rule.reference.trim().is_empty() {
            return Err(DomainError::IncomeTaxInvalid(
                "corporate rate rule is missing its source or reference".into(),
            ));
        }
        if rule
            .issued_on
            .is_some_and(|issued| rule.verified_on < issued)
        {
            return Err(DomainError::IncomeTaxInvalid(
                "corporate rate rule was verified before it was issued".into(),
            ));
        }
    }
    check_ranges(
        &document.entertainment,
        |r| (r.tax_year_from, r.tax_year_to),
        "entertainment",
    )?;
    for rule in &document.entertainment {
        parse_percent(&rule.nondeductible_percent, "entertainment")?;
        if rule.source.trim().is_empty() || rule.reference.trim().is_empty() {
            return Err(DomainError::IncomeTaxInvalid(
                "entertainment rule is missing its source or reference".into(),
            ));
        }
        if rule
            .issued_on
            .is_some_and(|issued| rule.verified_on < issued)
        {
            return Err(DomainError::IncomeTaxInvalid(
                "entertainment rule was verified before it was issued".into(),
            ));
        }
    }
    check_ranges(
        &document.loss_carryforward,
        |r| (r.loss_year_from, r.loss_year_to),
        "loss carryforward",
    )?;
    for rule in &document.loss_carryforward {
        if rule.years == 0 {
            return Err(DomainError::IncomeTaxInvalid(
                "loss carryforward rule has zero years".into(),
            ));
        }
        if rule.source.trim().is_empty() || rule.reference.trim().is_empty() {
            return Err(DomainError::IncomeTaxInvalid(
                "loss carryforward rule is missing its source or reference".into(),
            ));
        }
        if rule
            .issued_on
            .is_some_and(|issued| rule.verified_on < issued)
        {
            return Err(DomainError::IncomeTaxInvalid(
                "loss carryforward rule was verified before it was issued".into(),
            ));
        }
    }
    Ok(())
}

fn validate_account_rules(document: &AccountsDocument) -> Result<(), DomainError> {
    if document.table != "fi-income-tax-account-rules" || document.version.trim().is_empty() {
        return Err(DomainError::IncomeTaxInvalid(
            "income tax account rules table name or version is invalid".into(),
        ));
    }
    let mut versions = BTreeSet::new();
    for chart in &document.charts {
        if !versions.insert(chart.chart_version.as_str()) {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "income tax account rules name chart {} twice",
                chart.chart_version
            )));
        }
        if chart.chart_version.trim().is_empty() || chart.tax_expense_account.trim().is_empty() {
            return Err(DomainError::IncomeTaxInvalid(
                "income tax account rules have an empty chart version or tax expense account"
                    .into(),
            ));
        }
        let mut classified = BTreeSet::new();
        for account in chart
            .non_deductible_accounts
            .iter()
            .map(|r| r.account.as_str())
            .chain(
                chart
                    .half_deductible_accounts
                    .iter()
                    .map(|r| r.account.as_str()),
            )
            .chain(
                chart
                    .tax_free_income_accounts
                    .iter()
                    .map(|r| r.account.as_str()),
            )
            .chain(chart.general_accounts.iter().map(|r| r.account.as_str()))
        {
            if !classified.insert(account) {
                return Err(DomainError::IncomeTaxInvalid(format!(
                    "income tax account rules for chart {} classify account {account} more than once",
                    chart.chart_version
                )));
            }
        }
        let tax_expense_classified = chart
            .non_deductible_accounts
            .iter()
            .any(|rule| rule.account == chart.tax_expense_account);
        if !tax_expense_classified {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "income tax account rules for chart {} do not classify tax expense account {} as non-deductible",
                chart.chart_version, chart.tax_expense_account
            )));
        }
    }
    Ok(())
}

pub fn chart_account_rules(chart_version: &str) -> Option<&'static ChartIncomeTaxRules> {
    accounts_document()
        .charts
        .iter()
        .find(|chart| chart.chart_version == chart_version)
}

pub fn income_tax_rules_version() -> &'static str {
    &rules_document().version
}

pub fn rounding_rule() -> &'static RoundingRule {
    &rules_document().rounding
}

fn corporate_rate_rule(year: i32) -> Result<&'static DatedPercentRule, DomainError> {
    let rule = rules_document()
        .corporate_rate
        .iter()
        .find(|rule| rule.covers(year))
        .ok_or_else(|| {
            DomainError::IncomeTaxRateUnconfirmed(format!(
                "no corporate income tax rate covers tax year {year}; a year without a confirmed rate is refused"
            ))
        })?;
    if rule.status != RuleStatus::Confirmed {
        return Err(DomainError::IncomeTaxRateUnconfirmed(format!(
            "the corporate income tax rate for tax year {year} is not confirmed ({}: {})",
            rule.reference, rule.source
        )));
    }
    Ok(rule)
}

fn entertainment_rule(year: i32) -> Result<&'static DatedEntertainmentRule, DomainError> {
    let rule = rules_document()
        .entertainment
        .iter()
        .find(|rule| rule.covers(year))
        .ok_or_else(|| {
            DomainError::IncomeTaxRuleUnconfirmed(format!(
                "no entertainment deduction rule covers tax year {year}"
            ))
        })?;
    if rule.status != RuleStatus::Confirmed {
        return Err(DomainError::IncomeTaxRuleUnconfirmed(format!(
            "the entertainment rule for tax year {year} is not confirmed ({}: {})",
            rule.reference, rule.source
        )));
    }
    Ok(rule)
}

fn loss_carryforward_rule(loss_year: i32) -> Result<&'static DatedLossRule, DomainError> {
    let rule = rules_document()
        .loss_carryforward
        .iter()
        .find(|rule| rule.covers(loss_year))
        .ok_or_else(|| {
            DomainError::IncomeTaxRuleUnconfirmed(format!(
                "no confirmed loss carryforward rule covers loss year {loss_year}"
            ))
        })?;
    if rule.status != RuleStatus::Confirmed {
        return Err(DomainError::IncomeTaxRuleUnconfirmed(format!(
            "the loss carryforward rule for loss year {loss_year} is not confirmed ({}: {})",
            rule.reference, rule.source
        )));
    }
    Ok(rule)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncomeTaxLine {
    pub kind: IncomeTaxLineKind,
    pub effect: IncomeTaxEffect,
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accounts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    pub amount: String,
    pub rule: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncomeTaxLineKind {
    ProfitForYear,
    NonDeductible,
    HalfDeductible,
    TaxFreeIncome,
    InputDifference,
    LossDeducted,
    LossNotDeducted,
    Tax,
    LossCarryforward,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncomeTaxEffect {
    Base,
    Add,
    Deduct,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoundingAssumption {
    pub rule: String,
    pub status: RuleStatus,
    pub description: String,
    pub source: String,
    pub verified_on: Date,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncomeTaxEntryKind {
    Liability,
    Receivable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncomeTaxEntry {
    pub kind: IncomeTaxEntryKind,
    pub amount: String,
    pub debit_account: String,
    pub credit_account: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandBookedTax {
    pub booked_tax: String,
    pub difference: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncomeTaxComputation {
    pub tax_year: i32,
    pub rate_percent: String,
    pub rate_reference: String,
    pub rate_source: String,
    pub rounding: RoundingAssumption,
    pub profit_for_year: String,
    pub lines: Vec<IncomeTaxLine>,
    pub taxable_income_before_losses: String,
    pub losses_used: String,
    pub taxable_income: String,
    pub tax: String,
    pub new_loss_carryforward: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loss_carryforward_expires_after_year: Option<i32>,
    pub prepayments: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_entry: Option<IncomeTaxEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand_booked: Option<HandBookedTax>,
}

/// The income-tax record carried by the statements and the adjustments gate.
/// `NotComputed` says plainly that the program did not compute the tax.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StatementIncomeTax {
    Computed(Box<IncomeTaxComputation>),
    NotComputed { message: String },
}

impl StatementIncomeTax {
    pub fn computation(&self) -> Option<&IncomeTaxComputation> {
        match self {
            Self::Computed(computation) => Some(computation.as_ref()),
            Self::NotComputed { .. } => None,
        }
    }
}

fn eur() -> Currency {
    Currency::new("EUR").expect("EUR is a valid currency")
}

fn amount_str(mut d: Decimal) -> String {
    d.rescale(2);
    if d.is_zero() {
        d.set_sign_positive(true);
    }
    d.to_string()
}

fn round_half_up(d: Decimal) -> Decimal {
    d.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

fn account_balance(kind: AccountKind, signed: Decimal) -> Decimal {
    match kind {
        AccountKind::Asset | AccountKind::Expense => signed,
        AccountKind::Income | AccountKind::Liability | AccountKind::Equity => -signed,
    }
}

fn check_eur_cents(money: &Money, what: &str) -> Result<Decimal, DomainError> {
    if money.currency() != &eur() {
        return Err(DomainError::IncomeTaxInvalid(format!(
            "{what} is {}, but income tax input is EUR-only",
            money.currency()
        )));
    }
    if money.amount().scale() > 2 {
        return Err(DomainError::IncomeTaxInvalid(format!(
            "{what} has more than two decimal places"
        )));
    }
    Ok(money.amount())
}

#[allow(clippy::too_many_arguments)]
pub fn compute_income_tax(
    tax_year: i32,
    chart_version: &str,
    chart: &[Account],
    signed: &BTreeMap<String, Decimal>,
    input: &IncomeTaxInput,
    manual_booked_tax: Option<Decimal>,
) -> Result<IncomeTaxComputation, DomainError> {
    if input.mode != IncomeTaxMode::Computed {
        return Err(DomainError::IncomeTaxInvalid(
            "income tax computation requires mode computed".into(),
        ));
    }
    let rules = chart_account_rules(chart_version).ok_or_else(|| {
        DomainError::IncomeTaxUnavailable(format!(
            "chart edition {chart_version} has no income-tax account rules; give the tax as a correction"
        ))
    })?;
    if !rules.supports_computed_entry() {
        return Err(DomainError::IncomeTaxUnavailable(format!(
            "chart edition {chart_version} has no income-tax accrual accounts (the second chart edition's 1751 and 2761); give the tax as a correction or use the second chart edition"
        )));
    }
    let rate_rule = corporate_rate_rule(tax_year)?;
    let rate = parse_percent(&rate_rule.percent, "corporate rate")?;
    let kinds: BTreeMap<&str, (AccountKind, &str)> = chart
        .iter()
        .map(|account| (account.id.as_str(), (account.kind, account.name.as_str())))
        .collect();

    for rule in &rules.non_deductible_accounts {
        if !kinds.contains_key(rule.account.as_str()) {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "income-tax account rules for chart {chart_version} name account {} in non_deductible_accounts, but the chart does not contain it",
                rule.account
            )));
        }
    }
    for rule in &rules.half_deductible_accounts {
        if !kinds.contains_key(rule.account.as_str()) {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "income-tax account rules for chart {chart_version} name account {} in half_deductible_accounts, but the chart does not contain it",
                rule.account
            )));
        }
    }
    for rule in &rules.general_accounts {
        if !kinds.contains_key(rule.account.as_str()) {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "income-tax account rules for chart {chart_version} name account {} in general_accounts, but the chart does not contain it",
                rule.account
            )));
        }
    }

    // Validate the input differences and answer general-account questions by
    // name, once per account.
    let mut seen_accounts: BTreeMap<String, IncomeTaxDifferenceKind> = BTreeMap::new();
    for (index, difference) in input.differences.iter().enumerate() {
        let amount = check_eur_cents(
            &difference.amount,
            &format!("income_tax.differences[{index}].amount"),
        )?;
        if difference.reason.trim().is_empty() {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "income_tax.differences[{index}] needs a reason"
            )));
        }
        match difference.kind {
            IncomeTaxDifferenceKind::NonDeductible | IncomeTaxDifferenceKind::TaxFreeIncome => {
                if amount < Decimal::ZERO {
                    return Err(DomainError::IncomeTaxInvalid(format!(
                        "income_tax.differences[{index}].amount must not be negative; the kind says whether it is added or deducted"
                    )));
                }
            }
            IncomeTaxDifferenceKind::DepreciationDifference => {
                if difference.account.is_some() {
                    return Err(DomainError::IncomeTaxInvalid(format!(
                        "income_tax.differences[{index}] is a depreciation difference and is not tied to an account"
                    )));
                }
            }
        }
        if let Some(account) = &difference.account {
            let id = account.as_str();
            let (_, _) = kinds.get(id).ok_or_else(|| {
                DomainError::IncomeTaxInvalid(format!(
                    "income_tax.differences[{index}] names account {id}, which is not in chart {chart_version}"
                ))
            })?;
            let general = rules.general_rule(id).ok_or_else(|| {
                DomainError::IncomeTaxInvalid(format!(
                    "income_tax.differences[{index}] names account {id}, which is not a general account in chart {chart_version}; give the difference without an account or use the account named by the data"
                ))
            })?;
            let matches_treatment = matches!(
                (difference.kind, general.treatment),
                (
                    IncomeTaxDifferenceKind::NonDeductible,
                    GeneralAccountTreatment::NonDeductible
                ) | (
                    IncomeTaxDifferenceKind::TaxFreeIncome,
                    GeneralAccountTreatment::TaxFreeIncome
                )
            );
            if !matches_treatment {
                return Err(DomainError::IncomeTaxInvalid(format!(
                    "income_tax.differences[{index}] kind does not match general account {id} ({})",
                    general.reason
                )));
            }
            if let Some(previous) = seen_accounts.insert(id.to_string(), difference.kind) {
                return Err(DomainError::IncomeTaxInvalid(format!(
                    "income_tax.differences names account {id} twice (as {:?} and {:?}); answer an account once",
                    previous, difference.kind
                )));
            }
        }
    }
    let mut unanswered = Vec::new();
    for general in &rules.general_accounts {
        let (kind, name) = kinds[general.account.as_str()];
        let signed_sum = signed
            .get(general.account.as_str())
            .copied()
            .unwrap_or(Decimal::ZERO);
        let balance = account_balance(kind, signed_sum);
        if balance.is_zero() {
            continue;
        }
        let expected = match general.treatment {
            GeneralAccountTreatment::NonDeductible => IncomeTaxDifferenceKind::NonDeductible,
            GeneralAccountTreatment::TaxFreeIncome => IncomeTaxDifferenceKind::TaxFreeIncome,
        };
        let answered = input.differences.iter().any(|difference| {
            difference.kind == expected
                && difference
                    .account
                    .as_ref()
                    .is_some_and(|account| account.as_str() == general.account)
        });
        if !answered {
            unanswered.push(format!(
                "account {} {} ({}) may hold {}; give the amount and reason in income_tax.differences with kind {:?} and account {:?}",
                general.account,
                name,
                amount_str(balance),
                match expected {
                    IncomeTaxDifferenceKind::NonDeductible => "non-deductible costs",
                    IncomeTaxDifferenceKind::TaxFreeIncome => "tax-free income",
                    IncomeTaxDifferenceKind::DepreciationDifference => "a depreciation difference",
                },
                match expected {
                    IncomeTaxDifferenceKind::NonDeductible => "non_deductible",
                    IncomeTaxDifferenceKind::TaxFreeIncome => "tax_free_income",
                    IncomeTaxDifferenceKind::DepreciationDifference => "depreciation_difference",
                },
                general.account
            ));
        }
    }
    for loss in &input.losses {
        if loss.year >= tax_year {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "loss year {} must precede tax year {tax_year}",
                loss.year
            )));
        }
        let amount = check_eur_cents(&loss.amount, &format!("loss year {}", loss.year))?;
        if amount <= Decimal::ZERO {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "loss year {} amount must be positive",
                loss.year
            )));
        }
    }
    let mut loss_years = BTreeSet::new();
    for loss in &input.losses {
        if !loss_years.insert(loss.year) {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "income_tax.losses names loss year {} twice",
                loss.year
            )));
        }
    }
    let missing_ownership: Vec<String> = input
        .losses
        .iter()
        .filter(|loss| loss.ownership_change.is_none())
        .map(|loss| loss.year.to_string())
        .collect();
    if !missing_ownership.is_empty() {
        return Err(DomainError::IncomeTaxInputRequired(format!(
            "income_tax.losses gives earlier-year losses, but the input does not say for loss year(s) [{}] whether ownership changed by more than half (TVL 122 §); set ownership_change to none, forfeited or permission_granted on each loss entry",
            missing_ownership.join(", ")
        )));
    }
    if !unanswered.is_empty() {
        return Err(DomainError::IncomeTaxInputRequired(format!(
            "income tax input required: {}",
            unanswered.join("; ")
        )));
    }

    let mut lines = Vec::new();
    let mut profit = Decimal::ZERO;
    let mut profit_accounts = Vec::new();
    for (account, signed_sum) in signed {
        let Some((kind, _)) = kinds.get(account.as_str()) else {
            if !signed_sum.is_zero() {
                return Err(DomainError::IncomeTaxInvalid(format!(
                    "account {account} has a balance but is not in chart {chart_version}"
                )));
            }
            continue;
        };
        match kind {
            AccountKind::Income => {
                profit += -signed_sum;
                if !signed_sum.is_zero() {
                    profit_accounts.push(account.clone());
                }
            }
            AccountKind::Expense => {
                profit -= signed_sum;
                if !signed_sum.is_zero() {
                    profit_accounts.push(account.clone());
                }
            }
            _ => {}
        }
    }
    lines.push(IncomeTaxLine {
        kind: IncomeTaxLineKind::ProfitForYear,
        effect: IncomeTaxEffect::Base,
        description: "Profit (loss) for the year from the accounts".into(),
        accounts: profit_accounts,
        input: None,
        amount: amount_str(profit),
        rule: "PMA row IS-15: profit (loss) for the financial year before the income tax computed here".into(),
        source: None,
    });
    let mut taxable = profit;

    for rule in &rules.non_deductible_accounts {
        let (kind, name) = kinds[rule.account.as_str()];
        let signed_sum = signed
            .get(rule.account.as_str())
            .copied()
            .unwrap_or(Decimal::ZERO);
        let amount = account_balance(kind, signed_sum);
        if amount.is_zero() {
            continue;
        }
        lines.push(IncomeTaxLine {
            kind: IncomeTaxLineKind::NonDeductible,
            effect: IncomeTaxEffect::Add,
            description: format!("Non-deductible: {} {}", rule.account, name),
            accounts: vec![rule.account.clone()],
            input: None,
            amount: amount_str(amount),
            rule: rule.rule.clone(),
            source: Some(rule.source.clone()),
        });
        taxable += amount;
    }

    for rule in &rules.half_deductible_accounts {
        let (kind, name) = kinds[rule.account.as_str()];
        let signed_sum = signed
            .get(rule.account.as_str())
            .copied()
            .unwrap_or(Decimal::ZERO);
        let balance = account_balance(kind, signed_sum);
        if balance.is_zero() {
            continue;
        }
        let entertainment = if rule.rule_key == "entertainment" {
            Some(entertainment_rule(tax_year)?)
        } else {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "income-tax account rules name unknown half-deductible rule {:?} on account {}",
                rule.rule_key, rule.account
            )));
        };
        let percent_text = &entertainment
            .expect("checked rule key")
            .nondeductible_percent;
        let percent = parse_percent(percent_text, "entertainment")?;
        let amount = round_half_up(balance * percent / Decimal::from(100));
        if amount.is_zero() {
            continue;
        }
        let entertainment = entertainment.expect("checked rule key");
        lines.push(IncomeTaxLine {
            kind: IncomeTaxLineKind::HalfDeductible,
            effect: IncomeTaxEffect::Add,
            description: format!(
                "Entertainment expenses: non-deductible share ({} % of {} {})",
                percent_text, rule.account, name
            ),
            accounts: vec![rule.account.clone()],
            input: None,
            amount: amount_str(amount),
            rule: format!("{}: {} % non-deductible", rule.rule, percent_text),
            source: Some(format!("{}; {}", rule.source, entertainment.reference)),
        });
        taxable += amount;
    }

    for rule in &rules.tax_free_income_accounts {
        let (kind, name) = kinds[rule.account.as_str()];
        let signed_sum = signed
            .get(rule.account.as_str())
            .copied()
            .unwrap_or(Decimal::ZERO);
        let amount = account_balance(kind, signed_sum);
        if amount.is_zero() {
            continue;
        }
        lines.push(IncomeTaxLine {
            kind: IncomeTaxLineKind::TaxFreeIncome,
            effect: IncomeTaxEffect::Deduct,
            description: format!("Tax-free income: {} {}", rule.account, name),
            accounts: vec![rule.account.clone()],
            input: None,
            amount: amount_str(amount),
            rule: rule.rule.clone(),
            source: Some(rule.source.clone()),
        });
        taxable -= amount;
    }

    for (index, difference) in input.differences.iter().enumerate() {
        let amount = check_eur_cents(
            &difference.amount,
            &format!("income_tax.differences[{index}].amount"),
        )?;
        let account_name = difference.account.as_ref().map(|account| {
            let (_, name) = kinds[account.as_str()];
            format!("{} {}", account.as_str(), name)
        });
        let (kind, description, effect, delta) = match difference.kind {
            IncomeTaxDifferenceKind::NonDeductible => (
                IncomeTaxLineKind::InputDifference,
                match &account_name {
                    Some(account) => format!(
                        "Non-deductible item in general account {account}: {}",
                        difference.reason.trim()
                    ),
                    None => format!("Non-deductible item: {}", difference.reason.trim()),
                },
                IncomeTaxEffect::Add,
                amount,
            ),
            IncomeTaxDifferenceKind::TaxFreeIncome => (
                IncomeTaxLineKind::InputDifference,
                match &account_name {
                    Some(account) => format!(
                        "Tax-free income in general account {account}: {}",
                        difference.reason.trim()
                    ),
                    None => format!("Tax-free income: {}", difference.reason.trim()),
                },
                IncomeTaxEffect::Deduct,
                -amount,
            ),
            IncomeTaxDifferenceKind::DepreciationDifference => (
                IncomeTaxLineKind::InputDifference,
                format!(
                    "Depreciation difference between accounting and taxation: {}",
                    difference.reason.trim()
                ),
                if amount >= Decimal::ZERO {
                    IncomeTaxEffect::Add
                } else {
                    IncomeTaxEffect::Deduct
                },
                amount,
            ),
        };
        lines.push(IncomeTaxLine {
            kind,
            effect,
            description,
            accounts: difference
                .account
                .as_ref()
                .map(|account| vec![account.as_str().to_string()])
                .unwrap_or_default(),
            input: Some(format!("income_tax.differences[{index}]")),
            amount: amount_str(amount.abs()),
            rule: difference.reason.trim().to_string(),
            source: None,
        });
        taxable += delta;
    }

    let taxable_income_before_losses = taxable;
    let mut losses_used = Decimal::ZERO;

    let mut losses: Vec<&IncomeTaxLossInput> = input.losses.iter().collect();
    losses.sort_by_key(|loss| loss.year);
    for (index, loss) in losses.iter().enumerate() {
        let position = input
            .losses
            .iter()
            .position(|candidate| candidate.year == loss.year)
            .unwrap_or(index);
        match loss.ownership_change {
            Some(OwnershipChange::Forfeited) => {
                lines.push(IncomeTaxLine {
                    kind: IncomeTaxLineKind::LossNotDeducted,
                    effect: IncomeTaxEffect::Info,
                    description: format!(
                        "Earlier-year loss from tax year {} not deducted: ownership changed by more than half",
                        loss.year
                    ),
                    accounts: Vec::new(),
                    input: Some(format!("income_tax.losses[{position}].ownership_change")),
                    amount: amount_str(loss.amount.amount()),
                    rule: "TVL 122 §: a change of ownership of more than half may forfeit losses; the input states this loss was forfeited".into(),
                    source: Some("https://www.finlex.fi/fi/lainsaadanto/1992/1535".into()),
                });
                continue;
            }
            Some(OwnershipChange::None) | Some(OwnershipChange::PermissionGranted) => {}
            None => unreachable!("losses ownership was validated above"),
        }
        let amount = loss.amount.amount();
        let rule = loss_carryforward_rule(loss.year)?;
        let last_year = loss.year + i32::try_from(rule.years).unwrap_or(i32::MAX);
        if tax_year > last_year {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "loss from tax year {} has expired: it could be deducted in the following {} tax years, through tax year {} (TVL 119 § 1 mom)",
                loss.year, rule.years, last_year
            )));
        }
        let use_amount = if taxable > Decimal::ZERO {
            amount.min(taxable - losses_used)
        } else {
            Decimal::ZERO
        };
        if use_amount <= Decimal::ZERO {
            continue;
        }
        let permission = loss.ownership_change == Some(OwnershipChange::PermissionGranted);
        lines.push(IncomeTaxLine {
            kind: IncomeTaxLineKind::LossDeducted,
            effect: IncomeTaxEffect::Deduct,
            description: format!(
                "Confirmed loss from tax year {} deducted (oldest first)",
                loss.year
            ),
            accounts: Vec::new(),
            input: Some(format!("income_tax.losses[{position}]")),
            amount: amount_str(use_amount),
            rule: if permission {
                format!(
                    "TVL 117 § 2 mom (oldest first); TVL 119 § 1 mom ({} years, through {}); TVL 122 § permission stated in input",
                    rule.years, last_year
                )
            } else {
                format!(
                    "TVL 117 § 2 mom (oldest first); TVL 119 § 1 mom ({} years, through {})",
                    rule.years, last_year
                )
            },
            source: Some(rule.source.clone()),
        });
        losses_used += use_amount;
    }
    taxable -= losses_used;

    let taxable_income = taxable;
    let (tax, new_loss, expiry) = if taxable_income > Decimal::ZERO {
        let tax = round_half_up(taxable_income * rate / Decimal::from(100));
        (tax, Decimal::ZERO, None)
    } else {
        let new_loss = -taxable_income;
        if new_loss > Decimal::ZERO {
            let rule = loss_carryforward_rule(tax_year)?;
            let last_year = tax_year + i32::try_from(rule.years).unwrap_or(i32::MAX);
            (Decimal::ZERO, new_loss, Some(last_year))
        } else {
            (Decimal::ZERO, new_loss, None)
        }
    };
    lines.push(IncomeTaxLine {
        kind: IncomeTaxLineKind::Tax,
        effect: IncomeTaxEffect::Info,
        description: format!(
            "Income tax {} % for tax year {}",
            rate_rule.percent, tax_year
        ),
        accounts: Vec::new(),
        input: Some(format!("corporate rate data for tax year {tax_year}")),
        amount: amount_str(tax),
        rule: format!(
            "{}: corporate income tax rate {} %",
            rate_rule.reference, rate_rule.percent
        ),
        source: Some(rate_rule.source.clone()),
    });
    if new_loss > Decimal::ZERO {
        let rule = loss_carryforward_rule(tax_year)?;
        let last_year = expiry.expect("loss year has an expiry");
        lines.push(IncomeTaxLine {
            kind: IncomeTaxLineKind::LossCarryforward,
            effect: IncomeTaxEffect::Info,
            description: "Loss for the year to carry forward".into(),
            accounts: Vec::new(),
            input: Some(format!("loss carryforward data for loss year {tax_year}")),
            amount: amount_str(new_loss),
            rule: format!(
                "TVL 119 § 1 mom: deductible in the following {} tax years, through tax year {}",
                rule.years, last_year
            ),
            source: Some(rule.source.clone()),
        });
    }

    let tax_expense_account = rules.tax_expense_account.as_str();
    let (tax_expense_kind, _) = kinds.get(tax_expense_account).ok_or_else(|| {
        DomainError::IncomeTaxInvalid(format!(
            "tax expense account {tax_expense_account} is not in chart {chart_version}"
        ))
    })?;
    let tax_account_balance = account_balance(
        *tax_expense_kind,
        signed
            .get(tax_expense_account)
            .copied()
            .unwrap_or(Decimal::ZERO),
    );
    let (prepayments, proposed_entry, hand_booked) = if let Some(manual) = manual_booked_tax {
        let prepayments = tax_account_balance - manual;
        let difference = tax - tax_account_balance;
        (
            prepayments,
            None,
            Some(HandBookedTax {
                booked_tax: amount_str(tax_account_balance),
                difference: amount_str(difference),
                message: format!(
                    "A tax entry is already booked for this year; the program did not book a second one. Computed tax {}, booked tax {}, difference {}.",
                    amount_str(tax),
                    amount_str(tax_account_balance),
                    amount_str(difference)
                ),
            }),
        )
    } else {
        let prepayments = tax_account_balance;
        let difference = tax - prepayments;
        if difference.is_zero() {
            (prepayments, None, None)
        } else if difference > Decimal::ZERO {
            let liability = rules.tax_liability_account.clone().ok_or_else(|| {
                DomainError::IncomeTaxUnavailable(format!(
                    "chart edition {chart_version} has no income-tax liability account for the accrued tax"
                ))
            })?;
            let entry = IncomeTaxEntry {
                kind: IncomeTaxEntryKind::Liability,
                amount: amount_str(difference),
                debit_account: tax_expense_account.to_string(),
                credit_account: liability,
                description: format!(
                    "Year-end income tax: calculated {} less prepayments {} = liability {}",
                    amount_str(tax),
                    amount_str(prepayments),
                    amount_str(difference)
                ),
            };
            (prepayments, Some(entry), None)
        } else {
            let receivable = rules.tax_receivable_account.clone().ok_or_else(|| {
                DomainError::IncomeTaxUnavailable(format!(
                    "chart edition {chart_version} has no income-tax receivable account for the tax refund"
                ))
            })?;
            let entry = IncomeTaxEntry {
                kind: IncomeTaxEntryKind::Receivable,
                amount: amount_str(-difference),
                debit_account: receivable,
                credit_account: tax_expense_account.to_string(),
                description: format!(
                    "Year-end income tax: calculated {} less prepayments {} = refund {}",
                    amount_str(tax),
                    amount_str(prepayments),
                    amount_str(-difference)
                ),
            };
            (prepayments, Some(entry), None)
        }
    };

    let rounding = rules_document().rounding.clone();
    Ok(IncomeTaxComputation {
        tax_year,
        rate_percent: rate_rule.percent.clone(),
        rate_reference: rate_rule.reference.clone(),
        rate_source: rate_rule.source.clone(),
        rounding: RoundingAssumption {
            rule: rounding.rule,
            status: rounding.status,
            description: rounding.description.unwrap_or_else(|| {
                "Taxable income is kept to the cent and the tax is rounded to the nearest cent, half up.".into()
            }),
            source: rounding.source,
            verified_on: rounding.verified_on,
        },
        profit_for_year: amount_str(profit),
        lines,
        taxable_income_before_losses: amount_str(taxable_income_before_losses),
        losses_used: amount_str(losses_used),
        taxable_income: amount_str(taxable_income),
        tax: amount_str(tax),
        new_loss_carryforward: amount_str(new_loss),
        loss_carryforward_expires_after_year: expiry,
        prepayments: amount_str(prepayments),
        proposed_entry,
        hand_booked,
    })
}

pub fn not_computed_message(chart_version: &str, supports_computed: bool) -> String {
    if supports_computed {
        "The program did not compute the income tax; the tax is given as a correction.".to_string()
    } else {
        format!(
            "The program did not compute the income tax: chart edition {chart_version} has no income-tax accrual accounts (the second chart edition's 1751 and 2761); the tax is given as a correction."
        )
    }
}

pub fn validate_input_shape(input: &IncomeTaxInput) -> Result<(), DomainError> {
    for (index, difference) in input.differences.iter().enumerate() {
        check_eur_cents(
            &difference.amount,
            &format!("income_tax.differences[{index}].amount"),
        )?;
        if difference.reason.trim().is_empty() {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "income_tax.differences[{index}] needs a reason"
            )));
        }
        match difference.kind {
            IncomeTaxDifferenceKind::NonDeductible | IncomeTaxDifferenceKind::TaxFreeIncome => {
                if difference.amount.amount() < Decimal::ZERO {
                    return Err(DomainError::IncomeTaxInvalid(format!(
                        "income_tax.differences[{index}].amount must not be negative"
                    )));
                }
            }
            IncomeTaxDifferenceKind::DepreciationDifference => {
                if difference.account.is_some() {
                    return Err(DomainError::IncomeTaxInvalid(format!(
                        "income_tax.differences[{index}] is a depreciation difference and is not tied to an account"
                    )));
                }
            }
        }
    }
    for loss in &input.losses {
        let amount = check_eur_cents(&loss.amount, &format!("loss year {}", loss.year))?;
        if loss.year >= 3000 {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "income_tax.losses has an implausible year {}",
                loss.year
            )));
        }
        if amount <= Decimal::ZERO {
            return Err(DomainError::IncomeTaxInvalid(format!(
                "loss year {} amount must be positive",
                loss.year
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aggountant_model::AccountId;

    const CHART_B: &str =
        "fi-general-2026@a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06";
    const CHART_A: &str =
        "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b";

    #[derive(Deserialize)]
    struct ChartFile {
        accounts: Vec<ChartAccount>,
    }

    #[derive(Deserialize)]
    struct ChartAccount {
        id: String,
        name: String,
        kind: AccountKind,
    }

    fn chart_b() -> Vec<Account> {
        let file: ChartFile =
            serde_json::from_str(include_str!("../../ledger/data/fi-general-2026-02.json"))
                .expect("bundled chart B parses");
        file.accounts
            .into_iter()
            .map(|account| Account {
                id: AccountId::new(account.id).unwrap(),
                name: account.name,
                kind: account.kind,
            })
            .collect()
    }

    fn money(amount: &str) -> Money {
        Money::parse(amount, Currency::new("EUR").unwrap()).unwrap()
    }

    fn signed(pairs: &[(&str, &str)]) -> BTreeMap<String, Decimal> {
        pairs
            .iter()
            .map(|(account, amount)| ((*account).to_string(), amount.parse().unwrap()))
            .collect()
    }

    fn answer(account: &str, kind: IncomeTaxDifferenceKind) -> IncomeTaxDifferenceInput {
        IncomeTaxDifferenceInput {
            kind,
            amount: money("0.00"),
            account: Some(AccountId::new(account).unwrap()),
            reason: "Checked: deductible/ordinary item".into(),
        }
    }

    fn t1_input() -> IncomeTaxInput {
        IncomeTaxInput {
            differences: vec![answer("7790", IncomeTaxDifferenceKind::NonDeductible)],
            ..IncomeTaxInput::default()
        }
    }

    fn t1_signed() -> BTreeMap<String, Decimal> {
        signed(&[
            ("3020", "-80000.00"),
            ("4400", "8000.00"),
            ("7000", "6000.00"),
            ("7690", "1800.00"),
            ("7720", "2400.00"),
            ("7750", "1200.00"),
            ("7790", "240.00"),
            ("8900", "11400.00"),
        ])
    }

    #[test]
    fn t1_profitable_service_company_prepayment_to_the_cent() {
        let chart = chart_b();
        let tax =
            compute_income_tax(2026, CHART_B, &chart, &t1_signed(), &t1_input(), None).unwrap();
        assert_eq!(tax.profit_for_year, "48960.00");
        assert_eq!(tax.taxable_income_before_losses, "60360.00");
        assert_eq!(tax.taxable_income, "60360.00");
        assert_eq!(tax.tax, "12072.00");
        assert_eq!(tax.prepayments, "11400.00");
        assert_eq!(tax.rate_percent, "20");
        assert_eq!(tax.rounding.status, RuleStatus::Assumption);
        let entry = tax.proposed_entry.expect("residual tax entry");
        assert_eq!(entry.kind, IncomeTaxEntryKind::Liability);
        assert_eq!(entry.amount, "672.00");
        assert_eq!(entry.debit_account, "8900");
        assert_eq!(entry.credit_account, "2761");
        assert!(tax.hand_booked.is_none());
        // The result-before-taxes line and each account are visible with their rule.
        let tax_line = tax
            .lines
            .iter()
            .find(|line| line.accounts == vec!["8900".to_string()])
            .unwrap();
        assert_eq!(tax_line.amount, "11400.00");
        assert!(!tax_line.rule.is_empty());
        assert!(tax_line.source.is_some());
    }

    #[test]
    fn t2_next_year_uses_the_lower_rate() {
        let chart = chart_b();
        let tax = compute_income_tax(
            2027,
            CHART_B,
            &chart,
            &signed(&[
                ("3020", "-67560.00"),
                ("8310", "5.35"),
                ("8900", "12000.00"),
            ]),
            &IncomeTaxInput::default(),
            None,
        )
        .unwrap();
        assert_eq!(tax.rate_percent, "18");
        assert_eq!(tax.taxable_income, "67560.00");
        assert_eq!(tax.tax, "12160.80");
        let entry = tax.proposed_entry.unwrap();
        assert_eq!(entry.amount, "160.80");
    }

    #[test]
    fn t5_non_deductible_costs_and_half_entertainment() {
        let chart = chart_b();
        let tax = compute_income_tax(
            2026,
            CHART_B,
            &chart,
            &signed(&[
                ("3020", "-60360.00"),
                ("7400", "1200.00"),
                ("7791", "200.00"),
                ("7792", "100.00"),
                ("8310", "35.40"),
                ("8900", "11400.00"),
            ]),
            &IncomeTaxInput::default(),
            None,
        )
        .unwrap();
        assert_eq!(tax.taxable_income, "59760.00");
        assert_eq!(tax.tax, "11952.00");
        assert_eq!(tax.proposed_entry.unwrap().amount, "552.00");
        let half = tax
            .lines
            .iter()
            .find(|line| line.kind == IncomeTaxLineKind::HalfDeductible)
            .unwrap();
        assert_eq!(half.amount, "600.00");
        assert_eq!(half.accounts, vec!["7400".to_string()]);
    }

    #[test]
    fn t6a_loss_year_has_no_tax_and_shows_the_loss_to_carry_forward() {
        let chart = chart_b();
        let tax = compute_income_tax(
            2026,
            CHART_B,
            &chart,
            &signed(&[
                ("3020", "-30000.00"),
                ("4400", "20000.00"),
                ("7000", "6000.00"),
                ("7690", "4000.00"),
                ("7720", "2400.00"),
                ("7750", "1200.00"),
                ("7790", "240.00"),
                ("7400", "400.00"),
            ]),
            &t1_input(),
            None,
        )
        .unwrap();
        assert_eq!(tax.taxable_income, "-4040.00");
        assert_eq!(tax.tax, "0.00");
        assert_eq!(tax.new_loss_carryforward, "4040.00");
        assert_eq!(tax.loss_carryforward_expires_after_year, Some(2051));
        assert!(tax.proposed_entry.is_none());
    }

    #[test]
    fn t6b_loss_is_used_the_year_after_oldest_first() {
        let chart = chart_b();
        let input = IncomeTaxInput {
            differences: vec![answer("7790", IncomeTaxDifferenceKind::NonDeductible)],
            losses: vec![IncomeTaxLossInput {
                year: 2026,
                amount: money("4040.00"),
                ownership_change: Some(OwnershipChange::None),
            }],
            ..IncomeTaxInput::default()
        };
        let tax = compute_income_tax(
            2027,
            CHART_B,
            &chart,
            &signed(&[
                ("3020", "-60000.00"),
                ("4400", "20000.00"),
                ("7000", "6000.00"),
                ("7690", "1200.00"),
                ("7720", "2400.00"),
                ("7750", "1200.00"),
                ("7790", "240.00"),
                ("8900", "4000.00"),
            ]),
            &input,
            None,
        )
        .unwrap();
        assert_eq!(tax.taxable_income_before_losses, "28960.00");
        assert_eq!(tax.losses_used, "4040.00");
        assert_eq!(tax.taxable_income, "24920.00");
        assert_eq!(tax.tax, "4485.60");
        let entry = tax.proposed_entry.unwrap();
        assert_eq!(entry.amount, "485.60");
        assert_eq!(entry.credit_account, "2761");
    }

    #[test]
    fn t11_eighteen_month_first_year_uses_the_year_the_fiscal_year_ends_in() {
        let chart = chart_b();
        let input = IncomeTaxInput {
            differences: vec![
                answer("7780", IncomeTaxDifferenceKind::NonDeductible),
                answer("7790", IncomeTaxDifferenceKind::NonDeductible),
            ],
            ..IncomeTaxInput::default()
        };
        let tax = compute_income_tax(
            2027,
            CHART_B,
            &chart,
            &signed(&[
                ("3020", "-120000.00"),
                ("7780", "400.00"),
                ("6000", "2000.00"),
                ("4400", "15000.00"),
                ("7000", "9000.00"),
                ("7690", "3000.00"),
                ("7720", "3600.00"),
                ("7750", "1800.00"),
                ("7790", "360.00"),
                ("8900", "12000.00"),
            ]),
            &input,
            None,
        )
        .unwrap();
        assert_eq!(tax.tax_year, 2027);
        assert_eq!(tax.rate_percent, "18");
        assert_eq!(tax.taxable_income, "84840.00");
        assert_eq!(tax.tax, "15271.20");
        assert_eq!(tax.proposed_entry.unwrap().amount, "3271.20");
    }

    #[test]
    fn a_year_without_a_confirmed_rate_is_refused() {
        let chart = chart_b();
        let error = compute_income_tax(
            2025,
            CHART_B,
            &chart,
            &signed(&[("3020", "-1000.00"), ("8900", "0.00")]),
            &IncomeTaxInput::default(),
            None,
        )
        .unwrap_err();
        assert_eq!(error.error_code(), "INCOME_TAX_RATE_UNCONFIRMED");
        let later = compute_income_tax(
            2028,
            CHART_B,
            &chart,
            &signed(&[("3020", "-1000.00"), ("8900", "0.00")]),
            &IncomeTaxInput::default(),
            None,
        )
        .unwrap_err();
        assert_eq!(later.error_code(), "INCOME_TAX_RATE_UNCONFIRMED");
    }

    #[test]
    fn a_general_account_is_asked_about_by_name_once() {
        let chart = chart_b();
        let error = compute_income_tax(
            2026,
            CHART_B,
            &chart,
            &t1_signed(),
            &IncomeTaxInput::default(),
            None,
        )
        .unwrap_err();
        assert_eq!(error.error_code(), "INCOME_TAX_INPUT_REQUIRED");
        let message = error.to_string();
        assert!(message.contains("7790"), "{message}");
        assert!(message.contains("Muu"), "{message}");

        // One answer settles the account even when the amount is zero; a second
        // answer for the same account is refused.
        let mut twice = t1_input();
        twice
            .differences
            .push(answer("7790", IncomeTaxDifferenceKind::NonDeductible));
        let duplicate =
            compute_income_tax(2026, CHART_B, &chart, &t1_signed(), &twice, None).unwrap_err();
        assert_eq!(duplicate.error_code(), "INCOME_TAX_INVALID");
        assert!(duplicate.to_string().contains("7790"), "{duplicate}");
    }

    #[test]
    fn first_chart_edition_cannot_compute_but_says_so() {
        let chart = chart_b();
        let error = compute_income_tax(
            2026,
            CHART_A,
            &chart,
            &t1_signed(),
            &IncomeTaxInput::default(),
            None,
        )
        .unwrap_err();
        assert_eq!(error.error_code(), "INCOME_TAX_UNAVAILABLE");
        let message = not_computed_message(CHART_A, false);
        assert!(message.contains("did not compute"), "{message}");
        assert!(message.contains("correction"), "{message}");
    }

    #[test]
    fn ownership_change_is_asked_and_forfeited_losses_are_not_deducted() {
        let chart = chart_b();
        let base = signed(&[("3020", "-60000.00"), ("8900", "4000.00")]);
        let mut input = IncomeTaxInput {
            losses: vec![IncomeTaxLossInput {
                year: 2026,
                amount: money("4040.00"),
                ownership_change: None,
            }],
            ..IncomeTaxInput::default()
        };
        let error = compute_income_tax(2027, CHART_B, &chart, &base, &input, None).unwrap_err();
        assert_eq!(error.error_code(), "INCOME_TAX_INPUT_REQUIRED");
        assert!(error.to_string().contains("ownership"), "{error}");

        input.losses[0].ownership_change = Some(OwnershipChange::Forfeited);
        let forfeited = compute_income_tax(2027, CHART_B, &chart, &base, &input, None).unwrap();
        assert_eq!(forfeited.losses_used, "0.00");
        assert_eq!(forfeited.taxable_income, "60000.00");
        assert!(forfeited
            .lines
            .iter()
            .any(|line| line.kind == IncomeTaxLineKind::LossNotDeducted));

        input.losses[0].ownership_change = Some(OwnershipChange::PermissionGranted);
        let permitted = compute_income_tax(2027, CHART_B, &chart, &base, &input, None).unwrap();
        assert_eq!(permitted.losses_used, "4040.00");
        assert_eq!(permitted.taxable_income, "55960.00");

        // Each loss year is answered separately: one forfeited, one deducted.
        let mixed = compute_income_tax(
            2027,
            CHART_B,
            &chart,
            &base,
            &IncomeTaxInput {
                losses: vec![
                    IncomeTaxLossInput {
                        year: 2024,
                        amount: money("1000.00"),
                        ownership_change: Some(OwnershipChange::Forfeited),
                    },
                    IncomeTaxLossInput {
                        year: 2026,
                        amount: money("2000.00"),
                        ownership_change: Some(OwnershipChange::None),
                    },
                ],
                ..IncomeTaxInput::default()
            },
            None,
        )
        .unwrap();
        assert_eq!(mixed.losses_used, "2000.00");
        assert_eq!(mixed.taxable_income, "58000.00");
    }

    #[test]
    fn an_expired_loss_is_refused_and_a_tax_free_income_input_is_deducted() {
        let chart = chart_b();
        let expired = compute_income_tax(
            2027,
            CHART_B,
            &chart,
            &signed(&[("3020", "-60000.00"), ("8900", "0.00")]),
            &IncomeTaxInput {
                losses: vec![IncomeTaxLossInput {
                    year: 2016,
                    amount: money("100.00"),
                    ownership_change: Some(OwnershipChange::None),
                }],
                ..IncomeTaxInput::default()
            },
            None,
        )
        .unwrap_err();
        assert_eq!(expired.error_code(), "INCOME_TAX_INVALID");
        assert!(expired.to_string().contains("expired"), "{expired}");

        let tax = compute_income_tax(
            2026,
            CHART_B,
            &chart,
            &signed(&[("3020", "-1000.00"), ("8900", "100.00"), ("8000", "-10.00")]),
            &IncomeTaxInput {
                differences: vec![IncomeTaxDifferenceInput {
                    kind: IncomeTaxDifferenceKind::TaxFreeIncome,
                    amount: money("10.00"),
                    account: Some(AccountId::new("8000").unwrap()),
                    reason: "Tax-refund credit interest (VKL 37 §)".into(),
                }],
                ..IncomeTaxInput::default()
            },
            None,
        )
        .unwrap();
        assert_eq!(tax.profit_for_year, "910.00");
        assert_eq!(tax.taxable_income, "1000.00");
    }

    #[test]
    fn a_hand_booked_tax_entry_is_compared_and_not_proposed_again() {
        let chart = chart_b();
        // 11 400 prepayments + 500 hand-booked tax = 11 900 booked; computed 12 072.
        let mut booked = t1_signed();
        booked.insert("8900".into(), "11900.00".parse().unwrap());
        let tax = compute_income_tax(
            2026,
            CHART_B,
            &chart,
            &booked,
            &t1_input(),
            Some(Decimal::from(500)),
        )
        .unwrap();
        assert!(tax.proposed_entry.is_none());
        let hand = tax.hand_booked.expect("compared to the hand entry");
        assert_eq!(hand.booked_tax, "11900.00");
        assert_eq!(hand.difference, "172.00");
        assert_eq!(tax.prepayments, "11400.00");
        assert!(hand.message.contains("did not book a second"));
    }

    #[test]
    fn rounding_is_half_up_to_the_cent_and_named_as_an_assumption() {
        let chart = chart_b();
        // 1 000.03 - 1 000.00 prepayments? taxable 0.03 x 18 % = 0.0054 -> 0.01.
        let tax = compute_income_tax(
            2027,
            CHART_B,
            &chart,
            &signed(&[("3020", "-0.03"), ("8900", "0.00")]),
            &IncomeTaxInput::default(),
            None,
        )
        .unwrap();
        assert_eq!(tax.tax, "0.01");
        assert_eq!(tax.rounding.rule, "round-half-up-to-cent");
        assert_eq!(tax.rounding.status, RuleStatus::Assumption);
        assert!(!tax.rounding.description.is_empty());
    }

    #[test]
    fn investment_impairment_account_is_asked_about_not_assumed_non_deductible() {
        let chart = chart_b();
        let base = signed(&[("3020", "-10000.00"), ("8360", "1000.00")]);
        let error = compute_income_tax(
            2026,
            CHART_B,
            &chart,
            &base,
            &IncomeTaxInput::default(),
            None,
        )
        .unwrap_err();
        assert_eq!(error.error_code(), "INCOME_TAX_INPUT_REQUIRED");
        assert!(error.to_string().contains("8360"), "{error}");
        let deductible = compute_income_tax(
            2026,
            CHART_B,
            &chart,
            &base,
            &IncomeTaxInput {
                differences: vec![IncomeTaxDifferenceInput {
                    kind: IncomeTaxDifferenceKind::NonDeductible,
                    amount: money("0.00"),
                    account: Some(AccountId::new("8360").unwrap()),
                    reason: "Qualifying deductible impairment".into(),
                }],
                ..IncomeTaxInput::default()
            },
            None,
        )
        .unwrap();
        assert_eq!(deductible.taxable_income, "9000.00");
        assert_eq!(deductible.tax, "1800.00");
    }

    #[test]
    fn every_financial_income_account_of_chart_b_asks_for_its_tax_free_part() {
        // 8050 is interest from group companies, taxable like any interest there.
        let asked: Vec<&str> = chart_account_rules(CHART_B)
            .unwrap()
            .general_accounts
            .iter()
            .map(|rule| rule.account.as_str())
            .collect();
        for account in chart_b() {
            let id = account.id.as_str();
            if account.kind == AccountKind::Income && id.starts_with("80") && id != "8050" {
                assert!(asked.contains(&id), "{id} is not asked about");
            }
        }
    }

    #[test]
    fn bundled_tax_rules_and_chart_account_rules_parse_and_validate() {
        assert_eq!(income_tax_rules_version(), "2026-12-28");
        let rules = rules_document();
        validate_rules(rules).unwrap();
        assert!(chart_account_rules(CHART_A).is_some());
        let b = chart_account_rules(CHART_B).unwrap();
        assert!(b.supports_computed_entry());
        assert_eq!(b.tax_liability_account.as_deref(), Some("2761"));
        assert_eq!(b.tax_receivable_account.as_deref(), Some("1751"));
    }
}
