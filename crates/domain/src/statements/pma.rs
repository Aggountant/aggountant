//! PMA 1753/2015, Annexes I and V. The hierarchy is presentation data, not a
//! second ledger: leaf balances are assigned once; parents and checkpoints
//! never contribute a second time to the result or the sides of the balance sheet.

#[cfg(test)]
mod tests;

use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PmaRowPresentation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// A parent or a cumulative subtotal, not an additional posting amount.
    pub subtotal: bool,
    pub micro: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub long_term: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short_term: Option<String>,
}

/// Closing balances for which the chart gives no noncurrent portion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PmaMaturityNotice {
    pub code: String,
    pub message: String,
    /// Balances presented as due within one year based on their accounts.
    pub accounts: Vec<PmaCurrentBalance>,
    /// Balances presented as due after one year based on their accounts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub long_term_accounts: Vec<PmaCurrentBalance>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PmaCurrentBalance {
    pub account: String,
    pub row_id: String,
    pub amount: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    id: String,
    label: String,
    nature: RowNature,
    parent: Option<String>,
    #[serde(default)]
    accounts: Vec<String>,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    running: bool,
    #[serde(default)]
    detail: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    #[serde(rename = "source")]
    _source: String,
    version: String,
    charts: Vec<String>,
    opposite: BTreeMap<String, String>,
    contra: Vec<String>,
    long_term: Vec<String>,
    refused: BTreeMap<String, String>,
    rows: Vec<Row>,
}

const PROFIT: &str = "IS-15";
const YEAR_EQUITY: &str = "BS-LAVI";
const RETAINED_EARNINGS: &str = "BS-LAV";
const ASSETS: &str = "BS-A";
const FUNDING: &str = "BS-L";
const LIABILITIES: &str = "BS-LD";

fn policy() -> &'static Policy {
    static POLICY: OnceLock<Policy> = OnceLock::new();
    POLICY.get_or_init(|| {
        let policy: Policy = serde_json::from_str(include_str!("../../data/pma-rows.json"))
            .expect("bundled PMA rows parse");
        let mut ids = std::collections::BTreeSet::new();
        let mut accounts = std::collections::BTreeSet::new();
        for row in &policy.rows {
            assert!(ids.insert(row.id.as_str()), "duplicate PMA row {}", row.id);
            if let Some(parent) = &row.parent {
                assert!(
                    parent != &row.id && ids.contains(parent.as_str()),
                    "PMA parents must precede their children"
                );
            }
            for id in &row.accounts {
                assert!(accounts.insert(id), "duplicate PMA account {id}");
                assert!(
                    !policy.refused.contains_key(id),
                    "ambiguous PMA account {id}"
                );
            }
        }
        for (account, opposite) in &policy.opposite {
            let normal = policy
                .rows
                .iter()
                .find(|r| r.accounts.contains(account))
                .expect("PMA normal row exists");
            let opposite = policy
                .rows
                .iter()
                .find(|r| &r.id == opposite)
                .expect("PMA opposite row exists");
            assert!(matches!(
                (normal.nature, opposite.nature),
                (RowNature::Assets, RowNature::EquityLiabilities)
                    | (RowNature::EquityLiabilities, RowNature::Assets)
            ));
        }
        policy
    })
}

/// The default for an open year. Its version is independent of the chart edition.
pub fn statutory_policy_version() -> &'static str {
    &policy().version
}

impl Row {
    fn income(&self) -> bool {
        matches!(self.nature, RowNature::Revenue | RowNature::Expense)
    }

    fn accepts(&self, kind: AccountKind) -> bool {
        matches!(
            (self.nature, kind),
            (RowNature::Revenue, AccountKind::Income)
                | (RowNature::Expense, AccountKind::Expense)
                | (RowNature::Assets, AccountKind::Asset)
                | (
                    RowNature::EquityLiabilities,
                    AccountKind::Equity | AccountKind::Liability
                )
        )
    }
}

#[derive(Default)]
struct Figure {
    amount: Decimal,
    long: Decimal,
    /// Retain the parent of offsetting, visible sub-items even when it sums to zero.
    visible: bool,
    subtotal: bool,
}

fn fold<'a>(
    figures: &mut BTreeMap<&'a str, Figure>,
    rows: impl DoubleEndedIterator<Item = &'a Row>,
) {
    for row in rows.rev() {
        let figure = figures.entry(&row.id).or_default();
        figure.visible |= row.required || !figure.amount.is_zero();
        // A placeholder row with no postings and no visible children is not a
        // child of anything: it must not turn a row that carries its own
        // postings into a subtotal.
        let contributes = figure.visible || !figure.amount.is_zero() || !figure.long.is_zero();
        if contributes {
            if let Some(parent) = row.parent.as_deref() {
                let amount = figure.amount;
                let long = figure.long;
                let visible = figure.visible;
                let parent_figure = figures.entry(parent).or_default();
                // Within an income group, expenses are shown normal-positive. A
                // mixed group (financial items) reports its signed net contribution.
                if row.nature == RowNature::Expense && parent == "IS-10" {
                    parent_figure.amount -= amount;
                } else {
                    parent_figure.amount += amount;
                }
                parent_figure.long += long;
                parent_figure.visible |= visible;
                parent_figure.subtotal = true;
            }
        }
    }
}

/// Whether a balance-sheet account normally belongs to the receivable or payable
/// side of the layout, and has no opposite-side row where the layout presents
/// that balance legitimately (a VAT refund, an overdraft, an accrual).
pub(crate) fn is_receivable_or_payable_account(account: &str) -> bool {
    let policy = policy();
    if policy.opposite.contains_key(account) {
        return false;
    }
    policy
        .rows
        .iter()
        .find(|row| row.accounts.iter().any(|listed| listed == account))
        .is_some_and(|row| {
            is_under(policy, &row.id, "BS-A-BII")
                || is_under(policy, &row.id, LIABILITIES)
                // "Muut saamiset" under Investments is the long-term receivable row.
                || row.id == "BS-A-AIII6"
        })
}

/// Whether `row_id` is `ancestor` or one of its descendants in the layout tree.
fn is_under(policy: &Policy, row_id: &str, ancestor: &str) -> bool {
    let mut current = Some(row_id);
    while let Some(id) = current {
        if id == ancestor {
            return true;
        }
        current = policy
            .rows
            .iter()
            .find(|row| row.id == id)
            .and_then(|row| row.parent.as_deref());
    }
    false
}

pub(super) fn project(
    year: &FiscalYear,
    opening: Option<&OpeningBalance>,
    chart: &BTreeMap<&str, AccountKind>,
    balances: &BTreeMap<String, Decimal>,
    provenance: StatementProvenance,
) -> Result<Statements, DomainError> {
    let policy = policy();
    if !policy.charts.contains(&provenance.chart_version) {
        return Err(DomainError::Statements(format!(
            "chart {} has no PMA statement account mapping",
            provenance.chart_version
        )));
    }
    let account_rows: BTreeMap<_, _> = policy
        .rows
        .iter()
        .flat_map(|row| {
            row.accounts
                .iter()
                .map(move |account| (account.as_str(), row))
        })
        .collect();
    let mut figures: BTreeMap<&str, Figure> = BTreeMap::new();
    let mut current = Vec::new();
    let mut long_accounts = Vec::new();
    for (account, signed) in balances {
        let Some(&kind) = chart.get(account.as_str()) else {
            return Err(DomainError::Statements(format!(
                "account {account} has postings but is not in the chart"
            )));
        };
        let Some(&normal) = account_rows.get(account.as_str()) else {
            if let Some(reason) = policy.refused.get(account) {
                if signed.is_zero() {
                    continue;
                }
                return Err(DomainError::Statements(format!(
                    "account {account}: {reason}"
                )));
            }
            return Err(DomainError::Statements(format!(
                "account {account} maps to no PMA row"
            )));
        };
        if !normal.accepts(kind) {
            return Err(DomainError::Statements(format!(
                "account {account} ({kind:?}) is incompatible with PMA row {}",
                normal.id
            )));
        }
        let bal = account_balance(kind, *signed);
        if bal.is_zero() {
            continue;
        }
        let contra = policy.contra.contains(account);
        if contra && bal > Decimal::ZERO {
            return Err(DomainError::Statements(format!(
                "account {account} has a debit accumulated depreciation balance"
            )));
        }
        let (target, amount) =
            if bal < Decimal::ZERO && !normal.income() && !contra && normal.id != RETAINED_EARNINGS
            {
                let opposite = policy.opposite.get(account).ok_or_else(|| {
                    DomainError::Statements(format!(
                "account {account} has a balance on the opposite side and no PMA row for it"
            ))
                })?;
                (opposite.as_str(), -bal)
            } else {
                (normal.id.as_str(), bal)
            };
        let figure = figures.entry(target).or_default();
        figure.amount += amount;
        if policy.long_term.contains(account) {
            figure.long += amount;
            long_accounts.push(PmaCurrentBalance {
                account: account.clone(),
                row_id: target.to_string(),
                amount: statement_amount_str(amount),
            });
        } else if is_under(policy, target, "BS-A-BII") || is_under(policy, target, LIABILITIES) {
            // Annex V discloses maturity in receivables (B II) and debt (D),
            // not cash, investments (B III), appropriations, or provisions. Use the
            // destination row so an overdraft also appears in this notice.
            current.push(PmaCurrentBalance {
                account: account.clone(),
                row_id: target.to_string(),
                amount: statement_amount_str(amount),
            });
        }
    }
    fold(&mut figures, policy.rows.iter().filter(|row| row.income()));
    let mut result = Decimal::ZERO;
    for row in policy
        .rows
        .iter()
        .filter(|row| row.income() && row.parent.is_none())
    {
        let figure = figures.entry(&row.id).or_default();
        if row.running {
            figure.amount = result;
            figure.subtotal = true;
        } else if row.nature == RowNature::Expense {
            result -= figure.amount;
        } else {
            result += figure.amount;
        }
    }
    debug_assert_eq!(result, figures[PROFIT].amount);
    figures.entry(YEAR_EQUITY).or_default().amount = result;
    fold(&mut figures, policy.rows.iter().filter(|row| !row.income()));
    let assets = figures[ASSETS].amount;
    let funding = figures[FUNDING].amount;

    let (mut income, mut balance) = (Vec::new(), Vec::new());
    for row in &policy.rows {
        let figure = &figures[row.id.as_str()];
        if !figure.visible {
            continue;
        }
        let amount = statement_amount_str(figure.amount);
        let statement_row = StatementRow {
            row_id: row.id.clone(),
            label: row.label.clone(),
            nature: row.nature,
            amount,
            presentation: Some(PmaRowPresentation {
                parent: row.parent.clone(),
                subtotal: figure.subtotal,
                // Chapter 4 §1: show the top-level income rows with turnover
                // (do not elect gross profit); §2: retain named equity items.
                micro: !row.detail && (!row.income() || row.parent.is_none()),
                long_term: (!figure.long.is_zero()
                    && !matches!(row.id.as_str(), ASSETS | FUNDING | "BS-A-B"))
                .then(|| statement_amount_str(figure.long)),
                short_term: (row.id == LIABILITIES)
                    .then(|| statement_amount_str(figure.amount - figure.long)),
            }),
        };
        if row.income() {
            income.push(statement_row);
        } else {
            balance.push(statement_row);
        }
    }
    Ok(Statements {
        fiscal_year: year.year(),
        period: StatementPeriod::of(year),
        income,
        balance,
        result: statement_amount_str(result),
        assets_total: statement_amount_str(assets),
        equity_liabilities_total: statement_amount_str(funding),
        balanced: assets == funding,
        opening_balance_source: opening.map(|o| o.source().clone()),
        provenance,
        maturity_notice: (!current.is_empty() || !long_accounts.is_empty()).then(|| PmaMaturityNotice {
            code: "STATEMENTS_MATURITY_ASSUMED_CURRENT".into(),
            message: "The listed current balances are presented as due within one year of fiscal year-end based on their accounts, and the listed long-term balances as due after one year. Check the due dates before approving. Reclassify any long-term portion of a current balance to a suitable long-term account of the same nature, and reclassify the instalment of a long-term balance due within one year to a suitable short-term account. If the chart lacks a suitable account (for example for long-term trade receivables), arrange its separate statutory presentation with the preparer; do not move it to an unrelated account.".into(),
            accounts: current,
            long_term_accounts: long_accounts,
        }),
    })
}
