//! Project one computed cash payment into the existing earnings report Run.
use aggountant_broker::tulorekisteri::read_wage_profile;
use aggountant_domain::{
    hourly_pay,
    payroll::PensionInsurance,
    wage_report::{cash_payment_description, CashWage},
    WageReport,
};
use aggountant_ledger::{Ledger, VoucherView};
use aggountant_model::{FilingContactName, FilingContactPhone};
use serde::Deserialize;

use crate::{ProcessEngine, ProcessError, WageReportState};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CashWageInput {
    pub calculation: hourly_pay::Input,
    pub occupational_class: Option<String>,
    pension: Option<CashPensionInput>,
    pub contact_name: FilingContactName,
    pub contact_phone: FilingContactPhone,
    /// User verified payment and that this single ordinary domestic wage is
    /// all that needs reporting for this employee and payday.
    pub confirm_supported_payment: bool,
    /// A separately sealed exact reversal of the previous payment voucher,
    /// when a replacement is backed by a corrected payment voucher.
    pub reversal_voucher: Option<u64>,
    /// A cancelled file-wage Run, when filing a new report in its place.
    pub after_cancellation: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CashPensionInput {
    provider_code: Option<u32>,
    policy_number: Option<String>,
}

pub(crate) fn refused(code: &'static str, message: impl Into<String>) -> ProcessError {
    ProcessError::IncomesRegister {
        code,
        message: message.into(),
    }
}

impl ProcessEngine {
    /// The stored name of a cash report's employee for display only: read from
    /// the register each time it is shown, never stored in run state, the
    /// journal, the ledger or the approval hash.
    pub(crate) fn shown_employee_name(
        &self,
        report: &WageReport,
    ) -> Result<Option<String>, ProcessError> {
        if report.cash.is_none() {
            return Ok(None);
        }
        match Ledger::stored_employee_name(&self.home, &report.employee_id)? {
            Some(name) => Ok(Some(aggountant_model::safe_display(&name).to_string())),
            None => Err(aggountant_ledger::LedgerError::EmployeeNotFound(
                report.employee_id.clone(),
            )
            .into()),
        }
    }

    pub fn prepare_cash_wage(&self, input: &CashWageInput) -> Result<WageReport, ProcessError> {
        let calculation = &input.calculation;
        let occupational_class = input.occupational_class.clone().ok_or_else(|| {
            refused(
                "OCCUPATION_MISSING",
                "provide the employee's TK10 occupational_class",
            )
        })?;
        let pension = input
            .pension
            .as_ref()
            .and_then(|p| {
                Some(PensionInsurance {
                    provider_code: p.provider_code?,
                    policy_number: p.policy_number.clone()?,
                })
            })
            .ok_or_else(|| {
                refused(
                    "PENSION_DETAILS_MISSING",
                    "provide the TyEL pension provider_code and policy_number",
                )
            })?;
        let employee_id = calculation.report_employee_id.clone().ok_or_else(|| {
            refused(
                "CASH_WAGE_EMPLOYEE_MISSING",
                "use the opaque report_employee_id in the payroll calculation; never supply a HETU",
            )
        })?;
        if !input.confirm_supported_payment {
            return Err(refused("CASH_WAGE_SCOPE_UNCONFIRMED", "confirm payment and that it is the full supported report for the employee and payday"));
        }
        let profile =
            read_wage_profile(&self.home).map_err(|e| refused("CASH_WAGE_PAYER_MISSING", e))?;
        let context = Ledger::voucher_proposal_context(&self.home)?;
        let computed = hourly_pay::compute(
            calculation,
            &context.chart,
            &context.vat_roles,
            &context.calendar,
        )
        .map_err(|e| refused(e.error_code(), e.to_string()))?;
        let Some((payment, accruals)) = computed.voucher_proposals.split_last() else {
            return Err(refused("CASH_WAGE_VOUCHER_MISMATCH", "the payroll calculation did not produce a payment voucher; resolve its voucher blocker"));
        };
        let check_seal = |proposal: &hourly_pay::VoucherProposal| {
            match context
            .check_seal(&proposal.draft, &proposal.natural_key)
        {
            Ok(Some(number)) => Ok(number),
            Ok(None) => Err(refused(
                "CASH_WAGE_VOUCHER_MISMATCH",
                format!(
                    "{} is not sealed; seal the exact payroll proposal first",
                    proposal.natural_key
                ),
            )),
            // The ledger's own advice here (seal under a new key) would book
            // the same wage twice.
            Err(aggountant_ledger::LedgerError::IdempotencyKeyReuse(_)) => Err(refused(
                "CASH_WAGE_VOUCHER_MISMATCH",
                format!(
                    "{} is sealed from a different calculation, or without report_employee_id, so this report cannot be built from it. Do not seal the payment again: use the exact input the voucher was sealed from, or file this report in the e-service",
                    proposal.natural_key
                ),
            )),
            Err(error) => Err(refused(
                "CASH_WAGE_VOUCHER_MISMATCH",
                format!("{}: {error}", proposal.natural_key),
            )),
        }
        };
        let accrual_voucher = match accruals {
            [accrual]
                if payment.requires_accrual_natural_key.as_ref() == Some(&accrual.natural_key) =>
            {
                Some(check_seal(accrual)?)
            }
            [] if payment.requires_accrual_natural_key.is_none() => {
                if context
                    .sealed_number(&hourly_pay::accrual_natural_key(&calculation.pay_reference))?
                    .is_some()
                {
                    return Err(refused("CASH_WAGE_VOUCHER_MISMATCH", "an accrual already exists for a payment that would book expenses again; reconcile it with the bookkeeper"));
                }
                None
            }
            _ => {
                return Err(refused(
                    "CASH_WAGE_VOUCHER_MISMATCH",
                    "cannot identify the accrual that the payment needs",
                ))
            }
        };
        let payment_voucher = check_seal(payment)?;
        if accrual_voucher.is_some_and(|number| number >= payment_voucher) {
            return Err(refused(
                "CASH_WAGE_VOUCHER_MISMATCH",
                "the exact accrual must have been sealed before the payment voucher",
            ));
        }
        let ledger = Ledger::open(&self.home)?;
        let sealed = ledger.voucher(payment_voucher)?;
        let mut reversal_voucher = input.reversal_voucher;
        if let Some(previous_id) = &input.after_cancellation {
            let previous = self.wage_report_status(previous_id)?;
            if let Some(before) = previous
                .report
                .cash
                .filter(|cash| cash.payment_voucher == payment_voucher)
            {
                reversal_voucher = reversal_voucher.or(before.reversal_voucher);
            }
        }
        Ok(WageReport {
            business_id: profile.business_id,
            source_reference: match &input.after_cancellation {
                Some(previous) => format!("{}:{previous}", calculation.pay_reference),
                None => calculation.pay_reference.clone(),
            },
            employee_id,
            payment_date: calculation.payment_date,
            period_start: calculation.earnings_start,
            period_end: calculation.earnings_end,
            joint_owner: false,
            contact_name: input.contact_name.clone(),
            contact_phone: input.contact_phone.clone(),
            lines: vec![],
            cash: Some(Box::new(CashWage {
                voucher_hash: sealed.voucher_hash,
                amounts: computed.earnings_report_lines,
                occupational_class,
                pension,
                payment_voucher,
                accrual_voucher,
                payment_reference: calculation.pay_reference.clone(),
                reversal_voucher,
                after_cancellation: input.after_cancellation.clone(),
            })),
        })
    }

    pub fn prepare_cash_replacement(
        &self,
        run_id: &str,
        input: &CashWageInput,
    ) -> Result<WageReport, ProcessError> {
        if input.after_cancellation.is_some() {
            return Err(refused(
                "CASH_WAGE_CORRECTION_REQUIRED",
                "after_cancellation is for a new report, not a replacement",
            ));
        }
        let status = self.wage_report_status(run_id)?;
        let Some(before) = status.report.cash else {
            return Err(refused(
                "WAGE_CORRECTION_REPLACEMENT_NOT_ALLOWED",
                "cannot replace a travel report with a cash wage",
            ));
        };
        let mut report = self.prepare_cash_wage(input)?;
        report.source_reference = status.report.source_reference;
        let cash = report.cash.as_mut().expect("computed cash report");
        cash.after_cancellation = before.after_cancellation;
        if cash.payment_voucher == before.payment_voucher && cash.reversal_voucher.is_none() {
            cash.reversal_voucher = before.reversal_voucher;
        }
        Ok(report)
    }

    pub(crate) fn check_cash_voucher(
        &self,
        report: &WageReport,
        ledger: &Ledger,
    ) -> Result<(), ProcessError> {
        let cash = report.cash.as_ref().expect("computed cash report");
        let view = ledger.voucher(cash.payment_voucher)?;
        if view.voucher_hash != cash.voucher_hash
            || view.body.posting_date() != report.payment_date
            || view.provenance.natural_key
                != format!("hourly-pay:{}:payment", cash.payment_reference)
            || view.body.description()
                != cash_payment_description(
                    &cash.payment_reference,
                    &report.employee_id,
                    report.payment_date,
                    report.period_start,
                    report.period_end,
                    &cash.amounts,
                )
        {
            return Err(refused(
                "CASH_WAGE_VOUCHER_MISMATCH",
                "the report no longer matches the sealed payment voucher",
            ));
        }
        Ok(())
    }

    pub(crate) fn check_cash_revision(
        &self,
        before: &CashWage,
        after: &CashWage,
        ledger: &Ledger,
    ) -> Result<(), ProcessError> {
        let different = before.payment_voucher != after.payment_voucher;
        let expected = before.reversal_voucher;
        if different {
            if let Some(number) = after.reversal_voucher {
                let original = ledger.voucher(before.payment_voucher)?;
                let vouchers = Ledger::payroll_vouchers(
                    &self.home,
                    original.body.posting_date(),
                    original.body.posting_date(),
                )?;
                let reversals = exact_reversals(&original, &vouchers.reversals, "payment")
                    .map_err(inexact_reversal)?;
                if number < after.payment_voucher
                    && matches!(reversals.as_slice(), [r] if r.number == number)
                {
                    if let Some(number) = before.accrual_voucher {
                        let accrual = ledger.voucher(number)?;
                        let reversals = exact_reversals(&accrual, &vouchers.reversals, "accrual")
                            .map_err(inexact_reversal)?;
                        if !matches!(reversals.as_slice(), [r] if r.number < after.payment_voucher)
                        {
                            return Err(refused("CASH_WAGE_VOUCHER_MISMATCH", "the changed payment also needs exactly one sealed reversal naming its old accrual voucher, before the new payment"));
                        }
                    }
                    return Ok(());
                }
            }
        } else if after.reversal_voucher == expected
            && before.accrual_voucher == after.accrual_voucher
        {
            return Ok(());
        }
        Err(refused("CASH_WAGE_VOUCHER_MISMATCH", "a changed payment needs a separately sealed reversal naming the original payment voucher and a new exact payment voucher"))
    }

    pub(crate) fn cash_wage_run_ids(&self) -> Result<Vec<String>, ProcessError> {
        let mut ids = Vec::new();
        for id in self.list()? {
            if id.starts_with("wr-")
                && self.run_dir(&id).join("wage.json").exists()
                && self.read_wage(&id)?.report.cash.is_some()
            {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    pub(crate) fn check_cash_dispatch(
        &self,
        report: &WageReport,
        ledger: &Ledger,
        own_run: &str,
    ) -> Result<(), ProcessError> {
        self.check_cash_voucher(report, ledger)?;
        let cash = report.cash.as_ref().expect("cash dispatch");
        let payment = ledger.voucher(cash.payment_voucher)?;
        let vouchers =
            Ledger::payroll_vouchers(&self.home, report.payment_date, report.payment_date)?;
        if !exact_reversals(&payment, &vouchers.reversals, "payment")
            .map_err(inexact_reversal)?
            .is_empty()
        {
            return Err(refused(
                "CASH_WAGE_VOUCHER_MISMATCH",
                "the payment voucher was reversed; report the corrected payment instead",
            ));
        }
        if let Some(number) = cash.accrual_voucher {
            let accrual = ledger.voucher(number)?;
            if !exact_reversals(&accrual, &vouchers.reversals, "accrual")
                .map_err(inexact_reversal)?
                .is_empty()
            {
                return Err(refused(
                    "CASH_WAGE_VOUCHER_MISMATCH",
                    "the required accrual voucher was reversed; reconcile it before filing",
                ));
            }
        }
        for id in self.cash_wage_run_ids()? {
            if id == own_run {
                continue;
            }
            let previous = self.wage_report_status(&id)?;
            let before = previous.report.cash.as_ref().expect("cash wage run");
            if previous.report.business_id == report.business_id
                && (before.payment_voucher == cash.payment_voucher
                    || (previous.report.employee_id == report.employee_id
                        && previous.report.payment_date == report.payment_date)
                    || (cash.after_cancellation.is_some()
                        && cash.after_cancellation == before.after_cancellation))
                && !(previous.state == WageReportState::Cancelled
                    && cash.after_cancellation.is_some())
            {
                return Err(refused("CASH_WAGE_CORRECTION_REQUIRED", "use the existing cash wage Run to correct its report; send a new one only after a confirmed cancellation"));
            }
        }
        Ok(())
    }

    pub(crate) fn check_new_cash_report(
        &self,
        report: &WageReport,
        ledger: &Ledger,
    ) -> Result<(), ProcessError> {
        let Some(cash) = &report.cash else {
            return Ok(());
        };
        let profile =
            read_wage_profile(&self.home).map_err(|e| refused("CASH_WAGE_PAYER_MISSING", e))?;
        if report.business_id != profile.business_id {
            return Err(refused(
                "CASH_WAGE_PAYER_MISSING",
                "the report payer no longer matches the configured Tulorekisteri payer",
            ));
        }
        let invalid = || {
            refused("CASH_WAGE_CORRECTION_REQUIRED", "use the existing cash wage Run to correct its report; send a new one only after a confirmed cancellation")
        };
        if let Some(previous_id) = &cash.after_cancellation {
            let previous = self.wage_report_status(previous_id)?;
            let before = previous.report.cash.as_ref().ok_or_else(invalid)?;
            if previous.state != WageReportState::Cancelled
                || previous.report.business_id != report.business_id
                || report.source_reference != format!("{}:{previous_id}", cash.payment_reference)
            {
                return Err(invalid());
            }
            self.check_cash_revision(before, cash, ledger)?;
        } else if cash.reversal_voucher.is_some()
            || report.source_reference != cash.payment_reference
        {
            return Err(invalid());
        }
        self.check_cash_dispatch(report, ledger, &format!("wr-{}", report.identity_hash()))
    }
}

/// A sealed voucher that names `old` as the wage voucher it reverses but is
/// not its exact reversal.
pub(crate) struct InexactReversal {
    pub reversal: u64,
    pub of: u64,
}

fn inexact_reversal(found: InexactReversal) -> ProcessError {
    refused("CASH_WAGE_VOUCHER_MISMATCH", found.message())
}

impl InexactReversal {
    pub(crate) fn message(&self) -> String {
        format!("voucher #{} is labelled as the reversal of wage voucher #{} but does not reverse it exactly, so the books and the report cannot be matched; reconcile it with the bookkeeper and use the e-service", self.reversal, self.of)
    }
}

/// The exact reversals of `old`. A voucher whose description names `old` as
/// reversed without mirroring it (another amount, an extra posting, an added
/// word, an earlier date) is a refusal, never ignored: the books then say the
/// payment changed in a way the report cannot follow.
pub(crate) fn exact_reversals<'a>(
    old: &VoucherView,
    reversals: &'a [VoucherView],
    kind: &str,
) -> Result<Vec<&'a VoucherView>, InexactReversal> {
    let label = format!("Reverse wage {kind} voucher #{}", old.number);
    let mut exact = Vec::new();
    for reversal in reversals {
        let names_old = reversal
            .body
            .description()
            .strip_prefix(&label)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()));
        if !names_old {
            continue;
        }
        if !reverses_cash_voucher(old, reversal, kind) {
            return Err(InexactReversal {
                reversal: reversal.number,
                of: old.number,
            });
        }
        exact.push(reversal);
    }
    Ok(exact)
}

fn reverses_cash_voucher(old: &VoucherView, reversal: &VoucherView, kind: &str) -> bool {
    let mut unmatched: Vec<_> = reversal.body.postings().iter().collect();
    if reversal.number <= old.number
        || reversal.body.description() != format!("Reverse wage {kind} voucher #{}", old.number)
        || !reversal.body.vat_expansions().is_empty()
        || reversal.body.posting_date() < old.body.posting_date()
    {
        return false;
    }
    for posting in old.body.postings() {
        let Some(i) = unmatched.iter().position(|other| {
            posting.account == other.account
                && posting.side != other.side
                && posting.amount == other.amount
                && other.vat_code.is_none()
        }) else {
            return false;
        };
        unmatched.swap_remove(i);
    }
    unmatched.is_empty()
}
