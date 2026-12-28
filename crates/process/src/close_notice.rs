use aggountant_domain::TaseErittelyt;
use aggountant_model::Date;
use serde::Serialize;

/// A non-blocking finding shown by the period close preview and approval gate.
/// A notice names something to check; it never prevents starting or approving
/// the close.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "code")]
pub enum CloseNotice {
    #[serde(rename = "CLOSE_VAT_UNCOMPUTABLE")]
    VatUncomputable {
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        related_issue: Option<&'static str>,
    },
    #[serde(rename = "CLOSE_WRONG_SIGN_BALANCE")]
    WrongSignBalance {
        message: String,
        account: String,
        amount: String,
    },
}

impl CloseNotice {
    pub fn code(&self) -> &'static str {
        match self {
            Self::VatUncomputable { .. } => "CLOSE_VAT_UNCOMPUTABLE",
            Self::WrongSignBalance { .. } => "CLOSE_WRONG_SIGN_BALANCE",
        }
    }
}

pub(crate) fn vat_uncomputable_notice(
    period: &aggountant_model::PeriodId,
    figures: &aggountant_domain::DerivedVatFigures,
    error: &aggountant_domain::DomainError,
) -> CloseNotice {
    let related_issue = matches!(
        error,
        aggountant_domain::DomainError::VatCurrency(message)
            if message.contains("non-negative")
    )
    .then_some("vat-negative-period-filing");
    let reference = related_issue.map_or_else(String::new, |issue| format!("; see {issue}"));
    CloseNotice::VatUncomputable {
        message: format!(
            "The VAT return for {period} cannot be computed as such: {error} (sales VAT {} EUR, \
             purchase VAT {} EUR){reference}. Check the period's credit notes and other VAT \
             corrections against its sales and purchases. If VAT is filed for a longer period, \
             these figures count only as part of it. The close can still proceed.",
            figures.sales_vat.amount_str(),
            figures.purchase_vat.amount_str(),
        ),
        related_issue,
    }
}

pub(crate) fn wrong_sign_notices(
    balances: &TaseErittelyt,
    date: Date,
) -> impl Iterator<Item = CloseNotice> + '_ {
    balances
        .wrong_sign_receivables_and_payables()
        .map(move |line| CloseNotice::WrongSignBalance {
            message: format!(
                "Account {} ({}) has a closing balance of {} EUR at {date}, opposite to its normal \
                 side. Check the entries behind the balance: an invoice and its payment may fall \
                 in different periods, or a payment may be duplicated. Reclassify a genuine \
                 overpayment or prepayment with a new voucher if needed; the close can still \
                 proceed.",
                line.account, line.account_name, line.closing_balance
            ),
            account: line.account.clone(),
            amount: line.closing_balance.clone(),
        })
}
