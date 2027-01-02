//! The optional maturity schedule: the preparer's evidenced long-term portion
//! for a closing or entered-comparison balance whose accounts cannot establish
//! it. It is supplemental display data, never a change to a statement figure.

use std::collections::BTreeMap;

use aggountant_model::Money;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::{statement_amount_str, Statements};
use crate::{statements::pma, DomainError};

pub const MATURITY_SCHEDULE_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaturitySchedule {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub entries: Vec<MaturityScheduleEntry>,
}

fn default_version() -> u32 {
    MATURITY_SCHEDULE_VERSION
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaturityScheduleEntry {
    pub period: MaturityPeriod,
    pub row_id: String,
    pub long_term: Money,
    pub source: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaturityPeriod {
    /// The fiscal year being closed.
    Current,
    /// The previous year given as an `entered` comparison.
    Entered,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaturitySupplement {
    pub version: u32,
    pub rows: Vec<MaturitySupplementRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaturitySupplementRow {
    pub period: MaturityPeriod,
    pub row_id: String,
    pub long_term: String,
    pub source: String,
}

fn error(message: impl Into<String>) -> DomainError {
    DomainError::Statements(message.into())
}

fn row_amount(
    statements: &Statements,
    period: MaturityPeriod,
    row_id: &str,
) -> Result<Option<Decimal>, DomainError> {
    let rows = match period {
        MaturityPeriod::Current => &statements.balance,
        MaturityPeriod::Entered => {
            let Some(figures) = statements.comparison.as_ref().and_then(|c| c.figures()) else {
                return Ok(None);
            };
            &figures.balance
        }
    };
    let Some(row) = rows.iter().find(|row| row.row_id == row_id) else {
        return Ok(None);
    };
    let amount = row
        .amount
        .parse::<Decimal>()
        .map_err(|_| error(format!("statement row {row_id} has a non-decimal amount")))?;
    Ok(Some(amount))
}

fn validate_row_entry(
    statements: &Statements,
    period: MaturityPeriod,
    row_id: &str,
    long: Decimal,
    source: &str,
    expressible_chart: Option<&str>,
) -> Result<(), DomainError> {
    if source.trim().is_empty() || source.trim() != source || source.len() > 128 * 1024 {
        return Err(error(format!(
            "maturity schedule row {row_id} needs a dated source or evidence reference"
        )));
    }
    if !pma::row_is_maturity_item(row_id) || super::pma_row_is_memo(row_id) {
        return Err(error(format!(
            "maturity schedule row {row_id} is not a receivable or liability row with a maturity split"
        )));
    }
    let rows = match period {
        MaturityPeriod::Current => &statements.balance,
        MaturityPeriod::Entered => {
            let Some(figures) = statements.comparison.as_ref().and_then(|c| c.figures()) else {
                return Err(error(
                    "a maturity split for an entered period needs an entered comparison",
                ));
            };
            &figures.balance
        }
    };
    let row = rows
        .iter()
        .find(|row| row.row_id == row_id)
        .ok_or_else(|| {
            error(format!(
                "maturity schedule row {row_id} is not in the statements"
            ))
        })?;
    if row
        .presentation
        .as_ref()
        .is_none_or(|presentation| presentation.subtotal)
    {
        return Err(error(format!(
            "maturity schedule row {row_id} is a subtotal, not a balance to split"
        )));
    }
    let total = row
        .amount
        .parse::<Decimal>()
        .map_err(|_| error(format!("statement row {row_id} has a non-decimal amount")))?;
    if total <= Decimal::ZERO {
        return Err(error(format!(
            "maturity schedule row {row_id} has no positive balance to split"
        )));
    }
    if long < Decimal::ZERO || long > total {
        return Err(error(format!(
            "maturity schedule long-term portion {long} for {row_id} is outside the balance {total}"
        )));
    }
    let classified_long = row
        .presentation
        .as_ref()
        .and_then(|presentation| presentation.long_term.as_deref());
    if classified_long.is_some() {
        return Err(error(format!(
            "maturity schedule row {row_id} already has a classified long-term portion; the schedule only fills a gap the accounts cannot express"
        )));
    }
    if let Some(chart_version) = expressible_chart {
        if pma::row_has_long_term_account_for_version(row_id, chart_version) {
            return Err(error(format!(
                "maturity schedule row {row_id} can express its long-term portion with the chart's accounts; reclassify the balance to the long-term account instead of overriding the classified split"
            )));
        }
    }
    Ok(())
}

/// Validate the optional schedule (and any verified prior supplement rows) and
/// return the supplemental display rows bound to this statement set.
pub fn build_maturity_supplement(
    statements: &Statements,
    schedule: Option<&MaturitySchedule>,
    prior_rows: &[MaturitySupplementRow],
    prior_chart_version: Option<&str>,
) -> Result<Option<MaturitySupplement>, DomainError> {
    let mut rows: BTreeMap<(MaturityPeriod, String), (String, String)> = BTreeMap::new();
    if let Some(schedule) = schedule {
        if schedule.version != MATURITY_SCHEDULE_VERSION {
            return Err(error(format!(
                "unsupported maturity schedule version {}",
                schedule.version
            )));
        }
        for entry in &schedule.entries {
            if entry.long_term.currency().as_str() != "EUR" {
                return Err(error(format!(
                    "maturity schedule long-term portion for {} must be in EUR",
                    entry.row_id
                )));
            }
            let expressible_chart = match entry.period {
                MaturityPeriod::Current => {
                    Some(statements.provenance.chart_version.as_str())
                }
                MaturityPeriod::Entered => match statements.comparison {
                    Some(
                        super::StatementComparison::Sealed(_)
                        | super::StatementComparison::Reclassified(_),
                    ) => prior_chart_version,
                    Some(super::StatementComparison::Entered(_)) => None,
                    _ => {
                        return Err(error(
                            "a maturity schedule entered-period row is only for an entered comparison, or for an unresolved row in a sealed comparison",
                        ))
                    }
                },
            };
            validate_row_entry(
                statements,
                entry.period,
                &entry.row_id,
                entry.long_term.amount(),
                &entry.source,
                expressible_chart,
            )?;
            let key = (entry.period, entry.row_id.clone());
            if rows
                .insert(
                    key,
                    (
                        statement_amount_str(entry.long_term.amount()),
                        entry.source.clone(),
                    ),
                )
                .is_some()
            {
                return Err(error(format!(
                    "maturity schedule names row {} twice for one period",
                    entry.row_id
                )));
            }
        }
    }
    for row in prior_rows {
        if row.period != MaturityPeriod::Entered {
            continue;
        }
        let long = row.long_term.parse::<Decimal>().map_err(|_| {
            error(format!(
                "prior maturity supplement row {} has a non-decimal long-term portion",
                row.row_id
            ))
        })?;
        validate_row_entry(
            statements,
            MaturityPeriod::Entered,
            &row.row_id,
            long,
            &row.source,
            None,
        )?;
        if rows
            .insert(
                (MaturityPeriod::Entered, row.row_id.clone()),
                (statement_amount_str(long), row.source.clone()),
            )
            .is_some()
        {
            return Err(error(format!(
                "maturity schedule and prior supplement both name entered row {}",
                row.row_id
            )));
        }
    }

    // A scheduled liability row also changes the aggregate long-term total on
    // BS-LD; derive that total from the same classified and scheduled amounts.
    for period in [MaturityPeriod::Current, MaturityPeriod::Entered] {
        let scheduled_liabilities: Vec<(String, Decimal)> = rows
            .iter()
            .filter_map(|((p, row_id), (long, _))| {
                if *p == period
                    && row_id.as_str() != "BS-LD"
                    && pma::row_is_liability_maturity(row_id)
                {
                    Some((row_id.clone(), long.parse::<Decimal>().unwrap_or_default()))
                } else {
                    None
                }
            })
            .collect();
        if scheduled_liabilities.is_empty() {
            continue;
        }
        let parent_rows = match period {
            MaturityPeriod::Current => &statements.balance,
            MaturityPeriod::Entered => {
                match statements.comparison.as_ref().and_then(|c| c.figures()) {
                    Some(figures) => &figures.balance,
                    None => continue,
                }
            }
        };
        let Some(parent) = parent_rows.iter().find(|row| row.row_id == "BS-LD") else {
            continue;
        };
        let total = parent.amount.parse::<Decimal>().unwrap_or_default();
        let classified = parent
            .presentation
            .as_ref()
            .and_then(|p| p.long_term.as_deref())
            .and_then(|value| value.parse::<Decimal>().ok())
            .unwrap_or_default();
        let extra: Decimal = scheduled_liabilities.iter().map(|(_, long)| *long).sum();
        let long = classified + extra;
        if long > total {
            return Err(error(format!(
                "maturity schedule long-term portions of liabilities exceed the liability total {total}"
            )));
        }
        let source = "combined from the classified balances and the maturity schedule".to_string();
        rows.insert(
            (period, "BS-LD".to_string()),
            (statement_amount_str(long), source),
        );
    }

    if rows.is_empty() {
        return Ok(None);
    }
    let rows = rows
        .into_iter()
        .map(
            |((period, row_id), (long_term, source))| MaturitySupplementRow {
                period,
                row_id,
                long_term,
                source,
            },
        )
        .collect();
    Ok(Some(MaturitySupplement {
        version: MATURITY_SCHEDULE_VERSION,
        rows,
    }))
}

/// Verify a prior sealed year's supplement against its statements. Only rows for
/// that year's current period are carried into a new comparison.
pub fn verify_maturity_supplement(
    statements: &Statements,
    supplement: &MaturitySupplement,
) -> Result<Vec<MaturitySupplementRow>, DomainError> {
    if supplement.version != MATURITY_SCHEDULE_VERSION {
        return Err(error(format!(
            "unsupported prior maturity supplement version {}",
            supplement.version
        )));
    }
    let mut out = Vec::new();
    let mut parent_long: Option<Decimal> = None;
    let mut liability_leaf_long = Decimal::ZERO;
    for row in &supplement.rows {
        if row.period != MaturityPeriod::Current {
            continue;
        }
        let long = row.long_term.parse::<Decimal>().map_err(|_| {
            error(format!(
                "prior maturity supplement row {} has a non-decimal long-term portion",
                row.row_id
            ))
        })?;
        if row.row_id == "BS-LD" {
            let Some(total) = row_amount(statements, MaturityPeriod::Current, "BS-LD")? else {
                return Err(error("prior maturity supplement names a missing BS-LD row"));
            };
            if long < Decimal::ZERO || long > total {
                return Err(error(
                    "prior maturity supplement BS-LD long-term portion is outside the liability total",
                ));
            }
            parent_long = Some(long);
            continue;
        }
        validate_row_entry(
            statements,
            MaturityPeriod::Current,
            &row.row_id,
            long,
            &row.source,
            Some(statements.provenance.chart_version.as_str()),
        )?;
        if pma::row_is_liability_maturity(&row.row_id) {
            liability_leaf_long += long;
        }
        out.push(MaturitySupplementRow {
            period: MaturityPeriod::Entered,
            row_id: row.row_id.clone(),
            long_term: statement_amount_str(long),
            source: row.source.clone(),
        });
    }
    if let Some(parent_long) = parent_long {
        let parent = statements
            .balance
            .iter()
            .find(|row| row.row_id == "BS-LD")
            .ok_or_else(|| error("prior maturity supplement names a missing BS-LD row"))?;
        let classified = parent
            .presentation
            .as_ref()
            .and_then(|p| p.long_term.as_deref())
            .and_then(|value| value.parse::<Decimal>().ok())
            .unwrap_or_default();
        if parent_long != classified + liability_leaf_long {
            return Err(error(
                "prior maturity supplement BS-LD aggregate does not match its classified and scheduled children",
            ));
        }
    }
    Ok(out)
}
