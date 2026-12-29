//! PMA 1753/2015, Annexes I and V. The hierarchy is presentation data, not a
//! second ledger: leaf balances are assigned once; parents and checkpoints
//! never contribute a second time to the result or the sides of the balance sheet.

#[cfg(test)]
mod tests;

use super::*;
use aggountant_model::AccountId;
use std::collections::BTreeSet;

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

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Row {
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

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Policy {
    #[serde(rename = "source")]
    _source: String,
    version: String,
    charts: Vec<String>,
    opposite: BTreeMap<String, String>,
    contra: Vec<String>,
    long_term: Vec<String>,
    refused: BTreeMap<String, String>,
    /// Accounts that identify one of a refused generic account's rows, named
    /// only when the selected chart contains them.
    #[serde(default)]
    refusal_alternatives: BTreeMap<String, Vec<String>>,
    rows: Vec<Row>,
}

const PROFIT: &str = "IS-15";
const YEAR_EQUITY: &str = "BS-LAVI";
const RETAINED_EARNINGS: &str = "BS-LAV";
const ASSETS: &str = "BS-A";
const FUNDING: &str = "BS-L";
const LIABILITIES: &str = "BS-LD";

fn parse_policy(json: &str, label: &str) -> Policy {
    let policy: Policy = serde_json::from_str(json)
        .unwrap_or_else(|error| panic!("{label} PMA rows parse: {error}"));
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
    for (account, alternatives) in &policy.refusal_alternatives {
        assert!(
            policy.refused.contains_key(account),
            "PMA refusal alternatives name non-refused account {account}"
        );
        assert!(
            !alternatives.is_empty(),
            "PMA refusal alternatives for {account} are empty"
        );
        let mut seen = std::collections::BTreeSet::new();
        for alternative in alternatives {
            assert!(
                seen.insert(alternative),
                "PMA refusal alternatives for {account} duplicate {alternative}"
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
}

pub(crate) fn policy() -> &'static Policy {
    static POLICY: OnceLock<Policy> = OnceLock::new();
    POLICY.get_or_init(|| parse_policy(include_str!("../../data/pma-rows.json"), "bundled"))
}

/// Frozen A evidence for the proof: the pma-1 policy before edition B's additive
/// account lists were extended. Comparing the current policy against this data
/// catches an old account moved between rows, a changed refusal, contra,
/// opposite, maturity or row definition, because the source is not a copy of
/// the mutated destination.
pub(super) fn legacy_policy() -> &'static Policy {
    static LEGACY: OnceLock<Policy> = OnceLock::new();
    LEGACY.get_or_init(|| parse_policy(include_str!("../../data/pma-rows-a.json"), "legacy A"))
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

#[derive(Clone, Default)]
struct Figure {
    amount: Decimal,
    long: Decimal,
    /// Retain the parent of offsetting, visible sub-items even when it sums to zero.
    visible: bool,
    subtotal: bool,
}

/// Rows that are "of which" disclosures under a parent item (for example the
/// group-company portion of an item). They are shown under their parent but do
/// not add to it: the parent's amount already includes them.
pub(super) fn is_memo_id(id: &str) -> bool {
    id.ends_with("-group") || id.ends_with("-lease")
}

fn is_memo(row: &Row) -> bool {
    is_memo_id(&row.id)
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
        if is_memo(row) {
            // A memo row ("of which") does not add to its parent and does not
            // turn a leaf carrying its own postings into a subtotal.
            continue;
        }
        if let Some(parent) = row.parent.as_deref() {
            if contributes {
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

fn find_row<'a>(policy: &'a Policy, account: &str) -> Option<&'a Row> {
    policy
        .rows
        .iter()
        .find(|row| row.accounts.iter().any(|id| id == account))
}

/// The ordinary row for an account whose movements can matter even when its
/// closing balance is zero. This is not a classification of a closing balance.
pub(crate) fn account_in_row(account: &str, row_id: &str) -> bool {
    row_of_account(account) == Some(row_id)
}

pub(crate) fn row_of_account(account: &str) -> Option<&'static str> {
    find_row(policy(), account).map(|row| row.id.as_str())
}

fn validate_pma_shape(policy: &Policy) -> Result<(), DomainError> {
    let mut ids = BTreeSet::new();
    let mut row_positions = BTreeMap::new();
    let mut accounts = BTreeSet::new();
    for (index, row) in policy.rows.iter().enumerate() {
        if !ids.insert(row.id.as_str()) {
            return Err(DomainError::Statements(format!(
                "duplicate PMA row {}",
                row.id
            )));
        }
        row_positions.insert(row.id.as_str(), index);
        if let Some(parent) = row.parent.as_deref() {
            if !row_positions.contains_key(parent) || parent == row.id {
                return Err(DomainError::Statements(format!(
                    "PMA row {} has invalid parent {parent}",
                    row.id
                )));
            }
        }
        for account in &row.accounts {
            if !accounts.insert(account.as_str()) {
                return Err(DomainError::Statements(format!(
                    "duplicate PMA account {account}"
                )));
            }
            if policy.refused.contains_key(account) {
                return Err(DomainError::Statements(format!(
                    "ambiguous PMA account {account}"
                )));
            }
        }
    }
    for (account, opposite) in &policy.opposite {
        let normal = find_row(policy, account).ok_or_else(|| {
            DomainError::Statements(format!("PMA opposite key {account} has no normal row"))
        })?;
        let opposite_row = policy
            .rows
            .iter()
            .find(|row| &row.id == opposite)
            .ok_or_else(|| {
                DomainError::Statements(format!(
                    "PMA opposite row {opposite} for {account} does not exist"
                ))
            })?;
        if !matches!(
            (normal.nature, opposite_row.nature),
            (RowNature::Assets, RowNature::EquityLiabilities)
                | (RowNature::EquityLiabilities, RowNature::Assets)
        ) {
            return Err(DomainError::Statements(format!(
                "PMA opposite mapping {account} -> {opposite} does not cross sides"
            )));
        }
    }
    for account in &policy.contra {
        let row = find_row(policy, account).ok_or_else(|| {
            DomainError::Statements(format!("PMA contra account {account} has no row"))
        })?;
        if !matches!(row.nature, RowNature::Assets) {
            return Err(DomainError::Statements(format!(
                "PMA contra account {account} is not an asset contra account"
            )));
        }
    }
    for account in policy.refused.keys() {
        if accounts.contains(account.as_str()) {
            return Err(DomainError::Statements(format!(
                "PMA refused account {account} is also mapped"
            )));
        }
    }
    Ok(())
}

fn row_definition(row: &Row) -> (&str, &str, RowNature, Option<&str>, bool, bool, bool) {
    (
        row.id.as_str(),
        row.label.as_str(),
        row.nature,
        row.parent.as_deref(),
        row.required,
        row.running,
        row.detail,
    )
}

/// Prove that `destination` preserves every old PMA meaning and gives each new
/// account exactly one compatible destination row. `source_policy` and
/// `destination_policy` are separate so the proof also catches a changed row
/// definition or an old account moved between rows.
#[allow(clippy::too_many_arguments)]
pub(super) fn verify_extension_with_policies(
    source_policy: &Policy,
    destination_policy: &Policy,
    source_version: &str,
    destination_version: &str,
    source_accounts: &[Account],
    destination_accounts: &[Account],
    source_retained: &AccountId,
    destination_retained: &AccountId,
) -> Result<(), DomainError> {
    validate_pma_shape(source_policy)?;
    validate_pma_shape(destination_policy)?;
    if !source_policy.charts.contains(&source_version.to_string()) {
        return Err(DomainError::Statements(format!(
            "PMA policy does not list source chart {source_version}"
        )));
    }
    if !destination_policy
        .charts
        .contains(&destination_version.to_string())
    {
        return Err(DomainError::Statements(format!(
            "PMA policy does not list destination chart {destination_version}"
        )));
    }
    if source_policy.rows.len() != destination_policy.rows.len()
        || source_policy
            .rows
            .iter()
            .zip(&destination_policy.rows)
            .any(|(old, new)| row_definition(old) != row_definition(new))
    {
        return Err(DomainError::Statements(
            "PMA row definitions or order changed between editions".into(),
        ));
    }
    let source_ids: BTreeSet<&str> = source_accounts.iter().map(|a| a.id.as_str()).collect();
    for account in source_accounts {
        let id = account.id.as_str();
        let source_row = find_row(source_policy, id);
        let destination_row = find_row(destination_policy, id);
        match (source_row, destination_row) {
            (Some(source_row), Some(destination_row)) => {
                if source_row.id != destination_row.id {
                    return Err(DomainError::Statements(format!(
                        "PMA mapping for old account {id} moved from {} to {}",
                        source_row.id, destination_row.id
                    )));
                }
                if !source_row.accepts(account.kind) || !destination_row.accepts(account.kind) {
                    return Err(DomainError::Statements(format!(
                        "old account {id} ({:?}) is incompatible with PMA row {}",
                        account.kind, destination_row.id
                    )));
                }
                if source_policy.refused.contains_key(id)
                    || destination_policy.refused.contains_key(id)
                {
                    return Err(DomainError::Statements(format!(
                        "old account {id} is both mapped and refused"
                    )));
                }
            }
            (None, None) => {
                let source_reason = source_policy.refused.get(id);
                let destination_reason = destination_policy.refused.get(id);
                if source_reason.is_none() || source_reason != destination_reason {
                    return Err(DomainError::Statements(format!(
                        "old account {id} has no PMA row and its refusal reason changed or is missing"
                    )));
                }
            }
            _ => {
                return Err(DomainError::Statements(format!(
                    "old account {id} changed between a mapped row and refusal"
                )))
            }
        }
        if source_policy.contra.iter().any(|a| a == id)
            != destination_policy.contra.iter().any(|a| a == id)
        {
            return Err(DomainError::Statements(format!(
                "PMA contra treatment changed for old account {id}"
            )));
        }
        if source_policy.opposite.get(id) != destination_policy.opposite.get(id) {
            return Err(DomainError::Statements(format!(
                "PMA opposite treatment changed for old account {id}"
            )));
        }
        if source_policy.long_term.iter().any(|a| a == id)
            != destination_policy.long_term.iter().any(|a| a == id)
        {
            return Err(DomainError::Statements(format!(
                "PMA maturity treatment changed for old account {id}"
            )));
        }
    }
    for account in destination_accounts {
        let id = account.id.as_str();
        if source_ids.contains(id) {
            continue;
        }
        if destination_policy.refused.contains_key(id) {
            return Err(DomainError::Statements(format!(
                "new account {id} is refused instead of mapped"
            )));
        }
        let row = find_row(destination_policy, id).ok_or_else(|| {
            DomainError::Statements(format!("new account {id} maps to no PMA destination row"))
        })?;
        if !row.accepts(account.kind) {
            return Err(DomainError::Statements(format!(
                "new account {id} ({:?}) is incompatible with PMA row {}",
                account.kind, row.id
            )));
        }
    }
    let destination_ids: BTreeSet<&str> = destination_accounts
        .iter()
        .map(|account| account.id.as_str())
        .collect();
    for (account, alternatives) in &destination_policy.refusal_alternatives {
        if !destination_policy.refused.contains_key(account) {
            return Err(DomainError::Statements(format!(
                "PMA refusal alternatives name non-refused account {account}"
            )));
        }
        for alternative in alternatives {
            if alternative == account
                || !destination_ids.contains(alternative.as_str())
                || destination_policy.refused.contains_key(alternative)
                || find_row(destination_policy, alternative).is_none()
            {
                return Err(DomainError::Statements(format!(
                    "PMA refusal alternative {alternative} for {account} is not a mapped destination account"
                )));
            }
        }
    }
    for retained in [source_retained, destination_retained] {
        let id = retained.as_str();
        let row = find_row(destination_policy, id).ok_or_else(|| {
            DomainError::Statements(format!("retained earnings account {id} has no PMA row"))
        })?;
        if row.id != RETAINED_EARNINGS || !row.accounts.iter().any(|a| a == id) {
            return Err(DomainError::Statements(format!(
                "retained earnings account {id} is not on the retained-earnings PMA row {RETAINED_EARNINGS}"
            )));
        }
    }
    if source_retained != destination_retained {
        return Err(DomainError::Statements(format!(
            "retained earnings role changed from {source_retained} to {destination_retained}"
        )));
    }
    if find_row(destination_policy, "2251").is_some()
        || !destination_policy.refused.contains_key("2251")
    {
        return Err(DomainError::Statements(
            "current-year result account 2251 must stay refused and derived".into(),
        ));
    }
    for account in &destination_policy.long_term {
        let row = find_row(destination_policy, account).ok_or_else(|| {
            DomainError::Statements(format!("PMA long-term account {account} has no row"))
        })?;
        if !(row.id.starts_with("BS-A-BII") || row.id.starts_with(LIABILITIES)) {
            return Err(DomainError::Statements(format!(
                "PMA long-term account {account} is on a row without maturity disclosure ({})",
                row.id
            )));
        }
    }
    Ok(())
}

pub(crate) fn verify_chart_extension(
    source_version: &str,
    destination_version: &str,
    source_accounts: &[Account],
    destination_accounts: &[Account],
    source_retained: &AccountId,
    destination_retained: &AccountId,
) -> Result<(), DomainError> {
    verify_extension_with_policies(
        legacy_policy(),
        policy(),
        source_version,
        destination_version,
        source_accounts,
        destination_accounts,
        source_retained,
        destination_retained,
    )
}

pub(super) fn row_ids_in_order() -> Vec<&'static str> {
    policy().rows.iter().map(|row| row.id.as_str()).collect()
}

#[cfg(test)]
pub(super) fn row_ids() -> Vec<(&'static str, Option<&'static str>)> {
    policy()
        .rows
        .iter()
        .map(|row| (row.id.as_str(), row.parent.as_deref()))
        .collect()
}

pub(super) fn row_label(id: &str) -> Option<&'static str> {
    policy()
        .rows
        .iter()
        .find(|row| row.id == id)
        .map(|row| row.label.as_str())
}

/// The equity rows in the layout's order, as `(row_id, label)`.
pub(crate) fn equity_rows() -> impl Iterator<Item = (&'static str, &'static str)> {
    policy()
        .rows
        .iter()
        .filter(|row| row.id.starts_with("BS-LA"))
        .map(|row| (row.id.as_str(), row.label.as_str()))
}

/// Whether `row_id` sits under receivables (B II) or liabilities (D), the
/// balance-sheet items whose maturity Annex V splits into long-term and current.
pub(super) fn row_is_maturity_item(row_id: &str) -> bool {
    let policy = policy();
    is_under(policy, row_id, "BS-A-BII") || is_under(policy, row_id, LIABILITIES)
}

/// Whether the chart has any long-term account mapped to this row. A row without
/// one cannot express a long-term portion, so a chart-derived amount with no
/// long-term presentation leaves its split unresolved rather than all current.
pub(super) fn row_has_long_term_account(row_id: &str) -> bool {
    let policy = policy();
    policy
        .rows
        .iter()
        .find(|row| row.id == row_id)
        .is_some_and(|row| {
            row.accounts
                .iter()
                .any(|account| policy.long_term.contains(account))
        })
}

/// A row whose chart accounts do not establish a current maturity and which has
/// no long-term account to express a long portion either. The bundled chart maps
/// loan receivables only to the generic `1710`, so their split cannot be read from
/// the accounts and needs evidenced input (the maturity schedule added later).
pub(super) fn row_maturity_needs_schedule(row_id: &str) -> bool {
    row_id == "BS-A-BII4" && !row_has_long_term_account(row_id)
}

/// Whether the chart edition's own accounts can express a long-term portion on
/// this row. The merged policy lists edition B accounts; edition A has no
/// long-term account for trade receivables, payables and some other rows.
pub(super) fn row_has_long_term_account_for_version(row_id: &str, chart_version: &str) -> bool {
    let policy = if legacy_policy()
        .charts
        .iter()
        .any(|chart| chart == chart_version)
    {
        legacy_policy()
    } else {
        policy()
    };
    policy
        .rows
        .iter()
        .find(|row| row.id == row_id)
        .is_some_and(|row| {
            row.accounts
                .iter()
                .any(|account| policy.long_term.contains(account))
        })
}

pub(super) fn row_is_liability_maturity(row_id: &str) -> bool {
    row_is_maturity_item(row_id) && is_under(policy(), row_id, LIABILITIES)
}

pub(super) fn row_depth(row_id: &str) -> u8 {
    let policy = policy();
    let mut depth = 0u8;
    let mut current = Some(row_id);
    while let Some(id) = current {
        let Some(row) = policy.rows.iter().find(|row| row.id == id) else {
            break;
        };
        if let Some(parent) = row.parent.as_deref() {
            depth = depth.saturating_add(1);
            current = Some(parent);
        } else {
            break;
        }
    }
    depth
}

/// Build the current-layout comparison from rows entered for an adopted prior
/// year's financial statements. The current layout is the authority for the
/// row hierarchy, labels, subtotals and totals; a supplied row that disagrees
/// with what the rows add up to is refused by row id.
pub(super) fn entered_statements(
    fiscal_year: i32,
    period: Option<StatementPeriod>,
    input_rows: &[(String, Decimal)],
) -> Result<ComparisonFigures, DomainError> {
    let policy = policy();
    let mut given: BTreeMap<&str, Decimal> = BTreeMap::new();
    for (id, amount) in input_rows {
        let row = policy
            .rows
            .iter()
            .find(|row| &row.id == id)
            .ok_or_else(|| {
                DomainError::Statements(format!(
                    "comparison row {id:?} is not a row of the current statement layout"
                ))
            })?;
        if given.insert(row.id.as_str(), *amount).is_some() {
            return Err(DomainError::Statements(format!(
                "comparison row {} is given twice",
                row.id
            )));
        }
    }
    for row in policy.rows.iter().filter(|row| is_memo(row)) {
        let Some(memo_amount) = given.get(row.id.as_str()).copied() else {
            continue;
        };
        let parent_id = row.parent.as_deref().expect("memo row has a parent");
        let Some(parent_amount) = given.get(parent_id).copied() else {
            return Err(DomainError::Statements(format!(
                "comparison row {} ({}) is an \"of which\" row and needs its parent row {} in the input",
                row.id, row.label, parent_id
            )));
        };
        // Financial income and expense rows report a signed net that can be
        // reduced by offsetting components, so a positive "of which" disclosure
        // may legitimately exceed a smaller or zero parent net. Other rows
        // (for example capitalised lease rights under an asset row) are
        // nonnegative portions and cannot exceed their parent.
        if !parent_id.starts_with("IS-10") && memo_amount.abs() > parent_amount.abs() {
            return Err(DomainError::Statements(format!(
                "comparison row {} ({}) is {} but its parent row {} ({}) is only {}; an \"of which\" row cannot exceed its parent",
                row.id,
                row.label,
                statement_amount_str(memo_amount),
                parent_id,
                row_label(parent_id).unwrap_or(parent_id),
                statement_amount_str(parent_amount),
            )));
        }
    }
    let additive_parents: std::collections::BTreeSet<&str> = policy
        .rows
        .iter()
        .filter(|row| !is_memo(row))
        .filter_map(|row| row.parent.as_deref())
        .collect();
    let mut figures: BTreeMap<&str, Figure> = BTreeMap::new();
    for row in &policy.rows {
        if row.running || row.id == YEAR_EQUITY {
            continue;
        }
        if !is_memo(row) && additive_parents.contains(row.id.as_str()) {
            continue;
        }
        // Memo ("of which") rows and additive leaves are given directly; memo
        // rows do not fold into their parent.
        let amount = given.get(row.id.as_str()).copied().unwrap_or(Decimal::ZERO);
        figures.entry(row.id.as_str()).or_default().amount = amount;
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
    figures.entry(YEAR_EQUITY).or_default().amount = result;
    fold(&mut figures, policy.rows.iter().filter(|row| !row.income()));
    let mut mismatches = Vec::new();
    for row in &policy.rows {
        let Some(given_amount) = given.get(row.id.as_str()) else {
            continue;
        };
        let computed = figures
            .get(row.id.as_str())
            .map_or(Decimal::ZERO, |figure| figure.amount);
        if *given_amount != computed {
            let below: Vec<String> = policy
                .rows
                .iter()
                .filter(|child| child.parent.as_deref() == Some(row.id.as_str()))
                .filter(|child| !additive_parents.contains(child.id.as_str()))
                .filter(|child| given.contains_key(child.id.as_str()))
                .map(|child| {
                    format!(
                        "{} {}",
                        child.id,
                        statement_amount_str(
                            given
                                .get(child.id.as_str())
                                .copied()
                                .unwrap_or(Decimal::ZERO)
                        )
                    )
                })
                .collect();
            let below = if below.is_empty() {
                String::new()
            } else {
                format!(" (rows below: {})", below.join(", "))
            };
            mismatches.push(format!(
                "row {} ({}) is {} but its rows add up to {}{below}",
                row.id,
                row.label,
                statement_amount_str(*given_amount),
                statement_amount_str(computed),
            ));
        }
    }
    if !mismatches.is_empty() {
        return Err(DomainError::Statements(format!(
            "comparison does not add up: {}",
            mismatches.join("; ")
        )));
    }
    let assets = figures
        .get(ASSETS)
        .map_or(Decimal::ZERO, |figure| figure.amount);
    let funding = figures
        .get(FUNDING)
        .map_or(Decimal::ZERO, |figure| figure.amount);
    if assets != funding {
        return Err(DomainError::Statements(format!(
            "comparison balance sheet does not balance: row {ASSETS} ({}) is {} but row {FUNDING} ({}) is {}",
            row_label(ASSETS).unwrap_or(ASSETS),
            statement_amount_str(assets),
            row_label(FUNDING).unwrap_or(FUNDING),
            statement_amount_str(funding),
        )));
    }
    let (mut income, mut balance) = (Vec::new(), Vec::new());
    for row in &policy.rows {
        let figure = figures.get(row.id.as_str()).cloned().unwrap_or_default();
        if !figure.visible {
            continue;
        }
        let statement_row = StatementRow {
            row_id: row.id.clone(),
            label: row.label.clone(),
            nature: row.nature,
            amount: statement_amount_str(figure.amount),
            presentation: Some(PmaRowPresentation {
                parent: row.parent.clone(),
                subtotal: figure.subtotal || is_memo(row),
                micro: !row.detail && (!row.income() || row.parent.is_none()),
                long_term: None,
                short_term: None,
            }),
        };
        if row.income() {
            income.push(statement_row);
        } else {
            balance.push(statement_row);
        }
    }
    Ok(ComparisonFigures {
        fiscal_year,
        period,
        income,
        balance,
        result: statement_amount_str(result),
        assets_total: statement_amount_str(assets),
        equity_liabilities_total: statement_amount_str(funding),
        balanced: true,
        message: None,
    })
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
                let alternatives: Vec<&str> = policy
                    .refusal_alternatives
                    .get(account)
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .filter(|alternative| chart.contains_key(*alternative))
                    .collect();
                let hint = if alternatives.is_empty() {
                    String::new()
                } else {
                    format!("; use {} instead", alternatives.join(" or "))
                };
                return Err(DomainError::Statements(format!(
                    "account {account}: {reason}{hint}"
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
        let memo_parent = policy
            .rows
            .iter()
            .find(|row| row.id == target && is_memo(row))
            .and_then(|row| row.parent.as_deref());
        if let Some(parent) = memo_parent {
            let parent_figure = figures.entry(parent).or_default();
            parent_figure.amount += amount;
            parent_figure.visible = true;
        }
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
                // A memo row is not an additional posting amount: it is
                // already included in its parent, so it does not sum.
                subtotal: figure.subtotal || is_memo(row),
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
        comparison: None,
        income_tax: None,
        maturity: None,
        maturity_notice: (!current.is_empty() || !long_accounts.is_empty()).then(|| {
            // Edition A's statement bytes are frozen: its notice stays verbatim.
            // Charts that carry the long-term accounts added by edition B get
            // wording that names them.
            let message = if chart.contains_key("1701") && chart.contains_key("1723") {
                "The listed current balances are presented as due within one year of fiscal year-end based on their accounts, and the listed long-term balances as due after one year. Check the due dates before approving. Reclassify any long-term portion of a current balance to a suitable long-term account of the same nature, and reclassify the instalment of a long-term balance due within one year to a suitable short-term account. Long-term trade receivables, loan receivables, advances received, trade payables, and long-term receivables from associated and group companies, have their own accounts (1701, 1711, 1721, 1723, 1240, 2522, 2523). If the chart still lacks a suitable account for the item, arrange its separate statutory presentation with the preparer; do not move it to an unrelated account."
            } else {
                "The listed current balances are presented as due within one year of fiscal year-end based on their accounts, and the listed long-term balances as due after one year. Check the due dates before approving. Reclassify any long-term portion of a current balance to a suitable long-term account of the same nature, and reclassify the instalment of a long-term balance due within one year to a suitable short-term account. If the chart lacks a suitable account (for example for long-term trade receivables), arrange its separate statutory presentation with the preparer; do not move it to an unrelated account."
            };
            PmaMaturityNotice {
                code: "STATEMENTS_MATURITY_ASSUMED_CURRENT".into(),
                message: message.into(),
                accounts: current,
                long_term_accounts: long_accounts,
            }
        }),
    })
}
