use super::*;
use aggountant_broker::tulorekisteri::{
    production_broker, read_wage_profile, EmployerReportProfile,
};
use aggountant_broker::ytj::HttpYtj;
use aggountant_domain::{
    payroll::{MonthPayments, PensionInsurance, ReportMonth},
    WageCorrectionAction, WageReport,
};
use aggountant_model::{Date, FilingContactName, FilingContactPhone, Instant};
use aggountant_process::{
    CashWageInput, EmployerReportInput, EmployerReportReceipt, RegistrationCheck,
    WageCorrectionInput,
};

#[derive(Subcommand, Debug)]
pub enum WageCmd {
    /// Read report JSON on stdin. Offline; returns lines, explicit period/ownership, deadline and unsigned canonical record hash; for a cash wage it also shows the stored employee name beside employee_id (employee_name, display only). record_hash is derived from the HETU and sensitive (output field `sensitive`): use it only to approve, never store, log or share it. Example: file-wage preview --timestamp 2026-10-25T12:00:00Z < report.json
    #[command(after_help = crate::input_help::FILE_WAGE_REPORT)]
    Preview {
        #[arg(long)]
        timestamp: Instant,
        /// Use the computed cash wage input instead of travel allowance lines.
        #[arg(long)]
        cash: bool,
    },
    /// Persist the offline proposal and open approval gate. Use the preview timestamp. Example: file-wage start --timestamp 2026-10-25T12:00:00Z < report.json
    #[command(after_help = crate::input_help::FILE_WAGE_REPORT)]
    Start {
        #[arg(long)]
        timestamp: Instant,
        /// Use the computed cash wage input instead of travel allowance lines.
        #[arg(long)]
        cash: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Approve exactly the record hash and dispatch once. The record_hash is sensitive: give it with --record-hash-file, the file the reviewed preview's hash was captured to, so it never appears in argv. The effect's `outcome` carries the Incomes Register receipt (ir_delivery_id, ir_report_id, version) once accepted, or names `file-wage reconcile` when the outcome is unknown; read it again offline with `run show --run-id wr-DIGEST`. Example: file-wage approve wr-DIGEST --record-hash-file HASH_FILE
    Approve {
        run_id: String,
        #[command(flatten)]
        approval: RecordHash,
        #[arg(long)]
        dry_run: bool,
    },
    /// Signed status query for an unknown outcome; never repeats SendWageReport. To read an already recorded receipt use `run show --run-id wr-DIGEST` (offline). Example: file-wage reconcile wr-DIGEST
    Reconcile {
        run_id: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Explicit e-service fallback evidence for a report with no recorded acceptance; check for existing API delivery first. On an already accepted report it is refused with WAGE_REPORT_ALREADY_ACCEPTED and records nothing: a correction goes through `file-wage correction`. References are given as the e-service shows them. Example: file-wage complete-manual wr-DIGEST --ir-delivery-id 11111111-2222-3333-4444-555555555555 --ir-report-id 850166cc-02fa-4a03-8da5-ee36b990b07a
    CompleteManual {
        run_id: String,
        /// The record (delivery) reference from the e-service, as it shows it (8-4-4-4-12 hyphenated) or as 32 hexadecimal characters, either case. Stored as 32 lowercase characters.
        #[arg(long)]
        ir_delivery_id: String,
        /// The report reference from the e-service, as it shows it (8-4-4-4-12 hyphenated) or as 32 hexadecimal characters, either case. Stored as 32 lowercase characters.
        #[arg(long)]
        ir_report_id: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Correct an accepted earnings report: a replacement report or a cancellation, previewed, approved by record hash and sent once; settle an unknown outcome; record a correction that was made in the e-service.
    #[command(subcommand)]
    Correction(CorrectionCmd),
    /// Monthly employer's separate report (työnantajan erillisilmoitus): preview, approve-and-submit once, settle an unknown outcome, list missing months, check the employer-register start in YTJ, import transcript 630 of months reported elsewhere.
    #[command(subcommand)]
    EmployerReport(EmployerReportCmd),
}

/// How the accepted report is corrected.
#[derive(clap::ValueEnum, Clone, Copy, Debug)]
pub enum CorrectionAction {
    /// A replacement report: the whole report again on stdin, corrected. It keeps the payer, the income earner, the payment date and the pay period.
    Replace,
    /// A cancellation: the report is withdrawn. Needed to change the payer, the income earner, the payment date or the pay period, followed by a new `file-wage start`.
    Cancel,
}

impl From<CorrectionAction> for WageCorrectionAction {
    fn from(action: CorrectionAction) -> Self {
        match action {
            CorrectionAction::Replace => WageCorrectionAction::Replacement,
            CorrectionAction::Cancel => WageCorrectionAction::Cancellation,
        }
    }
}

#[derive(clap::Args, Debug)]
pub struct CorrectionArgs {
    /// The file-wage Run of the accepted report (wr-DIGEST).
    run_id: String,
    #[arg(long, value_enum)]
    action: CorrectionAction,
    /// Record creation time. Use the same value in preview and submit.
    #[arg(long)]
    timestamp: Instant,
    /// Replace a cash wage report from its calculation input. Omit for cancellation.
    #[arg(long)]
    cash: bool,
}

fn read_wage_input(
    engine: &ProcessEngine,
    cash: bool,
    replacement: Option<&str>,
) -> Result<WageReport, CliError> {
    if cash {
        // serde errors can quote the offending input; a mis-pasted personal
        // identity code must not turn into a diagnostic or log entry.
        let input: CashWageInput = serde_json::from_str(&crate::read_stdin_text()?).map_err(|error| {
            CliError::user("INVALID_INPUT", format!("invalid cash wage JSON at line {}, column {}; see file-wage preview --help for the input shape", error.line(), error.column()))
        })?;
        return Ok(match replacement {
            Some(id) => engine.prepare_cash_replacement(id, &input)?,
            None => engine.prepare_cash_wage(&input)?,
        });
    }
    let report: WageReport = read_stdin_json()?;
    if report.cash.is_some() {
        return Err(CliError::user(
            "INVALID_INPUT",
            "cash reports come from the payroll calculation: use --cash",
        ));
    }
    Ok(report)
}

impl CorrectionArgs {
    /// A replacement reads the corrected report on stdin; a cancellation reads nothing.
    fn input(&self, engine: &ProcessEngine) -> Result<WageCorrectionInput, CliError> {
        if self.cash && matches!(self.action, CorrectionAction::Cancel) {
            return Err(CliError::user(
                "INVALID_INPUT",
                "cancellation takes no --cash input",
            ));
        }
        Ok(WageCorrectionInput {
            action: self.action.into(),
            report: match self.action {
                CorrectionAction::Replace => {
                    Some(read_wage_input(engine, self.cash, Some(&self.run_id))?)
                }
                CorrectionAction::Cancel => None,
            },
        })
    }
}

#[derive(Subcommand, Debug)]
pub enum CorrectionCmd {
    /// Offline, writes nothing: the exact correction, the version it corrects and the record_hash an approval names; for a cash wage it also shows the stored employee name beside employee_id (employee_name, display only). --action replace reads the whole corrected report on stdin (INPUT below) and its record_hash is sensitive like the one of `file-wage preview`; --action cancel reads nothing. Refused when the report is not accepted, is already cancelled, or has a correction without a definitive answer. Examples: file-wage correction preview wr-DIGEST --action replace --timestamp 2026-11-02T08:00:00Z < report.json; file-wage correction preview wr-DIGEST --action cancel --timestamp 2026-11-02T08:00:00Z
    #[command(after_help = crate::input_help::FILE_WAGE_REPORT)]
    Preview {
        #[command(flatten)]
        args: CorrectionArgs,
    },
    /// Approve the previewed record_hash and send the correction once. A replacement's record_hash is sensitive like the one of `file-wage approve`: give it with --record-hash-file. The answer is the report's history with the new receipt, or an unknown outcome that only `file-wage correction status` settles; nothing is ever resent. Example: file-wage correction submit wr-DIGEST --action replace --timestamp 2026-11-02T08:00:00Z --record-hash-file HASH_FILE < report.json
    #[command(after_help = crate::input_help::FILE_WAGE_REPORT)]
    Submit {
        #[command(flatten)]
        args: CorrectionArgs,
        #[command(flatten)]
        approval: RecordHash,
        #[arg(long)]
        dry_run: bool,
    },
    /// What the Incomes Register holds for the report: state (accepted, replaced, cancelled, correction_outcome_unknown, ...), the current receipt and every filing. A correction with an unknown outcome is settled with the signed status query; otherwise offline. Example: file-wage correction status wr-DIGEST
    Status {
        /// The file-wage Run of the report (wr-DIGEST).
        run_id: String,
    },
    /// Record e-service evidence of a correction: the answer to a correction sent without a definitive answer, or a replacement or cancellation that was made in the e-service. Sends nothing. The report reference stays the same in a correction; give the report's new version when the e-service shows it. Example: file-wage correction complete-manual wr-DIGEST --action cancel --ir-report-id 850166cc-02fa-4a03-8da5-ee36b990b07a --report-version 2
    CompleteManual {
        /// The file-wage Run of the report (wr-DIGEST).
        run_id: String,
        #[arg(long, value_enum)]
        action: CorrectionAction,
        /// The report reference from the e-service, as it shows it (8-4-4-4-12 hyphenated) or as 32 hexadecimal characters, either case. Stored as 32 lowercase characters.
        #[arg(long)]
        ir_report_id: String,
        /// The record (delivery) reference from the e-service, as it shows it (8-4-4-4-12 hyphenated) or as 32 hexadecimal characters, either case. Stored as 32 lowercase characters.
        #[arg(long)]
        ir_delivery_id: Option<String>,
        #[arg(long)]
        report_version: Option<u32>,
        #[arg(long)]
        dry_run: bool,
    },
}

/// What was paid in the month.
#[derive(clap::ValueEnum, Clone, Copy, Debug)]
pub enum Payments {
    /// Nothing at all: reported as "No wages payable".
    None,
    /// Only tax-free reimbursements (kilometre or daily allowances): EUR 0 health insurance contribution.
    TaxFreeReimbursementsOnly,
    /// Computed cash wages. Read the confirmed complete month's earnings-report runs on stdin.
    Wages,
}

#[derive(clap::Args, Debug)]
pub struct EmployerReportArgs {
    /// Reporting month, YYYY-MM.
    #[arg(long, value_parser = parse_month)]
    month: ReportMonth,
    #[arg(long, value_enum)]
    payments: Payments,
    /// Record creation time; it also sets the report date. Use the same value in preview and submit.
    #[arg(long)]
    timestamp: Instant,
    /// Replace the month's accepted report instead of sending a new one.
    #[arg(long)]
    replace: bool,
    /// With --replace of a report recorded with complete-manual (given outside aggountant): a pension insurance the replaced report states, as PROVIDER_CODE:POLICY_NUMBER, read from the report under Submitted reports in the Incomes Register e-service. Repeatable. The replacement must repeat them: a tax-free-reimbursements-only (EUR 0) replacement sends the stated ones, and a "no wages payable" replacement, which states the profile's, is refused when they differ (EMPLOYER_REPORT_REPLACEMENT_NOT_ALLOWED). Without this or --previous-no-pension-insurance such a replacement is refused (EMPLOYER_REPORT_PREVIOUS_UNKNOWN).
    #[arg(long, value_name = "PROVIDER_CODE:POLICY_NUMBER", value_parser = parse_pension_insurance, conflicts_with = "previous_no_pension_insurance", requires = "replace")]
    previous_pension_insurance: Vec<PensionInsurance>,
    /// With --replace of a report recorded with complete-manual: the replaced report states no pension insurance, as read in the e-service.
    #[arg(long, requires = "replace")]
    previous_no_pension_insurance: bool,
}

#[derive(Subcommand, Debug)]
pub enum EmployerReportCmd {
    /// Offline, writes nothing: the exact report, its deadline and the record_hash an approval names. Example: file-wage employer-report preview --month 2026-10 --payments none --timestamp 2026-11-02T08:00:00Z
    #[command(after_help = crate::input_help::EMPLOYER_REPORT_WAGE_MONTH)]
    Preview {
        #[command(flatten)]
        args: EmployerReportArgs,
    },
    /// Approve the previewed record_hash and send once. Refused when the month already has an accepted report or an unsettled send. This record_hash holds no personal data, so --record-hash is fine; --record-hash-file works as in the other approvals. Example: file-wage employer-report submit --month 2026-10 --payments none --timestamp 2026-11-02T08:00:00Z --record-hash HASH
    #[command(after_help = crate::input_help::EMPLOYER_REPORT_WAGE_MONTH)]
    Submit {
        #[command(flatten)]
        args: EmployerReportArgs,
        #[command(flatten)]
        approval: RecordHash,
        #[arg(long)]
        dry_run: bool,
    },
    /// The month's state and receipt. An unknown outcome is settled with the signed status query; nothing is ever resent. Example: file-wage employer-report status --month 2026-10
    Status {
        #[arg(long, value_parser = parse_month)]
        month: ReportMonth,
    },
    /// Read-only: months since the employer-register entry with no accepted report, each with its deadline. Months an imported transcript 630 shows reported are left out and listed under filed_outside with their evidence. Offline. Example: file-wage employer-report missing
    Missing {
        /// Date to judge against (default: today, UTC).
        #[arg(long)]
        as_of: Option<Date>,
    },
    /// Record e-service evidence: the answer to an unsettled send, or a report given outside aggountant. Example: file-wage employer-report complete-manual --month 2026-07 --ir-report-id 850166cc-02fa-4a03-8da5-ee36b990b07a
    CompleteManual {
        #[arg(long, value_parser = parse_month)]
        month: ReportMonth,
        /// The report reference from the e-service, as it shows it (8-4-4-4-12 hyphenated) or as 32 hexadecimal characters, either case. Stored as 32 lowercase characters.
        #[arg(long)]
        ir_report_id: String,
        /// The record (delivery) reference from the e-service, as it shows it (8-4-4-4-12 hyphenated) or as 32 hexadecimal characters, either case. Stored as 32 lowercase characters.
        #[arg(long)]
        ir_delivery_id: Option<String>,
        #[arg(long)]
        report_version: Option<u32>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Read-only, online: the employer-register (työnantajarekisteri) entries PRH/YTJ open data holds for the profile's business_id, compared with employer_report.registered_from (match, profile_later_than_register, profile_earlier_than_register, register_ended, not_in_register, profile_not_set). implied_registered_from is the value to write on the user's say-so; nothing is written. A network failure is YTJ_UNAVAILABLE, never "not registered". Example: file-wage employer-report registration
    Registration {
        /// Date to judge the entries against (default: today, UTC).
        #[arg(long)]
        as_of: Option<Date>,
    },
    /// Write the employer_report block of .aggountant/tulorekisteri.json (registered_from, contact_name, contact_phone, pension_insurances), keeping every other byte of the profile, and print the block before and after. Give all four with flags, or none and the block as stdin JSON (INPUT below). registered_from is checked against the employer register in PRH/YTJ open data: a disagreement is refused (EMPLOYER_REGISTER_MISMATCH, with the comparison) unless --accept-register-mismatch, and a YTJ failure (YTJ_UNAVAILABLE) writes nothing unless --offline skips the check. Examples: file-wage employer-report configure --registered-from 2020-02 --contact-name "Maija Meikäläinen" --contact-phone "+358 40 1234567" --pension-insurance 46:12-3456789 --dry-run; file-wage employer-report configure --registered-from 2020-02 --contact-name "Maija Meikäläinen" --contact-phone "+358 40 1234567" --no-pension-insurance; file-wage employer-report configure --offline < employer-report.json
    #[command(after_help = crate::input_help::EMPLOYER_REPORT_CONFIGURE)]
    Configure {
        /// First month of the employer-register entry, YYYY-MM (2019-01 or later).
        #[arg(long, value_parser = parse_month)]
        registered_from: Option<ReportMonth>,
        /// Contact person named in the report, 1..70 characters.
        #[arg(long)]
        contact_name: Option<String>,
        /// Contact phone, 5..15 digits with phone punctuation (+, space, -, parentheses).
        #[arg(long)]
        contact_phone: Option<String>,
        /// An earnings-related pension insurance as PROVIDER_CODE:POLICY_NUMBER (Incomes Register PensionProvIdCode, policy number 1..11 characters). Repeatable, at most 20.
        #[arg(long, value_name = "PROVIDER_CODE:POLICY_NUMBER", value_parser = parse_pension_insurance, conflicts_with = "no_pension_insurance")]
        pension_insurance: Vec<PensionInsurance>,
        /// The company has no obligation to take out earnings-related pension insurance (for example only YEL-insured owners): pension_insurances is empty. Stated explicitly, so an empty list is never a default.
        #[arg(long)]
        no_pension_insurance: bool,
        /// Write even though registered_from disagrees with the employer register (on the user's say-so).
        #[arg(long)]
        accept_register_mismatch: bool,
        /// Skip the YTJ registration check and write without it.
        #[arg(long)]
        offline: bool,
        /// Validate, check and report before/after; write nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Import Incomes Register transcript 630 "Maksajan palkkatietojen yhteenveto" (CSV, ordered in Finnish in the e-service without a reception time range): stores the file as an artifact and records each month with at least one employer's separate report as filed outside aggountant. Months aggountant holds are not overwritten; conflicts are reported, and a month two transcripts disagree on becomes transcript_conflict and refuses every send; the same file again is a no-op; an unknown header is refused (TRANSCRIPT_UNKNOWN_HEADER). Such months have no report reference, so --replace for them is refused. Example: file-wage employer-report import-transcript raportti-630.csv
    ImportTranscript {
        /// The CSV file downloaded from the e-service (unzip a ZIP download first).
        file: std::path::PathBuf,
        /// Show what would be recorded; write nothing.
        #[arg(long)]
        dry_run: bool,
    },
}

/// The record_hash an approval names, from argv or read from a file or stdin.
/// An earnings report's hash is derived from the income earner's identity code, so
/// the file form keeps it out of shell history, process listings and transcripts.
#[derive(clap::Args, Debug)]
#[group(required = true, multiple = false)]
pub struct RecordHash {
    /// The previewed record_hash. On the command line it ends up in shell history and process listings; prefer --record-hash-file.
    #[arg(long, value_name = "HASH")]
    record_hash: Option<String>,
    /// Read the record_hash from PATH (`-`: stdin, unless stdin carries the report); surrounding whitespace is ignored. Capture it from the very preview the user reviews, keeping it out of view, into a private file made by mktemp: aggountant --json file-wage preview ... < report.json | tee >(jq -r .record_hash > HASH_FILE) | jq 'del(.record_hash)'. Delete the file after the approval. Do not regenerate the hash from a new preview at approval time: that would approve whatever the input is by then.
    #[arg(long, value_name = "PATH")]
    record_hash_file: Option<std::path::PathBuf>,
}

impl RecordHash {
    fn require_file(&self) -> Result<(), CliError> {
        if self.record_hash_file.is_none() {
            return Err(CliError::user("INVALID_INPUT", "cash wage approval requires --record-hash-file; never give an identity-derived hash in argv"));
        }
        Ok(())
    }

    /// The hash, read when it comes from a file. `stdin_carries` names what the
    /// command already reads on stdin, which then cannot also carry the hash.
    /// Errors never contain what was read.
    fn resolve(&self, stdin_carries: Option<&str>) -> Result<String, CliError> {
        let Some(path) = &self.record_hash_file else {
            return Ok(self.record_hash.clone().unwrap_or_default());
        };
        let bytes = if path.as_os_str() == "-" {
            if let Some(input) = stdin_carries {
                return Err(CliError::user(
                    "INVALID_INPUT",
                    format!("stdin carries {input} here, so it cannot also carry the record_hash; give --record-hash-file the path of the captured hash"),
                ));
            }
            let mut bytes = Vec::new();
            std::io::stdin().read_to_end(&mut bytes).map_err(|e| {
                CliError::system(
                    "IO_ERROR",
                    format!("could not read the record_hash on stdin: {}", e.kind()),
                )
            })?;
            bytes
        } else {
            std::fs::read(path).map_err(|e| {
                CliError::user(
                    "INVALID_INPUT",
                    format!(
                        "could not read the record_hash from {}: {}",
                        path.display(),
                        e.kind()
                    ),
                )
            })?
        };
        parse_record_hash(&bytes)
    }
}

/// One token, trimmed of surrounding whitespace (the newline `jq -r` adds).
fn parse_record_hash(bytes: &[u8]) -> Result<String, CliError> {
    let hash = std::str::from_utf8(bytes)
        .map(str::trim)
        .ok()
        .filter(|h| !h.is_empty() && !h.chars().any(char::is_whitespace))
        .ok_or_else(|| {
            CliError::user(
                "INVALID_INPUT",
                "--record-hash-file must hold exactly one record_hash (the preview's record_hash field); what it holds is not repeated here because the hash is sensitive",
            )
        })?;
    Ok(hash.to_string())
}

fn parse_month(s: &str) -> Result<ReportMonth, String> {
    ReportMonth::parse(s).map_err(|e| e.to_string())
}

fn parse_pension_insurance(s: &str) -> Result<PensionInsurance, String> {
    let (code, policy) = s
        .split_once(':')
        .ok_or("expected PROVIDER_CODE:POLICY_NUMBER, for example 46:12-3456789")?;
    let insurance = PensionInsurance {
        provider_code: code
            .parse()
            .map_err(|_| format!("provider code {code:?} is not a number"))?,
        policy_number: policy.to_string(),
    };
    insurance.validate().map_err(|e| e.to_string())?;
    Ok(insurance)
}

/// The employer_report block from flags, or from stdin JSON when no field flag
/// is given. A partial set of flags is refused rather than mixed with stdin.
fn configure_settings(
    registered_from: Option<ReportMonth>,
    contact_name: &Option<String>,
    contact_phone: &Option<String>,
    pension_insurance: &[PensionInsurance],
    no_pension_insurance: bool,
) -> Result<EmployerReportProfile, CliError> {
    let pensions_given = !pension_insurance.is_empty() || no_pension_insurance;
    if registered_from.is_none()
        && contact_name.is_none()
        && contact_phone.is_none()
        && !pensions_given
    {
        return read_stdin_json();
    }
    let mut missing = Vec::new();
    if registered_from.is_none() {
        missing.push("--registered-from");
    }
    if contact_name.is_none() {
        missing.push("--contact-name");
    }
    if contact_phone.is_none() {
        missing.push("--contact-phone");
    }
    if !pensions_given {
        missing.push("--pension-insurance or --no-pension-insurance");
    }
    if !missing.is_empty() {
        return Err(CliError::user(
            "INVALID_INPUT",
            format!(
                "configure needs all of the employer_report fields as flags, or none and the block as stdin JSON; missing {}",
                missing.join(", ")
            ),
        ));
    }
    let invalid = |e: aggountant_model::ModelError| CliError::user("INVALID_INPUT", e.to_string());
    Ok(EmployerReportProfile {
        registered_from: registered_from.expect("checked"),
        contact_name: FilingContactName::parse(contact_name.clone().expect("checked"))
            .map_err(invalid)?,
        contact_phone: FilingContactPhone::parse(contact_phone.clone().expect("checked"))
            .map_err(invalid)?,
        pension_insurances: pension_insurance.to_vec(),
    })
}

impl EmployerReportArgs {
    fn input(&self) -> Result<EmployerReportInput, CliError> {
        Ok(EmployerReportInput {
            month: self.month,
            payments: match self.payments {
                Payments::None => MonthPayments::None,
                Payments::TaxFreeReimbursementsOnly => MonthPayments::TaxFreeReimbursementsOnly,
                Payments::Wages => MonthPayments::Wages,
            },
            wage_month: if matches!(self.payments, Payments::Wages) {
                Some(read_stdin_json()?)
            } else {
                None
            },
            replace: self.replace,
            previous_pension_insurances: (self.previous_no_pension_insurance
                || !self.previous_pension_insurance.is_empty())
            .then(|| self.previous_pension_insurance.clone()),
        })
    }
}

fn employer_report(cmd: &EmployerReportCmd, home: &Path) -> Result<Value, CliError> {
    let engine = ProcessEngine::open(home);
    let value = match cmd {
        EmployerReportCmd::Preview { args } => {
            serde_json::to_value(engine.preview_employer_report(args.input()?, args.timestamp)?)
        }
        EmployerReportCmd::Submit {
            args,
            approval,
            dry_run,
        } => {
            let record_hash = &approval.resolve(None)?;
            let input = args.input()?;
            let preview = engine.preview_employer_report(input.clone(), args.timestamp)?;
            if *dry_run {
                return Ok(
                    json!({"dry_run":true,"would":[{"action":"submit","resource":"file-wage employer-report","matches_approval":preview.record_hash == *record_hash,"preview":preview}]}),
                );
            }
            serde_json::to_value(engine.submit_employer_report(
                input,
                args.timestamp,
                record_hash,
                &broker(home)?,
                Instant::now(),
            )?)
        }
        EmployerReportCmd::Status { month } => {
            if engine.employer_report_in_doubt(*month)? {
                serde_json::to_value(engine.reconcile_employer_report(
                    *month,
                    &broker(home)?,
                    Instant::now(),
                )?)
            } else {
                serde_json::to_value(engine.employer_report_status(*month)?)
            }
        }
        EmployerReportCmd::Missing { as_of } => {
            serde_json::to_value(engine.missing_employer_reports(
                as_of.map_or_else(|| Instant::now().utc_date(), |d| d.inner()),
            )?)
        }
        EmployerReportCmd::CompleteManual {
            month,
            ir_report_id,
            ir_delivery_id,
            report_version,
            dry_run,
        } => {
            refuse_dry_run(*dry_run)?;
            serde_json::to_value(engine.complete_employer_report_manual(
                *month,
                EmployerReportReceipt {
                    ir_delivery_id: ir_delivery_id.clone(),
                    ir_report_id: ir_report_id.clone(),
                    version: *report_version,
                    source: "e_service".into(),
                },
                Instant::now(),
            )?)
        }
        EmployerReportCmd::Registration { as_of } => {
            let lookup =
                HttpYtj::new().map_err(|e| CliError::system("YTJ_UNAVAILABLE", e.to_string()))?;
            serde_json::to_value(engine.employer_registration(
                &lookup,
                as_of.map_or_else(|| Instant::now().utc_date(), |d| d.inner()),
            )?)
        }
        EmployerReportCmd::Configure {
            registered_from,
            contact_name,
            contact_phone,
            pension_insurance,
            no_pension_insurance,
            accept_register_mismatch,
            offline,
            dry_run,
        } => {
            let settings = configure_settings(
                *registered_from,
                contact_name,
                contact_phone,
                pension_insurance,
                *no_pension_insurance,
            )?;
            let lookup;
            let check = if *offline {
                RegistrationCheck::Offline
            } else {
                lookup = HttpYtj::new().map_err(|e| {
                    CliError::system(
                        "YTJ_UNAVAILABLE",
                        format!(
                            "{e}; nothing was written (pass --offline to write without the check)"
                        ),
                    )
                })?;
                RegistrationCheck::Online {
                    lookup: &lookup,
                    today: Instant::now().utc_date(),
                }
            };
            let done = engine.configure_employer_report(
                settings,
                check,
                *accept_register_mismatch,
                *dry_run,
            )?;
            let mut value = serde_json::to_value(&done)
                .map_err(|e| CliError::system("INTERNAL_ERROR", e.to_string()))?;
            if *dry_run && done.changed {
                value["would"] = json!([{"action":"update","resource":"tulorekisteri_profile","path":done.path,"field":"employer_report"}]);
            }
            return Ok(value);
        }
        EmployerReportCmd::ImportTranscript { file, dry_run } => {
            let bytes = std::fs::read(file).map_err(|e| {
                CliError::user(
                    "TRANSCRIPT_UNREADABLE",
                    format!("could not read {}: {e}", file.display()),
                )
            })?;
            serde_json::to_value(engine.import_employer_transcript(
                &bytes,
                Instant::now(),
                *dry_run,
            )?)
        }
    };
    value.map_err(|e| CliError::system("INTERNAL_ERROR", e.to_string()))
}
fn correction(cmd: &CorrectionCmd, home: &Path) -> Result<Value, CliError> {
    let engine = ProcessEngine::open(home);
    let value = match cmd {
        CorrectionCmd::Preview { args } => serde_json::to_value(engine.preview_wage_correction(
            &args.run_id,
            &args.input(&engine)?,
            args.timestamp,
        )?),
        CorrectionCmd::Submit {
            args,
            approval,
            dry_run,
        } => {
            if args.cash {
                approval.require_file()?;
            }
            let record_hash = &approval.resolve(match args.action {
                CorrectionAction::Replace => Some("the replacement report"),
                CorrectionAction::Cancel => None,
            })?;
            let input = args.input(&engine)?;
            let preview = engine.preview_wage_correction(&args.run_id, &input, args.timestamp)?;
            if *dry_run {
                return Ok(
                    json!({"dry_run":true,"would":[{"action":"submit","resource":"file-wage correction","matches_approval":preview.record_hash == *record_hash,"preview":preview}]}),
                );
            }
            serde_json::to_value(engine.submit_wage_correction(
                &args.run_id,
                &input,
                args.timestamp,
                record_hash,
                &broker(home)?,
                Instant::now(),
            )?)
        }
        CorrectionCmd::Status { run_id } => {
            if engine.wage_correction_in_doubt(run_id)? {
                serde_json::to_value(engine.reconcile_wage_correction(
                    run_id,
                    &broker(home)?,
                    Instant::now(),
                )?)
            } else {
                serde_json::to_value(engine.wage_report_status(run_id)?)
            }
        }
        CorrectionCmd::CompleteManual {
            run_id,
            action,
            ir_report_id,
            ir_delivery_id,
            report_version,
            dry_run,
        } => {
            refuse_dry_run(*dry_run)?;
            serde_json::to_value(engine.complete_wage_correction_manual(
                run_id,
                (*action).into(),
                EmployerReportReceipt {
                    ir_delivery_id: ir_delivery_id.clone(),
                    ir_report_id: ir_report_id.clone(),
                    version: *report_version,
                    source: "e_service".into(),
                },
            )?)
        }
    };
    value.map_err(|e| CliError::system("INTERNAL_ERROR", e.to_string()))
}
pub fn execute(cmd: &WageCmd, home: &Path) -> Result<Value, CliError> {
    let sub = match cmd {
        WageCmd::EmployerReport(cmd) => Some(employer_report(cmd, home)),
        WageCmd::Correction(cmd) => Some(correction(cmd, home)),
        _ => None,
    };
    if let Some(result) = sub {
        return result.map(|mut v| {
            v["schema_version"] = json!(1);
            v
        });
    }
    let engine = ProcessEngine::open(home);
    let value = match cmd {
        WageCmd::EmployerReport(_) | WageCmd::Correction(_) => unreachable!("handled above"),
        WageCmd::Preview { timestamp, cash } => serde_json::to_value(
            engine.preview_wage(&read_wage_input(&engine, *cash, None)?, *timestamp)?,
        ),
        WageCmd::Start {
            timestamp,
            cash,
            dry_run,
        } => {
            let report = read_wage_input(&engine, *cash, None)?;
            if *dry_run {
                return Ok(
                    json!({"schema_version":1,"dry_run":true,"would":[{"action":"create","resource":"file-wage","preview":engine.preview_wage(&report,*timestamp)?}]}),
                );
            }
            serde_json::to_value(engine.start_wage(&report, *timestamp)?)
        }
        WageCmd::Approve {
            run_id,
            approval,
            dry_run,
        } => {
            refuse_dry_run(*dry_run)?;
            if approval.record_hash_file.is_none()
                && engine.wage_report_status(run_id)?.report.cash.is_some()
            {
                approval.require_file()?;
            }
            let record_hash = approval.resolve(None)?;
            serde_json::to_value(engine.approve_wage(run_id, &record_hash, &broker(home)?)?)
        }
        WageCmd::Reconcile { run_id, dry_run } => {
            refuse_dry_run(*dry_run)?;
            serde_json::to_value(engine.reconcile_wage(run_id, &broker(home)?, Instant::now())?)
        }
        WageCmd::CompleteManual {
            run_id,
            ir_delivery_id,
            ir_report_id,
            dry_run,
        } => {
            refuse_dry_run(*dry_run)?;
            serde_json::to_value(engine.complete_wage_manual(
                run_id,
                ir_delivery_id,
                ir_report_id,
            )?)
        }
    };
    value
        .map(|mut v| {
            v["schema_version"] = json!(1);
            v
        })
        .map_err(|e| CliError::system("INTERNAL_ERROR", e.to_string()))
}
fn refuse_dry_run(dry_run: bool) -> Result<(), CliError> {
    if dry_run {
        Err(CliError::user(
            "dry_run_unsupported",
            "use offline preview/start --dry-run; this state transition requires live evidence",
        ))
    } else {
        Ok(())
    }
}
fn broker(home: &Path) -> Result<Broker, CliError> {
    let profile =
        read_wage_profile(home).map_err(|s| CliError::user("TULOREKISTERI_NOT_READY", s))?;
    let path = crate::tulorekisteri::credential_path(Some(&profile))?.ok_or_else(|| {
        CliError::user(
            "MISSING_CREDENTIAL",
            "configure Vero credential path or a separate Tulorekisteri credentials_file",
        )
    })?;
    if !path.is_absolute() {
        return Err(CliError::user(
            "INVALID_CREDENTIAL_PATH",
            "credential path must be absolute",
        ));
    }
    let canonical = path
        .canonicalize()
        .map_err(|_| CliError::system("IO_ERROR", "credential path is unavailable"))?;
    let canonical_home = home
        .canonicalize()
        .map_err(|_| CliError::system("IO_ERROR", "accounting home is unavailable"))?;
    if canonical.starts_with(canonical_home) {
        return Err(CliError::user(
            "CREDENTIAL_IN_ACCOUNTING_HOME",
            "credential must remain outside the git-versioned accounting home",
        ));
    }
    let secret = std::fs::read_to_string(&path).map_err(|_| {
        CliError::system("IO_ERROR", "could not read the configured credential file")
    })?;
    production_broker(home, profile, secret, Instant::now())
        .map_err(|e| CliError::user("TULOREKISTERI_NOT_READY", e.to_string()))
}
