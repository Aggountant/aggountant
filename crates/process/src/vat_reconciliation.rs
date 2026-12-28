//! Period VAT reconciliation for `file-vat`: the VAT-role accounts against the
//! derived return figures (issue `vat-untagged-posting-omitted`). The Domain finds
//! the postings the return would leave out; this module turns that into the
//! preview's attention items and the filing refusal.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use aggountant_domain::{
    reconcile_vat_accounts, DerivedVatFigures, VatAccountReconciliation, VatReconciliationStatus,
};
use aggountant_ledger::{Ledger, PeriodState};
use aggountant_model::{AccountKind, PeriodId, VoucherBody};

use crate::ProcessError;

/// The operator's recorded decision to file although untagged VAT-account postings
/// remain. It names the exact vouchers it covers, so it cannot carry over to a
/// period whose discrepancy has changed, and it is stored in the Run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VatReconciliationAcknowledgement {
    /// Why these postings correctly stay out of the return.
    pub reason: String,
    /// The voucher numbers of every untagged posting, as the preview lists them.
    pub vouchers: Vec<u64>,
}

/// One item the preview asks the operator to look at.
#[derive(Debug, Clone, Serialize)]
pub struct VatAttentionItem {
    pub code: &'static str,
    /// `blocking` stops the direct filing; `info` does not.
    pub severity: &'static str,
    pub message: String,
    pub vouchers: Vec<u64>,
}

pub(crate) fn reconcile_period(
    ledger: &Ledger,
    period: &PeriodId,
    vouchers: &[VoucherBody],
    figures: &DerivedVatFigures,
) -> Result<VatAccountReconciliation, ProcessError> {
    // Resolve account kinds from each voucher's exact pinned chart. A checked
    // union rejects two editions that disagree on an account's kind instead of
    // guessing from the latest chart.
    let mut kinds: HashMap<String, (AccountKind, String)> = HashMap::new();
    for version in vouchers
        .iter()
        .filter(|voucher| voucher.in_vat_period(period))
        .map(|voucher| voucher.chart_version())
    {
        if kinds
            .values()
            .any(|(_, seen)| seen == version)
        {
            continue;
        }
        let accounts = ledger.chart_at_version(version)?;
        for account in accounts {
            let id = account.id.as_str().to_string();
            if let Some((existing, previous)) = kinds.get(&id) {
                if *existing != account.kind {
                    return Err(ProcessError::Store(format!(
                        "VAT reconciliation: account {id} is {:?} in chart {previous} and {:?} in chart {version}; the period cannot be reconciled across conflicting editions",
                        existing, account.kind
                    )));
                }
                continue;
            }
            kinds.insert(id, (account.kind, version.to_string()));
        }
    }
    reconcile_vat_accounts(
        period,
        vouchers,
        figures,
        ledger.vat_role_table(),
        ledger.settlement_role_table(),
        &|account: &str| kinds.get(account).map(|(kind, _)| *kind),
    )
    .map_err(|e| ProcessError::Store(format!("{}: {e}", e.error_code())))
}

/// The preview's attention items. `state` decides what an unreconciled period
/// asks for: before the close the voucher can still be corrected in the period,
/// after it only the return can carry the corrected figures.
pub(crate) fn attention_items(
    reconciliation: &VatAccountReconciliation,
    state: PeriodState,
) -> Vec<VatAttentionItem> {
    let mut items = Vec::new();
    if state != PeriodState::Sealed {
        items.push(VatAttentionItem {
            code: "VAT_PERIOD_NOT_SEALED",
            severity: "blocking",
            message: format!(
                "Period {} is not closed: these are draft figures for checking, not for \
                 filing. Filing needs the closed period, and its figures change with every \
                 voucher sealed into it before then.",
                reconciliation.period
            ),
            vouchers: Vec::new(),
        });
    }
    let untagged = reconciliation.untagged_vouchers();
    if reconciliation.status == VatReconciliationStatus::Unreconciled {
        let remedy = match state {
            PeriodState::Open => {
                "VAT that belongs in this return is corrected now, before the close, with \
                 a correcting voucher in this period that carries the VAT code on the line \
                 of the VAT base."
            }
            PeriodState::Closing => {
                "VAT that belongs in this return is corrected before the close: reject the \
                 close gate to reopen the period, then seal a correcting voucher in this \
                 period that carries the VAT code on the line of the VAT base."
            }
            PeriodState::Sealed => {
                "VAT that belongs in this return is filed in OmaVero with corrected \
                 figures (the closed period cannot be corrected here) and must not be \
                 recorded again with a VAT code later."
            }
        };
        items.push(VatAttentionItem {
            code: "VAT_ACCOUNTS_UNRECONCILED",
            severity: "blocking",
            message: format!(
                "{} posting(s) on VAT accounts are not covered by a VAT code, and the VAT \
                 accounts differ from the return (output VAT {}, input VAT {}). Check them \
                 against their source. {remedy} Acknowledge only postings that do not \
                 belong in a return.",
                reconciliation.untagged_postings.len(),
                reconciliation.output.difference.amount_str(),
                reconciliation.input.difference.amount_str(),
            ),
            vouchers: untagged,
        });
        if let Some(item) = settlement_roles_missing(reconciliation) {
            items.push(item);
        }
    } else if !untagged.is_empty() {
        items.push(VatAttentionItem {
            code: "VAT_UNTAGGED_POSTINGS_COVERED",
            severity: "info",
            message: "Postings on VAT accounts without a VAT code are matched by VAT-coded \
                      entries in the same period, so the return agrees with the VAT accounts."
                .to_string(),
            vouchers: untagged,
        });
    }
    // With no untagged postings the whole difference sits on VAT-coded vouchers.
    // Within one cent per tagged line it is per-line rounding and not worth a note.
    let (output, input) = (&reconciliation.output, &reconciliation.input);
    let beyond = |d: &aggountant_domain::VatDirectionReconciliation| {
        d.difference.amount().abs() > d.rounding_tolerance.amount()
    };
    if reconciliation.untagged_postings.is_empty() && (beyond(output) || beyond(input)) {
        items.push(VatAttentionItem {
            code: "VAT_ACCOUNTS_DIFFER_ON_TAGGED_VOUCHERS",
            severity: "info",
            message: format!(
                "On vouchers with a VAT code the VAT accounts differ from the computed VAT by \
                 more than per-line rounding (output {}, input {}): a VAT leg is missing, on another account, or does not \
                 match its VAT code. The return follows the VAT codes.",
                output.difference.amount_str(),
                input.difference.amount_str(),
            ),
            vouchers: Vec::new(),
        });
    }
    items
}

/// Explain an unreconciled period whose VAT payments or refunds may be counted as
/// untagged only because their chart has no settlement roles, so that it does not
/// read as wrong books.
fn settlement_roles_missing(reconciliation: &VatAccountReconciliation) -> Option<VatAttentionItem> {
    let missing = &reconciliation.settlement_roles_missing;
    if missing.is_empty() {
        return None;
    }
    let mut charts: Vec<&str> = missing.iter().map(|m| m.chart_version.as_str()).collect();
    charts.sort_unstable();
    charts.dedup();
    Some(VatAttentionItem {
        code: "VAT_SETTLEMENT_ROLES_MISSING",
        severity: "blocking",
        message: format!(
            "The chart of these vouchers ({}) has no settlement-account roles, so a VAT \
             payment or refund among them cannot be told apart from a correction and is \
             counted as untagged. Run `aggountant home upgrade --apply` to add the roles for \
             the bundled chart, or give the company's own bank and tax accounts the role in \
             masterdata/reference/settlement-account-roles.json; or, if these vouchers are \
             VAT payments or refunds, acknowledge them.",
            charts.join(", ")
        ),
        vouchers: missing.iter().map(|m| m.voucher).collect(),
    })
}

/// Refuse a filing whose period leaves untagged VAT out of the return, unless the
/// acknowledgement names exactly the vouchers involved and gives a reason.
pub(crate) fn require_reconciled(
    reconciliation: &VatAccountReconciliation,
    acknowledgement: Option<&VatReconciliationAcknowledgement>,
) -> Result<(), ProcessError> {
    let vouchers = reconciliation.untagged_vouchers();
    let reconciled = reconciliation.status == VatReconciliationStatus::Reconciled;
    match acknowledgement {
        None if reconciled => Ok(()),
        None => Err(ProcessError::VatAccountsUnreconciled(format!(
            "period {}: VAT-account postings on voucher(s) {vouchers:?} are not covered by a \
             VAT code and the VAT accounts differ from the return (output VAT {}, input VAT \
             {}); see `file-vat preview`{}",
            reconciliation.period,
            reconciliation.output.difference.amount_str(),
            reconciliation.input.difference.amount_str(),
            if reconciliation.settlement_roles_missing.is_empty() {
                ""
            } else {
                " (their chart has no settlement-account roles: `aggountant home upgrade` \
                 adds them for the bundled chart)"
            },
        ))),
        Some(ack) => {
            let mut acknowledged = ack.vouchers.clone();
            acknowledged.sort_unstable();
            acknowledged.dedup();
            if reconciled || ack.reason.trim().is_empty() || acknowledged != vouchers {
                return Err(ProcessError::VatReconciliationAckMismatch(format!(
                    "period {}: the acknowledgement must give a reason and name exactly the \
                     vouchers with untagged VAT-account postings {vouchers:?}, got {:?}",
                    reconciliation.period, ack.vouchers
                )));
            }
            Ok(())
        }
    }
}
