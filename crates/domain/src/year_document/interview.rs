//! The year-end interview catalogue. The filesystem and revision clock belong
//! to process; this module decides what the current evidence can establish.

use std::collections::{BTreeMap, BTreeSet};

use aggountant_model::{BusinessId, Date};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub use super::equity::{equity_row, EquityBooks, EquityMovement, EquityPeriod};
use super::{
    format_eur_unit, parse_amount, DocumentComparisonKind, StatementRow, Statements, YearDocument,
};
use crate::{DepreciationLine, DomainError};

/// One question of the interview. The stored key is the variant's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Question {
    OpeningBalances,
    Company,
    People,
    Staff,
    SpecialCases,
    Exceptional,
    Accounting,
    Management,
    InterestedParties,
    OwnShares,
    Group,
    Revaluation,
    Commitments,
    Collateral,
    Loans,
    Maturity,
    EquityMovements,
    GoingConcern,
    AfterPeriod,
    OtherInformation,
    CapitalLoss,
    Proposal,
}

impl Question {
    /// The order they are asked in. A question that depends on another answer
    /// comes after it, because the answers in force are collected in this order.
    pub const ORDER: [Self; 22] = [
        Self::OpeningBalances,
        Self::Company,
        Self::People,
        Self::Staff,
        Self::SpecialCases,
        Self::Exceptional,
        Self::Accounting,
        Self::Management,
        Self::InterestedParties,
        Self::OwnShares,
        Self::Group,
        Self::Revaluation,
        Self::Commitments,
        Self::Collateral,
        Self::Loans,
        Self::Maturity,
        Self::EquityMovements,
        Self::GoingConcern,
        Self::AfterPeriod,
        Self::OtherInformation,
        Self::CapitalLoss,
        Self::Proposal,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::OpeningBalances => "opening_balances",
            Self::Company => "company",
            Self::People => "people",
            Self::Staff => "staff",
            Self::SpecialCases => "special_cases",
            Self::Exceptional => "exceptional",
            Self::Accounting => "accounting",
            Self::Management => "management",
            Self::InterestedParties => "interested_parties",
            Self::OwnShares => "own_shares",
            Self::Group => "group",
            Self::Revaluation => "revaluation",
            Self::Commitments => "commitments",
            Self::Collateral => "collateral",
            Self::Loans => "loans",
            Self::Maturity => "maturity",
            Self::EquityMovements => "equity_movements",
            Self::GoingConcern => "going_concern",
            Self::AfterPeriod => "after_period",
            Self::OtherInformation => "other_information",
            Self::CapitalLoss => "capital_loss",
            Self::Proposal => "proposal",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rules {
    Micro,
    Small,
}

/// The vouchers that bring in opening balances from another system during the
/// fiscal year. Empty says the books contain none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningBalances {
    pub vouchers: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Company {
    pub name: String,
    pub business_id: String,
    pub domicile: String,
    pub private_oy: bool,
    /// A micro company may follow the small-company rules instead.
    #[serde(default)]
    pub prefer_small_rules: bool,
}

/// An officeholder. No `since` means from before the fiscal year, no `until`
/// that the person still holds the office.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Person {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Date>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Date>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Auditor {
    None,
    Firm { name: String },
    Individual { name: String, deputy: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct People {
    pub board: Vec<Person>,
    pub deputies: Vec<Person>,
    /// Everyone who held the office; an empty list says there is none.
    pub managing_directors: Vec<Person>,
    pub auditor: Auditor,
    pub articles_require_audit: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Staff {
    pub current: String,
    pub previous: Option<String>,
}

/// What rarely happens. The owner is shown a plain sentence for each; a named
/// case opens its own question or is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecialCase {
    Exceptional,
    Management,
    InterestedParties,
    OwnShares,
    Group,
    Derivatives,
    Continuity,
    UnusualMethod,
    DueAfterYear,
    OtherInformation,
    OtherFramework,
}

impl SpecialCase {
    pub fn key(self) -> &'static str {
        match self {
            Self::Exceptional => "exceptional",
            Self::Management => "management",
            Self::InterestedParties => "interested_parties",
            Self::OwnShares => "own_shares",
            Self::Group => "group",
            Self::Derivatives => "derivatives",
            Self::Continuity => "continuity",
            Self::UnusualMethod => "unusual_method",
            Self::DueAfterYear => "due_after_year",
            Self::OtherInformation => "other_information",
            Self::OtherFramework => "other_framework",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecialCases {
    /// The cases the owner named; an empty list is "none of these".
    pub apply: Vec<SpecialCase>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Disclosure {
    None,
    Disclose { text: String },
}

/// A disclosure the question has already established is needed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wording {
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accounting {
    /// How the depreciation the user booked themselves was calculated.
    pub own_depreciation: Disclosure,
    /// What else was done differently from what the draft states.
    pub deviations: Disclosure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    #[serde(deserialize_with = "Option::<Parent>::deserialize")]
    pub parent: Option<Parent>,
    pub consolidated_statements: bool,
    /// Its main business is owning securities and it has significant influence
    /// in another company, which always requires an auditor.
    pub securities_holding_company: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parent {
    pub name: String,
    pub domicile: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AfterPeriod {
    pub through: Date,
    pub events: Disclosure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoingConcern {
    pub continues: bool,
    pub grounds: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commitments {
    pub payments: Vec<Commitment>,
    pub arrangements: Disclosure,
    pub uninsured_pensions: Disclosure,
    pub collateral_given: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commitment {
    /// In the note's words, for example "Leasingsopimukset".
    pub description: String,
    pub remaining: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollateralGiven {
    pub items: Vec<Collateral>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Collateral {
    pub kind: SecurityKind,
    pub value: String,
    pub obligation: String,
    pub basis: String,
    pub for_party: SecuredParty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecuredParty {
    Own,
    Group,
    Associate,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecurityKind {
    Pledge,
    PropertyMortgage,
    BusinessMortgage,
    VehicleMortgage,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Management {
    pub loans: Vec<ManagementLoan>,
    /// Whether someone else also owes the company money on the same row.
    pub other_borrowers: bool,
    /// Guarantees, collateral and pension commitments given for them.
    pub guarantees_and_pensions: Disclosure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManagementLoan {
    pub body: ManagementBody,
    pub opening: String,
    pub increases: String,
    pub repayments: String,
    pub closing: String,
    pub terms: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManagementBody {
    Board,
    ManagingDirector,
    Equivalent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Loans {
    pub repayments: Vec<Repayment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repayment {
    pub due: Date,
    pub amount: String,
}

/// The owner has checked the due-date classification the program derived from
/// the accounts and the evidenced maturity rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaturityCheck {
    pub confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EquityMovements {
    pub explanations: Vec<EquityExplanation>,
    /// Gross pre-move movements when the owner knows both increases and
    /// decreases happened before the books were moved here. Each entry's net
    /// must equal the movement it explains.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_move: Vec<BeforeMoveEquity>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeforeMoveEquity {
    /// The movement id as the question lists it.
    pub movement: String,
    pub increases: String,
    pub decreases: String,
    pub reason: EquityReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EquityExplanation {
    /// The movement's id as the question lists it.
    pub movement: String,
    pub reason: EquityReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EquityReason {
    Dividend,
    CapitalReturn,
    Investment,
    /// The balance the books were opened with when they were moved here.
    OpeningBalance,
    ErrorCorrection {
        text: String,
    },
    Other {
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Proposal {
    Retain,
    Dividend {
        amount: String,
        /// The number of shares, when the proposal also states an amount per share.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shares: Option<u64>,
        /// What the articles or an agreement keep from being distributed.
        restrictions: String,
        solvent_after: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapitalLoss {
    pub qualifying_capital_loans: String,
    pub prudent_excess_value: String,
    pub explanation: String,
    pub notice_date: Option<Date>,
    pub public_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "key",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Answer {
    OpeningBalances(OpeningBalances),
    Company(Company),
    People(People),
    Staff(Staff),
    SpecialCases(SpecialCases),
    Exceptional(Wording),
    Accounting(Accounting),
    Management(Management),
    InterestedParties(Disclosure),
    OwnShares(Wording),
    Group(Group),
    Revaluation(Wording),
    Commitments(Commitments),
    Collateral(CollateralGiven),
    Loans(Loans),
    Maturity(MaturityCheck),
    EquityMovements(EquityMovements),
    GoingConcern(GoingConcern),
    AfterPeriod(AfterPeriod),
    OtherInformation(Wording),
    CapitalLoss(CapitalLoss),
    Proposal(Proposal),
}

impl Answer {
    pub fn key(&self) -> Question {
        match self {
            Self::OpeningBalances(_) => Question::OpeningBalances,
            Self::Company(_) => Question::Company,
            Self::People(_) => Question::People,
            Self::Staff(_) => Question::Staff,
            Self::SpecialCases(_) => Question::SpecialCases,
            Self::Exceptional(_) => Question::Exceptional,
            Self::Accounting(_) => Question::Accounting,
            Self::Management(_) => Question::Management,
            Self::InterestedParties(_) => Question::InterestedParties,
            Self::OwnShares(_) => Question::OwnShares,
            Self::Group(_) => Question::Group,
            Self::Revaluation(_) => Question::Revaluation,
            Self::Commitments(_) => Question::Commitments,
            Self::Collateral(_) => Question::Collateral,
            Self::Loans(_) => Question::Loans,
            Self::Maturity(_) => Question::Maturity,
            Self::EquityMovements(_) => Question::EquityMovements,
            Self::GoingConcern(_) => Question::GoingConcern,
            Self::AfterPeriod(_) => Question::AfterPeriod,
            Self::OtherInformation(_) => Question::OtherInformation,
            Self::CapitalLoss(_) => Question::CapitalLoss,
            Self::Proposal(_) => Question::Proposal,
        }
    }
}

pub type Answers = BTreeMap<Question, Answer>;

/// One disclosure in the decree's terms. `question` is absent when the program
/// derived it from the books alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub title: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<NoteTable>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<Question>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteTable {
    pub columns: Vec<String>,
    pub rows: Vec<NoteTableRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteTableRow {
    pub label: String,
    pub total: bool,
    /// One formatted amount per column; `None` when the books do not have it.
    pub values: Vec<Option<String>>,
}

/// The decree's order (PMA 1:1, 3:1–13), then the Companies Act bridge and the
/// board's proposal.
const NOTE_ORDER: [&str; 20] = [
    "framework",
    "depreciation",
    "accounting-policies",
    "going-concern",
    "exceptional-items",
    "subsequent-events",
    "revaluations",
    "debt-after-five-years",
    "collateral",
    "commitments",
    "off-balance-arrangements",
    "uninsured-pensions",
    "parent",
    "management",
    "interested-parties",
    "staff",
    "own-shares",
    "other-information",
    "equity",
    "capital-loss",
];

pub fn sort_notes(notes: &mut [Note]) {
    notes.sort_by_key(|note| {
        NOTE_ORDER
            .iter()
            .position(|id| *id == note.id)
            .unwrap_or(NOTE_ORDER.len())
    });
}

#[derive(Debug, Clone, Serialize)]
pub struct InterviewIssue {
    pub key: Question,
    pub unsupported: bool,
    pub message: String,
}

impl InterviewIssue {
    pub(super) fn invalid(key: Question, message: impl Into<String>) -> Self {
        Self {
            key,
            unsupported: false,
            message: message.into(),
        }
    }
    fn unsupported(key: Question, message: impl Into<String>) -> Self {
        Self {
            key,
            unsupported: true,
            message: message.into(),
        }
    }
}

/// One fiscal period's size figures. `scaled_turnover` is present when the
/// period is not twelve months: the limits are yearly, so a class that depends
/// on whether the turnover is scaled is not decided here.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SizeFigures {
    assets: Decimal,
    turnover: Decimal,
    scaled_turnover: Option<Decimal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Over {
    Yes,
    No,
    NeedsStaff,
    /// The answer depends on how a period of another length is compared.
    PeriodLength,
}

/// Whether more than one of the three limits is strictly exceeded.
fn over(figures: &SizeFigures, staff: Option<Decimal>, limits: (i64, i64, i64)) -> Over {
    let decide = |turnover: Decimal| {
        let count = |staff_exceeds: bool| {
            u8::from(figures.assets > Decimal::from(limits.0))
                + u8::from(turnover > Decimal::from(limits.1))
                + u8::from(staff_exceeds)
                > 1
        };
        match staff {
            Some(n) => Some(count(n > Decimal::from(limits.2))),
            None => (count(false) == count(true)).then(|| count(true)),
        }
    };
    let raw = decide(figures.turnover);
    match (raw, figures.scaled_turnover.map(decide)) {
        (Some(true), None | Some(Some(true))) => Over::Yes,
        (Some(false), None | Some(Some(false))) => Over::No,
        (Some(_), Some(Some(_))) => Over::PeriodLength,
        _ => Over::NeedsStaff,
    }
}

const MICRO: (i64, i64, i64) = (450_000, 900_000, 10);
const SMALL: (i64, i64, i64) = (7_500_000, 15_000_000, 50);
const AUDIT: (i64, i64, i64) = (100_000, 200_000, 3);

/// The largest single entry on the other operating expenses, as a lead to an
/// exceptional item.
#[derive(Debug, Clone, Serialize)]
pub struct LargestExpense {
    #[serde(serialize_with = "super::equity::amount_text")]
    pub amount: Decimal,
    pub date: Date,
    pub description: String,
}

/// A voucher that changes equity and may therefore bring in opening balances.
/// The program cannot tell; the question lists these for the owner.
#[derive(Debug, Clone)]
pub struct OpeningCandidate {
    pub number: u64,
    pub date: Date,
    pub description: String,
}

pub struct InterviewContext<'a> {
    pub doc: &'a YearDocument,
    pub statements: Option<&'a Statements>,
    pub start: Date,
    pub end: Date,
    pub today: Date,
    pub equity: Option<&'a EquityBooks>,
    pub loan_activity: Option<&'a LoanActivity>,
    /// The depreciation the close computes, without the assets whose
    /// depreciation the user books themselves.
    pub depreciation: &'a [DepreciationLine],
    pub largest_expense: Option<&'a LargestExpense>,
    /// Voucher numbers in the closing year, for validating an opening-voucher answer.
    pub voucher_numbers: &'a [u64],
    /// Vouchers of the year that change equity: an opening does, so without any
    /// there is nothing to ask.
    pub opening_candidates: &'a [OpeningCandidate],
    /// True when the books themselves already mark the opening vouchers (or the
    /// fiscal year opens from an `OpeningBalance`), so the question is not needed.
    pub books_mark_opening: bool,
}

/// Separate gross changes so a loan repaid during the period cannot disappear
/// from the interview when both its opening and closing balances are zero.
#[derive(Debug, Serialize)]
pub struct LoanActivity {
    /// Loan receivables at the start of the fiscal year (previous statements, or
    /// zero in the first year).
    pub opening: String,
    /// Known gross increases and repayments after the opening position.
    pub debit: String,
    pub credit: String,
    /// Net change brought in by an opening voucher compared with the start.
    pub pre_move: String,
    /// True when current-year opening vouchers exist; what happened before the
    /// move inside the fiscal year is then asked from the owner.
    pub before_move: bool,
    pub fingerprint: String,
}

pub fn is_loan_receivable_account(account: &str) -> bool {
    crate::statements::pma_account_in_row(account, "BS-A-BII4")
}

pub fn is_other_expense_account(account: &str) -> bool {
    crate::statements::pma_account_in_row(account, "IS-8")
}

fn find<'a>(rows: &'a [StatementRow], key: &str) -> Option<&'a StatementRow> {
    rows.iter().find(|row| row.row_id == key)
}

fn row_amount(rows: &[StatementRow], key: &str) -> Result<Decimal, DomainError> {
    find(rows, key)
        .map(|row| parse_amount(&row.amount, key))
        .transpose()
        .map(Option::unwrap_or_default)
}

fn decimal(value: &str, scale: usize) -> Option<Decimal> {
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    let (whole, fraction) = unsigned
        .split_once('.')
        .map_or((unsigned, None), |(a, b)| (a, Some(b)));
    if whole.is_empty()
        || !whole.bytes().all(|c| c.is_ascii_digit())
        || fraction.is_some_and(|s| {
            s.is_empty() || s.len() > scale || !s.bytes().all(|c| c.is_ascii_digit())
        })
    {
        return None;
    }
    Decimal::from_str_exact(value).ok()
}

fn valid_text(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(|c| c.is_control() && c != '\n')
}

fn date(year: i32, month: u8, day: u8) -> Date {
    Date::parse(&format!("{year:04}-{month:02}-{day:02}")).expect("fixed calendar date")
}

/// `None` for a twelve-month period, otherwise its length in days.
fn odd_length_days(start: Date, end: Date) -> Option<i64> {
    let next = end.inner().tomorrow().ok()?;
    let year_later = start.inner().checked_add(jiff::Span::new().years(1)).ok()?;
    (next != year_later)
        .then(|| start.inner().until(next).ok())
        .flatten()
        .map(|span| i64::from(span.get_days()))
}

impl InterviewContext<'_> {
    pub(super) fn previous(&self) -> Option<&crate::statements::ComparisonFigures> {
        match self.statements?.comparison.as_ref()? {
            crate::StatementComparison::FirstFiscalYear { .. } => None,
            crate::StatementComparison::Entered(f)
            | crate::StatementComparison::Sealed(f)
            | crate::StatementComparison::Reclassified(f) => Some(f),
        }
    }

    pub(super) fn first(&self) -> bool {
        self.doc.comparison.kind == DocumentComparisonKind::FirstFiscalYear
    }

    fn previous_period(&self) -> Option<(Date, Date)> {
        let p = self.previous()?;
        Some(p.period.map_or_else(
            || (date(p.fiscal_year, 1, 1), date(p.fiscal_year, 12, 31)),
            |p| (p.start, p.end),
        ))
    }

    fn size_figures(
        rows: &[StatementRow],
        assets: &str,
        (start, end): (Date, Date),
    ) -> Result<SizeFigures, DomainError> {
        let turnover = row_amount(rows, "IS-1")?;
        Ok(SizeFigures {
            assets: parse_amount(assets, "BS-A")?,
            turnover,
            scaled_turnover: odd_length_days(start, end)
                .map(|days| turnover * Decimal::from(365) / Decimal::from(days)),
        })
    }

    /// The closing period and, unless this is the first one, the period before.
    fn figures(&self) -> Result<Option<(SizeFigures, Option<SizeFigures>)>, DomainError> {
        let Some(s) = self.statements else {
            return Ok(None);
        };
        let closing = Self::size_figures(&s.income, &s.assets_total, (self.start, self.end))?;
        let prior = self
            .previous()
            .zip(self.previous_period())
            .map(|(p, period)| Self::size_figures(&p.income, &p.assets_total, period))
            .transpose()?;
        Ok(Some((closing, prior)))
    }

    pub(super) fn income(&self, key: &str) -> Result<Decimal, DomainError> {
        self.statements
            .map(|s| row_amount(&s.income, key))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    pub(super) fn previous_income(&self, key: &str) -> Result<Decimal, DomainError> {
        self.previous()
            .map(|p| row_amount(&p.income, key))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    pub(super) fn current_balance(&self, key: &str) -> Result<Decimal, DomainError> {
        self.statements
            .map(|s| row_amount(&s.balance, key))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    pub(super) fn previous_balance(&self, key: &str) -> Result<Decimal, DomainError> {
        self.previous()
            .map(|p| row_amount(&p.balance, key))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    /// The long-term and current parts of all liabilities, when the accounts
    /// establish them.
    pub(super) fn liabilities(&self) -> Option<(Decimal, Decimal)> {
        let statements = self.statements?;
        let row = find(&statements.balance, "BS-LD")?;
        if let Some(supplement) = statements.maturity.as_ref() {
            if let Some(scheduled) = supplement.rows.iter().find(|row| {
                row.period == crate::statements::MaturityPeriod::Current && row.row_id == "BS-LD"
            }) {
                let long = decimal(&scheduled.long_term, 2)?;
                let total = decimal(&row.amount, 2)?;
                let short = total - long;
                if long >= Decimal::ZERO && short >= Decimal::ZERO {
                    return Some((long, short));
                }
            }
        }
        let part = row.presentation.as_ref()?;
        Some((
            decimal(part.long_term.as_deref()?, 2)?,
            decimal(part.short_term.as_deref()?, 2)?,
        ))
    }

    /// Depreciation the user booked themselves: what the income statement has
    /// beyond the lines the close computed.
    pub(super) fn own_depreciation(&self) -> Result<Decimal, DomainError> {
        let computed: Decimal = self
            .depreciation
            .iter()
            .filter(|line| {
                crate::statements::pma_account_in_row(line.expense_account.as_str(), "IS-7a")
            })
            .map(|line| line.amount.amount())
            .sum();
        Ok(if self.statements.is_some() {
            self.income("IS-7a")? - computed
        } else {
            Decimal::ZERO
        })
    }

    pub(super) fn has_loan_receivables(&self) -> Result<bool, DomainError> {
        Ok(!self.current_balance("BS-A-BII4")?.is_zero()
            || !self.previous_balance("BS-A-BII4")?.is_zero()
            || self
                .loan_activity
                .is_some_and(|a| [&a.debit, &a.credit].iter().any(|v| v.as_str() != "0")))
    }

    pub(super) fn negative_equity(&self) -> Result<bool, DomainError> {
        Ok(self.current_balance("BS-LA")? < Decimal::ZERO)
    }

    pub(super) fn named(&self, case: SpecialCase, active: &Answers) -> bool {
        matches!(active.get(&Question::SpecialCases), Some(Answer::SpecialCases(a)) if a.apply.contains(&case))
    }

    /// Every receivable and liability is shown as due within a year, so one
    /// rare case replaces a separate check of the due dates.
    pub fn everything_is_current(&self) -> bool {
        self.doc.points.iter().any(|p| p.key == "maturity-check")
            && !self
                .doc
                .points
                .iter()
                .any(|p| p.key.starts_with("maturity-split:"))
            && !self.doc.balance.iter().any(|row| {
                row.maturity == Some(super::MaturityPart::LongTerm)
                    && [&row.current, &row.previous]
                        .into_iter()
                        .flatten()
                        .any(|amount| amount != "0,00")
            })
    }

    /// The rare cases this company's owner reads. A case whose own question the
    /// books already raise is left out.
    pub(super) fn special_cases(&self) -> Result<Vec<SpecialCase>, DomainError> {
        let mut cases = vec![SpecialCase::Exceptional];
        if !self.has_loan_receivables()? {
            cases.push(SpecialCase::Management);
        }
        cases.extend([
            SpecialCase::InterestedParties,
            SpecialCase::OwnShares,
            SpecialCase::Group,
            SpecialCase::Derivatives,
            SpecialCase::UnusualMethod,
        ]);
        if self.everything_is_current() {
            cases.push(SpecialCase::DueAfterYear);
        }
        if !self.negative_equity()? {
            cases.push(SpecialCase::Continuity);
        }
        // Read from the figures alone, so that recording the headcount does not
        // change the list the owner already answered.
        if !matches!(self.rules(&Answers::new()), Ok(Some(Rules::Micro))) {
            cases.extend([SpecialCase::OtherInformation, SpecialCase::OtherFramework]);
        }
        Ok(cases)
    }

    /// Only facts pertinent to the question are captured, so that a changed
    /// figure reopens the answers that relied on it and no others.
    pub fn dependencies(&self, q: Question, active: &Answers) -> Result<Value, DomainError> {
        let rows = |keys: &[&str]| -> Result<Vec<[String; 2]>, DomainError> {
            keys.iter()
                .map(|key| {
                    Ok([
                        self.current_balance(key)?.normalize().to_string(),
                        self.previous_balance(key)?.normalize().to_string(),
                    ])
                })
                .collect()
        };
        let facts = match q {
            Question::OpeningBalances => json!((self.voucher_numbers, self.books_mark_opening)),
            Question::Company
            | Question::People
            | Question::Exceptional
            | Question::OwnShares
            | Question::Group
            | Question::Commitments
            | Question::OtherInformation => Value::Null,
            Question::Staff => json!((
                self.first(),
                self.previous_period(),
                self.income("IS-6a")?.is_zero(),
                self.previous_income("IS-6a")?.is_zero()
            )),
            Question::SpecialCases => {
                json!((self.special_cases()?, self.largest_expense))
            }
            Question::Accounting => json!((
                self.depreciation,
                self.own_depreciation()?.normalize().to_string(),
                rows(&["BS-A-BI"])?,
                self.named(SpecialCase::UnusualMethod, active)
            )),
            Question::Management => json!((rows(&["BS-A-BII4"])?, self.loan_activity)),
            Question::InterestedParties => json!((
                rows(&["BS-LD-subordinated"])?,
                self.named(SpecialCase::InterestedParties, active)
            )),
            Question::Revaluation => json!(rows(&["BS-LAIII"])?),
            Question::Collateral => json!(rows(&["BS-LD3"])?),
            Question::Loans => json!((
                rows(&["BS-LD"])?,
                self.liabilities().map(|(long, _)| long.to_string())
            )),
            Question::Maturity => json!(self
                .doc
                .points
                .iter()
                .find(|p| p.key == "maturity-check")
                .map(|p| p.detail.clone())),
            Question::EquityMovements => json!(self.equity.map(|e| &e.current)),
            Question::GoingConcern => json!(rows(&["BS-LA"])?),
            Question::AfterPeriod => json!(self.today),
            Question::CapitalLoss => {
                json!(rows(&["BS-LA", "BS-LB1", "BS-LB2", "BS-LD-subordinated"])?)
            }
            Question::Proposal => json!((
                rows(&[
                    "BS-A-AI1", "BS-A-BIV", "BS-L", "BS-LA", "BS-LAIV1", "BS-LAIV5", "BS-LAV",
                    "BS-LAVI", "BS-LD",
                ])?,
                self.equity.map(|e| &e.current),
                // Solvency after the dividend is judged with what is known when
                // signing. "Nothing happened" and an expired check are the same
                // here, so that the daily check does not reopen the proposal.
                match active.get(&Question::AfterPeriod) {
                    Some(Answer::AfterPeriod(AfterPeriod {
                        events: Disclosure::Disclose { text },
                        ..
                    })) => Some(text),
                    _ => None,
                }
            )),
        };
        Ok(json!((self.start, self.end, facts)))
    }

    /// Whether it is still open which vouchers are opening balances. Gross
    /// movements would then present an opening as an event of the year.
    pub(super) fn opening_open(&self, active: &Answers) -> Result<bool, DomainError> {
        Ok(self.applies(Question::OpeningBalances, active)?
            && !active.contains_key(&Question::OpeningBalances))
    }

    /// Whether the year's movements cannot be told yet: which vouchers are openings
    /// is open, or an opening came in during the year and the previous year's
    /// figures it is compared with are missing. Counting from zero would then
    /// present the whole opening as a change.
    pub(super) fn movements_open(&self, active: &Answers) -> Result<bool, DomainError> {
        let before_move = self.loan_activity.is_some_and(|a| a.before_move)
            || self
                .equity
                .is_some_and(|e| e.current.movements.iter().any(|m| m.before_move));
        Ok(self.opening_open(active)?
            || (before_move && self.doc.comparison.kind == super::DocumentComparisonKind::Missing))
    }

    pub fn applies(&self, q: Question, active: &Answers) -> Result<bool, DomainError> {
        let named = |case| self.named(case, active);
        Ok(match q {
            Question::OpeningBalances => {
                !self.books_mark_opening
                    && !self.opening_candidates.is_empty()
                    // Asked from the first draft on, before the previous year's
                    // figures are given: until then the year's events are not known.
                    && !matches!(
                        self.doc.comparison.kind,
                        super::DocumentComparisonKind::Sealed
                            | super::DocumentComparisonKind::Reclassified
                    )
            }
            Question::Company
            | Question::People
            | Question::Staff
            | Question::SpecialCases
            | Question::Commitments
            | Question::AfterPeriod => true,
            Question::Exceptional => named(SpecialCase::Exceptional),
            Question::Accounting => {
                named(SpecialCase::UnusualMethod)
                    || !self.depreciation.is_empty()
                    || !self.own_depreciation()?.is_zero()
                    || !self.current_balance("BS-A-BI")?.is_zero()
            }
            Question::Management => {
                named(SpecialCase::Management) || self.has_loan_receivables()?
            }
            Question::InterestedParties => {
                named(SpecialCase::InterestedParties)
                    || !self.current_balance("BS-LD-subordinated")?.is_zero()
            }
            Question::OwnShares => named(SpecialCase::OwnShares),
            Question::Group => named(SpecialCase::Group),
            Question::Revaluation => {
                !self.current_balance("BS-LAIII")?.is_zero()
                    || !self.previous_balance("BS-LAIII")?.is_zero()
                    || self
                        .equity
                        .is_some_and(|e| e.current.movements.iter().any(|m| m.row_id == "BS-LAIII"))
            }
            Question::Collateral => {
                !self.current_balance("BS-LD3")?.is_zero()
                    || matches!(active.get(&Question::Commitments), Some(Answer::Commitments(c)) if c.collateral_given)
            }
            Question::Loans => self.liabilities().is_some_and(|(long, _)| !long.is_zero()),
            Question::Maturity => {
                self.doc.points.iter().any(|p| p.key == "maturity-check")
                    && !self.everything_is_current()
            }
            Question::EquityMovements => {
                !self.movements_open(active)?
                    && self.equity.is_some_and(|e| !e.current.movements.is_empty())
            }
            Question::GoingConcern => named(SpecialCase::Continuity) || self.negative_equity()?,
            Question::OtherInformation => named(SpecialCase::OtherInformation),
            Question::CapitalLoss => self.negative_equity()?,
            Question::Proposal => self.statements.is_some(),
        })
    }

    /// The size class that the figures and headcounts establish, `None` while
    /// something is still missing.
    pub fn rules(&self, active: &Answers) -> Result<Option<Rules>, InterviewIssue> {
        let unsupported = |message| InterviewIssue::unsupported(Question::Staff, message);
        if self.start < date(2025, 1, 1) {
            return Err(unsupported(
                "Ennen 1.1.2025 alkaneen tilikauden kokorajoja ei tueta.",
            ));
        }
        let Some((current, prior)) = self
            .figures()
            .map_err(|_| unsupported("Kokoluokan luvut eivät ole käytettävissä."))?
        else {
            return Ok(None);
        };
        if prior.is_none() && !self.first() {
            return Ok(None);
        }
        if self
            .previous_period()
            .is_some_and(|(_, end)| end.inner().tomorrow().ok() != Some(self.start.inner()))
            || std::iter::once(&current)
                .chain(&prior)
                .any(|p| p.turnover.is_sign_negative() || p.assets.is_sign_negative())
        {
            return Err(unsupported(
                "Kokoluokka ei selviä annetuista tilikausista ja luvuista.",
            ));
        }
        let exceeds = |limits| self.either_over(&current, prior.as_ref(), limits, active);
        match exceeds(SMALL) {
            Over::Yes => return Err(unsupported("Yhtiö ylittää pienyrityksen rajat.")),
            Over::NeedsStaff => return Ok(None),
            Over::PeriodLength => return Err(unsupported(PERIOD_LENGTH)),
            Over::No => {}
        }
        let small = matches!(active.get(&Question::Company), Some(Answer::Company(c)) if c.prefer_small_rules);
        Ok(match exceeds(MICRO) {
            Over::Yes => Some(Rules::Small),
            Over::NeedsStaff => None,
            Over::PeriodLength => return Err(unsupported(PERIOD_LENGTH)),
            Over::No if small => Some(Rules::Small),
            Over::No => Some(Rules::Micro),
        })
    }

    /// Both size classes and the audit exemption fall away when either period
    /// strictly exceeds more than one limit.
    fn either_over(
        &self,
        current: &SizeFigures,
        prior: Option<&SizeFigures>,
        limits: (i64, i64, i64),
        active: &Answers,
    ) -> Over {
        let staff = match active.get(&Question::Staff) {
            Some(Answer::Staff(staff)) => Some(staff),
            _ => None,
        };
        let now = over(current, staff.and_then(|s| decimal(&s.current, 6)), limits);
        let before = prior.map_or(Over::No, |p| {
            over(
                p,
                staff.and_then(|s| decimal(s.previous.as_deref()?, 6)),
                limits,
            )
        });
        [Over::Yes, Over::PeriodLength, Over::NeedsStaff]
            .into_iter()
            .find(|result| now == *result || before == *result)
            .unwrap_or(Over::No)
    }

    /// Whether an auditor must be elected (Auditing Act 2:2). A new company has
    /// no two periods yet; its exemption falls away only when its own figures
    /// already show that the conditions are not met.
    pub(super) fn audit_required(&self, active: &Answers) -> Result<Over, DomainError> {
        if matches!(active.get(&Question::Group), Some(Answer::Group(g)) if g.securities_holding_company)
        {
            return Ok(Over::Yes);
        }
        let Some((current, prior)) = self.figures()? else {
            return Ok(Over::NeedsStaff);
        };
        if prior.is_none() && !self.first() {
            return Ok(Over::NeedsStaff);
        }
        Ok(self.either_over(&current, prior.as_ref(), AUDIT, active))
    }

    /// Free equity and what the result adds to it, or the reason it cannot be
    /// established.
    pub(super) fn free_equity(&self) -> Result<Decimal, DomainError> {
        Ok(self.current_balance("BS-LAIV1")?
            + self.current_balance("BS-LAV")?
            + self.current_balance("BS-LAVI")?)
    }

    pub(super) fn unsupported_equity(&self) -> Result<bool, DomainError> {
        Ok(!self.current_balance("BS-LAIV5")?.is_zero()
            || !self.current_balance("BS-A-AI1")?.is_zero())
    }

    /// What the Companies Act 20:23 calculation adds from the balance sheet.
    pub(super) fn balance_sheet_additions(
        &self,
    ) -> Result<[(&'static str, Decimal); 2], DomainError> {
        Ok([
            ("Poistoero", self.current_balance("BS-LB1")?),
            ("Vapaaehtoiset varaukset", self.current_balance("BS-LB2")?),
        ])
    }

    /// The disclosures the books alone establish, in the decree's terms.
    pub fn derived_notes(&self, active: &Answers) -> Result<Vec<Note>, InterviewIssue> {
        let mut notes = Vec::new();
        notes.extend(self.framework_note(active)?);
        if !self.depreciation.is_empty() {
            notes.push(Note {
                id: "depreciation".into(),
                title: "Suunnitelman mukaiset poistot".into(),
                text: format!(
                    "Suunnitelman mukaiset poistot: {}.",
                    super::questions::depreciation_methods(self.depreciation)
                ),
                table: None,
                question: None,
            });
        }
        notes.extend(self.equity_note(active)?);
        Ok(notes)
    }

    pub fn framework_note(&self, active: &Answers) -> Result<Option<Note>, InterviewIssue> {
        Ok(self.rules(active)?.map(|rules| {
            let rules = match rules {
                Rules::Micro => "mikroyrityssäännösten",
                Rules::Small => "pienyrityssäännösten",
            };
            Note {
                id: "framework".into(),
                title: "Laatimisperusta".into(),
                text: format!("Tilinpäätös on laadittu pien- ja mikroyrityksen tilinpäätöksessä esitettävistä tiedoista annetun valtioneuvoston asetuksen (1753/2015) {rules} mukaisesti."),
                table: None,
                question: None,
            }
        }))
    }

    /// Validate one active answer and produce only the public wording. Error
    /// messages identify the field or rule but never repeat private values.
    pub fn notes(&self, answer: &Answer, active: &Answers) -> Result<Vec<Note>, InterviewIssue> {
        let q = answer.key();
        let invalid = |message| InterviewIssue::invalid(q, message);
        let unsupported = |message| InterviewIssue::unsupported(q, message);
        let figures = |_| invalid("Kirjanpidon tietoa ei voitu tarkistaa. Tee luonnos uudelleen.");
        let money = |v: &str| {
            decimal(v, 2).filter(|n| !n.is_sign_negative() && *n < Decimal::from(1_000_000_000_000_i64)).ok_or_else(|| invalid("Anna euromäärä pisteellä erotettuna desimaalilukuna, enintään kaksi desimaalia. Määrä ei saa olla negatiivinen."))
        };
        let mut notes = Vec::new();
        let mut note = |id: &str, title: &str, text: String| {
            notes.push(Note {
                id: id.into(),
                title: title.into(),
                text,
                table: None,
                question: Some(q),
            })
        };
        let mut wording = |id: &str, title: &str, text: &str| {
            if !valid_text(text) {
                return Err(invalid(
                    "Täydennä liitetiedon teksti. Jos asia ei koske yhtiötä, korjaa vastaus, joka avasi kysymyksen.",
                ));
            }
            note(id, title, text.to_owned());
            Ok(())
        };
        match answer {
            Answer::OpeningBalances(opening) => {
                let mut seen = BTreeSet::new();
                if opening
                    .vouchers
                    .iter()
                    .any(|number| !self.voucher_numbers.contains(number) || !seen.insert(*number))
                {
                    return Err(invalid(
                        "Anna jokainen avaavan tositteen numero kerran tämän tilikauden tositteista.",
                    ));
                }
            }
            Answer::Company(c) => {
                if !valid_text(&c.name)
                    || !valid_text(&c.domicile)
                    || BusinessId::parse(&c.business_id).is_err()
                {
                    return Err(invalid(
                        "Anna virallinen nimi, kotipaikka ja Y-tunnus muodossa 1234567-1.",
                    ));
                }
                if !c.private_oy {
                    return Err(unsupported(
                        "Tämä haastattelu tukee vain yksityistä osakeyhtiötä.",
                    ));
                }
            }
            Answer::People(p) => self.check_people(p, active)?,
            Answer::Staff(staff) => {
                let current = decimal(&staff.current, 6).filter(|v| !v.is_sign_negative()).ok_or_else(|| invalid("Anna tilikauden keskimääräinen työntekijämäärä desimaalina tai nollana."))?;
                if self.first() == staff.previous.is_some()
                    || staff
                        .previous
                        .as_deref()
                        .is_some_and(|v| decimal(v, 6).is_none_or(|n| n.is_sign_negative()))
                {
                    return Err(invalid("Anna myös edellisen tilikauden keskimääräinen työntekijämäärä, paitsi jos kyseessä on ensimmäinen tilikausi."));
                }
                self.rules(active)?;
                note(
                    "staff",
                    "Henkilöstö",
                    format!(
                        "Henkilöstön keskimääräinen lukumäärä tilikauden aikana: {}.",
                        current.normalize().to_string().replace('.', ",")
                    ),
                );
            }
            Answer::SpecialCases(cases) => {
                let mut seen = cases.apply.clone();
                seen.sort_unstable();
                seen.dedup();
                if seen.len() != cases.apply.len() {
                    return Err(invalid("Sama tapaus on annettu kahdesti."));
                }
                if seen.contains(&SpecialCase::Derivatives)
                    || !self.current_balance("BS-LAIV4").map_err(figures)?.is_zero()
                    || !self
                        .previous_balance("BS-LAIV4")
                        .map_err(figures)?
                        .is_zero()
                {
                    return Err(unsupported("Johdannaissopimusten ja käypään arvoon arvostettujen sijoitusten liitetietoja (PMA 3:5) ei tueta."));
                }
                if seen.contains(&SpecialCase::DueAfterYear) {
                    return Err(unsupported("Yli vuoden päästä maksettavan saamisen tai velan osuutta ei voi vielä antaa ohjelmalle. Tase näyttäisi sen lyhytaikaisena."));
                }
                if seen.contains(&SpecialCase::OtherFramework) {
                    return Err(unsupported(
                        "IFRS-tilinpäätöstä ja toimintakertomusta ei tueta.",
                    ));
                }
            }
            Answer::Exceptional(w) => {
                wording("exceptional-items", "Poikkeukselliset erät", &w.text)?;
            }
            Answer::OwnShares(w) => wording("own-shares", "Omat osakkeet", &w.text)?,
            Answer::Revaluation(w) => wording("revaluations", "Arvonkorotusrahasto", &w.text)?,
            Answer::OtherInformation(w) => wording(
                "other-information",
                "Muut oikean ja riittävän kuvan antamiseksi tarpeelliset tiedot",
                &w.text,
            )?,
            Answer::Accounting(a) => {
                let own = self.own_depreciation().map_err(figures)?;
                let mut parts = Vec::new();
                match &a.own_depreciation {
                    Disclosure::None if !own.is_zero() => return Err(invalid("Kirjanpidossa on poistoja, joita ohjelma ei ole laskenut. Kerro, miten ne laskettiin.")),
                    Disclosure::Disclose { .. } if own.is_zero() => return Err(invalid("Ohjelma laski kaikki tilikauden poistot, joten itse kirjattuja poistoja ei ole.")),
                    Disclosure::Disclose { text } => parts.push(text.as_str()),
                    Disclosure::None => {}
                }
                match &a.deviations {
                    Disclosure::None if self.named(SpecialCase::UnusualMethod, active) => return Err(invalid("Harvinaisissa asioissa kerrottiin poikkeavasta laskentatavasta. Kuvaa se tähän tai korjaa aiempi vastaus.")),
                    Disclosure::Disclose { text } => parts.push(text.as_str()),
                    Disclosure::None => {}
                }
                for text in &parts {
                    if !valid_text(text) {
                        return Err(invalid("Täydennä kuvaus laskentatavasta."));
                    }
                }
                if !parts.is_empty() {
                    note(
                        "accounting-policies",
                        "Arvostus- ja jaksotusperiaatteet",
                        parts.join(" "),
                    );
                }
            }
            Answer::InterestedParties(d) => match d {
                Disclosure::None if self.named(SpecialCase::InterestedParties, active) => {
                    return Err(invalid("Harvinaisissa asioissa kerrottiin poikkeavista ehdoista. Kuvaa liiketoimi tähän tai korjaa aiempi vastaus."));
                }
                Disclosure::None => {}
                Disclosure::Disclose { text } => wording(
                    "interested-parties",
                    "Liiketoimet intressitahojen kanssa",
                    text,
                )?,
            },
            Answer::Group(g) => {
                if g.consolidated_statements {
                    return Err(unsupported("Konsernitilinpäätöstä ei tueta."));
                }
                if let Some(parent) = &g.parent {
                    if !valid_text(&parent.name) || !valid_text(&parent.domicile) {
                        return Err(invalid("Anna lähimmän konsernitilinpäätöksen laativan emoyrityksen nimi ja kotipaikka."));
                    }
                    note("parent", "Emoyritys", format!("Yhtiö sisältyy lähimpänä emoyrityksenä toimivan yrityksen {} konsernitilinpäätökseen. Emoyrityksen kotipaikka on {}.", parent.name, parent.domicile));
                }
            }
            Answer::AfterPeriod(p) => {
                if self.today <= self.end {
                    let message = format!(
                        "Tähän kysymykseen voi vastata vasta, kun tilikausi on päättynyt {}.",
                        super::date_fi(self.end)
                    );
                    return Err(InterviewIssue::invalid(q, message));
                }
                if p.through < self.end || p.through != self.today {
                    return Err(invalid(
                        "Tarkista tilikauden jälkeen tapahtuneet asiat tähän päivään asti. Vahvista tämän päivän päivämäärä.",
                    ));
                }
                if let Disclosure::Disclose { text } = &p.events {
                    wording(
                        "subsequent-events",
                        "Tilikauden päättymisen jälkeiset tapahtumat",
                        text,
                    )?;
                }
            }
            Answer::GoingConcern(g) => {
                if !g.continues {
                    return Err(unsupported(
                        "Toiminnan jatkuvuudesta poikkeavaa laatimisperustaa ei tueta.",
                    ));
                }
                wording("going-concern", "Toiminnan jatkuvuus", &g.grounds)?;
            }
            Answer::Commitments(c) => {
                let mut total = Decimal::ZERO;
                let mut items = Vec::new();
                for payment in &c.payments {
                    let amount = money(&payment.remaining)?;
                    if amount.is_zero() || !valid_text(&payment.description) {
                        return Err(invalid("Nimeä sitoumus ja anna siitä vielä maksettava määrä. Jätä luettelosta pois se, mistä ei ole enää maksettavaa."));
                    }
                    total += amount;
                    items.push(format!(
                        "{} {}",
                        payment.description,
                        format_eur_unit(amount)
                    ));
                }
                if !items.is_empty() {
                    note(
                        "commitments",
                        "Taseen ulkopuoliset sitoumukset",
                        format!(
                            "Taseen ulkopuolisten taloudellisten sitoumusten yhteismäärä on {}: {}.",
                            format_eur_unit(total),
                            super::join_fi(&items)
                        ),
                    );
                }
                for (disclosure, id, title) in [
                    (
                        &c.arrangements,
                        "off-balance-arrangements",
                        "Taseen ulkopuoliset järjestelyt",
                    ),
                    (&c.uninsured_pensions, "uninsured-pensions", "Eläkevastuut"),
                ] {
                    if let Disclosure::Disclose { text } = disclosure {
                        if !valid_text(text) {
                            return Err(invalid("Täydennä järjestelyn tai eläkevastuun kuvaus."));
                        }
                        note(id, title, text.clone());
                    }
                }
            }
            Answer::Collateral(c) => {
                if c.items.is_empty()
                    && matches!(active.get(&Question::Commitments), Some(Answer::Commitments(c)) if c.collateral_given)
                {
                    return Err(invalid("Aiemman vastauksen mukaan yhtiö on antanut vakuuden. Erittele se tai korjaa aiempi vastaus."));
                }
                let mut collateral = BTreeMap::<(SecurityKind, SecuredParty), Decimal>::new();
                for security in &c.items {
                    if !valid_text(&security.basis) {
                        return Err(invalid("Kerro vakuuden arvostusperuste."));
                    }
                    let amount = money(&security.value)?.min(money(&security.obligation)?);
                    if amount.is_zero() {
                        return Err(invalid(
                            "Vakuuden ja sen kattaman velvoitteen on oltava positiivisia.",
                        ));
                    }
                    *collateral
                        .entry((security.kind, security.for_party))
                        .or_default() += amount;
                }
                if !collateral.is_empty() {
                    let mut items = Vec::new();
                    for ((kind, party), amount) in &collateral {
                        let kind = match kind {
                            SecurityKind::Pledge => "Pantit",
                            SecurityKind::PropertyMortgage => "Kiinteistökiinnitykset",
                            SecurityKind::BusinessMortgage => "Yrityskiinnitykset",
                            SecurityKind::VehicleMortgage => "Ajoneuvokiinnitykset",
                            SecurityKind::Other => "Muut vakuudet",
                        };
                        let party = match party {
                            SecuredParty::Own => "omasta puolesta",
                            SecuredParty::Group => "konserniyritysten puolesta",
                            SecuredParty::Associate => "omistusyhteysyritysten puolesta",
                            SecuredParty::Other => "muiden puolesta",
                        };
                        items.push(format!("{kind} {party}: {}.", format_eur_unit(*amount)));
                    }
                    if collateral.len() > 1 {
                        let total: Decimal = collateral.values().copied().sum();
                        items.push(format!(
                            "Annetut vakuudet yhteensä {}.",
                            format_eur_unit(total)
                        ));
                    }
                    note("collateral", "Annetut vakuudet", items.join(" "));
                }
            }
            Answer::Management(m) => {
                if self.movements_open(active).map_err(|_| {
                    invalid("Kirjanpidon tietoa ei voitu tarkistaa. Tee luonnos uudelleen.")
                })? && self.has_loan_receivables().unwrap_or(true)
                {
                    return Err(invalid("Vastaa ensin alkusaldoja koskevaan kysymykseen ja anna edellisen tilikauden luvut. Lainojen alkusaldo ja muutokset tarkistetaan niistä."));
                }
                let text = self.management_loans(m)?;
                let mut parts: Vec<&str> = text.iter().map(String::as_str).collect();
                if let Disclosure::Disclose { text } = &m.guarantees_and_pensions {
                    if !valid_text(text) {
                        return Err(invalid("Täydennä johdon vakuuksien tai eläkkeiden kuvaus."));
                    }
                    parts.push(text);
                }
                if parts.is_empty() && self.named(SpecialCase::Management, active) {
                    return Err(invalid("Harvinaisissa asioissa kerrottiin johdon lainasta tai takauksesta. Erittele se tai korjaa aiempi vastaus."));
                }
                if !parts.is_empty() {
                    note(
                        "management",
                        "Lainat ja sitoumukset johdolle",
                        parts.join(" "),
                    );
                }
            }
            Answer::Loans(l) => {
                let (long, _) = self
                    .liabilities()
                    .ok_or_else(|| invalid("Pitkäaikaisten velkojen määrä puuttuu."))?;
                let limit = |years: i64| {
                    self.end
                        .inner()
                        .checked_add(jiff::Span::new().years(years))
                        .map_err(|_| invalid("Velkojen eräpäiväraja ei ole käytettävissä."))
                };
                let (one, five) = (limit(1)?, limit(5)?);
                let mut sum = Decimal::ZERO;
                let mut beyond = Decimal::ZERO;
                for payment in &l.repayments {
                    let amount = money(&payment.amount)?;
                    if payment.due.inner() <= one || amount.is_zero() {
                        return Err(invalid("Ilmoita pitkäaikaisissa veloissa vain positiiviset erät, jotka erääntyvät yli vuoden kuluttua."));
                    }
                    sum += amount;
                    if payment.due.inner() > five {
                        beyond += amount;
                    }
                }
                if sum != long {
                    return Err(invalid(
                        "Maksuaikataulun summa ei täsmää taseen pitkäaikaisiin velkoihin.",
                    ));
                }
                if !beyond.is_zero() {
                    note(
                        "debt-after-five-years",
                        "Yli viiden vuoden kuluttua erääntyvät velat",
                        format!(
                            "Pitkäaikaisista veloista erääntyy yli viiden vuoden kuluttua {}.",
                            format_eur_unit(beyond)
                        ),
                    );
                }
            }
            Answer::Maturity(check) => {
                if !check.confirmed {
                    return Err(invalid(
                        "Vahvista, että luettelo erääntymisistä on oikein. Jos se ei ole, korjaa erääntyminen kirjanpidossa tai anna puuttuva eräpäiväjako ennen vahvistusta.",
                    ));
                }
            }
            Answer::EquityMovements(e) => {
                self.check_equity_explanations(e)?;
                notes.extend(self.equity_note(active)?);
            }
            Answer::Proposal(p) => {
                if self.unsupported_equity().map_err(figures)? {
                    return Err(unsupported("Muiden oman pääoman rahastojen tai aktivoitujen kehittämismenojen jakokelpoisuuden käsittelyä ei tueta."));
                }
                let result = self.current_balance("BS-LAVI").map_err(figures)?;
                let free = self.free_equity().map_err(figures)?;
                let text = match p {
                    Proposal::Retain => {
                        let position = if free > Decimal::ZERO {
                            format!(
                                "Yhtiön vapaa oma pääoma {} on {}.",
                                super::date_fi(self.end),
                                format_eur_unit(free)
                            )
                        } else {
                            format!(
                                "Yhtiöllä ei ole jakokelpoista vapaata omaa pääomaa. Vapaa oma pääoma {} on {}.",
                                super::date_fi(self.end),
                                format_eur_unit(free)
                            )
                        };
                        if result < Decimal::ZERO {
                            format!("{position} Hallitus ehdottaa, että tilikauden tappio {} siirretään edellisten tilikausien voiton (tappion) tilille ja että osinkoa ei jaeta.", format_eur_unit(result.abs()))
                        } else {
                            format!("{position} Hallitus ehdottaa, että tilikauden voitto {} jätetään omaan pääomaan ja että osinkoa ei jaeta.", format_eur_unit(result))
                        }
                    }
                    Proposal::Dividend {
                        amount,
                        shares,
                        restrictions,
                        solvent_after,
                    } => {
                        let amount = money(amount)?;
                        let available = free - money(restrictions)?;
                        if amount.is_zero() || amount > available {
                            return Err(invalid(
                                "Osinko on suurempi kuin jakokelpoinen vapaa oma pääoma, tai se on nolla.",
                            ));
                        }
                        if !solvent_after {
                            return Err(invalid("Osinkoa ei saa jakaa, jos yhtiö ei pysty jaon jälkeen maksamaan velkojaan (OYL 13:2)."));
                        }
                        let per_share = match shares {
                            None => String::new(),
                            Some(0) => return Err(invalid("Osakkeiden määrä ei voi olla nolla.")),
                            Some(n) => {
                                let each = amount / Decimal::from(*n);
                                if each.round_dp(2) != each {
                                    return Err(invalid("Osinko ei jakaudu osakkeille tasasentein. Tarkista summa ja osakkeiden määrä."));
                                }
                                format!("{} osakkeelta eli yhteensä ", format_eur_unit(each))
                            }
                        };
                        format!("Yhtiön jakokelpoinen vapaa oma pääoma {} on {}. Hallitus ehdottaa, että osinkoa jaetaan {per_share}{} ja että loppuosa {} jätetään omaan pääomaan.", super::date_fi(self.end), format_eur_unit(available), format_eur_unit(amount), format_eur_unit(free - amount))
                    }
                };
                note(
                    "proposal",
                    "Hallituksen ehdotus jakokelpoisen vapaan oman pääoman käytöstä",
                    text,
                );
            }
            Answer::CapitalLoss(loss) => {
                let equity = self.current_balance("BS-LA").map_err(figures)?;
                let loan = money(&loss.qualifying_capital_loans)?;
                let excess = money(&loss.prudent_excess_value)?;
                if loan
                    > self
                        .current_balance("BS-LD-subordinated")
                        .map_err(figures)?
                    || !valid_text(&loss.explanation)
                    || loss.notice_date.is_some_and(|date| date > self.today)
                {
                    return Err(invalid("Tarkista pääomalainan määrä, lisäysten perusteet ja ilmoituksen päivämäärä."));
                }
                let mut additions = vec![("Pääomalainat", loan)];
                additions.extend(self.balance_sheet_additions().map_err(figures)?);
                additions.push((
                    "Kirjanpitoarvon ylittävä todennäköinen luovutushinta",
                    excess,
                ));
                if additions
                    .iter()
                    .any(|(_, amount)| amount.is_sign_negative())
                {
                    return Err(unsupported("Negatiivista lisäystä osakeyhtiölain mukaiseen oman pääoman laskelmaan ei tueta."));
                }
                let adjusted =
                    equity + additions.iter().map(|(_, amount)| *amount).sum::<Decimal>();
                if adjusted < Decimal::ZERO && loss.notice_date.is_none() {
                    return Err(invalid("Tee viipymättä ilmoitus kaupparekisteriin, koska oman pääoman laskelma jää negatiiviseksi. Kirjaa ilmoituksen päivä ja tosite."));
                }
                if let Some(reason) = &loss.public_reason {
                    if !valid_text(reason) {
                        return Err(invalid(
                            "Kerro, miksi laskelma tarvitaan tilinpäätöksen lukijalle.",
                        ));
                    }
                    let text = loss.notice_date.map(|d| format!("Hallitus on tehnyt osakepääoman menettämisestä rekisteri-ilmoituksen {}.", super::date_fi(d))).unwrap_or_default();
                    let row = |label: &str, amount, total| NoteTableRow {
                        label: label.into(),
                        total,
                        values: vec![Some(super::format_eur(amount))],
                    };
                    let mut rows = vec![row("Oma pääoma taseessa", equity, false)];
                    rows.extend(
                        additions
                            .iter()
                            .filter(|(_, amount)| !amount.is_zero())
                            .map(|(label, amount)| row(label, *amount, false)),
                    );
                    rows.push(row("Oma pääoma laskelmassa", adjusted, true));
                    notes.push(Note {
                        id: "capital-loss".into(),
                        title: "Oma pääoma osakeyhtiölain 20 luvun 23 §:n mukaan".into(),
                        text,
                        table: Some(NoteTable {
                            columns: vec![super::date_fi(self.end)],
                            rows,
                        }),
                        question: Some(q),
                    });
                }
            }
        }
        Ok(notes)
    }

    fn check_people(&self, p: &People, active: &Answers) -> Result<(), InterviewIssue> {
        let invalid = |message| InterviewIssue::invalid(Question::People, message);
        let unsupported = |message| InterviewIssue::unsupported(Question::People, message);
        let everyone = || {
            p.board
                .iter()
                .chain(&p.deputies)
                .chain(&p.managing_directors)
        };
        if everyone().any(|a| {
            !valid_text(&a.name)
                || a.since.is_some_and(|d| d > self.today)
                || a.until
                    .is_some_and(|end| end > self.today || a.since.is_some_and(|d| end < d))
        }) {
            return Err(invalid(
                "Tarkista henkilöiden nimet sekä tehtävien alkamis- ja päättymispäivät.",
            ));
        }
        if !p.board.iter().any(|a| a.until.is_none())
            || !p.board.iter().any(|a| {
                a.since.is_none_or(|d| d <= self.end) && a.until.is_none_or(|d| d >= self.start)
            })
        {
            return Err(invalid("Hallituksessa on oltava vähintään yksi jäsen sekä tilikaudella että nyt, kun tilinpäätös allekirjoitetaan."));
        }
        if p.managing_directors
            .iter()
            .filter(|a| a.until.is_none())
            .count()
            > 1
        {
            return Err(invalid("Yhtiöllä voi olla vain yksi toimitusjohtaja kerrallaan. Merkitse aiemman tehtävän päättymispäivä."));
        }
        match &p.auditor {
            Auditor::Firm { name } if !valid_text(name) => {
                return Err(invalid("Anna tilintarkastusyhteisön nimi."))
            }
            Auditor::Individual { name, deputy }
                if !valid_text(name) || !valid_text(deputy) || name == deputy =>
            {
                return Err(invalid(
                    "Anna eri henkilöt tilintarkastajaksi ja varatilintarkastajaksi.",
                ))
            }
            _ => {}
        }
        let required = if p.articles_require_audit {
            Over::Yes
        } else {
            self.audit_required(active).map_err(|_| {
                invalid("Kirjanpidon tietoa ei voitu tarkistaa. Tee luonnos uudelleen.")
            })?
        };
        if p.auditor == Auditor::None {
            match required {
                Over::Yes => {
                    return Err(invalid(
                        "Tilintarkastaja on valittava. Palaa, kun valinta on tehty.",
                    ))
                }
                Over::PeriodLength => {
                    return Err(unsupported("Tilikausi ei ole 12 kuukautta, eikä ohjelma ratkaise, onko tilintarkastaja sen vuoksi valittava. Selvitä asia tilinpäätöksen laatijan kanssa."))
                }
                Over::No | Over::NeedsStaff => {}
            }
        }
        if self.start >= date(2028, 7, 1)
            || (self.start >= date(2027, 7, 1) && required == Over::Yes)
        {
            return Err(unsupported(
                "Digitaalisen tilinpäätöksen liitetietoja (KPL 3:8 c) ei tueta.",
            ));
        }
        Ok(())
    }

    /// Reconcile the loans to management with the loan receivables' opening
    /// balance, gross changes and closing balance, and word them by body.
    fn management_loans(&self, m: &Management) -> Result<Vec<String>, InterviewIssue> {
        let invalid = |message| InterviewIssue::invalid(Question::Management, message);
        let figures = |_| invalid("Kirjanpidon tietoa ei voitu tarkistaa. Tee luonnos uudelleen.");
        let amount = |v: &str| {
            decimal(v, 2)
                .filter(|n| !n.is_sign_negative())
                .ok_or_else(|| {
                    invalid("Anna lainan määrät pisteellä erotettuina desimaalilukuina.")
                })
        };
        let mut by_body = BTreeMap::<ManagementBody, ([Decimal; 4], Vec<&str>)>::new();
        let mut total = [Decimal::ZERO; 4];
        for loan in &m.loans {
            let sums = [
                amount(&loan.opening)?,
                amount(&loan.increases)?,
                amount(&loan.repayments)?,
                amount(&loan.closing)?,
            ];
            if sums[0] + sums[1] - sums[2] != sums[3]
                || sums[0] + sums[1] == Decimal::ZERO
                || !valid_text(&loan.terms)
            {
                return Err(invalid("Johdon lainan alkusaldo, lisäykset ja lyhennykset eivät täsmää loppusaldoon tai lainaehto puuttuu."));
            }
            let entry = by_body.entry(loan.body).or_default();
            for (i, sum) in sums.into_iter().enumerate() {
                entry.0[i] += sum;
                total[i] += sum;
            }
            entry.1.push(&loan.terms);
        }
        let activity = self
            .loan_activity
            .filter(|_| self.statements.is_some())
            .ok_or_else(|| invalid("Lainasaamisten tilikauden kirjauksia ei voitu tarkistaa."))?;
        let closing = self.current_balance("BS-A-BII4").map_err(figures)?;
        let opening = parse_amount(&activity.opening, "loan opening").map_err(figures)?;
        let debit = parse_amount(&activity.debit, "loan debits").map_err(figures)?;
        let credit = parse_amount(&activity.credit, "loan credits").map_err(figures)?;
        let pre_move = parse_amount(&activity.pre_move, "loan pre-move").map_err(figures)?;
        if (self.previous().is_some() || self.first())
            && opening != self.previous_balance("BS-A-BII4").map_err(figures)?
        {
            return Err(invalid(
                "Lainasaamisten alkusaldo ei täsmää edelliseen tilinpäätökseen.",
            ));
        }
        if activity.before_move {
            if m.other_borrowers {
                if total[0] > opening || total[3] > closing {
                    return Err(invalid("Johdon lainat ovat suuremmat kuin kirjanpidon lainasaamiset tai niiden muutokset. Tarkista määrät ja se, onko laina kirjattu toiselle tilille."));
                }
            } else {
                let extra_increases = total[1] - debit;
                let extra_repayments = total[2] - credit;
                if total[0] != opening
                    || total[3] != closing
                    || extra_increases < Decimal::ZERO
                    || extra_repayments < Decimal::ZERO
                    || extra_increases - extra_repayments != pre_move
                {
                    return Err(invalid(
                        "Erittele johdon lainat niin, että alkusaldo ja loppusaldo täsmäävät taseeseen ja lisäykset ja takaisinmaksut kattavat myös ennen kirjanpidon siirtoa tehdyt muutokset. Selvitä myös ennen vuoden loppua takaisin maksetut lainat.",
                    ));
                }
            }
        } else {
            let books = [opening, debit, credit, closing];
            if books.iter().zip(&total).any(|(book, ours)| ours > book) {
                return Err(invalid("Johdon lainat ovat suuremmat kuin kirjanpidon lainasaamiset tai niiden muutokset. Tarkista määrät ja se, onko laina kirjattu toiselle tilille."));
            }
            if (books != total) != m.other_borrowers {
                return Err(invalid("Erittele johdon ja muiden lainasaamiset niin, että ne täsmäävät taseeseen ja tilikauden kirjauksiin. Selvitä myös ennen vuoden loppua takaisin maksetut lainat."));
            }
        }
        Ok(by_body
            .into_iter()
            .map(|(body, (sums, terms))| {
                let role = match body {
                    ManagementBody::Board => "hallituksen jäsenille ja varajäsenille",
                    ManagementBody::ManagingDirector => "toimitusjohtajalle",
                    ManagementBody::Equivalent => "vastaavaan toimielimeen kuuluville",
                };
                format!("Rahalainat {role}: tilikauden alussa {}, lisäykset {}, vähennykset {}, tilikauden lopussa {}. {}", format_eur_unit(sums[0]), format_eur_unit(sums[1]), format_eur_unit(sums[2]), format_eur_unit(sums[3]), terms.join(" "))
            })
            .collect())
    }
}

const PERIOD_LENGTH: &str = "Tilikausi ei ole 12 kuukautta, ja kokoluokka riippuu siitä, miten liikevaihtoa verrataan vuosirajaan. Ohjelma ei ratkaise sitä.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_and_audit_count_strict_excesses_per_period() {
        let count = |assets: i64, turnover: i64, staff: i64, limits| {
            over(
                &SizeFigures {
                    assets: assets.into(),
                    turnover: turnover.into(),
                    scaled_turnover: None,
                },
                Some(staff.into()),
                limits,
            ) == Over::Yes
        };
        assert!(!count(450_000, 900_000, 10, MICRO));
        let closing = count(450_001, 900_000, 10, MICRO);
        let prior = count(450_000, 900_001, 10, MICRO);
        assert!(
            !closing && !prior,
            "one strict excess in each year is allowed even if the criteria differ"
        );
        assert!(count(450_001, 900_001, 10, MICRO));
        assert!(count(450_001, 900_000, 11, MICRO));
        assert!(!count(7_500_000, 15_000_000, 50, SMALL));
        assert!(count(7_500_001, 15_000_001, 50, SMALL));
        assert!(!count(100_000, 200_000, 3, AUDIT));
        assert!(count(100_001, 200_000, 4, AUDIT));
    }

    #[test]
    fn headcount_and_period_length_are_asked_about_only_when_they_decide() {
        let figures = |assets: i64, turnover: i64, scaled: Option<i64>| SizeFigures {
            assets: assets.into(),
            turnover: turnover.into(),
            scaled_turnover: scaled.map(Decimal::from),
        };
        // No limit exceeded: any headcount is at most one excess.
        assert_eq!(over(&figures(1, 1, None), None, MICRO), Over::No);
        assert_eq!(
            over(&figures(450_001, 1, None), None, MICRO),
            Over::NeedsStaff
        );
        assert_eq!(
            over(&figures(450_001, 900_001, None), None, MICRO),
            Over::Yes
        );
        // 1,000,000 in 18 months is 666,667 in a year; the assets are over.
        assert_eq!(
            over(
                &figures(450_001, 1_000_000, Some(666_667)),
                Some(Decimal::ZERO),
                MICRO
            ),
            Over::PeriodLength
        );
        assert_eq!(
            over(
                &figures(1, 1_000_000, Some(666_667)),
                Some(Decimal::ZERO),
                MICRO
            ),
            Over::No
        );
    }

    #[test]
    fn only_a_twelve_month_period_needs_no_scaling() {
        let d = |s| Date::parse(s).unwrap();
        assert_eq!(odd_length_days(d("2026-01-01"), d("2026-12-31")), None);
        assert_eq!(odd_length_days(d("2025-07-01"), d("2026-06-30")), None);
        // January to June 2026: 31 + 28 + 31 + 30 + 31 + 30 days.
        assert_eq!(odd_length_days(d("2026-01-01"), d("2026-06-30")), Some(181));
    }
}
