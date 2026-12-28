//! A wage-month projection. The operator supplies reconciliation with all paid
//! payroll (including outside this program); the books and report history must
//! also account for every locally known payment. Never infer from an account.
use std::collections::BTreeSet;

use aggountant_domain::{hourly_pay::monthly_health, payroll::ReportMonth};
use aggountant_ledger::{Ledger, PayrollVouchers};
use aggountant_model::{BusinessId, Date, Instant};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{
    cash_wage::{refused, reverses_cash_payment},
    ProcessEngine, ProcessError, WageReportState,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WageMonthInput {
    pub all_payments_confirmed: bool,
    pub wage_runs: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WageMonthTotals {
    pub payment_vouchers: Vec<u64>,
    pub gross_eur: String,
    pub withheld_eur: String,
    pub contribution_eur: String,
    pub tax_payment_eur: String,
}

fn incomplete(message: impl Into<String>) -> ProcessError {
    refused("MONTH_INCOMPLETE", message)
}

impl ProcessEngine {
    pub(crate) fn sealed_payroll_vouchers(
        &self,
        month: ReportMonth,
    ) -> Result<PayrollVouchers, ProcessError> {
        if !self.home.join("fiscal.sqlite").exists() {
            return Ok(PayrollVouchers::default());
        }
        let first = month.first_day();
        let date =
            |day: jiff::civil::Date| Date::parse(&day.to_string()).expect("supported report date");
        Ok(Ledger::payroll_vouchers(
            &self.home,
            date(first),
            date(first.last_of_month()),
        )?)
    }

    pub(crate) fn wage_month_totals(
        &self,
        month: ReportMonth,
        payer: &BusinessId,
        timestamp: Instant,
        input: Option<&WageMonthInput>,
        vouchers: PayrollVouchers,
    ) -> Result<WageMonthTotals, ProcessError> {
        let input = input.filter(|i| i.all_payments_confirmed && !i.wage_runs.is_empty())
            .ok_or_else(|| incomplete("reconcile all wage payments from all channels, then supply all_payments_confirmed and the accepted wage_runs; otherwise use the e-service"))?;
        if timestamp.utc_date() < month.next().first_day() {
            return Err(incomplete(
                "a month with wages can be reconciled only after it has ended",
            ));
        }
        let ledger = Ledger::open(&self.home)?;
        let ids: BTreeSet<_> = input.wage_runs.iter().collect();
        if ids.len() != input.wage_runs.len() {
            return Err(incomplete("wage_runs repeats a run"));
        }
        let mut accounted = BTreeSet::new();
        let mut gross = Decimal::ZERO;
        let mut withheld = Decimal::ZERO;
        for id in &ids {
            let status = self.wage_report_status(id)?;
            let report = &status.report;
            let cash = report
                .cash
                .as_ref()
                .filter(|_| {
                    &report.business_id == payer
                        && ReportMonth::of(report.payment_date.inner()) == month
                        && matches!(
                            status.state,
                            WageReportState::Accepted | WageReportState::Replaced
                        )
                })
                .ok_or_else(|| {
                    incomplete(format!(
                        "{id} is not a settled cash wage report of this payer and month"
                    ))
                })?;
            if !status.report_is_current {
                return Err(incomplete(format!("the contents of {id} were not verified by an API acceptance; reconcile and file the total in the e-service")));
            }
            self.check_cash_voucher(report, &ledger)?;
            if !accounted.insert(cash.payment_voucher) {
                return Err(incomplete(
                    "more than one report accounts for the same payment voucher",
                ));
            }
            gross += cash.gross();
            withheld += cash.amounts.get(&402).map_or(Decimal::ZERO, |m| m.amount());
        }
        for id in self.cash_wage_run_ids()? {
            let status = self.wage_report_status(&id)?;
            if &status.report.business_id == payer
                && ReportMonth::of(status.report.payment_date.inner()) == month
                && status.state != WageReportState::Cancelled
                && !ids.contains(&id)
            {
                return Err(incomplete(format!("cash wage run {id} is not accounted for; resolve it before filing the whole month")));
            }
        }
        let known: BTreeSet<_> = vouchers.payments.iter().map(|v| v.number).collect();
        if !accounted.is_subset(&known) {
            return Err(incomplete(
                "a reported cash payment is missing from this month's payroll vouchers",
            ));
        }
        for voucher in vouchers.payments {
            let reversals = vouchers
                .reversals
                .iter()
                .filter(|r| reverses_cash_payment(&voucher, r))
                .count();
            if usize::from(accounted.contains(&voucher.number)) + reversals != 1 {
                return Err(incomplete(format!("payment voucher #{} is not accounted for by exactly one current report or a verified reversal", voucher.number)));
            }
        }
        let contribution = monthly_health(month, gross)
            .map_err(|e| refused(e.error_code(), e.to_string()))?
            .amount();
        Ok(WageMonthTotals {
            payment_vouchers: accounted.into_iter().collect(),
            gross_eur: format!("{gross:.2}"),
            withheld_eur: format!("{withheld:.2}"),
            contribution_eur: format!("{contribution:.2}"),
            tax_payment_eur: format!("{:.2}", withheld + contribution),
        })
    }
}
