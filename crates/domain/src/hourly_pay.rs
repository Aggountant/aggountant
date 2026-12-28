//! Read-only calculation of one Finnish TyEL cash wage. No employee store, payment or filing.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::OnceLock;

use aggountant_model::{
    Account, AccountId, AccountKind, Date, FiscalCalendar, Money, Posting, Side, VoucherDraft,
};
use jiff::ToSpan;
use rust_decimal::Decimal;
use serde::de::{Error as _, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::bank_days::{is_finnish_bank_day, next_finnish_bank_day};
use crate::payroll::{eur, pct_of, round_eur};
use crate::{ChartVatRoles, DomainError};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub payment_date: Date,
    pub earnings_start: Date,
    pub earnings_end: Date,
    pub employee_label: String,
    /// Opaque identifier in the employee store, not a name or identity code.
    pub report_employee_id: Option<String>,
    pub pay_reference: String,
    pub age_at_earnings_start: u8,
    pub age_at_payment: u8,
    pub employment: Employment,
    pub other_pay_cases: Vec<OtherPayCase>,
    #[serde(deserialize_with = "deserialize_lines")]
    pub lines: Vec<PayInput>,
    pub tax_card: Option<TaxCard>,
    pub tyel_total_percent: Option<String>,
    pub accident_insurance_percent: Option<String>,
    pub daily_allowance_applies: Option<bool>,
    pub only_payment_in_month: bool,
    pub estimated_annual_unemployment_payroll: Option<String>,
    pub year_totals_before: Option<YearTotalsInput>,
    pub accounts: Accounts,
    /// Employer and employee facts for `payroll compute --payslip`. Ignored
    /// when no payslip is requested.
    #[serde(default)]
    pub payslip: Option<crate::payslip::PayslipInput>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct YearTotalsInput {
    pub year: i32,
    pub gross_eur: String,
    pub withholding_eur: String,
    pub tyel_eur: String,
    pub unemployment_eur: String,
    pub net_eur: String,
    pub payments: u32,
}

#[derive(Debug, Serialize)]
pub struct YearTotals {
    pub year: i32,
    pub gross: Money,
    pub withholding: Money,
    pub tyel: Money,
    pub unemployment: Money,
    pub net: Money,
    pub payments: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Employment {
    FinnishTyelEmployee,
    YelOwner,
    PartOwner,
    Other,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OtherPayCase {
    BenefitsInKind,
    Distraint,
    HolidayPay,
    GroupLifeInsurance,
    TemporaryEmployer,
    NonMonthlyTaxPeriod,
}

#[derive(Debug)]
pub enum PayInput {
    Hourly {
        hours: String,
        hourly_eur: String,
        sunday: Option<Supplement>,
    },
    Weekly {
        weeks: String,
        weekly_eur: String,
        partial_weeks: Vec<PartialWeek>,
    },
    /// A structurally invalid line, refused by compute with INVALID_HOURLY_PAY.
    Invalid { message: String },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartialWeek {
    pub hours: String,
    pub agreed_hours: String,
}

// Read one strict record rather than trying both variants: untagged enum
// deserialization would discard the actionable field error from each attempt.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LineFields {
    #[serde(default, deserialize_with = "present")]
    hours: Option<String>,
    #[serde(default, deserialize_with = "present")]
    hourly_eur: Option<String>,
    #[serde(default, deserialize_with = "present")]
    sunday: Option<Option<Supplement>>,
    #[serde(default, deserialize_with = "present")]
    weeks: Option<String>,
    #[serde(default, deserialize_with = "present")]
    weekly_eur: Option<String>,
    #[serde(default, deserialize_with = "present")]
    partial_weeks: Option<Vec<PartialWeek>>,
}

// A supplied field is evidence of a pay basis even when its value is null.
// This also retains the existing acceptance of `sunday: null` on hourly lines.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

impl LineFields {
    fn into_line(self) -> PayInput {
        let Self {
            hours,
            hourly_eur,
            sunday,
            weeks,
            weekly_eur,
            partial_weeks,
        } = self;
        let invalid = |message: String| PayInput::Invalid { message };
        let has_hourly = hours.is_some() || hourly_eur.is_some();
        let has_weekly = weeks.is_some() || weekly_eur.is_some() || partial_weeks.is_some();
        if has_weekly && has_hourly {
            let field = if hours.is_some() {
                "hours"
            } else {
                "hourly_eur"
            };
            return invalid(format!("{field}: top-level hours and hourly_eur belong to hourly lines; use a separate hourly line or put partial-week hours inside partial_weeks"));
        }
        if has_weekly {
            if sunday.is_some() {
                return invalid("sunday: not supported on a weekly line; handle the premium separately using an agreed hourly basis".into());
            }
            let Some(weeks) = weeks else {
                return invalid("weeks: supply weeks as a whole-number string; use \"0\" for partial weeks only".into());
            };
            let Some(weekly_eur) = weekly_eur else {
                return invalid(
                    "weekly_eur: supply the agreed weekly_eur as a decimal string".into(),
                );
            };
            PayInput::Weekly {
                weeks,
                weekly_eur,
                partial_weeks: partial_weeks.unwrap_or_default(),
            }
        } else {
            let Some(hours) = hours else {
                return invalid("hours: supply hours as a decimal string on an hourly line".into());
            };
            let Some(hourly_eur) = hourly_eur else {
                return invalid(
                    "hourly_eur: supply the agreed hourly_eur as a decimal string".into(),
                );
            };
            PayInput::Hourly {
                hours,
                hourly_eur,
                sunday: sunday.flatten(),
            }
        }
    }
}

fn deserialize_lines<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<PayInput>, D::Error> {
    struct Lines;

    impl<'de> Visitor<'de> for Lines {
        type Value = Vec<PayInput>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an array of hourly or weekly pay lines")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut lines = Vec::new();
            loop {
                let i = lines.len();
                let bad = |error| {
                    A::Error::custom(format_args!(
                        "lines[{i}]: {error}; see payroll compute --help for the accepted fields"
                    ))
                };
                let Some(fields) = seq
                    .next_element::<LineFields>()
                    .map_err(|e| bad(e.to_string()))?
                else {
                    return Ok(lines);
                };
                lines.push(fields.into_line());
            }
        }
    }

    d.deserialize_seq(Lines)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Supplement {
    pub hours: String,
    pub percent: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum TaxCard {
    Valid {
        valid_from: Date,
        valid_to: Date,
        basic_percent: String,
        additional_percent: String,
        income_ceiling_eur: String,
        earnings_already_counted_eur: Option<String>,
    },
    NoCard {
        prior_year_rate_applies: bool,
    },
}

/// These selections are supplied by the bookkeeper and checked against the exact company chart.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accounts {
    pub wages: AccountId,
    pub pension_expense: AccountId,
    pub other_employer_expense: AccountId,
    pub accrual: AccountId,
    pub net_payable: AccountId,
    pub withholding_payable: AccountId,
    pub health_payable: AccountId,
    pub insurance_payable: AccountId,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Status {
    Confirmed,
    Unconfirmed,
}

#[derive(Debug, Serialize, Deserialize)]
struct Rate {
    percent: String,
    status: Status,
    source: String,
    issued_on: Date,
    verified_on: Date,
}

impl Rate {
    fn confirmed(&self) -> Result<Decimal, DomainError> {
        if self.status != Status::Confirmed {
            return Err(refuse(
                "RATE_UNCONFIRMED",
                format!("rate from {} is not confirmed", self.source),
            ));
        }
        Ok(Decimal::from_str_exact(&self.percent).expect("bundled rate is a decimal"))
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Edition {
    valid_from: Date,
    valid_to: Date,
    employee_tyel: Rate,
    employer_health: Rate,
    daily_allowance: Rate,
    employee_unemployment: Rate,
    employer_unemployment: Rate,
    unemployment_lower_bracket_ceiling: String,
    unemployment_billing_floor: String,
    unemployment_billing_floor_source: String,
    daily_allowance_income_threshold: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct DatedRate {
    valid_from: Date,
    valid_to: Date,
    rate: Rate,
}

impl DatedRate {
    fn confirmed_on(&self, date: Date) -> Result<Decimal, DomainError> {
        if !(self.valid_from..=self.valid_to).contains(&date) {
            return Err(refuse(
                "RATE_UNCONFIRMED",
                format!("no confirmed withholding rate without a tax card covers {date}"),
            ));
        }
        self.rate.confirmed()
    }
}

#[derive(Deserialize)]
struct RateTable {
    withholding_without_card: DatedRate,
    editions: Vec<Edition>,
}

fn rate_table() -> &'static RateTable {
    static TABLE: OnceLock<RateTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        serde_json::from_str(include_str!("../data/hourly-pay-rates.json"))
            .expect("bundled hourly pay rates parse")
    })
}

#[derive(Debug, Serialize)]
pub struct PayLine {
    pub income_type: u16,
    pub name: &'static str,
    #[serde(flatten)]
    pub basis: PayBasis,
    pub amount: Money,
}

#[derive(Debug, Serialize)]
#[serde(untagged)] // serialization only; retain the hourly line's existing fields
pub enum PayBasis {
    Hourly {
        hours: String,
        hourly_eur: String,
        supplement_percent: Option<String>,
    },
    WholeWeeks {
        weeks: String,
        weekly_eur: String,
    },
    PartialWeek {
        hours: String,
        agreed_hours: String,
        weekly_eur: String,
    },
}

#[derive(Debug, Serialize)]
pub struct Band {
    pub kind: &'static str,
    pub basis: Money,
    pub percent: String,
    pub amount: Money,
}

#[derive(Debug, Serialize)]
pub struct Deduction {
    pub amount: Money,
    pub bands: Vec<Band>,
    pub source: &'static str,
    pub income_ceiling: Option<Money>,
    pub earnings_already_counted: Option<Money>,
    pub valid_from: Option<Date>,
    pub valid_to: Option<Date>,
    pub ceiling_remaining: Option<Money>,
    pub ceiling_crossed: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct Estimate {
    pub amount: Money,
    pub estimated: bool,
    pub percent: String,
    pub source: &'static str,
}

/// A no-VAT draft and natural key, with dependency metadata when applicable.
#[derive(Debug, Serialize)]
pub struct VoucherProposal {
    pub draft: VoucherDraft,
    pub natural_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires_accrual_natural_key: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SelectedAccount {
    id: AccountId,
    name: String,
}

#[derive(Debug, Serialize)]
pub struct VoucherBlocker {
    pub code: &'static str,
    pub natural_key: Option<String>,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct Output<'a> {
    pub employee_label: &'a str,
    pub pay_reference: &'a str,
    pub earnings_start: Date,
    pub earnings_end: Date,
    pub payment_date: Date,
    pub pay_lines: Vec<PayLine>,
    pub gross: Money,
    pub withholding: Deduction,
    pub employee_tyel: Money,
    pub employee_unemployment: Money,
    pub total_deductions: Money,
    pub net: Money,
    pub payment_year: i32,
    pub year_totals_after: Option<YearTotals>,
    /// A note for the payslip, not another deduction. None means confirm manually.
    pub daily_allowance_in_withholding: Option<Money>,
    pub employer_health: Money,
    pub tyel_total_estimate: Estimate,
    pub employer_tyel_estimate: Estimate,
    pub employer_unemployment_estimate: Estimate,
    pub employer_accident_estimate: Option<Estimate>,
    pub employer_total_cost_estimate: Option<Money>,
    pub unemployment_invoice_estimate: Money,
    pub tax_payment: Money,
    pub tax_payment_due: Date,
    pub earnings_report_due: Date,
    pub earnings_report_lines: BTreeMap<u16, Money>,
    pub employer_report_due: Date,
    pub employer_report_month: String,
    pub employer_report_lines: BTreeMap<u16, Money>,
    rates: &'static Edition,
    withholding_without_card_rate: Option<&'static DatedRate>,
    pub accounts: BTreeMap<&'static str, SelectedAccount>,
    pub voucher_proposals: Vec<VoucherProposal>,
    pub voucher_blocker: Option<VoucherBlocker>,
    pub warnings: Vec<String>,
}

impl Output<'_> {
    /// The employee's TyEL percentage used in this calculation, for display.
    pub fn employee_tyel_percent(&self) -> &str {
        &self.rates.employee_tyel.percent
    }

    /// The employee's unemployment insurance percentage used in this calculation.
    pub fn employee_unemployment_percent(&self) -> &str {
        &self.rates.employee_unemployment.percent
    }
}

fn refuse(code: &'static str, message: impl Into<String>) -> DomainError {
    DomainError::HourlyPay {
        code,
        message: message.into(),
    }
}

fn number(field: &str, value: &str, scale: u32, max: u32) -> Result<Decimal, DomainError> {
    if let Ok(n) = Decimal::from_str_exact(value) {
        if !value.starts_with(['-', '+'])
            && value.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && n.scale() <= scale
            && n <= Decimal::from(max)
        {
            return Ok(n);
        }
    }
    Err(refuse(
        "INVALID_HOURLY_PAY",
        format!(
            "{field} must be a decimal string in 0..={max} with at most {scale} decimal places"
        ),
    ))
}

fn money(n: Decimal) -> Money {
    Money::new(round_eur(n), eur())
}

fn time_rate_pay(basis: PayBasis, amount: Money) -> PayLine {
    PayLine {
        income_type: 201,
        name: "Time-rate pay",
        basis,
        amount,
    }
}

fn week_caps(earnings_start: Date, earnings_end: Date) -> (usize, usize) {
    // Count the Monday-to-Sunday weeks the period touches. A week at either end
    // counts, because all its agreed hours can fall in the period without all
    // seven calendar days. A single day is too short to claim a whole week,
    // though it may hold one partial week.
    let span_days = (earnings_end.inner() - earnings_start.inner()).get_days();
    let from_monday = earnings_start.inner().weekday().to_monday_zero_offset();
    let week_slots = usize::try_from((i32::from(from_monday) + span_days) / 7 + 1).unwrap_or(0);
    let whole_weeks = if span_days == 0 { 0 } else { week_slots };
    (whole_weeks, week_slots)
}

fn pay_lines(
    lines: &[PayInput],
    earnings_start: Date,
    earnings_end: Date,
) -> Result<Vec<PayLine>, DomainError> {
    if lines.is_empty() || lines.len() > 200 {
        return Err(refuse(
            "INVALID_HOURLY_PAY",
            "supply 1–200 hourly or weekly pay lines",
        ));
    }
    let mut result = Vec::new();
    let (mut remaining_whole_weeks, mut remaining_week_slots) =
        week_caps(earnings_start, earnings_end);
    for (i, line) in lines.iter().enumerate() {
        let path = format!("lines[{i}]");
        let (hours_text, hourly_eur, sunday) = match line {
            PayInput::Invalid { message } => {
                return Err(refuse("INVALID_HOURLY_PAY", format!("{path}.{message}")));
            }
            PayInput::Hourly {
                hours,
                hourly_eur,
                sunday,
            } => (hours, hourly_eur, sunday),
            PayInput::Weekly {
                weeks,
                weekly_eur,
                partial_weeks,
            } => {
                let bad = |message| refuse("INVALID_HOURLY_PAY", format!("{path}.{message}"));
                if weeks.is_empty() || !weeks.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(bad("weeks must be a whole-number string; put fractions in partial_weeks as worked and agreed hours"));
                }
                if weeks.len() > 1 && weeks.starts_with('0') {
                    return Err(bad("weeks must not have leading zeros; write the whole-week count without them"));
                }
                let count = weeks
                    .parse::<usize>()
                    .map_err(|_| bad("weeks must be a whole-number string; put fractions in partial_weeks as worked and agreed hours"))?;
                if count > remaining_whole_weeks {
                    return Err(bad("weeks exceed the whole weeks that fit the earnings period; include only this period's weeks, once each"));
                }
                if count + partial_weeks.len() > remaining_week_slots {
                    return Err(bad("weeks and partial_weeks together exceed the week slots in the earnings period; include only this period's weeks, once each"));
                }
                remaining_whole_weeks -= count;
                remaining_week_slots -= count + partial_weeks.len();
                weekly_lines(&mut result, &path, count, weeks, weekly_eur, partial_weeks)?;
                continue;
            }
        };
        let hours = number(&format!("{path}.hours"), hours_text, 4, 744)?;
        let per_hour = number(&format!("{path}.hourly_eur"), hourly_eur, 2, 100_000)?;
        let amount = money(hours * per_hour);
        if amount.amount() <= Decimal::ZERO {
            return Err(refuse(
                "INVALID_HOURLY_PAY",
                format!("lines[{i}] must produce positive base pay"),
            ));
        }
        result.push(time_rate_pay(
            PayBasis::Hourly {
                hours: hours_text.clone(),
                hourly_eur: hourly_eur.clone(),
                supplement_percent: None,
            },
            amount,
        ));
        if let Some(s) = sunday {
            let supplement_hours = number(&format!("lines[{i}].sunday.hours"), &s.hours, 4, 744)?;
            let percent = number(&format!("lines[{i}].sunday.percent"), &s.percent, 4, 1000)?;
            let amount = money(pct_of(supplement_hours * per_hour, percent));
            if supplement_hours > hours || amount.amount() <= Decimal::ZERO {
                return Err(refuse("INVALID_HOURLY_PAY", format!("lines[{i}].sunday must produce positive pay and cannot cover more than the base hours")));
            }
            result.push(PayLine {
                income_type: 221,
                name: "Sunday work compensation",
                basis: PayBasis::Hourly {
                    hours: s.hours.clone(),
                    hourly_eur: hourly_eur.clone(),
                    supplement_percent: Some(s.percent.clone()),
                },
                amount,
            });
        }
    }
    Ok(result)
}

fn weekly_lines(
    result: &mut Vec<PayLine>,
    path: &str,
    count: usize,
    weeks: &str,
    weekly_eur: &str,
    partial_weeks: &[PartialWeek],
) -> Result<(), DomainError> {
    let invalid = |field, action| refuse("INVALID_HOURLY_PAY", format!("{field}: {action}"));
    let rate_field = format!("{path}.weekly_eur");
    let rate = number(&rate_field, weekly_eur, 2, 1_000_000_000)?;
    if rate.is_zero() {
        return Err(invalid(
            rate_field,
            "supply a positive weekly wage, or omit the unpaid line",
        ));
    }
    if count == 0 && partial_weeks.is_empty() {
        return Err(invalid(
            format!("{path}.weeks and {path}.partial_weeks"),
            "supply at least one whole or partial week, or omit the unpaid line",
        ));
    }
    if count > 0 {
        result.push(time_rate_pay(
            PayBasis::WholeWeeks {
                weeks: weeks.into(),
                weekly_eur: weekly_eur.into(),
            },
            money(Decimal::from(count) * rate),
        ));
    }
    for (j, partial) in partial_weeks.iter().enumerate() {
        let field = format!("{path}.partial_weeks[{j}]");
        let agreed_field = format!("{field}.agreed_hours");
        let hours_field = format!("{field}.hours");
        let agreed = number(&agreed_field, &partial.agreed_hours, 4, 168)?;
        if agreed.is_zero() {
            return Err(invalid(
                agreed_field,
                "supply the positive agreed hours for this week",
            ));
        }
        let hours = number(&hours_field, &partial.hours, 4, 168)?;
        if hours >= agreed {
            return Err(invalid(hours_field, "must be less than agreed_hours; state a completed week in weeks and handle any overtime separately"));
        }
        let amount = money(rate * hours / agreed);
        if amount.amount().is_zero() {
            return Err(invalid(hours_field, "produces zero pay at the agreed rate; check worked hours and rate or omit this unpaid partial week"));
        }
        result.push(time_rate_pay(
            PayBasis::PartialWeek {
                hours: partial.hours.clone(),
                agreed_hours: partial.agreed_hours.clone(),
                weekly_eur: weekly_eur.into(),
            },
            amount,
        ));
    }
    Ok(())
}

fn withholding(input: &Input, gross: Decimal, table: &RateTable) -> Result<Deduction, DomainError> {
    let card = input.tax_card.as_ref().ok_or_else(|| {
        refuse(
            "TAX_CARD_MISSING",
            "provide the payment-year tax card or explicitly confirm no card",
        )
    })?;
    let band = |kind, basis, percent: Decimal, amount| Band {
        kind,
        basis: money(basis),
        percent: percent.to_string(),
        amount: money(amount),
    };
    Ok(match card {
        TaxCard::NoCard { prior_year_rate_applies: false } => {
            let rate = table.withholding_without_card.confirmed_on(input.payment_date)?;
            let total = pct_of(gross, rate);
            Deduction { amount: money(total), bands: vec![band("no_card", gross, rate, total)], source: "statutory_no_card_rate", income_ceiling: None, earnings_already_counted: None, valid_from: None, valid_to: None, ceiling_remaining: None, ceiling_crossed: None }
        }
        TaxCard::NoCard { prior_year_rate_applies: true } => return Err(refuse("PRIOR_YEAR_TAX_CARD_UNSUPPORTED", "the prior-year withholding percentage applies; calculate this payment outside this command")),
        TaxCard::Valid { valid_from, valid_to, basic_percent, additional_percent, income_ceiling_eur, earnings_already_counted_eur } => {
            if valid_from.year() != input.payment_date.year() || valid_to.year() != input.payment_date.year()
                || &input.payment_date < valid_from || &input.payment_date > valid_to {
                return Err(refuse("TAX_CARD_INVALID_DATE", "the payment date must fall within the payment-year card's validity"));
            }
            let basic = number("basic_percent", basic_percent, 1, 60)?;
            let extra = number("additional_percent", additional_percent, 1, 60)?;
            if extra < basic || !(basic * Decimal::TWO).fract().is_zero() || !(extra * Decimal::TWO).fract().is_zero() {
                return Err(refuse("INVALID_HOURLY_PAY", "tax card percentages must be in half-point increments and the additional percentage must not be lower"));
            }
            let limit = number("income_ceiling_eur", income_ceiling_eur, 2, 1_000_000_000)?;
            let counted = earnings_already_counted_eur.as_deref().ok_or_else(|| refuse("TAX_CARD_TOTAL_MISSING", "provide this payer's earnings already counted against the card, explicitly zero for the first payment"))?;
            let counted = number("earnings_already_counted_eur", counted, 2, 1_000_000_000)?;
            let room = (limit - counted).max(Decimal::ZERO);
            let under = gross.min(room);
            let over = gross - under;
            let total = round_eur((under * basic + over * extra) / Decimal::ONE_HUNDRED);
            let basic_amount = pct_of(under, basic);
            // Withholding itself rounds once; assign any display rounding difference to the additional band.
            Deduction { amount: money(total), bands: vec![band("basic", under, basic, basic_amount), band("additional", over, extra, total - basic_amount)], source: "payment_year_tax_card", income_ceiling: Some(money(limit)), earnings_already_counted: Some(money(counted)), valid_from: Some(*valid_from), valid_to: Some(*valid_to), ceiling_remaining: Some(money(room - under)), ceiling_crossed: Some(room > Decimal::ZERO && over > Decimal::ZERO) }
        }
    })
}

fn check_scope(input: &Input, rates: &Edition) -> Result<Decimal, DomainError> {
    match input.employment {
        Employment::FinnishTyelEmployee => (),
        Employment::YelOwner => {
            return Err(refuse(
                "YEL_OWNER_UNSUPPORTED",
                "YEL-insured owners are not supported",
            ))
        }
        Employment::PartOwner => {
            return Err(refuse(
                "PART_OWNER_UNSUPPORTED",
                "part-owners are not supported",
            ))
        }
        Employment::Other => {
            return Err(refuse(
                "EMPLOYMENT_UNSUPPORTED",
                "only ordinary TyEL employees covered by Finnish social insurance are supported",
            ))
        }
    }
    if let Some(case) = input.other_pay_cases.first() {
        let code = match case {
            OtherPayCase::BenefitsInKind => "BENEFITS_IN_KIND_UNSUPPORTED",
            OtherPayCase::Distraint => "DISTRAINT_UNSUPPORTED",
            OtherPayCase::HolidayPay => "HOLIDAY_PAY_UNSUPPORTED",
            OtherPayCase::GroupLifeInsurance => "GROUP_LIFE_INSURANCE_UNSUPPORTED",
            OtherPayCase::TemporaryEmployer => "TEMPORARY_EMPLOYER_UNSUPPORTED",
            OtherPayCase::NonMonthlyTaxPeriod => "NON_MONTHLY_TAX_PERIOD_UNSUPPORTED",
        };
        return Err(refuse(
            code,
            format!("{case:?} must be handled outside this command"),
        ));
    }
    if !(19..=62).contains(&input.age_at_earnings_start)
        || !(input.age_at_earnings_start..=62).contains(&input.age_at_payment)
    {
        return Err(refuse("CONTRIBUTION_AGE_UNSUPPORTED", "this command supports ages 19–62 throughout the earnings period and through payment; handle contribution-age boundaries separately"));
    }
    if !input.only_payment_in_month && input.report_employee_id.is_none() {
        return Err(refuse("MULTIPLE_MONTHLY_PAYMENTS_UNSUPPORTED", "calculate the monthly health contribution and reconcile rounding outside this command when the employer has multiple wage payments in the month"));
    }
    let annual = input.estimated_annual_unemployment_payroll.as_deref().ok_or_else(|| refuse("UNEMPLOYMENT_PAYROLL_MISSING", "provide the employer's estimated annual unemployment-insurable payroll, including this payment"))?;
    let annual = number(
        "estimated_annual_unemployment_payroll",
        annual,
        2,
        1_000_000_000,
    )?;
    let floor = Decimal::from_str_exact(&rates.unemployment_billing_floor)
        .expect("bundled threshold is a decimal");
    let ceiling = Decimal::from_str_exact(&rates.unemployment_lower_bracket_ceiling)
        .expect("bundled threshold is a decimal");
    if annual <= floor || annual > ceiling {
        return Err(refuse(
            "UNEMPLOYMENT_BRACKET_UNSUPPORTED",
            format!(
                "only estimated annual payroll above €{floor} and at most €{ceiling} is supported"
            ),
        ));
    }
    Ok(annual)
}

fn year_totals(
    before: &YearTotalsInput,
    year: i32,
    current: [Decimal; 5],
) -> Result<YearTotals, DomainError> {
    let bad = || {
        refuse("INVALID_YEAR_TOTALS", "earlier totals must be for the payment year, balance to net and agree with the payment count")
    };
    let parse = |v| number("year_totals_before amount", v, 2, 1_000_000_000);
    let prior = [
        parse(&before.gross_eur)?,
        parse(&before.withholding_eur)?,
        parse(&before.tyel_eur)?,
        parse(&before.unemployment_eur)?,
        parse(&before.net_eur)?,
    ];
    let [gross, tax, tyel, unemployment, net] = prior;
    if before.year != year
        || gross - tax - tyel - unemployment != net
        || gross.is_zero() != (before.payments == 0)
    {
        return Err(bad());
    }
    let [gross, withholding, tyel, unemployment, net] =
        std::array::from_fn(|i| money(prior[i] + current[i]));
    Ok(YearTotals {
        year,
        gross,
        withholding,
        tyel,
        unemployment,
        net,
        payments: before.payments.checked_add(1).ok_or_else(bad)?,
    })
}

fn edition_for(payment: Date) -> Result<&'static Edition, DomainError> {
    rate_table()
        .editions
        .iter()
        .find(|r| (r.valid_from..=r.valid_to).contains(&payment))
        .ok_or_else(|| {
            refuse(
                "RATE_UNCONFIRMED",
                format!("no confirmed hourly pay rates cover {payment}"),
            )
        })
}

/// The employer's monthly health insurance contribution, rounded once from
/// the confirmed total base (Tax Administration VH/6401/00.01.00/2026, see the
/// detailed guidance 'Työnantajan sairausvakuutusmaksu').
pub fn monthly_health(
    month: crate::payroll::ReportMonth,
    gross: Decimal,
) -> Result<Money, DomainError> {
    let payment = Date::parse(&month.first_day().to_string()).expect("valid report month");
    let rates = edition_for(payment)?;
    Ok(money(pct_of(gross, rates.employer_health.confirmed()?)))
}

pub fn compute<'a>(
    input: &'a Input,
    chart: &[Account],
    vat_roles: &ChartVatRoles,
    calendar: &FiscalCalendar,
) -> Result<Output<'a>, DomainError> {
    let table = rate_table();
    let payment = input.payment_date;
    let rates = edition_for(payment)?;
    if input.earnings_start > input.earnings_end || input.earnings_end > payment {
        return Err(refuse(
            "INVALID_HOURLY_PAY",
            "earnings must start on or before their end and end on or before payment",
        ));
    }
    if (input.earnings_start.year(), input.earnings_start.month())
        != (input.earnings_end.year(), input.earnings_end.month())
    {
        return Err(refuse(
            "MULTI_MONTH_EARNINGS_UNSUPPORTED",
            "earnings must be within one calendar month",
        ));
    }
    if input.employee_label.trim() != input.employee_label
        || input.employee_label.is_empty()
        || input.employee_label.chars().any(char::is_control)
        || !crate::wage_report::valid_pay_reference(&input.pay_reference)
    {
        return Err(refuse("INVALID_HOURLY_PAY", "provide a plain employee_label and a non-personal pay_reference (1–64 ASCII letters, digits, hyphens or underscores)"));
    }
    if input
        .report_employee_id
        .as_deref()
        .is_some_and(|id| !crate::wage_report::valid_pay_reference(id))
    {
        return Err(refuse("INVALID_HOURLY_PAY", "report_employee_id must be an opaque employee identifier, never a personal identity code"));
    }
    let annual_unemployment_payroll = check_scope(input, rates)?;
    let accounts = validate_accounts(&input.accounts, chart, vat_roles)?;
    let earned = calendar.year_of(input.earnings_end)?;
    let paid = calendar.year_of(input.payment_date)?;
    if calendar.year_of(input.earnings_start)? != earned
        || (earned != paid && calendar.next(&earned)? != paid)
    {
        return Err(refuse("PAYROLL_FISCAL_YEARS_UNSUPPORTED", "earnings must be within one fiscal year and payment must be in that or the following fiscal year"));
    }
    let lines = pay_lines(&input.lines, input.earnings_start, input.earnings_end)?;
    let gross: Decimal = lines.iter().map(|l| l.amount.amount()).sum();
    // Deliberate slice floor: do not infer coverage near the TyEL earnings minimum or the withholding exception for small payments.
    if gross < Decimal::from(100) {
        return Err(refuse(
            "LOW_GROSS_UNSUPPORTED",
            "this command only supports TyEL-insurable gross pay of at least €100",
        ));
    }
    if annual_unemployment_payroll < gross {
        return Err(refuse(
            "INVALID_HOURLY_PAY",
            "estimated annual unemployment payroll must include this payment",
        ));
    }
    let withholding = withholding(input, gross, table)?;
    let tyel_pct = rates.employee_tyel.confirmed()?;
    let tyel_total_pct = number("tyel_total_percent", input.tyel_total_percent.as_deref()
        .ok_or_else(|| refuse("TYEL_RATE_MISSING", "provide the payment-year policy-specific total TyEL percentage, including the employee's share"))?, 4, 100)?;
    if tyel_total_pct <= tyel_pct {
        return Err(refuse(
            "INVALID_HOURLY_PAY",
            "total TyEL percentage must exceed the employee's percentage",
        ));
    }
    let employee_tyel = pct_of(gross, tyel_pct);
    let employee_unemployment = pct_of(gross, rates.employee_unemployment.confirmed()?);
    let employer_health = pct_of(gross, rates.employer_health.confirmed()?);
    let employer_unemployment_pct = rates.employer_unemployment.confirmed()?;
    let employer_unemployment = pct_of(gross, employer_unemployment_pct);
    let tyel_total = pct_of(gross, tyel_total_pct);
    let employer_tyel = tyel_total - employee_tyel;
    let total_deductions = withholding.amount.amount() + employee_tyel + employee_unemployment;
    let net = gross - total_deductions;
    let year_totals_after = input
        .year_totals_before
        .as_ref()
        .map(|before| {
            year_totals(
                before,
                payment.year(),
                [
                    gross,
                    withholding.amount.amount(),
                    employee_tyel,
                    employee_unemployment,
                    net,
                ],
            )
        })
        .transpose()?;
    let daily_allowance_rate = rates.daily_allowance.confirmed()?;
    let daily_allowance = input.daily_allowance_applies.map(|applies| {
        money(if applies {
            pct_of(gross, daily_allowance_rate)
        } else {
            Decimal::ZERO
        })
    });
    let accident_pct = input
        .accident_insurance_percent
        .as_deref()
        .map(|p| number("accident_insurance_percent", p, 4, 100))
        .transpose()?;
    let accident = accident_pct.map(|p| pct_of(gross, p));
    let other_costs = accident.map(|a| a + employer_health + employer_unemployment);
    let tax_payment = withholding.amount.amount() + employer_health;
    let mut warnings = Vec::new();
    if !input.only_payment_in_month {
        warnings.push("Employer health contribution and tax payment figures are per-payment estimates only. Compute the contribution once for the whole month and reconcile any rounding difference in the books.".into());
    }
    if !is_finnish_bank_day(payment.inner()) {
        warnings.push("The payment date is not a Finnish bank day. Check the contractual due date and the date funds are available; recalculate if the payment date changes.".into());
    }
    let voucher_blocker = accident.is_none().then(|| VoucherBlocker {
        code: "ACCIDENT_RATE_MISSING",
        natural_key: None,
        message: "Accident insurance rate is unknown: no voucher proposals or total employer cost. Confirm coverage and the rate with the insurer.".into(),
    });
    if let Some(blocker) = &voucher_blocker {
        warnings.push(blocker.message.clone());
    }
    if daily_allowance.is_none() {
        warnings.push("Confirm the employee's daily allowance contribution for the payslip. Do not deduct it again.".into());
    }
    if year_totals_after.is_none() {
        warnings
            .push("Year totals unavailable: no earlier payment-year totals were supplied.".into());
    }
    let mut report: BTreeMap<_, Decimal> = BTreeMap::new();
    for l in &lines {
        *report.entry(l.income_type).or_default() += l.amount.amount();
    }
    report.extend(
        [
            (402, withholding.amount.amount()),
            (413, employee_tyel),
            (414, employee_unemployment),
        ]
        .into_iter()
        .filter(|(_, amount)| !amount.is_zero()),
    );
    let due = |d: jiff::civil::Date| {
        let day = if is_finnish_bank_day(d) {
            d
        } else {
            next_finnish_bank_day(d)
        };
        Date::parse(&day.to_string()).expect("deadline in supported payment years")
    };
    let next_month = payment.inner().first_of_month() + 1.month();
    let estimate = |amount, pct: Decimal, source| Estimate {
        amount: money(amount),
        estimated: true,
        percent: pct.to_string(),
        source,
    };
    let earnings_report_lines = report
        .into_iter()
        .map(|(code, n)| (code, money(n)))
        .collect();
    let description = match &input.report_employee_id {
        Some(employee_id) => crate::wage_report::cash_payment_description(
            &input.pay_reference,
            employee_id,
            payment,
            input.earnings_start,
            input.earnings_end,
            &earnings_report_lines,
        ),
        None => format!("Palkka {}", input.pay_reference),
    };
    let voucher_proposals = match (other_costs, accident) {
        (Some(other), Some(accident)) => vouchers(
            input,
            (earned != paid).then_some(earned.end()),
            [gross, employer_tyel, other],
            [
                net,
                withholding.amount.amount(),
                employer_health,
                tyel_total + employee_unemployment + employer_unemployment + accident,
            ],
            description,
        )?,
        _ => Vec::new(),
    };
    Ok(Output {
        employee_label: &input.employee_label,
        pay_reference: &input.pay_reference,
        earnings_start: input.earnings_start,
        earnings_end: input.earnings_end,
        payment_date: payment,
        pay_lines: lines,
        gross: money(gross),
        withholding,
        employee_tyel: money(employee_tyel),
        employee_unemployment: money(employee_unemployment),
        total_deductions: money(total_deductions),
        net: money(net),
        payment_year: payment.year(),
        year_totals_after,
        daily_allowance_in_withholding: daily_allowance,
        employer_health: money(employer_health),
        tyel_total_estimate: estimate(
            tyel_total,
            tyel_total_pct,
            "employer_insurance_policy_input",
        ),
        employer_tyel_estimate: estimate(
            employer_tyel,
            tyel_total_pct - tyel_pct,
            "rounded_total_less_rounded_employee_share",
        ),
        employer_unemployment_estimate: estimate(
            employer_unemployment,
            employer_unemployment_pct,
            "statutory_employer_unemployment_lower_bracket",
        ),
        employer_accident_estimate: accident_pct
            .zip(accident)
            .map(|(p, a)| estimate(a, p, "employer_accident_insurance_input")),
        employer_total_cost_estimate: other_costs.map(|other| money(gross + employer_tyel + other)),
        unemployment_invoice_estimate: money(employee_unemployment + employer_unemployment),
        tax_payment: money(tax_payment),
        tax_payment_due: due(next_month + 11.days()),
        earnings_report_due: crate::payroll::palkkatieto_deadline(payment),
        earnings_report_lines,
        employer_report_due: due(next_month + 4.days()),
        employer_report_month: format!("{:04}-{:02}", payment.year(), payment.month()),
        employer_report_lines: BTreeMap::from([(102, money(employer_health))]),
        rates,
        withholding_without_card_rate: matches!(input.tax_card, Some(TaxCard::NoCard { .. }))
            .then_some(&table.withholding_without_card),
        accounts,
        voucher_proposals,
        voucher_blocker,
        warnings,
    })
}

fn validate_accounts(
    a: &Accounts,
    chart: &[Account],
    vat_roles: &ChartVatRoles,
) -> Result<BTreeMap<&'static str, SelectedAccount>, DomainError> {
    let mut selected = BTreeMap::new();
    for (kind, role, id) in [
        (AccountKind::Expense, "wages", &a.wages),
        (AccountKind::Expense, "pension_expense", &a.pension_expense),
        (
            AccountKind::Expense,
            "other_employer_expense",
            &a.other_employer_expense,
        ),
        (AccountKind::Liability, "accrual", &a.accrual),
        (AccountKind::Liability, "net_payable", &a.net_payable),
        (
            AccountKind::Liability,
            "withholding_payable",
            &a.withholding_payable,
        ),
        (AccountKind::Liability, "health_payable", &a.health_payable),
        (
            AccountKind::Liability,
            "insurance_payable",
            &a.insurance_payable,
        ),
    ] {
        let account = chart
            .iter()
            .find(|account| &account.id == id && account.kind == kind)
            .ok_or_else(|| {
                refuse(
                    "PAYROLL_ACCOUNT_INVALID",
                    format!(
                        "{role}: account {} is not a {kind:?} account in the active chart",
                        id.as_str()
                    ),
                )
            })?;
        if vat_roles.role_of(id.as_str()).is_some() {
            return Err(refuse(
                "PAYROLL_ACCOUNT_INVALID",
                format!(
                    "{role}: account {} has a VAT role in the active chart",
                    id.as_str()
                ),
            ));
        }
        selected.insert(
            role,
            SelectedAccount {
                id: id.clone(),
                name: account.name.clone(),
            },
        );
    }
    if a.wages == a.pension_expense {
        return Err(refuse(
            "PAYROLL_ACCOUNT_INVALID",
            "wages and pension_expense must use different accounts",
        ));
    }
    if [
        &a.withholding_payable,
        &a.health_payable,
        &a.insurance_payable,
    ]
    .contains(&&a.net_payable)
    {
        return Err(refuse(
            "PAYROLL_ACCOUNT_INVALID",
            "net_payable must be separate from amounts owed to the authorities and insurers",
        ));
    }
    Ok(selected)
}

pub fn accrual_natural_key(pay_reference: &str) -> String {
    format!("hourly-pay:{pay_reference}:accrual")
}

fn vouchers(
    input: &Input,
    accrual_date: Option<Date>,
    debits: [Decimal; 3],
    credits: [Decimal; 4],
    payment_description: String,
) -> Result<Vec<VoucherProposal>, DomainError> {
    let a = &input.accounts;
    let expenses = [&a.wages, &a.pension_expense, &a.other_employer_expense];
    let liabilities = [
        &a.net_payable,
        &a.withholding_payable,
        &a.health_payable,
        &a.insurance_payable,
    ];
    let posting = |id: &AccountId, n, side| Posting {
        account: id.clone(),
        amount: money(n),
        side,
        vat_code: None,
    };
    let mut expense: Vec<_> = expenses
        .into_iter()
        .zip(debits)
        .filter(|(_, n)| !n.is_zero())
        .map(|(id, n)| posting(id, n, Side::Debit))
        .collect();
    let mut liability: Vec<_> = liabilities
        .into_iter()
        .zip(credits)
        .filter(|(_, n)| !n.is_zero())
        .map(|(id, n)| posting(id, n, Side::Credit))
        .collect();
    let mut drafts = Vec::new();
    let mut requires_accrual_natural_key = None;
    if let Some(accrual_date) = accrual_date {
        let natural_key = accrual_natural_key(&input.pay_reference);
        requires_accrual_natural_key = Some(natural_key.clone());
        let total = debits.into_iter().sum();
        expense.push(posting(&a.accrual, total, Side::Credit));
        drafts.push(VoucherProposal {
            draft: VoucherDraft::new(
                input.earnings_end,
                accrual_date,
                format!("Palkan jaksotus {}", input.pay_reference),
                expense,
                None,
            )?,
            natural_key,
            requires_accrual_natural_key: None,
        });
        expense = vec![posting(&a.accrual, total, Side::Debit)];
    }
    expense.append(&mut liability);
    drafts.push(VoucherProposal {
        draft: VoucherDraft::new(
            input.payment_date,
            input.payment_date,
            payment_description,
            expense,
            None,
        )?,
        natural_key: format!("hourly-pay:{}:payment", input.pay_reference),
        requires_accrual_natural_key,
    });
    Ok(drafts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editions_are_closed_and_ordered_and_unconfirmed_rates_refuse() {
        let table = rate_table();
        let editions = &table.editions;
        let no_card = &table.withholding_without_card;
        assert!(no_card.confirmed_on(no_card.valid_from).is_ok());
        assert!(no_card.confirmed_on(no_card.valid_to).is_ok());
        assert_eq!(
            no_card
                .confirmed_on(Date::parse("2028-01-01").unwrap())
                .unwrap_err()
                .error_code(),
            "RATE_UNCONFIRMED"
        );
        assert!(editions.iter().all(|e| e.valid_from <= e.valid_to));
        assert!(editions
            .windows(2)
            .all(|pair| pair[0].valid_to < pair[1].valid_from));
        let mut rate: Rate =
            serde_json::from_value(serde_json::to_value(&editions[0].employee_tyel).unwrap())
                .unwrap();
        rate.status = Status::Unconfirmed;
        assert_eq!(
            rate.confirmed().unwrap_err().error_code(),
            "RATE_UNCONFIRMED"
        );
    }

    fn weekly(weeks: &str, weekly_eur: &str, partial: &[(&str, &str)]) -> PayInput {
        PayInput::Weekly {
            weeks: weeks.into(),
            weekly_eur: weekly_eur.into(),
            partial_weeks: partial
                .iter()
                .map(|(hours, agreed_hours)| PartialWeek {
                    hours: (*hours).into(),
                    agreed_hours: (*agreed_hours).into(),
                })
                .collect(),
        }
    }

    fn period(start: &str, end: &str) -> (Date, Date) {
        (Date::parse(start).unwrap(), Date::parse(end).unwrap())
    }

    #[test]
    fn weekly_pay_uses_the_agreed_basis_and_names_the_period_cap() {
        let (start, end) = period("2026-12-01", "2026-12-31");
        let lines = pay_lines(&[weekly("3", "500.00", &[("10", "37.5")])], start, end).unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].amount.amount().to_string(), "1500.00");
        assert_eq!(lines[1].amount.amount().to_string(), "133.33");
        match &lines[0].basis {
            PayBasis::WholeWeeks { weeks, weekly_eur } => {
                assert_eq!((weeks.as_str(), weekly_eur.as_str()), ("3", "500.00"));
            }
            _ => panic!("whole weeks basis"),
        }
        match &lines[1].basis {
            PayBasis::PartialWeek {
                hours,
                agreed_hours,
                weekly_eur,
            } => assert_eq!(
                (hours.as_str(), agreed_hours.as_str(), weekly_eur.as_str()),
                ("10", "37.5", "500.00")
            ),
            _ => panic!("partial week basis"),
        }

        let (short_start, short_end) = period("2026-12-28", "2026-12-31");
        let err = pay_lines(&[weekly("6", "500.00", &[])], short_start, short_end).unwrap_err();
        assert_eq!(err.error_code(), "INVALID_HOURLY_PAY");
        assert!(err.to_string().contains("lines[0].weeks"), "{err}");
        // Monday to Thursday touches one calendar week, December 2026 five.
        assert!(pay_lines(&[weekly("1", "500.00", &[])], short_start, short_end).is_ok());
        assert!(pay_lines(&[weekly("2", "500.00", &[])], short_start, short_end).is_err());
        assert!(pay_lines(&[weekly("5", "500.00", &[])], start, end).is_ok());
        assert!(pay_lines(&[weekly("6", "500.00", &[])], start, end).is_err());
        // August 2026 runs from a Saturday to a Monday and touches six.
        let (august, august_end) = period("2026-08-01", "2026-08-31");
        assert!(pay_lines(&[weekly("6", "500.00", &[])], august, august_end).is_ok());
        assert!(pay_lines(&[weekly("7", "500.00", &[])], august, august_end).is_err());

        // Two completed weeks on both sides of a period shorter than seven days.
        let (boundary_start, boundary_end) = period("2026-12-03", "2026-12-08");
        let lines = pay_lines(&[weekly("2", "500.00", &[])], boundary_start, boundary_end).unwrap();
        assert_eq!(lines[0].amount.amount().to_string(), "1000.00");

        let (one_day, one_day_end) = period("2026-12-31", "2026-12-31");
        let err = pay_lines(&[weekly("1", "500.00", &[])], one_day, one_day_end).unwrap_err();
        assert_eq!(err.error_code(), "INVALID_HOURLY_PAY");
        assert!(err.to_string().contains("lines[0].weeks"), "{err}");
        assert!(pay_lines(
            &[weekly("0", "500.00", &[("7.5", "37.5")])],
            one_day,
            one_day_end
        )
        .is_ok());

        // An eight-day period touches two weeks: one may be whole, and both
        // boundary weeks may be partial.
        let (wide_start, wide_end) = period("2026-12-01", "2026-12-08");
        let lines = pay_lines(
            &[weekly("0", "500.00", &[("10", "37.5"), ("20", "37.5")])],
            wide_start,
            wide_end,
        )
        .unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].amount.amount().to_string(), "133.33");
        assert_eq!(lines[1].amount.amount().to_string(), "266.67");

        let err = pay_lines(&[weekly("03", "500.00", &[])], start, end).unwrap_err();
        assert_eq!(err.error_code(), "INVALID_HOURLY_PAY");
        assert!(err.to_string().contains("leading zeros"), "{err}");
    }

    #[test]
    fn a_week_split_over_two_months_keeps_the_weekly_wage() {
        let share = |start: &str, end: &str, hours: &str| {
            let (start, end) = period(start, end);
            pay_lines(&[weekly("0", "500.00", &[(hours, "37.5")])], start, end)
                .unwrap()
                .remove(0)
                .amount
                .amount()
        };
        let november = share("2026-11-01", "2026-11-30", "20");
        let december = share("2026-12-01", "2026-12-31", "17.5");
        assert_eq!(november.to_string(), "266.67");
        assert_eq!(december.to_string(), "233.33");
        assert_eq!(
            november + december,
            Decimal::from_str_exact("500.00").unwrap()
        );
    }

    #[test]
    fn structural_line_mistakes_are_flagged_for_compute_to_refuse() {
        for (value, field, remedy) in [
            (
                serde_json::json!({"weeks":"1","weekly_eur":"500","sunday":{"hours":"1","percent":"100"}}),
                "sunday",
                "agreed hourly basis",
            ),
            (
                serde_json::json!({"weeks":"1","weekly_eur":"500","hours":"1","hourly_eur":"20"}),
                "hourly_eur",
                "separate hourly line",
            ),
            (
                serde_json::json!({"weekly_eur":"500"}),
                "weeks",
                "supply weeks",
            ),
        ] {
            let fields: LineFields = serde_json::from_value(value).unwrap();
            match fields.into_line() {
                PayInput::Invalid { message } => {
                    assert!(message.contains(field), "{message}");
                    assert!(message.contains(remedy), "{message}");
                }
                other => panic!("expected invalid line, got {other:?}"),
            }
        }
    }
}
