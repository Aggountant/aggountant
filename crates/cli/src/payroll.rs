use std::fmt::Write as _;
use std::path::Path;

use aggountant_domain::hourly_pay;
use aggountant_ledger::Ledger;
use clap::Subcommand;
use serde_json::{json, Value};

use crate::{read_stdin_json, CliError};

#[derive(Debug, Subcommand)]
pub(crate) enum PayrollCmd {
    /// Calculate a Finnish TyEL employee's hourly cash wage from JSON on stdin.
    #[command(after_help = crate::input_help::HOURLY_PAY)]
    Compute,
}

pub(crate) fn run(cmd: &PayrollCmd, home: &Path) -> Result<Value, CliError> {
    match cmd {
        PayrollCmd::Compute => {
            let input = read_stdin_json()?;
            let (chart, chart_version, calendar) = Ledger::voucher_proposal_context(home)?;
            let calculation = hourly_pay::compute(&input, &chart, &calendar)?;
            Ok(
                json!({"schema_version": 1, "chart_version": chart_version, "calculation": calculation}),
            )
        }
    }
}

pub(crate) fn human_line(value: &Value) -> String {
    let v = &value["calculation"];
    let text = |key: &str| v[key].as_str().unwrap_or("?");
    let amount = |key| v[key]["amount"].as_str().unwrap_or("?");
    let estimate = |key| v[key]["amount"]["amount"].as_str().unwrap_or("unknown");
    let mut out = format!(
        "Hourly wage for {} ({}), earned {} to {}\nGross €{}; deduct withholding €{}, TyEL €{}, unemployment insurance €{}.\nEmployer health insurance €{}; estimates: employer TyEL €{}, employer unemployment €{}, accident insurance {}.\n\nPay the employee €{} on {} and give them a payslip.\nFile the earnings payment report by {} and the employer's separate report for {} by {}.\nPay OmaVero €{} by {} for the monthly tax period. Confirm the amount and reference in OmaVero.\nPay TyEL (estimate €{}) and unemployment insurance (estimate €{}) and any accident insurance per the insurers' invoices.\n",
        text("employee_label"), text("pay_reference"), text("earnings_start"), text("earnings_end"),
        amount("gross"), v["withholding"]["amount"]["amount"].as_str().unwrap_or("?"),
        amount("employee_tyel"), amount("employee_unemployment"), amount("employer_health"),
        estimate("employer_tyel_estimate"), estimate("employer_unemployment_estimate"),
        v["employer_accident_estimate"]["amount"]["amount"].as_str().map_or_else(|| "unknown".into(), |a| format!("€{a}")),
        amount("net"), text("payment_date"), text("earnings_report_due"), text("employer_report_month"), text("employer_report_due"),
        amount("tax_payment"), text("tax_payment_due"), estimate("tyel_total_estimate"), amount("unemployment_invoice_estimate"),
    );
    for warning in v["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let _ = writeln!(out, "Note: {warning}");
    }
    if let Some(drafts) = v["voucher_proposals"].as_array() {
        if !drafts.is_empty() {
            let _ = writeln!(out, "Review and validate {} voucher proposal(s) from --json, then seal them separately. Reconcile estimates to invoices.", drafts.len());
        }
    }
    out.push_str("Nothing was posted, paid or filed.");
    out
}
