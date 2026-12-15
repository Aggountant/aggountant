use aggountant_domain::TaseErittelyt;
use serde::Serialize;

/// Advisory findings shown before an approval; they do not prevent it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "code")]
pub enum CloseWarning {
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
        balance: String,
    },
}

pub(crate) fn wrong_sign_warnings(
    balances: &TaseErittelyt,
) -> impl Iterator<Item = CloseWarning> + '_ {
    balances
        .wrong_sign_receivables_and_payables()
        .map(|line| CloseWarning::WrongSignBalance {
            message: format!(
                "Account {} ({}) has a closing balance of {} EUR, opposite to its normal side. \
                 Check the entries and any necessary reclassification before approving.",
                line.account, line.account_name, line.closing_balance
            ),
            account: line.account.clone(),
            balance: line.closing_balance.clone(),
        })
}
