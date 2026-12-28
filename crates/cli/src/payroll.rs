use std::fmt::Write as _;
use std::path::Path;

use aggountant_domain::hourly_pay;
use aggountant_ledger::{Ledger, LedgerError, VoucherProposalContext};
use clap::Subcommand;
use serde_json::{json, Value};

use crate::{read_stdin_json, CliError};

#[derive(Debug, Subcommand)]
pub(crate) enum PayrollCmd {
    /// Calculate a Finnish TyEL employee's hourly or weekly cash wage from JSON on stdin.
    #[command(after_help = crate::input_help::PAYROLL_COMPUTE)]
    Compute,
}

pub(crate) fn run(cmd: &PayrollCmd, home: &Path) -> Result<Value, CliError> {
    match cmd {
        PayrollCmd::Compute => {
            let input = read_stdin_json()?;
            let context = Ledger::voucher_proposal_context(home)?;
            let mut calculation = hourly_pay::compute(
                &input,
                &context.chart,
                &context.vat_roles,
                &context.calendar,
            )?;
            check_proposals(&mut calculation, &context)?;
            Ok(
                json!({"schema_version": 1, "chart_version": context.chart_version, "calculation": calculation}),
            )
        }
    }
}

fn check_proposals(
    calculation: &mut hourly_pay::Output<'_>,
    context: &VoucherProposalContext,
) -> Result<(), LedgerError> {
    let proposals = std::mem::take(&mut calculation.voucher_proposals);
    let Some(payment) = proposals.last() else {
        return Ok(());
    };
    let accrual_key = payment.requires_accrual_natural_key.clone();
    if accrual_key.is_none() {
        let key = hourly_pay::accrual_natural_key(calculation.pay_reference);
        if let Some(view) = context.sealed_key(&key)? {
            let label = voucher_label(&view);
            let message = format!("Accrual voucher {label} is already in the books under {key}. The same-year payment proposal would book the expense again. Reconcile the accrual with the bookkeeper before recording payment.");
            block_proposals(calculation, "PAYROLL_ACCRUAL_ALREADY_SEALED", key, message);
            return Ok(());
        }
    }
    let mut usable = Vec::new();
    for proposal in proposals {
        let key = &proposal.natural_key;
        let accrual = accrual_key.as_ref() == Some(key);
        let (code, message) = match context.check_seal(&proposal.draft, key) {
            Ok(None) => {
                usable.push(proposal);
                continue;
            }
            Ok(Some(_)) if accrual => continue,
            Ok(Some(number)) => {
                let label = match context.sealed_key(key)? {
                    Some(view) => voucher_label(&view),
                    None => format!("#{number}"),
                };
                let mut message = format!("Payment voucher {label} is already in the books under {key}. No new proposals; reconcile the wage against the existing voucher.");
                if let Some(missing) = usable.first() {
                    let _ = write!(message, " Its required accrual {} is not sealed; reconcile both entries with the bookkeeper.", missing.natural_key);
                }
                ("NATURAL_KEY_ALREADY_SEALED", message)
            }
            Err(err @ (LedgerError::PeriodSealed(_) | LedgerError::PeriodClosing(_))) => {
                let action = if accrual {
                    "The accrual is not in the books and cannot be sealed there. Do not book the payment as a clearing of that accrual; ask the bookkeeper how to record the expense."
                } else {
                    "The payment voucher cannot be sealed in this period. Ask the bookkeeper how to record the payment."
                };
                (
                    err.error_code(),
                    format!(
                        "No voucher proposals for {key} dated {}: {action}",
                        proposal.draft.posting_date()
                    ),
                )
            }
            Err(err @ LedgerError::IdempotencyKeyReuse(_)) => {
                let action = if accrual {
                    "The existing accrual is not an exact match for this calculation. Reconcile it against this calculation with the bookkeeper before recording the payment; do not edit or duplicate the sealed accrual."
                } else {
                    "The payment key already refers to a different seal. Reconcile with the bookkeeper; do not seal the payment again under another key."
                };
                (
                    err.error_code(),
                    format!("No voucher proposals for {key}. {action}"),
                )
            }
            Err(err) => return Err(err),
        };
        block_proposals(calculation, code, proposal.natural_key, message);
        return Ok(());
    }
    calculation.voucher_proposals = usable;
    Ok(())
}

fn voucher_label(view: &aggountant_ledger::ProposalKeyView) -> String {
    if view.current_entries.is_empty() {
        return format!(
            "{} (retired; current entries: none)",
            if view.original_entry_id.is_empty() {
                "voucher"
            } else {
                view.original_entry_id.as_str()
            }
        );
    }
    let parts: Vec<String> = view
        .current_entries
        .iter()
        .map(|entry| {
            if entry.id.is_empty() {
                format!("#{}", entry.number)
            } else {
                format!("{} (#{})", entry.id, entry.number)
            }
        })
        .collect();
    parts.join(", ")
}

fn block_proposals(
    calculation: &mut hourly_pay::Output<'_>,
    code: &'static str,
    key: String,
    message: String,
) {
    calculation.warnings.push(message.clone());
    calculation.voucher_blocker = Some(hourly_pay::VoucherBlocker {
        code,
        natural_key: Some(key),
        message,
    });
}

pub(crate) fn human_line(value: &Value) -> String {
    let v = &value["calculation"];
    let text = |key: &str| v[key].as_str().unwrap_or("?");
    let amount = |key| v[key]["amount"].as_str().unwrap_or("?");
    let estimate = |key| v[key]["amount"]["amount"].as_str().unwrap_or("unknown");
    let heading = if v["pay_lines"]
        .as_array()
        .is_some_and(|lines| lines.iter().any(|line| line.get("weekly_eur").is_some()))
    {
        "Wage"
    } else {
        "Hourly wage"
    };
    let mut out = format!(
        "{heading} for {} ({}), earned {} to {}\nGross €{}; deduct withholding €{}, TyEL €{}, unemployment insurance €{}.\nEmployer health insurance €{}; estimates: employer TyEL €{}, employer unemployment €{}, accident insurance {}.\n\nPay the employee €{} on {} and give them a payslip.\nFile the earnings payment report by {} and the employer's separate report for {} by {}.\nPay OmaVero €{} by {} for the monthly tax period. Confirm the amount and reference in OmaVero.\nPay TyEL (estimate €{}) and unemployment insurance (estimate €{}) and any accident insurance per the insurers' invoices.\n",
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
    if let Some(accounts) = v["accounts"].as_object() {
        out.push_str("Accounts (active chart):\n");
        for (role, account) in accounts {
            let id = account["id"].as_str().unwrap_or("?");
            let name = account["name"].as_str().unwrap_or("?");
            let _ = writeln!(out, "  {role}: {id} {name}");
        }
    }
    if let Some(drafts) = v["voucher_proposals"].as_array().filter(|d| !d.is_empty()) {
        let _ = writeln!(out, "Review and validate {} voucher proposal(s) from --json. Reconcile estimates to invoices.", drafts.len());
        if let Some(key) = drafts
            .last()
            .and_then(|d| d["requires_accrual_natural_key"].as_str())
        {
            if drafts.len() == 2 {
                let _ = writeln!(
                    out,
                    "Seal accrual {key} first. If it is refused, do not seal the payment voucher."
                );
            } else {
                let _ = writeln!(out, "Matching accrual {key} is already sealed; only the payment voucher is proposed.");
            }
        }
    }
    out.push_str("Nothing was posted, paid or filed.");
    out
}
