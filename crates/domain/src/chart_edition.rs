//! Proof that a newer chart edition is a strict, meaning-preserving successor of
//! the earlier one. The proof compares the actual chart, role, settlement,
//! retained-result and statement mapping data instead of a hand-written list of
//! exceptions, so a rename, removal, re-kind, changed role or changed mapping is
//! refused loudly before an edition can be offered for activation.

use std::collections::{BTreeMap, BTreeSet};

use aggountant_model::{Account, AccountId, AccountKind};

use crate::statements::{
    kpa_policy_for_chart, validate_kpa_policy, verify_chart_extension, verify_kpa_extension,
};
use crate::vat::{
    validate_vat_account_role_table, SettlementAccountRoleTable, VatAccountRoleTable,
};
use crate::DomainError;

fn chart_map<'a>(
    accounts: &'a [Account],
    label: &str,
) -> Result<BTreeMap<&'a str, &'a Account>, DomainError> {
    let mut map = BTreeMap::new();
    for account in accounts {
        if map.insert(account.id.as_str(), account).is_some() {
            return Err(DomainError::Statements(format!(
                "{label} chart has duplicate account id {}",
                account.id
            )));
        }
    }
    Ok(map)
}

fn check_role_table(
    version: &str,
    accounts: &[Account],
    roles: &VatAccountRoleTable,
    added: &BTreeSet<&str>,
) -> Result<(), DomainError> {
    validate_vat_account_role_table(roles)?;
    let snapshot = roles.resolve(version)?;
    if !snapshot.has_complete_coverage() {
        return Err(DomainError::VatStructure(format!(
            "chart {version:?} VAT roles are incomplete: input-vat and sales/output-vat coverage are both required"
        )));
    }
    snapshot.validate_against_chart(accounts)?;
    for role in snapshot.accounts() {
        if added.contains(role.account()) {
            return Err(DomainError::VatStructure(format!(
                "new account {} carries a VAT role in chart {version:?}",
                role.account()
            )));
        }
    }
    for guard in snapshot.mistag_guards() {
        if added.contains(guard.account()) {
            return Err(DomainError::VatStructure(format!(
                "new account {} carries a VAT mistag guard in chart {version:?}",
                guard.account()
            )));
        }
    }
    Ok(())
}

fn check_settlement_table(
    version: &str,
    accounts: &[Account],
    roles: &VatAccountRoleTable,
    settlement: &SettlementAccountRoleTable,
    added: &BTreeSet<&str>,
) -> Result<Vec<String>, DomainError> {
    let accounts_by_id = chart_map(accounts, version)?;
    let snapshot = settlement.resolve(version).ok_or_else(|| {
        DomainError::VatStructure(format!(
            "chart {version:?} has no settlement account roles; run `aggountant home upgrade --dry-run` then `--apply` to add the bundled settlement roles"
        ))
    })?;
    let vat = roles.resolve(version)?;
    for account in snapshot.accounts() {
        if added.contains(account.as_str()) {
            return Err(DomainError::VatStructure(format!(
                "new account {account} carries a settlement role in chart {version:?}"
            )));
        }
        let record = accounts_by_id.get(account.as_str()).ok_or_else(|| {
            DomainError::VatStructure(format!(
                "chart {version:?} settlement account {account} is absent from the chart"
            ))
        })?;
        if !matches!(record.kind, AccountKind::Asset | AccountKind::Liability) {
            return Err(DomainError::VatStructure(format!(
                "chart {version:?} settlement account {account} must be asset or liability, got {:?}",
                record.kind
            )));
        }
        if vat.role_of(account).is_some() {
            return Err(DomainError::VatStructure(format!(
                "chart {version:?} settlement account {account} is a VAT-role account"
            )));
        }
    }
    Ok(snapshot.accounts().to_vec())
}

/// Compare one edition's installed or bundled roles with another copy of the same
/// edition (for example an installed sidecar against the frozen bundled sidecar),
/// ignoring only human formatting. The chart version must be the same.
#[allow(clippy::too_many_arguments)]
pub fn verify_equivalent_edition_roles(
    version: &str,
    accounts: &[Account],
    left_vat: &VatAccountRoleTable,
    left_settlement: &SettlementAccountRoleTable,
    left_retained: &AccountId,
    right_vat: &VatAccountRoleTable,
    right_settlement: &SettlementAccountRoleTable,
    right_retained: &AccountId,
) -> Result<(), DomainError> {
    let empty = BTreeSet::new();
    let left_roles = left_vat.resolve(version)?;
    let right_roles = right_vat.resolve(version)?;
    if !left_roles.same_resolved_roles(right_roles) {
        return Err(DomainError::VatStructure(format!(
            "chart {version:?} VAT roles disagree with the registered edition"
        )));
    }
    let left = check_settlement_table(version, accounts, left_vat, left_settlement, &empty)?;
    let right = check_settlement_table(version, accounts, right_vat, right_settlement, &empty)?;
    if left != right {
        return Err(DomainError::VatStructure(format!(
            "chart {version:?} settlement roles disagree with the registered edition"
        )));
    }
    if left_retained != right_retained {
        return Err(DomainError::Statements(format!(
            "chart {version:?} retained-earnings role disagrees with the registered edition"
        )));
    }
    check_role_table(version, accounts, left_vat, &empty)?;
    check_rules_against_chart(version, accounts, left_retained)?;
    Ok(())
}

fn check_rules_against_chart(
    version: &str,
    accounts: &[Account],
    retained: &AccountId,
) -> Result<(), DomainError> {
    let by_id = chart_map(accounts, version)?;
    let record = by_id.get(retained.as_str()).ok_or_else(|| {
        DomainError::Statements(format!(
            "retained-earnings account {retained} is absent from chart {version}"
        ))
    })?;
    if record.kind != AccountKind::Equity {
        return Err(DomainError::Statements(format!(
            "retained-earnings account {retained} must be equity in chart {version}, got {:?}",
            record.kind
        )));
    }
    Ok(())
}

/// Prove that `destination` is a strictly additive successor of `source` with the
/// same VAT, settlement, retained-result and statement meaning for every old
/// account, and one compatible destination for every added account.
#[allow(clippy::too_many_arguments)]
pub fn verify_additive_edition(
    source_version: &str,
    source_accounts: &[Account],
    source_vat: &VatAccountRoleTable,
    source_settlement: &SettlementAccountRoleTable,
    source_retained: &AccountId,
    destination_version: &str,
    destination_accounts: &[Account],
    destination_vat: &VatAccountRoleTable,
    destination_settlement: &SettlementAccountRoleTable,
    destination_retained: &AccountId,
) -> Result<(), DomainError> {
    if source_version == destination_version {
        return Err(DomainError::Statements(format!(
            "chart edition proof needs two distinct versions, got {source_version:?}"
        )));
    }
    let source_map = chart_map(source_accounts, source_version)?;
    let destination_map = chart_map(destination_accounts, destination_version)?;
    if destination_map.len() <= source_map.len() {
        return Err(DomainError::Statements(format!(
            "chart {destination_version} is not a strict superset of {source_version}: {} accounts vs {}",
            destination_map.len(),
            source_map.len()
        )));
    }
    for (id, source) in &source_map {
        let Some(destination) = destination_map.get(id) else {
            return Err(DomainError::Statements(format!(
                "chart {destination_version} removes old account {id}"
            )));
        };
        if source.id != destination.id
            || source.name != destination.name
            || source.kind != destination.kind
        {
            return Err(DomainError::Statements(format!(
                "chart {destination_version} changes old account {id}: {:?}/{:?} became {:?}/{:?}",
                source.name, source.kind, destination.name, destination.kind
            )));
        }
    }
    let added: BTreeSet<&str> = destination_map
        .keys()
        .copied()
        .filter(|id| !source_map.contains_key(id))
        .collect();

    validate_vat_account_role_table(source_vat)?;
    validate_vat_account_role_table(destination_vat)?;
    let source_roles = source_vat.resolve(source_version)?;
    let destination_roles = destination_vat.resolve(destination_version)?;
    if !source_roles.same_resolved_roles(destination_roles) {
        return Err(DomainError::VatStructure(format!(
            "chart {destination_version} changes the resolved VAT roles of {source_version}"
        )));
    }
    check_role_table(
        source_version,
        source_accounts,
        source_vat,
        &BTreeSet::new(),
    )?;
    check_role_table(
        destination_version,
        destination_accounts,
        destination_vat,
        &added,
    )?;

    let source_settlement_accounts = check_settlement_table(
        source_version,
        source_accounts,
        source_vat,
        source_settlement,
        &BTreeSet::new(),
    )?;
    let destination_settlement_accounts = check_settlement_table(
        destination_version,
        destination_accounts,
        destination_vat,
        destination_settlement,
        &added,
    )?;
    if source_settlement_accounts != destination_settlement_accounts {
        return Err(DomainError::VatStructure(format!(
            "chart {destination_version} changes the settlement roles of {source_version}"
        )));
    }

    check_rules_against_chart(source_version, source_accounts, source_retained)?;
    check_rules_against_chart(
        destination_version,
        destination_accounts,
        destination_retained,
    )?;
    if source_retained != destination_retained {
        return Err(DomainError::Statements(format!(
            "retained-earnings role changed from {source_retained} to {destination_retained}"
        )));
    }

    verify_chart_extension(
        source_version,
        destination_version,
        source_accounts,
        destination_accounts,
        source_retained,
        destination_retained,
    )?;

    let source_kpa = kpa_policy_for_chart(source_version);
    let destination_kpa = kpa_policy_for_chart(destination_version);
    validate_kpa_policy(source_kpa)?;
    validate_kpa_policy(destination_kpa)?;
    verify_kpa_extension(
        source_kpa,
        destination_kpa,
        source_accounts,
        destination_accounts,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
