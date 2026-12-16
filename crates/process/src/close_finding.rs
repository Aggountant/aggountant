use aggountant_domain::TaseErittelyt;
use serde::Serialize;

use crate::ProcessError;

/// Findings shown before an approval that cannot proceed while they are present.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "code")]
pub enum CloseFinding {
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

impl CloseFinding {
    pub(crate) fn approval_error(&self, next_step: &str) -> ProcessError {
        match self {
            Self::VatUncomputable { message, .. } => {
                ProcessError::CloseVatUncomputable(format!("{message} {next_step}"))
            }
            Self::WrongSignBalance { message, .. } => {
                ProcessError::CloseWrongSignBalance(format!("{message} {next_step}"))
            }
        }
    }
}

pub(crate) fn wrong_sign_findings(
    balances: &TaseErittelyt,
) -> impl Iterator<Item = CloseFinding> + '_ {
    balances
        .wrong_sign_receivables_and_payables()
        .map(|line| CloseFinding::WrongSignBalance {
            message: format!(
                "Account {} ({}) has a closing balance of {} EUR, opposite to its normal side. \
                 Check the entries and correct their classification before approving. For example, \
                 reclassify a duplicate supplier payment from payables to receivables.",
                line.account, line.account_name, line.closing_balance
            ),
            account: line.account.clone(),
            balance: line.closing_balance.clone(),
        })
}
