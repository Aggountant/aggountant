//! The read-only year-end document draft: the statement rows turned into the
//! Selitys draft with plain-language summary sentences, named missing pieces and
//! an HTML rendering. The draft never fills a gap with zero or a guess.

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
    pma_row_depth, pma_row_has_long_term_account, pma_row_is_maturity_item,
    pma_row_maturity_needs_schedule, statutory_policy_version, ComparisonFigures, RowNature,
    StatementComparison, StatementRow, Statements,
};
use crate::{DomainError, StatementPeriod};

/// One blocker or missing input the process adapter found, in plain Finnish for
/// the owner's draft. `key` is stable across redraws of the same situation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentBlocker {
    pub key: String,
    pub title: String,
    pub detail: String,
}

/// One non-blocking warning, kept visible in the draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentWarning {
    pub code: String,
    pub message: String,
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

impl MaturityPart {
    pub fn fi(self) -> &'static str {
        match self {
            Self::LongTerm => "pitkäaikainen",
            Self::Current => "lyhytaikainen",
        }
    }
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maturity: Option<MaturityPart>,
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
pub struct DocumentPoint {
    pub number: u32,
    pub key: String,
    pub status: String,
    pub title: String,
    pub detail: String,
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
}

impl YearDocument {
    pub fn render_html(&self) -> String {
        render_draft(self)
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
            Some("Edellisen vuoden vertailutiedot puuttuvat.".to_string())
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
        let mut points = number_points(blockers);
        points.shrink_to_fit();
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
        });
    };

    check_supported_layout(statements)?;
    let previous_figures = figures;

    let mut unresolved: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let income = build_rows(
        &statements.income,
        previous_figures.map(|f| f.income.as_slice()),
        kind,
        false,
        &mut unresolved,
    )?;
    let balance = build_rows(
        &statements.balance,
        previous_figures.map(|f| f.balance.as_slice()),
        kind,
        true,
        &mut unresolved,
    )?;

    // Maturity blockers, one stable point per unresolved row, in row order.
    let mut maturity_points = Vec::new();
    for (row_id, reasons) in unresolved {
        let label = crate::statements::pma_row_label(&row_id).unwrap_or(row_id.as_str());
        let detail = format!(
            "Eräpäiväjakoa ei voi päätellä kirjanpidosta: {}. Pitkäaikainen ja lyhytaikainen osuus on vahvistettava ennen allekirjoitusta.",
            reasons.join("; ")
        );
        maturity_points.push(DocumentBlocker {
            key: format!("maturity-split:{row_id}"),
            title: format!("Eräpäiväjako puuttuu: {label}"),
            detail,
        });
    }
    blockers.extend(maturity_points);

    let summary = build_summary(statements, previous_figures, comparison.previous_year, year)?;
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
    let tax = Some(tax_status(statements.income_tax.as_ref()));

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
        tax,
        notes_available: false,
        notes_message: NOTES_MESSAGE.to_string(),
    })
}

const NOTES_MESSAGE: &str = "Liitetiedot eivät sisälly tähän luonnoksen vaiheeseen. Niitä ei ole vielä laadittu, eikä tämä luonnos ole täydellinen tilinpäätös.";

pub const NOTES_UNAVAILABLE_MESSAGE: &str = NOTES_MESSAGE;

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
                status: "Puuttuu".to_string(),
                title: blocker.title,
                detail: blocker.detail,
            }
        })
        .collect()
}

fn build_rows(
    current_rows: &[StatementRow],
    previous_rows: Option<&[StatementRow]>,
    comparison_kind: DocumentComparisonKind,
    balance: bool,
    unresolved: &mut BTreeMap<String, Vec<String>>,
) -> Result<Vec<DocumentRow>, DomainError> {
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
        let can_express_long = pma_row_has_long_term_account(&row_id);

        let current_cell = current_row.map(|row| {
            classify_cell(
                row,
                row_id.as_str(),
                maturity_scope,
                can_express_long,
                comparison_kind,
                false,
                unresolved,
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
                can_express_long,
                comparison_kind,
                true,
                unresolved,
            )
        });
        let previous_cell = match previous_cell {
            Some(cell) => Some(cell?),
            None => None,
        };

        // If either year cannot be split, show the total for both years with the
        // named blocker instead of filling one year with zero or a guess.
        let any_unresolved = matches!(
            current_cell.as_ref().map(|c| &c.value),
            Some(RowValues::Unresolved(_))
        ) || matches!(
            previous_cell.as_ref().map(|c| &c.value),
            Some(RowValues::Unresolved(_))
        );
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
                    label: format!("{label} ({})", MaturityPart::LongTerm.fi()),
                    nature: presentation_row.nature,
                    level,
                    subtotal: false,
                    maturity: Some(MaturityPart::LongTerm),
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
                        label: format!("{label} ({})", MaturityPart::Current.fi()),
                        nature: presentation_row.nature,
                        level,
                        subtotal: false,
                        maturity: Some(MaturityPart::Current),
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
            // No long-term portion in either year: one ordinary row, no split label.
            out.push(DocumentRow {
                key: row_id.clone(),
                row_id,
                label,
                nature: presentation_row.nature,
                level,
                subtotal: false,
                maturity: None,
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
            maturity: None,
            current,
            previous,
        });
    }

    if balance {
        check_maturity_aggregate(current_rows, previous_rows)?;
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn classify_cell(
    row: &StatementRow,
    row_id: &str,
    maturity_scope: bool,
    can_express_long: bool,
    comparison_kind: DocumentComparisonKind,
    is_previous: bool,
    unresolved: &mut BTreeMap<String, Vec<String>>,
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
    let entered_comparison = is_previous && comparison_kind == DocumentComparisonKind::Entered;
    if entered_comparison {
        if !total.is_zero() {
            unresolved
                .entry(row_id.to_string())
                .or_default()
                .push(format!("aiemman vuoden luku {}", format_eur_unit(total)));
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
    if can_express_long || !pma_row_maturity_needs_schedule(row_id) {
        // The chart can express the row's long-term portion and the projection
        // put none on it, or the chart's accounts explicitly establish current
        // maturity; the missing long-term amount is therefore zero.
        cell.value = RowValues::Split {
            long: Decimal::ZERO,
            current: total,
        };
        return Ok(cell);
    }
    if !total.is_zero() {
        unresolved
            .entry(row_id.to_string())
            .or_default()
            .push(format!("{} {}", row.label, format_eur_unit(total)));
        cell.value = RowValues::Unresolved(total);
    }
    Ok(cell)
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
    year: i32,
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
        lead_sentences.push(format!(
            "Yhtiö teki tappiota {} vuonna {year}.",
            format_eur_unit(-result)
        ));
        if !has_turnover {
            lead_sentences.push("Yhtiöllä ei ollut liikevaihtoa.".to_string());
        } else if let (Some(current), Some(prior)) = (turnover, previous_turnover) {
            let change = prior - current;
            if change > Decimal::ZERO {
                lead_sentences.push(format!(
                    "Myynti pieneni {} edellisestä vuodesta.",
                    format_eur_unit(change)
                ));
            } else if change < Decimal::ZERO {
                lead_sentences.push(format!(
                    "Myynti kasvoi {} edellisestä vuodesta.",
                    format_eur_unit(-change)
                ));
            } else {
                lead_sentences.push("Myynti oli sama kuin edellisenä vuonna.".to_string());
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
                    "Voittoa jäi, kun {} {source} vähennettiin {} kuluja ja {} veroa.",
                    format_eur_unit(revenue),
                    format_eur_unit(expenses_before_tax),
                    format_eur_unit(tax),
                ));
            } else if tax_known_zero {
                lead_sentences.push(format!(
                    "Voittoa jäi, kun {} {source} vähennettiin {} kuluja, eikä tuloveroa ollut.",
                    format_eur_unit(revenue),
                    format_eur_unit(expenses_before_tax),
                ));
            } else {
                lead_sentences.push(format!(
                    "Voittoa jäi, kun {} {source} vähennettiin {} kuluja. Tuloveroa ei ole vielä laskettu.",
                    format_eur_unit(revenue),
                    format_eur_unit(expenses_before_tax),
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
                    " Tämä on yhtiön ensimmäinen tilikausi, joten edellisen vuoden vertailutietoja ei ole.",
                );
            }
            _ => result_text.push_str(" Edellisen vuoden vertailutieto puuttuu."),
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
        _ => result_text.push_str(" Edellisen vuoden vertailutieto puuttuu."),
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
            " Oma pääoma on negatiivinen."
        } else {
            ""
        };
        format!(
            "Vuoden lopussa yhtiön varat olivat {}. Oma pääoma oli {}, vieras pääoma {} ja muu rahoitus (varaukset ja tilinpäätössiirtojen kertymä) {}.{equity_note}",
            format_eur_unit(assets),
            format_eur_unit(equity),
            format_eur_unit(liabilities),
            format_eur_unit(other_funding),
        )
    } else if equity < Decimal::ZERO {
        let shortfall = -equity;
        if liabilities > Decimal::ZERO || assets > Decimal::ZERO {
            format!(
                "Vuoden lopussa yhtiöllä oli varoja {} ja velkaa {}. Velkaa on siis {} enemmän kuin varoja, eli oma pääoma on negatiivinen.",
                format_eur_unit(assets),
                format_eur_unit(liabilities),
                format_eur_unit(shortfall)
            )
        } else {
            format!(
                "Yhtiön oma pääoma on negatiivinen: {}.",
                format_eur_unit(equity)
            )
        }
    } else if liabilities.is_zero() {
        format!(
            "Vuoden lopussa yhtiöllä oli varoja {} eikä velkaa. Oma pääoma on {}.",
            format_eur_unit(assets),
            format_eur_unit(equity)
        )
    } else {
        format!(
            "Vuoden lopussa yhtiöllä oli varoja {} ja velkaa {}. Erotus {} on yhtiön omaa pääomaa.",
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

fn tax_status(tax: Option<&StatementIncomeTax>) -> DocumentTaxStatus {
    match tax {
        Some(StatementIncomeTax::Computed(computation)) => DocumentTaxStatus {
            kind: "computed".to_string(),
            text: format!(
                "Tulovero on laskettu kirjanpidosta: {}.",
                format_eur_unit(computation.tax.parse::<Decimal>().unwrap_or(Decimal::ZERO))
            ),
            amount: Some(computation.tax.clone()),
        },
        Some(StatementIncomeTax::NotComputed { message: _ }) => DocumentTaxStatus {
            kind: "not_computed".to_string(),
            text: "Tuloveroa ei ole laskettu tässä luonnoksessa.".to_string(),
            amount: None,
        },
        None => DocumentTaxStatus {
            kind: "missing".to_string(),
            text: "Tuloveron tila puuttuu tästä luonnoksesta.".to_string(),
            amount: None,
        },
    }
}
