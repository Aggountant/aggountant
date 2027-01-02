use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use aggountant_broker::read_vero_profile;
use aggountant_broker::tulorekisteri::read_wage_profile;
use aggountant_domain::{hourly_pay, payslip};
use aggountant_ledger::{Ledger, LedgerError, VoucherProposalContext};
use clap::Subcommand;
use serde_json::{json, Value};

use crate::{read_stdin_json, CliError};

#[derive(Debug, Subcommand)]
pub(crate) enum PayrollCmd {
    /// Calculate a Finnish TyEL employee's hourly or weekly cash wage from JSON on stdin.
    /// Add --payslip to write the employee's personal payslip HTML under <home>/payslips.
    #[command(after_help = crate::input_help::PAYROLL_COMPUTE)]
    Compute {
        /// Write the employee's payslip for this calculation as a private HTML file under <home>/payslips.
        #[arg(long)]
        payslip: bool,
    },
}

pub(crate) fn run(cmd: &PayrollCmd, home: &Path) -> Result<Value, CliError> {
    match cmd {
        PayrollCmd::Compute {
            payslip: write_payslip,
        } => {
            let input: hourly_pay::Input = read_stdin_json()?;
            let context = Ledger::voucher_proposal_context(home)?;
            let mut calculation = hourly_pay::compute(
                &input,
                &context.chart,
                &context.vat_roles,
                &context.calendar,
            )?;
            check_report_employee(home, &input, &mut calculation)?;
            check_proposals(&mut calculation, &context)?;
            let payslip_info = if *write_payslip {
                let home_facts = home_employer_facts(home);
                let rendered = payslip::render(&calculation, input.payslip.as_ref(), &home_facts)?;
                let path = write_payslip_file(home, &rendered)?;
                Some(json!({
                    "path": path.display().to_string(),
                    "calculation_id": rendered.calculation_id,
                }))
            } else {
                None
            };
            let mut output = json!({
                "schema_version": 1,
                "chart_version": context.chart_version,
                "calculation": calculation,
            });
            if let Some(info) = payslip_info {
                output["payslip"] = info;
            }
            Ok(output)
        }
    }
}

/// Refuse an employee id the home's register does not know, and warn when the
/// payslip names a different person than the register stores for that id. The
/// comparison ignores case and surrounding or repeated whitespace; a changed or
/// shortened name can still be right, so a mismatch is only a notice.
fn check_report_employee(
    home: &Path,
    input: &hourly_pay::Input,
    calculation: &mut hourly_pay::Output<'_>,
) -> Result<(), CliError> {
    let Some(employee_id) = input.report_employee_id.as_deref() else {
        return Ok(());
    };
    let Some(stored_name) = Ledger::stored_employee_name(home, employee_id)? else {
        return Err(CliError::user(
            "EMPLOYEE_NOT_FOUND",
            format!(
                "report_employee_id {employee_id} is not in this home's employee register; add the employee to the register, or leave report_employee_id out of the calculation and report this wage in the Incomes Register e-service."
            ),
        ));
    };
    let Some(payslip_name) = input
        .payslip
        .as_ref()
        .and_then(|payslip| payslip.employee.name.as_deref())
    else {
        return Ok(());
    };
    if normalized_name(payslip_name) != normalized_name(&stored_name) {
        let shown_name = aggountant_model::safe_display(&stored_name);
        calculation.warnings.push(format!(
            "payslip.employee.name does not match the stored employee name \"{shown_name}\" for report_employee_id {employee_id}. Check that this is the intended employee before sealing the payment voucher."
        ));
    }
    Ok(())
}

fn normalized_name(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn home_employer_facts(home: &Path) -> payslip::HomeEmployerFacts {
    let mut facts = payslip::HomeEmployerFacts::default();
    if let Ok(profile) = read_wage_profile(home) {
        facts.profiles.push(payslip::HomeProfileFacts {
            source: ".aggountant/tulorekisteri.json",
            business_id: Some(profile.business_id.as_str().to_string()),
            contact: profile.employer_report.map(|report| {
                format!(
                    "{}, {}",
                    report.contact_name.as_str(),
                    report.contact_phone.as_str()
                )
            }),
        });
    }
    if let Ok(profile) = read_vero_profile(home) {
        facts.profiles.push(payslip::HomeProfileFacts {
            source: "vero-filing.json",
            business_id: profile.business_id.map(|id| id.as_str().to_string()),
            contact: match (profile.contact_name, profile.contact_phone) {
                (Some(name), Some(phone)) => Some(format!("{}, {}", name.as_str(), phone.as_str())),
                _ => None,
            },
        });
    }
    facts
}

fn write_payslip_file(
    home: &Path,
    rendered: &payslip::RenderedPayslip,
) -> Result<PathBuf, CliError> {
    let dir = home.join("payslips");
    create_private_dir(&dir)?;
    ensure_ignored(&dir)?;
    let target = dir.join(&rendered.file_name);
    let temporary = write_private_temp(&dir, &rendered.file_name, rendered.html.as_bytes())?;
    if let Err(error) = fs::rename(&temporary, &target) {
        let _ = fs::remove_file(&temporary);
        return Err(CliError::system(
            "OUTPUT_WRITE_ERROR",
            format!(
                "could not move the payslip into place at {}: {error}",
                target.display()
            ),
        ));
    }
    sync_dir(&dir)?;
    Ok(target)
}

fn create_private_dir(dir: &Path) -> Result<(), CliError> {
    match fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(CliError::system(
                "OUTPUT_WRITE_ERROR",
                format!("{} exists and is not a directory", dir.display()),
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(dir).map_err(|error| {
                CliError::system(
                    "OUTPUT_WRITE_ERROR",
                    format!(
                        "could not create payslip directory {}: {error}",
                        dir.display()
                    ),
                )
            })?;
        }
        Err(error) => {
            return Err(CliError::system(
                "OUTPUT_WRITE_ERROR",
                format!(
                    "could not read payslip directory {}: {error}",
                    dir.display()
                ),
            ))
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|error| {
            CliError::system(
                "OUTPUT_WRITE_ERROR",
                format!(
                    "could not make payslip directory private {}: {error}",
                    dir.display()
                ),
            )
        })?;
    }
    Ok(())
}

/// The directory's own `.gitignore`, created or extended so that its last
/// rule ignores everything. A home's root `.gitignore` may predate payslips;
/// operator rules above it are kept.
fn ensure_ignored(dir: &Path) -> Result<(), CliError> {
    const IGNORE_RULE: &str = "*";
    let path = dir.join(".gitignore");
    let current = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            return Err(CliError::system(
                "OUTPUT_WRITE_ERROR",
                format!("could not read {}: {error}", path.display()),
            ))
        }
    };
    if current.lines().rfind(|line| !line.trim().is_empty()) == Some(IGNORE_RULE) {
        return Ok(());
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| {
            CliError::system(
                "OUTPUT_WRITE_ERROR",
                format!("could not write {}: {error}", path.display()),
            )
        })?;
    let separator = if current.is_empty() || current.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    write!(
        file,
        "{separator}# aggountant: payslips hold personal data and never go to git.\n{IGNORE_RULE}\n"
    )
    .and_then(|()| file.sync_all())
    .map_err(|error| {
        CliError::system(
            "OUTPUT_WRITE_ERROR",
            format!("could not write {}: {error}", path.display()),
        )
    })
}

fn write_private_temp(dir: &Path, file_name: &str, bytes: &[u8]) -> Result<PathBuf, CliError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    for _ in 0..100 {
        let n = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = dir.join(format!(".{}.{}.{}.tmp", file_name, std::process::id(), n));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&temporary) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                    let _ = fs::remove_file(&temporary);
                    return Err(CliError::system(
                        "OUTPUT_WRITE_ERROR",
                        format!("could not write {}: {error}", temporary.display()),
                    ));
                }
                return Ok(temporary);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(CliError::system(
                    "OUTPUT_WRITE_ERROR",
                    format!("could not create {}: {error}", temporary.display()),
                ))
            }
        }
    }
    Err(CliError::system(
        "OUTPUT_WRITE_ERROR",
        "could not create a temporary payslip file".to_string(),
    ))
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> Result<(), CliError> {
    fs::File::open(dir)
        .and_then(|file| file.sync_all())
        .map_err(|error| {
            CliError::system(
                "OUTPUT_WRITE_ERROR",
                format!(
                    "could not sync payslip directory {}: {error}",
                    dir.display()
                ),
            )
        })
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> Result<(), CliError> {
    Ok(())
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
        if let Some(number) = context.sealed_number(&key)? {
            let message = format!("Accrual voucher #{number} is already in the books under {key}. The same-year payment proposal would book the expense again. Reconcile the accrual with the bookkeeper before recording payment.");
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
                let mut message = format!("Payment voucher #{number} is already in the books under {key}. No new proposals; reconcile the wage against the existing voucher.");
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
    if let Some(payslip) = value["payslip"].as_object() {
        let _ = writeln!(
            out,
            "Payslip written to {} (calculation {}). Give the HTML file to the employee; the program sent nothing.",
            payslip["path"].as_str().unwrap_or("?"),
            payslip["calculation_id"].as_str().unwrap_or("?")
        );
    }
    out.push_str("Nothing was posted, paid or filed.");
    out
}
