//! The read-only year-end document draft: the statement rows turned into the
//! Selitys draft with plain-language summary sentences, named missing pieces and
//! an HTML rendering. The draft never fills a gap with zero or a guess.

mod equity;
mod explain;
pub mod interview;
mod layout;
mod questions;
mod render;
#[cfg(test)]
mod tests;

pub use render::render_draft;

use std::collections::BTreeMap;

use aggountant_model::{Date, FiscalYear};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::income_tax::StatementIncomeTax;
use crate::statements::{
    pma_row_depth, pma_row_is_maturity_item, pma_row_is_memo,
    pma_row_maturity_needs_schedule_for_version, statutory_policy_version, ComparisonFigures,
    MaturityPeriod, MaturitySupplement, RowNature, StatementComparison, StatementRow, Statements,
};
use crate::{DomainError, StatementPeriod};

/// One blocker or missing input the process adapter found, in plain Finnish for
/// the owner's draft. `key` is stable across redraws of the same situation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentBlocker {
    pub key: String,
    pub status: DocumentPointStatus,
    pub title: String,
    pub detail: String,
}

/// What a point needs from its reader; the draft prints one of these words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DocumentPointStatus {
    /// Something is missing.
    Puuttuu,
    /// A person must answer.
    Vastaa,
    /// The program has a value a person must check.
    Tarkista,
    /// Something must be done in the books first.
    Tee,
}

impl DocumentPointStatus {
    pub fn fi(self) -> &'static str {
        match self {
            Self::Puuttuu => "Puuttuu",
            Self::Vastaa => "Vastaa",
            Self::Tarkista => "Tarkista",
            Self::Tee => "Tee",
        }
    }
}

/// One non-blocking warning, kept visible in the draft. `message` is the machine
/// and agent text; `text` says the same to the owner in Finnish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentWarning {
    pub code: String,
    pub message: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentComparisonKind {
    Missing,
    FirstFiscalYear,
    Sealed,
    Reclassified,
    Entered,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentComparison {
    pub kind: DocumentComparisonKind,
    pub current_year: i32,
    pub previous_year: Option<i32>,
    pub current_income_label: String,
    pub current_balance_label: String,
    pub previous_income_label: Option<String>,
    pub previous_balance_label: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaturityPart {
    LongTerm,
    Current,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentRow {
    /// Stable row key (`IS-1`, or `BS-LD3:long_term` for a maturity part).
    pub key: String,
    pub row_id: String,
    pub label: String,
    pub nature: RowNature,
    pub level: u8,
    pub subtotal: bool,
    /// The row this one is a part of (or an "of which" row of).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// An "of which" row: its amount is already in the parent.
    #[serde(default)]
    pub memo: bool,
    /// The established due-date part. `None` on a receivable or liability means
    /// that its parts are not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maturity: Option<MaturityPart>,
    /// One plain sentence that says what the row means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explanation: Option<String>,
    /// Visible text value of the current column, formatted in Finnish EUR notation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    /// Visible text value of the comparison column; absent when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentParagraph {
    pub title: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentSummary {
    pub lead_word: String,
    pub lead_amount: String,
    pub lead_text: String,
    pub three: Vec<DocumentParagraph>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentTaxStatus {
    pub kind: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterviewCard {
    /// What this company's books already say; absent when they say nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known: Option<String>,
    pub why: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub law: Option<String>,
    pub example: String,
    /// The listed cases or movements the owner reads, with the key the recorded
    /// answer uses for each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<InterviewItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterviewItem {
    pub key: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentPoint {
    pub number: u32,
    pub key: String,
    pub status: DocumentPointStatus,
    pub title: String,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interview: Option<InterviewCard>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentMaturityNotice {
    pub code: String,
    pub message: String,
    pub current_accounts: Vec<DocumentMaturityAccount>,
    pub long_term_accounts: Vec<DocumentMaturityAccount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentMaturityAccount {
    pub account: String,
    pub row_id: String,
    pub amount: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearDocument {
    pub year: i32,
    pub period_start: String,
    pub period_end: String,
    pub comparison: DocumentComparison,
    pub statements_available: bool,
    pub income: Vec<DocumentRow>,
    pub balance: Vec<DocumentRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<DocumentSummary>,
    pub points: Vec<DocumentPoint>,
    pub warnings: Vec<DocumentWarning>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maturity_notice: Option<DocumentMaturityNotice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tax: Option<DocumentTaxStatus>,
    pub notes_available: bool,
    pub notes_message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company_identity: Option<[String; 3]>,
    /// The officeholders at the time of signing, as `[office, names]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<[String; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<interview::Rules>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<interview::Note>,
}

impl YearDocument {
    pub fn render_html(&self) -> String {
        render_draft(self)
    }

    pub fn apply_micro(&mut self, statements: &Statements) -> Result<(), DomainError> {
        let micro = statements.abridged_micro()?;
        let compact = |rows: &mut Vec<DocumentRow>,
                       visible: &[&StatementRow],
                       prior: Option<&[StatementRow]>| {
            rows.retain(|row| {
                visible.iter().any(|r| r.row_id == row.row_id)
                    || prior.is_some_and(|prior| {
                        prior.iter().any(|r| {
                            r.row_id == row.row_id
                                && r.presentation.as_ref().is_some_and(|p| p.micro)
                        })
                    })
            });
        };
        let previous = match statements.comparison.as_ref() {
            Some(
                StatementComparison::Entered(f)
                | StatementComparison::Sealed(f)
                | StatementComparison::Reclassified(f),
            ) => Some(f),
            _ => None,
        };
        compact(
            &mut self.income,
            &micro.income,
            previous.map(|p| p.income.as_slice()),
        );
        compact(
            &mut self.balance,
            &micro.balance,
            previous.map(|p| p.balance.as_slice()),
        );
        Ok(())
    }
}

#[derive(Debug, Clone)]
enum RowValues {
    Single(Decimal),
    Split { long: Decimal, current: Decimal },
    Unresolved(Decimal),
}

#[derive(Debug, Clone)]
struct YearCell {
    value: RowValues,
}

/// Format a decimal amount in Finnish EUR notation: unicode minus, comma decimal
/// and non-breaking grouping spaces. A zero never prints with a sign.
pub fn format_eur(amount: Decimal) -> String {
    let mut d = amount;
    d.rescale(2);
    let zero = d.is_zero();
    if zero {
        d.set_sign_positive(true);
    }
    let negative = d.is_sign_negative() && !zero;
    let mut abs = d.abs();
    abs.rescale(2);
    let text = abs.to_string();
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, "00"));
    let mut grouped = String::new();
    for (index, ch) in whole.chars().enumerate() {
        let remaining = whole.len().saturating_sub(index);
        if index > 0 && remaining % 3 == 0 {
            grouped.push('\u{a0}');
        }
        grouped.push(ch);
    }
    let body = format!("{grouped},{fraction}");
    if negative {
        format!("−{body}")
    } else {
        body
    }
}

pub fn format_eur_unit(amount: Decimal) -> String {
    format!("{}\u{a0}€", format_eur(amount))
}

fn parse_amount(value: &str, what: &str) -> Result<Decimal, DomainError> {
    value.parse::<Decimal>().map_err(|_| {
        DomainError::Statements(format!(
            "statement {what} amount {value:?} is not a decimal number"
        ))
    })
}

/// The one display conversion for both years: an expense row's stored amount is
/// normal-positive, so it is negated once (including reversals); signed net rows
/// and the other natures keep their sign.
pub fn display_amount(row: &StatementRow) -> Result<Decimal, DomainError> {
    let stored = parse_amount(&row.amount, &row.row_id)?;
    Ok(match row.nature {
        RowNature::Expense => -stored,
        RowNature::Revenue | RowNature::Assets | RowNature::EquityLiabilities => stored,
    })
}

fn date_fi(date: Date) -> String {
    format!("{}.{}.{}", date.day(), date.month(), date.year())
}

fn range_fi(start: Date, end: Date) -> String {
    if start.year() == end.year() {
        format!("{}.{}.–{}", start.day(), start.month(), date_fi(end))
    } else {
        format!("{}–{}", date_fi(start), date_fi(end))
    }
}

fn period_and_heads(
    fiscal_year: &FiscalYear,
    period: Option<StatementPeriod>,
) -> (String, String, String) {
    let (start, end) = period
        .map(|p| (p.start, p.end))
        .unwrap_or((fiscal_year.start(), fiscal_year.end()));
    let start_s = start.to_string();
    let end_s = end.to_string();
    if fiscal_year.is_calendar_year() && start.month() == 1 && end.month() == 12 {
        let year = fiscal_year.year();
        (
            format!("1.1.–31.12.{year}"),
            format!("31.12.{year}"),
            format!("{}–{}", start_s, end_s),
        )
    } else {
        (
            range_fi(start, end),
            date_fi(end),
            format!("{}–{}", start_s, end_s),
        )
    }
}

fn previous_year_of(figures: &ComparisonFigures) -> Option<(i32, Option<StatementPeriod>)> {
    Some((figures.fiscal_year, figures.period))
}

fn previous_heads(previous_year: i32, period: Option<StatementPeriod>) -> (String, String) {
    match period {
        Some(period)
            if !(period.start.month() == 1
                && period.end.month() == 12
                && period.start.year() == period.end.year()) =>
        {
            (range_fi(period.start, period.end), date_fi(period.end))
        }
        _ => (
            format!("1.1.–31.12.{previous_year}"),
            format!("31.12.{previous_year}"),
        ),
    }
}

/// Build the read-only year-end draft from the statement projection.
///
/// `statements = None` is a legitimate state (for example an unsealed previous
/// year): the draft then names the blockers and explains that no figures can be
/// computed yet. An old layout or a row without PMA presentation is refused by
/// name instead of being improvised.
pub fn build_year_document(
    fiscal_year: &FiscalYear,
    statements: Option<&Statements>,
    comparison_missing: bool,
    mut blockers: Vec<DocumentBlocker>,
    warnings: Vec<DocumentWarning>,
    comparison_chart_version: Option<&str>,
) -> Result<YearDocument, DomainError> {
    let year = fiscal_year.year();
    let (current_income_label, current_balance_label, _) =
        period_and_heads(fiscal_year, statements.and_then(|s| s.period));

    let (kind, figures) = match statements.and_then(|s| s.comparison.as_ref()) {
        None => (DocumentComparisonKind::Missing, None),
        Some(StatementComparison::FirstFiscalYear { .. }) => {
            (DocumentComparisonKind::FirstFiscalYear, None)
        }
        Some(StatementComparison::Sealed(figures)) => {
            (DocumentComparisonKind::Sealed, Some(figures))
        }
        Some(StatementComparison::Reclassified(figures)) => {
            (DocumentComparisonKind::Reclassified, Some(figures))
        }
        Some(StatementComparison::Entered(figures)) => {
            (DocumentComparisonKind::Entered, Some(figures))
        }
    };
    // A supplied statements snapshot without a comparison is the preview's
    // current-only draft (comparison missing), never a first year and never zero.
    let kind = if statements.is_some() && comparison_missing && figures.is_none() {
        DocumentComparisonKind::Missing
    } else {
        kind
    };

    let previous_year = figures.and_then(previous_year_of);
    let (previous_income_label, previous_balance_label) = match previous_year {
        Some((prior_year, period)) => {
            let (income, balance) = previous_heads(prior_year, period);
            (Some(income), Some(balance))
        }
        None => (None, None),
    };
    let note = match statements.and_then(|s| s.comparison.as_ref()) {
        Some(StatementComparison::FirstFiscalYear { message }) => Some(message.clone()),
        Some(StatementComparison::Sealed(figures))
        | Some(StatementComparison::Reclassified(figures))
        | Some(StatementComparison::Entered(figures)) => figures.message.clone(),
        None if comparison_missing || statements.is_some() => {
            Some("Edellisen tilikauden luvut puuttuvat.".to_string())
        }
        None => None,
    };

    let comparison = DocumentComparison {
        kind,
        current_year: year,
        previous_year: previous_year.map(|(prior, _)| prior),
        current_income_label,
        current_balance_label,
        previous_income_label,
        previous_balance_label,
        note,
    };

    let Some(statements) = statements else {
        blockers.extend(unwritten_parts(None));
        let points = number_points(blockers);
        return Ok(YearDocument {
            year,
            period_start: fiscal_year.start().to_string(),
            period_end: fiscal_year.end().to_string(),
            comparison,
            statements_available: false,
            income: Vec::new(),
            balance: Vec::new(),
            summary: None,
            points,
            warnings,
            maturity_notice: None,
            tax: None,
            notes_available: false,
            notes_message: NOTES_MESSAGE.to_string(),
            company_identity: None,
            people: Vec::new(),
            rules: None,
            notes: Vec::new(),
        });
    };

    check_supported_layout(statements)?;
    let previous_figures = figures;

    let mut unresolved: Vec<UnknownDueDates> = Vec::new();
    let maturity = statements.maturity.as_ref();
    let mut income = build_rows(
        &statements.income,
        previous_figures.map(|f| f.income.as_slice()),
        kind,
        false,
        false,
        maturity,
        statements.provenance.chart_version.as_str(),
        comparison_chart_version,
        &mut unresolved,
    )?;
    let mut balance = build_rows(
        &statements.balance,
        previous_figures.map(|f| f.balance.as_slice()),
        kind,
        true,
        false,
        maturity,
        statements.provenance.chart_version.as_str(),
        comparison_chart_version,
        &mut unresolved,
    )?;

    explain_rows(
        &mut income,
        &statements.income,
        figures.map(|f| f.income.as_slice()),
        &comparison.current_balance_label,
    )?;
    explain_rows(
        &mut balance,
        &statements.balance,
        figures.map(|f| f.balance.as_slice()),
        &comparison.current_balance_label,
    )?;

    // One stable point per row whose due dates are unknown, in row order.
    for UnknownDueDates {
        row_id,
        current,
        previous,
    } in unresolved
    {
        let Some(row) = balance.iter().find(|row| row.key == row_id) else {
            continue;
        };
        blockers.push(DocumentBlocker {
            key: format!("maturity-split:{row_id}"),
            status: DocumentPointStatus::Puuttuu,
            title: format!("Mikä osa rivistä {} erääntyy vuoden sisällä?", row.label),
            detail: format!(
                "Rivillä {} on {}. Kerro, mikä osa erääntyy vuoden sisällä tilikauden päättymisestä ja mikä myöhemmin. Ohjelma ei tiedä sitä.",
                row.label,
                dated_amounts(row, &comparison, current, previous)
            ),
        });
    }
    let tax = tax_status(statements);
    if tax.kind != "computed" {
        blockers.push(DocumentBlocker {
            key: "income-tax-check".to_string(),
            status: DocumentPointStatus::Tarkista,
            title: "Onko tilikauden tulovero kirjattu oikein?".to_string(),
            detail: format!(
                "{} Vertaa kirjattua veroa verottajan päätökseen tai omaan laskelmaasi.",
                tax.text
            ),
        });
    }
    blockers.extend(maturity_check(&balance));
    blockers.extend(unwritten_parts(Some(statements)));

    let summary = build_summary(statements, previous_figures, comparison.previous_year)?;
    let maturity_notice =
        statements
            .maturity_notice
            .as_ref()
            .map(|notice| DocumentMaturityNotice {
                code: notice.code.clone(),
                message: notice.message.clone(),
                current_accounts: notice
                    .accounts
                    .iter()
                    .map(|a| DocumentMaturityAccount {
                        account: a.account.clone(),
                        row_id: a.row_id.clone(),
                        amount: a.amount.clone(),
                    })
                    .collect(),
                long_term_accounts: notice
                    .long_term_accounts
                    .iter()
                    .map(|a| DocumentMaturityAccount {
                        account: a.account.clone(),
                        row_id: a.row_id.clone(),
                        amount: a.amount.clone(),
                    })
                    .collect(),
            });

    Ok(YearDocument {
        year,
        period_start: fiscal_year.start().to_string(),
        period_end: fiscal_year.end().to_string(),
        comparison,
        statements_available: true,
        income,
        balance,
        summary: Some(summary),
        points: number_points(blockers),
        warnings,
        maturity_notice,
        tax: Some(tax),
        notes_available: false,
        notes_message: NOTES_MESSAGE.to_string(),
        company_identity: None,
        people: Vec::new(),
        rules: None,
        notes: Vec::new(),
    })
}

const NOTES_MESSAGE: &str =
    "Liitetiedot eivät ole vielä mukana. Ilman niitä tämä ei ole täydellinen tilinpäätös.";

/// What every signed document has and this draft cannot hold yet. They are points
/// like any other, so that the count at the top is everything that is left.
fn unwritten_parts(statements: Option<&Statements>) -> Vec<DocumentBlocker> {
    let point = |key: &str, title: &str, detail: &str| DocumentBlocker {
        key: key.to_string(),
        status: DocumentPointStatus::Puuttuu,
        title: title.to_string(),
        detail: detail.to_string(),
    };
    let loss = statements.is_some_and(|s| s.result.starts_with('-'));
    vec![
        point(
            "company-details",
            "Yhtiön nimi, Y-tunnus ja kotipaikka",
            "Niiden on oltava valmiissa tilinpäätöksessä samat kuin kaupparekisterissä.",
        ),
        point(
            "notes",
            "Liitetiedot",
            "Liitetiedoissa kerrotaan esimerkiksi, millä säännöillä tilinpäätös on tehty, miten oma pääoma muuttui, montako työntekijää yhtiöllä oli ja mitä vakuuksia tai muita sitoumuksia sillä on.",
        ),
        point(
            "board-proposal",
            "Hallituksen ehdotus voitonkäytöstä",
            if loss {
                "Hallitus ehdottaa, miten tappio käsitellään. Ehdotus tarvitaan myös tappiovuonna."
            } else {
                "Hallitus ehdottaa, jaetaanko osinkoa ja paljonko jää yhtiöön."
            },
        ),
        point(
            "place-and-date",
            "Paikka ja päiväys",
            "Päiväys on päivä, jona tilinpäätös allekirjoitetaan. Tilinpäätös on tehtävä neljän kuukauden kuluessa tilikauden päättymisestä.",
        ),
        point(
            "signers",
            "Allekirjoittajat",
            "Tilinpäätöksen allekirjoittavat hallitus ja toimitusjohtaja, jos yhtiöllä on sellainen.",
        ),
    ]
}

/// The program reads due dates from the accounts, so a person checks them. The
/// rows and amounts are named as the balance sheet shows them.
fn maturity_check(balance: &[DocumentRow]) -> Option<DocumentBlocker> {
    let named = |part: MaturityPart| {
        let items: Vec<String> = balance
            .iter()
            .filter(|row| row.maturity == Some(part) && !row.subtotal)
            .filter_map(|row| {
                let amount = row.current.as_deref().filter(|amount| *amount != "0,00")?;
                Some(format!("{} {amount}\u{a0}€", row.label))
            })
            .collect();
        (!items.is_empty()).then(|| join_fi(&items))
    };
    let current =
        named(MaturityPart::Current).map(|list| format!("Vuoden sisällä erääntyvät: {list}."));
    let long = named(MaturityPart::LongTerm).map(|list| format!("Myöhemmin erääntyvät: {list}."));
    let parts: Vec<String> = [current, long].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| DocumentBlocker {
        key: "maturity-check".to_string(),
        status: DocumentPointStatus::Tarkista,
        title: "Erääntyvätkö saamiset ja velat näin?".to_string(),
        detail: format!(
            "Ohjelma on päätellyt tämän siitä, mille tilille erä on kirjattu. {} Vertaa esimerkiksi lainasopimuksiin. Jos erä erääntyy toisin kuin tili osoittaa, kirjaa lyhytaikaisen erän yli vuoden päästä erääntyvä osuus saman luonteiselle pitkäaikaiselle tilille ja pitkäaikaisen erän vuoden kuluessa erääntyvä lyhennys lyhytaikaiselle tilille ennen hyväksyntää.",
            parts.join(" ")
        ),
    })
}

/// `a, b ja c`.
pub fn join_fi(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [head @ .., last] => format!("{} ja {last}", head.join(", ")),
    }
}

/// A balance row whose due dates are not known in the named years.
struct UnknownDueDates {
    row_id: String,
    current: bool,
    previous: bool,
}

/// The asked years' figures of a row with their dates, as the balance sheet
/// prints them.
fn dated_amounts(
    row: &DocumentRow,
    comparison: &DocumentComparison,
    current: bool,
    previous: bool,
) -> String {
    let mut items = Vec::new();
    if let Some(amount) = row.current.as_ref().filter(|_| current) {
        items.push(format!(
            "{amount}\u{a0}€ ({})",
            comparison.current_balance_label
        ));
    }
    if let (Some(amount), Some(date)) = (
        row.previous.as_ref().filter(|_| previous),
        &comparison.previous_balance_label,
    ) {
        items.push(format!("{amount}\u{a0}€ ({date})"));
    }
    join_fi(&items)
}

fn explain_rows(
    rows: &mut [DocumentRow],
    current: &[StatementRow],
    previous: Option<&[StatementRow]>,
    balance_date: &str,
) -> Result<(), DomainError> {
    let current = display_map(current)?;
    let previous = previous.map(display_map).transpose()?;
    for row in rows.iter_mut().filter(|row| row.explanation.is_none()) {
        row.explanation = match (row.maturity, row.subtotal) {
            (Some(MaturityPart::LongTerm), true) => Some(explain::LONG_TERM.to_string()),
            (Some(MaturityPart::Current), true) => Some(explain::CURRENT.to_string()),
            _ => explain::row(
                &row.row_id,
                &explain::RowFacts {
                    current: current.get(&row.row_id).copied().unwrap_or(Decimal::ZERO),
                    previous: previous
                        .as_ref()
                        .map(|map| map.get(&row.row_id).copied().unwrap_or(Decimal::ZERO)),
                    balance_date,
                },
            ),
        };
    }
    Ok(())
}

fn check_supported_layout(statements: &Statements) -> Result<(), DomainError> {
    if statements.provenance.kpa_policy_version != statutory_policy_version() {
        return Err(DomainError::DocumentUnsupported(format!(
            "statement layout {} is not supported for the year-end document (expected {}); sealed years keep their original layout",
            statements.provenance.kpa_policy_version,
            statutory_policy_version()
        )));
    }
    for row in statements.income.iter().chain(statements.balance.iter()) {
        if row.presentation.is_none() {
            return Err(DomainError::DocumentUnsupported(format!(
                "statement row {} has no PMA presentation; the draft cannot lay it out without guessing",
                row.row_id
            )));
        }
    }
    if let Some(figures) = statements.comparison.as_ref().and_then(|c| c.figures()) {
        for row in figures.income.iter().chain(figures.balance.iter()) {
            if row.presentation.is_none() {
                return Err(DomainError::DocumentUnsupported(format!(
                    "comparison row {} has no PMA presentation; the draft cannot lay it out without guessing",
                    row.row_id
                )));
            }
        }
    }
    Ok(())
}

fn number_points(blockers: Vec<DocumentBlocker>) -> Vec<DocumentPoint> {
    let mut seen = std::collections::BTreeMap::<String, u32>::new();
    blockers
        .into_iter()
        .enumerate()
        .map(|(index, blocker)| {
            let count = seen.entry(blocker.key.clone()).or_insert(0);
            *count += 1;
            let key = if *count == 1 {
                blocker.key
            } else {
                format!("{}#{}", blocker.key, count)
            };
            DocumentPoint {
                number: (index + 1) as u32,
                key,
                status: blocker.status,
                title: blocker.title,
                detail: blocker.detail,
                interview: None,
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn build_rows(
    current_rows: &[StatementRow],
    previous_rows: Option<&[StatementRow]>,
    comparison_kind: DocumentComparisonKind,
    balance: bool,
    previous: bool,
    maturity: Option<&MaturitySupplement>,
    chart_version: &str,
    comparison_chart_version: Option<&str>,
    unresolved: &mut Vec<UnknownDueDates>,
) -> Result<Vec<DocumentRow>, DomainError> {
    let scheduled_for = |period: MaturityPeriod| -> BTreeMap<&str, &str> {
        maturity
            .map(|supplement| {
                supplement
                    .rows
                    .iter()
                    .filter(|row| row.period == period)
                    .map(|row| (row.row_id.as_str(), row.long_term.as_str()))
                    .collect()
            })
            .unwrap_or_default()
    };
    let current_scheduled = scheduled_for(MaturityPeriod::Current);
    let previous_scheduled = scheduled_for(MaturityPeriod::Entered);
    let _ = previous;
    let previous_map: BTreeMap<&str, &StatementRow> = previous_rows
        .into_iter()
        .flatten()
        .map(|row| (row.row_id.as_str(), row))
        .collect();
    let current_map: BTreeMap<&str, &StatementRow> = current_rows
        .iter()
        .map(|row| (row.row_id.as_str(), row))
        .collect();

    // Current rows are in policy order and already aligned with the comparison;
    // append any previous-only row defensively in its own order.
    let mut order: Vec<String> = current_rows.iter().map(|row| row.row_id.clone()).collect();
    if let Some(previous) = previous_rows {
        for row in previous {
            if !current_map.contains_key(row.row_id.as_str()) {
                order.push(row.row_id.clone());
            }
        }
    }

    let mut out = Vec::new();
    for row_id in order {
        let current_row = current_map.get(row_id.as_str()).copied();
        let previous_row = previous_map.get(row_id.as_str()).copied();
        let presentation_row = current_row.or(previous_row).ok_or_else(|| {
            DomainError::Statements(format!("statement row {row_id} vanished from the draft"))
        })?;
        let presentation = presentation_row.presentation.as_ref().ok_or_else(|| {
            DomainError::DocumentUnsupported(format!(
                "statement row {row_id} has no PMA presentation"
            ))
        })?;
        let level = pma_row_depth(&row_id);
        let subtotal = presentation.subtotal;
        let maturity_scope = balance && !subtotal && pma_row_is_maturity_item(&row_id);
        let needs_schedule = pma_row_maturity_needs_schedule_for_version(&row_id, chart_version);
        let previous_needs_schedule = comparison_chart_version.map_or(needs_schedule, |version| {
            pma_row_maturity_needs_schedule_for_version(&row_id, version)
        });
        let current_long = if !subtotal {
            current_scheduled.get(row_id.as_str()).copied()
        } else {
            None
        };
        let previous_long = if !subtotal {
            previous_scheduled.get(row_id.as_str()).copied()
        } else {
            None
        };

        let current_cell = current_row.map(|row| {
            classify_cell(
                row,
                row_id.as_str(),
                maturity_scope,
                needs_schedule,
                comparison_kind,
                false,
                current_long,
            )
        });
        let current_cell = match current_cell {
            Some(cell) => Some(cell?),
            None => None,
        };
        let previous_cell = previous_row.map(|row| {
            classify_cell(
                row,
                row_id.as_str(),
                maturity_scope,
                previous_needs_schedule,
                comparison_kind,
                true,
                previous_long,
            )
        });
        let previous_cell = match previous_cell {
            Some(cell) => Some(cell?),
            None => None,
        };

        // If either year cannot be split, show the total for both years with the
        // named blocker instead of filling one year with zero or a guess.
        let is_unresolved = |cell: Option<&YearCell>| {
            matches!(cell.map(|c| &c.value), Some(RowValues::Unresolved(_)))
        };
        let current_unresolved = is_unresolved(current_cell.as_ref());
        let previous_unresolved = is_unresolved(previous_cell.as_ref());
        let any_unresolved = current_unresolved || previous_unresolved;
        let any_split = matches!(
            current_cell.as_ref().map(|c| &c.value),
            Some(RowValues::Split { .. })
        ) || matches!(
            previous_cell.as_ref().map(|c| &c.value),
            Some(RowValues::Split { .. })
        );

        if any_split && !any_unresolved {
            let label = presentation_row.label.clone();
            let (cur_long, cur_short) = split_values(current_cell.as_ref());
            let (prev_long, prev_short) = split_values(previous_cell.as_ref());
            let cur_has_long = cur_long.is_some_and(|v| !v.is_zero());
            let prev_has_long = prev_long.is_some_and(|v| !v.is_zero());
            let cur_has_short = cur_short.is_some_and(|v| !v.is_zero());
            let prev_has_short = prev_short.is_some_and(|v| !v.is_zero());
            if cur_has_long || prev_has_long {
                out.push(DocumentRow {
                    key: format!("{row_id}:long_term"),
                    row_id: row_id.clone(),
                    label: label.clone(),
                    nature: presentation_row.nature,
                    level,
                    subtotal: false,
                    parent: presentation.parent.clone(),
                    memo: false,
                    maturity: Some(MaturityPart::LongTerm),
                    explanation: None,
                    current: cur_long.map(format_eur),
                    previous: if previous_cell.is_some() {
                        prev_long.map(format_eur)
                    } else {
                        None
                    },
                });
                if cur_has_short || prev_has_short {
                    out.push(DocumentRow {
                        key: format!("{row_id}:short_term"),
                        row_id: row_id.clone(),
                        label: label.clone(),
                        nature: presentation_row.nature,
                        level,
                        subtotal: false,
                        parent: presentation.parent.clone(),
                        memo: false,
                        maturity: Some(MaturityPart::Current),
                        explanation: None,
                        current: cur_short.map(format_eur),
                        previous: if previous_cell.is_some() {
                            prev_short.map(format_eur)
                        } else {
                            None
                        },
                    });
                }
                continue;
            }
            // No long-term portion in either year: one ordinary row, all current.
            out.push(DocumentRow {
                key: row_id.clone(),
                row_id,
                label,
                nature: presentation_row.nature,
                level,
                subtotal: false,
                parent: presentation.parent.clone(),
                memo: false,
                maturity: Some(MaturityPart::Current),
                explanation: None,
                current: cur_short.map(format_eur),
                previous: if previous_cell.is_some() {
                    prev_short.map(format_eur)
                } else {
                    None
                },
            });
            continue;
        }

        let current = match current_cell.as_ref().map(|c| &c.value) {
            Some(RowValues::Single(v)) | Some(RowValues::Unresolved(v)) => Some(format_eur(*v)),
            Some(RowValues::Split { long, current }) => {
                // A lone resolved split with no split needed on the other year is
                // represented by its total so no page arithmetic is needed.
                Some(format_eur(*long + *current))
            }
            None => None,
        };
        let previous = if previous_cell.is_some() {
            match previous_cell.as_ref().map(|c| &c.value) {
                Some(RowValues::Single(v)) | Some(RowValues::Unresolved(v)) => Some(format_eur(*v)),
                Some(RowValues::Split { long, current }) => Some(format_eur(*long + *current)),
                None => None,
            }
        } else {
            None
        };
        out.push(DocumentRow {
            key: row_id.clone(),
            row_id,
            label: presentation_row.label.clone(),
            nature: presentation_row.nature,
            level,
            subtotal,
            parent: presentation.parent.clone(),
            memo: pma_row_is_memo(&presentation_row.row_id),
            maturity: None,
            explanation: any_unresolved.then(|| explain::UNRESOLVED_MATURITY.to_string()),
            current,
            previous,
        });
        if any_unresolved {
            unresolved.push(UnknownDueDates {
                row_id: presentation_row.row_id.clone(),
                current: current_unresolved,
                previous: previous_unresolved,
            });
        }
        if subtotal {
            out.extend(maturity_totals(
                presentation_row,
                current_row,
                previous_row,
                maturity,
            )?);
        }
    }

    if balance {
        check_maturity_aggregate(current_rows, previous_rows)?;
    }
    Ok(out)
}

fn classify_cell(
    row: &StatementRow,
    row_id: &str,
    maturity_scope: bool,
    needs_schedule: bool,
    comparison_kind: DocumentComparisonKind,
    is_previous: bool,
    scheduled_long: Option<&str>,
) -> Result<YearCell, DomainError> {
    let total = display_amount(row)?;
    let presentation = row.presentation.as_ref().ok_or_else(|| {
        DomainError::DocumentUnsupported(format!("statement row {row_id} has no PMA presentation"))
    })?;
    let mut cell = YearCell {
        value: RowValues::Single(total),
    };
    if !maturity_scope || presentation.subtotal {
        return Ok(cell);
    }
    if let Some(long_str) = scheduled_long {
        if presentation.long_term.is_some() {
            return Err(DomainError::Statements(format!(
                "maturity supplement row {row_id} would override a classified long-term portion"
            )));
        }
        let long = parse_amount(long_str, &format!("{row_id}.maturity.long_term"))?;
        if long < Decimal::ZERO || (total >= Decimal::ZERO && long > total) || total < Decimal::ZERO
        {
            return Err(DomainError::Statements(format!(
                "maturity supplement long-term portion {long_str} is outside the total {}",
                row.amount
            )));
        }
        cell.value = RowValues::Split {
            long,
            current: total - long,
        };
        return Ok(cell);
    }
    let entered_comparison = is_previous && comparison_kind == DocumentComparisonKind::Entered;
    if entered_comparison {
        if !total.is_zero() {
            cell.value = RowValues::Unresolved(total);
        }
        return Ok(cell);
    }
    if let Some(long_str) = presence_long(presentation) {
        let long = parse_amount(&long_str, &format!("{row_id}.presentation.long_term"))?;
        let current = total - long;
        if total >= Decimal::ZERO && (long < Decimal::ZERO || long > total) {
            return Err(DomainError::Statements(format!(
                "row {row_id} long-term portion {long_str} is outside the total {}",
                row.amount
            )));
        }
        if long + current != total {
            return Err(DomainError::Statements(format!(
                "row {row_id} maturity parts do not add up to the total {}",
                row.amount
            )));
        }
        cell.value = RowValues::Split { long, current };
        return Ok(cell);
    }
    if !needs_schedule {
        // The chart can express the row's long-term portion (and the projection
        // put none on it), or the row's accounts establish current maturity;
        // the missing long-term amount is therefore zero.
        cell.value = RowValues::Split {
            long: Decimal::ZERO,
            current: total,
        };
        return Ok(cell);
    }
    if !total.is_zero() {
        cell.value = RowValues::Unresolved(total);
    }
    Ok(cell)
}

/// The liabilities' own long-term and current totals, which the statements hold on
/// the liability total. Left out when either year does not state them.
fn maturity_totals(
    row: &StatementRow,
    current: Option<&StatementRow>,
    previous: Option<&StatementRow>,
    maturity: Option<&MaturitySupplement>,
) -> Result<Vec<DocumentRow>, DomainError> {
    let scheduled = |period: MaturityPeriod| -> Option<Decimal> {
        maturity?
            .rows
            .iter()
            .find(|r| r.period == period && r.row_id == row.row_id)
            .and_then(|r| r.long_term.parse::<Decimal>().ok())
    };
    let stated = |row: Option<&StatementRow>,
                  period: MaturityPeriod|
     -> Result<Option<(Decimal, Decimal)>, DomainError> {
        let Some(row) = row else { return Ok(None) };
        if let Some(long) = scheduled(period) {
            let total = display_amount(row)?;
            if long < Decimal::ZERO || long > total {
                return Err(DomainError::Statements(format!(
                    "maturity supplement long-term portion for {} is outside the total",
                    row.row_id
                )));
            }
            return Ok(Some((long, total - long)));
        }
        let Some(short) = row
            .presentation
            .as_ref()
            .and_then(|p| p.short_term.as_deref())
        else {
            // A row that is only there to align with the other year is zero.
            return Ok(display_amount(row)?
                .is_zero()
                .then_some((Decimal::ZERO, Decimal::ZERO)));
        };
        let short = parse_amount(short, "presentation.short_term")?;
        let long = match row.presentation.as_ref().and_then(presence_long) {
            Some(long) => parse_amount(&long, "presentation.long_term")?,
            None => Decimal::ZERO,
        };
        Ok(Some((long, short)))
    };
    let has_supplement = scheduled(MaturityPeriod::Current).is_some()
        || scheduled(MaturityPeriod::Entered).is_some();
    if (!has_supplement
        && row
            .presentation
            .as_ref()
            .is_none_or(|p| p.short_term.is_none()))
        || (current.is_some() && stated(current, MaturityPeriod::Current)?.is_none())
        || (previous.is_some() && stated(previous, MaturityPeriod::Entered)?.is_none())
    {
        return Ok(Vec::new());
    }
    let (current, previous) = (
        stated(current, MaturityPeriod::Current)?,
        stated(previous, MaturityPeriod::Entered)?,
    );
    let total =
        |suffix: &str, part, label: &str, pick: fn((Decimal, Decimal)) -> Decimal| DocumentRow {
            key: format!("{}:{suffix}", row.row_id),
            row_id: row.row_id.clone(),
            label: label.to_string(),
            nature: row.nature,
            level: pma_row_depth(&row.row_id) + 1,
            subtotal: true,
            parent: Some(row.row_id.clone()),
            memo: false,
            maturity: Some(part),
            explanation: None,
            current: current.map(|pair| format_eur(pick(pair))),
            previous: previous.map(|pair| format_eur(pick(pair))),
        };
    Ok(vec![
        total(
            "long_term",
            MaturityPart::LongTerm,
            "Pitkäaikainen vieras pääoma",
            |(long, _)| long,
        ),
        total(
            "short_term",
            MaturityPart::Current,
            "Lyhytaikainen vieras pääoma",
            |(_, short)| short,
        ),
    ])
}

fn presence_long(presentation: &crate::statements::PmaRowPresentation) -> Option<String> {
    presentation.long_term.clone()
}

fn split_values(cell: Option<&YearCell>) -> (Option<Decimal>, Option<Decimal>) {
    match cell.map(|c| &c.value) {
        Some(RowValues::Split { long, current }) => (Some(*long), Some(*current)),
        Some(RowValues::Single(v)) | Some(RowValues::Unresolved(v)) => {
            (Some(Decimal::ZERO), Some(*v))
        }
        None => (None, None),
    }
}

/// The parent liability total carries the aggregate long-term and current split;
/// the individual rows must add up to it exactly.
fn check_maturity_aggregate(
    current: &[StatementRow],
    previous: Option<&[StatementRow]>,
) -> Result<(), DomainError> {
    for (label, rows) in [("current", Some(current)), ("previous", previous)] {
        let Some(rows) = rows else { continue };
        let Some(parent) = rows
            .iter()
            .find(|row| row.row_id == "BS-LD")
            .and_then(|row| row.presentation.as_ref())
        else {
            continue;
        };
        let (Some(long_text), Some(short_text)) =
            (parent.long_term.as_deref(), parent.short_term.as_deref())
        else {
            continue;
        };
        let expected_long = parse_amount(long_text, "BS-LD.presentation.long_term")?;
        let expected_short = parse_amount(short_text, "BS-LD.presentation.short_term")?;
        let mut actual_long = Decimal::ZERO;
        let mut actual_short = Decimal::ZERO;
        for row in rows {
            let Some(presentation) = row.presentation.as_ref() else {
                continue;
            };
            if row.row_id == "BS-LD"
                || row.nature != RowNature::EquityLiabilities
                || presentation.subtotal
                || !pma_row_is_maturity_item(&row.row_id)
            {
                continue;
            }
            let total = display_amount(row)?;
            let long = presentation
                .long_term
                .as_deref()
                .map(|value| parse_amount(value, &format!("{}.long_term", row.row_id)))
                .transpose()?
                .unwrap_or(Decimal::ZERO);
            if long < Decimal::ZERO || (total >= Decimal::ZERO && long > total) {
                return Err(DomainError::Statements(format!(
                    "maturity split of {} does not fit its total {}",
                    row.row_id, row.amount
                )));
            }
            actual_long += long;
            actual_short += total - long;
        }
        if actual_long != expected_long || actual_short != expected_short {
            return Err(DomainError::Statements(format!(
                "maturity splits of the {label} liabilities add up to long-term {} and current {}, but BS-LD states long-term {} and current {}",
                format_eur(actual_long),
                format_eur(actual_short),
                format_eur(expected_long),
                format_eur(expected_short)
            )));
        }
    }
    Ok(())
}

fn display_map(rows: &[StatementRow]) -> Result<BTreeMap<String, Decimal>, DomainError> {
    let mut map = BTreeMap::new();
    for row in rows {
        map.insert(row.row_id.clone(), display_amount(row)?);
    }
    Ok(map)
}

fn totals(rows: &[StatementRow]) -> Result<(Decimal, Decimal), DomainError> {
    let mut revenue = Decimal::ZERO;
    let mut expenses = Decimal::ZERO;
    for row in rows {
        let subtotal = row
            .presentation
            .as_ref()
            .is_some_and(|presentation| presentation.subtotal);
        if subtotal {
            continue;
        }
        match row.nature {
            RowNature::Revenue => revenue += display_amount(row)?,
            RowNature::Expense => expenses -= display_amount(row)?,
            RowNature::Assets | RowNature::EquityLiabilities => {}
        }
    }
    Ok((revenue, expenses))
}

fn build_summary(
    statements: &Statements,
    previous: Option<&ComparisonFigures>,
    previous_year: Option<i32>,
) -> Result<DocumentSummary, DomainError> {
    let result = parse_amount(&statements.result, "result")?;
    let (revenue, expenses) = totals(&statements.income)?;
    let current = display_map(&statements.income)?;
    let turnover = current.get("IS-1").copied();
    let tax = current
        .get("IS-13")
        .map(|value| -*value)
        .unwrap_or(Decimal::ZERO);
    let tax_computed = matches!(statements.income_tax, Some(StatementIncomeTax::Computed(_)));
    let tax_known_zero = tax.is_zero() && tax_computed;
    let expenses_before_tax = expenses - tax;

    let lead_word = match result.cmp(&Decimal::ZERO) {
        std::cmp::Ordering::Greater => "Tilikauden voitto",
        std::cmp::Ordering::Less => "Tilikauden tappio",
        std::cmp::Ordering::Equal => "Tilikauden tulos",
    };

    let previous_map = match previous {
        Some(figures) => Some(display_map(&figures.income)?),
        None => None,
    };
    let previous_turnover = previous_map.as_ref().and_then(|m| m.get("IS-1").copied());

    let mut lead_sentences: Vec<String> = Vec::new();
    let has_turnover = turnover.is_some_and(|v| !v.is_zero());
    if result < Decimal::ZERO {
        if !has_turnover {
            lead_sentences.push("Yhtiöllä ei ollut liikevaihtoa.".to_string());
        } else if let (Some(current), Some(prior)) = (turnover, previous_turnover) {
            let change = prior - current;
            if change > Decimal::ZERO {
                lead_sentences.push(format!(
                    "Myynti pieneni {} euroa edellisestä tilikaudesta.",
                    format_eur(change)
                ));
            } else if change < Decimal::ZERO {
                lead_sentences.push(format!(
                    "Myynti kasvoi {} euroa edellisestä tilikaudesta.",
                    format_eur(-change)
                ));
            } else {
                lead_sentences.push("Myynti oli sama kuin edellisellä tilikaudella.".to_string());
            }
        }
        if expenses > revenue {
            lead_sentences.push("Kulut olivat tuottoja suuremmat.".to_string());
        }
    } else if result > Decimal::ZERO {
        if !has_turnover {
            lead_sentences.push("Yhtiöllä ei ollut liikevaihtoa.".to_string());
        }
        if revenue >= Decimal::ZERO
            && expenses_before_tax >= Decimal::ZERO
            && tax >= Decimal::ZERO
            && revenue > Decimal::ZERO
        {
            let source = if turnover == Some(revenue) {
                "myynnistä"
            } else {
                "tuotoista"
            };
            if tax > Decimal::ZERO {
                lead_sentences.push(format!(
                    "Voittoa jäi, kun {} euron {source} vähennettiin {} euroa kuluja ja {} euroa veroa.",
                    format_eur(revenue),
                    format_eur(expenses_before_tax),
                    format_eur(tax),
                ));
            } else if tax_known_zero {
                lead_sentences.push(format!(
                    "Voittoa jäi, kun {} euron {source} vähennettiin {} euroa kuluja, eikä tuloveroa ollut.",
                    format_eur(revenue),
                    format_eur(expenses_before_tax),
                ));
            } else {
                lead_sentences.push(format!(
                    "Voittoa jäi, kun {} euron {source} vähennettiin {} euroa kuluja. Tuloveroa ei ole vielä laskettu.",
                    format_eur(revenue),
                    format_eur(expenses_before_tax),
                ));
            }
        } else {
            lead_sentences.push(format!(
                "Tilikauden voitto oli {}. Tuotot olivat {} ja kulut {}.",
                format_eur_unit(result),
                format_eur_unit(revenue),
                format_eur_unit(expenses)
            ));
        }
    } else {
        lead_sentences.push(format!(
            "Tilikauden tulos oli {}.",
            format_eur_unit(Decimal::ZERO)
        ));
        if revenue == expenses && !revenue.is_zero() {
            lead_sentences.push(format!(
                "Tuotot ja kulut olivat yhtä suuret ({}).",
                format_eur_unit(revenue)
            ));
        }
    }
    let lead_text = lead_sentences.join(" ");

    let mut three = Vec::new();
    // Tulos
    let mut result_text = match result.cmp(&Decimal::ZERO) {
        std::cmp::Ordering::Greater => {
            format!("Yhtiö teki voittoa {}.", format_eur_unit(result))
        }
        std::cmp::Ordering::Less => {
            format!("Yhtiö teki tappiota {}.", format_eur_unit(-result))
        }
        std::cmp::Ordering::Equal => {
            format!("Tilikauden tulos oli {}.", format_eur_unit(Decimal::ZERO))
        }
    };
    match (previous_map.as_ref(), previous_year) {
        (_, None) => match statements.comparison.as_ref() {
            Some(StatementComparison::FirstFiscalYear { .. }) => {
                result_text.push_str(
                    " Tämä on yhtiön ensimmäinen tilikausi, joten edellisiä lukuja ei ole.",
                );
            }
            _ => result_text.push_str(" Edellisen tilikauden luvut puuttuvat."),
        },
        (Some(previous_map), Some(prior_year)) => {
            let prior_result = previous_map
                .get("IS-15")
                .copied()
                .or_else(|| previous.and_then(|figures| figures.result.parse::<Decimal>().ok()))
                .unwrap_or(Decimal::ZERO);
            match prior_result.cmp(&Decimal::ZERO) {
                std::cmp::Ordering::Greater => result_text.push_str(&format!(
                    " Vuonna {prior_year} voitto oli {}.",
                    format_eur_unit(prior_result)
                )),
                std::cmp::Ordering::Less => result_text.push_str(&format!(
                    " Vuonna {prior_year} tappio oli {}.",
                    format_eur_unit(-prior_result)
                )),
                std::cmp::Ordering::Equal => result_text.push_str(&format!(
                    " Vuonna {prior_year} tulos oli {}.",
                    format_eur_unit(Decimal::ZERO)
                )),
            }
        }
        _ => result_text.push_str(" Edellisen tilikauden luvut puuttuvat."),
    }
    three.push(DocumentParagraph {
        title: "Tulos".to_string(),
        text: result_text,
        anchor: Some("tulos".to_string()),
    });

    // Asema: debt is BS-LD only; appropriations and provisions are separate
    // funding categories and are not called debt.
    let assets = parse_amount(&statements.assets_total, "assets_total")?;
    let funding_total = parse_amount(
        &statements.equity_liabilities_total,
        "equity_liabilities_total",
    )?;
    let balance_map = display_map(&statements.balance)?;
    let equity = balance_map.get("BS-LA").copied().unwrap_or(Decimal::ZERO);
    let liabilities = balance_map.get("BS-LD").copied().unwrap_or(Decimal::ZERO);
    let other_funding = funding_total - equity - liabilities;
    let position_text = if !other_funding.is_zero() {
        let equity_note = if equity < Decimal::ZERO {
            " Oma pääoma on siis miinuksella."
        } else {
            ""
        };
        format!(
            "Tilikauden lopussa yhtiöllä oli varoja {}. Omaa pääomaa oli {}, velkaa {} sekä poistoeroa ja varauksia yhteensä {}.{equity_note}",
            format_eur_unit(assets),
            format_eur_unit(equity),
            format_eur_unit(liabilities),
            format_eur_unit(other_funding),
        )
    } else if equity < Decimal::ZERO {
        let shortfall = -equity;
        if liabilities > Decimal::ZERO || assets > Decimal::ZERO {
            format!(
                "Tilikauden lopussa yhtiöllä oli varoja {} ja velkaa {}. Velkaa on siis {} enemmän kuin varoja, eli oma pääoma on miinuksella.",
                format_eur_unit(assets),
                format_eur_unit(liabilities),
                format_eur_unit(shortfall)
            )
        } else {
            format!(
                "Yhtiön oma pääoma on miinuksella: {}.",
                format_eur_unit(equity)
            )
        }
    } else if liabilities.is_zero() {
        format!(
            "Tilikauden lopussa yhtiöllä oli varoja {} eikä velkaa. Oma pääoma on {}.",
            format_eur_unit(assets),
            format_eur_unit(equity)
        )
    } else {
        format!(
            "Tilikauden lopussa yhtiöllä oli varoja {} ja velkaa {}. Erotus {} on yhtiön omaa pääomaa.",
            format_eur_unit(assets),
            format_eur_unit(liabilities),
            format_eur_unit(equity)
        )
    };
    three.push(DocumentParagraph {
        title: "Asema".to_string(),
        text: position_text,
        anchor: Some("tase".to_string()),
    });

    // Ehdotus: the proposal belongs to the interview slice; name it missing.
    three.push(DocumentParagraph {
        title: "Ehdotus".to_string(),
        text: "Hallituksen ehdotus voitonkäytöstä puuttuu.".to_string(),
        anchor: Some("ehdotus".to_string()),
    });

    Ok(DocumentSummary {
        lead_word: lead_word.to_string(),
        lead_amount: format_eur(result),
        lead_text,
        three,
    })
}

fn tax_status(statements: &Statements) -> DocumentTaxStatus {
    let (kind, amount) = match &statements.income_tax {
        Some(StatementIncomeTax::Computed(computation)) => {
            let amount = computation.tax.clone();
            return DocumentTaxStatus {
                kind: "computed".to_string(),
                text: match amount.parse::<Decimal>() {
                    Ok(tax) if tax.is_zero() => {
                        "Ohjelman laskelman mukaan tuloveroa ei tule.".to_string()
                    }
                    Ok(tax) => format!("Ohjelma on laskenut tuloveron: {}.", format_eur_unit(tax)),
                    Err(_) => "Ohjelma on laskenut tuloveron.".to_string(),
                },
                amount: Some(amount),
            };
        }
        Some(StatementIncomeTax::NotComputed { .. }) => ("not_computed", None),
        None => ("missing", None),
    };
    DocumentTaxStatus {
        kind: kind.to_string(),
        text: "Ohjelma ei ole laskenut tuloveroa.".to_string(),
        amount,
    }
}
