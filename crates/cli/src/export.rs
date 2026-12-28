use std::path::{Path, PathBuf};

use clap::{ArgGroup, Subcommand, ValueEnum};
use serde_json::{json, Value};

use aggountant_ledger::{JournalFormat, JournalRange, LedgerError};
use aggountant_model::PeriodId;

use crate::reports::{opening_not_sealed, write_new};
use crate::CliError;

#[derive(Subcommand, Debug)]
pub(crate) enum ExportCmd {
    /// Write the sealed vouchers of a month, quarter or fiscal year as a plain
    /// text accounting journal (hledger).
    #[command(after_help = JOURNAL_HELP)]
    #[command(group(ArgGroup::new("range").required(true).args(["period", "fiscal_year"])))]
    Journal {
        /// Calendar month (YYYY-MM) or quarter (YYYY-Qn) inside one fiscal year.
        #[arg(long)]
        period: Option<String>,
        /// Whole fiscal year, by the calendar year it ends in.
        #[arg(long)]
        fiscal_year: Option<i32>,
        /// Journal format.
        #[arg(long, value_enum, default_value_t = ExportFormat::Hledger)]
        format: ExportFormat,
        /// New output file, or `-` for stdout (the default). Existing files are
        /// never overwritten.
        #[arg(long)]
        output: Option<PathBuf>,
    },
}

const JOURNAL_HELP: &str = r#"WHAT IS IN IT
  Sealed vouchers only, one transaction per voucher, ordered by voucher number:
  code (number), date, description, postings with account number and name and
  EUR amounts (debit positive, credit negative), the VAT code as a posting tag
  `vat:`, and the voucher's chain hash as the transaction tag `hash:`. Drafts,
  previews and anything not sealed are never included. The export writes
  nothing to the company home and refuses unless `voucher verify` passes.

  It is the statements' view of one fiscal year. When the range starts after
  the fiscal year's first day, or the year has an opening balance, a first
  transaction "Avaavat saldot" (tag `opening:`) carries every account's
  balance on the day before the range. So the balances of the whole file equal
  `report statements` for the range's last month (balance sheet and
  year-to-date), and `not:tag:opening` gives the range alone.

OUTPUT
  Without --output (or with --output -) the journal goes to stdout. With
  --json stdout is a summary object with counts and the journal as text in
  "content". With --output FILE the file must not exist, and stdout carries
  only the summary.

EXAMPLES
  A month to stdout and checked by hledger:
    aggountant export journal --period 2026-03 | hledger -f - bal
  A fiscal year into a file:
    aggountant --json export journal --fiscal-year 2026 --output 2026.journal"#;

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum ExportFormat {
    Hledger,
}

impl ExportFormat {
    fn journal_format(self) -> JournalFormat {
        match self {
            Self::Hledger => JournalFormat::Hledger,
        }
    }
}

pub(crate) fn run(cmd: &ExportCmd, home: &Path) -> Result<Value, CliError> {
    match cmd {
        ExportCmd::Journal {
            period,
            fiscal_year,
            format,
            output,
        } => {
            let range = match (period, fiscal_year) {
                (Some(period), None) => JournalRange::Period(
                    PeriodId::parse(period)
                        .map_err(|error| CliError::user(error.error_code(), error.to_string()))?,
                ),
                (None, Some(year)) => JournalRange::FiscalYear(*year),
                _ => unreachable!("clap requires exactly one of --period and --fiscal-year"),
            };
            let output = output.as_deref().filter(|path| *path != Path::new("-"));
            let ledger = crate::open_ledger_at(home)?;
            let export = ledger.export_journal(&range).map_err(|error| match error {
                LedgerError::PeriodNotSealed(reason) => {
                    let what = match &range {
                        JournalRange::Period(period) => format!("export journal for {period}"),
                        JournalRange::FiscalYear(year) => {
                            format!("export journal for fiscal year {year}")
                        }
                    };
                    opening_not_sealed(&what, &reason)
                }
                other => other.into(),
            })?;
            let format = format.journal_format();
            let journal = format.render(&export);
            let output_json = match output {
                Some(path) => {
                    write_new(path, journal.as_bytes())?;
                    json!(path.display().to_string())
                }
                None => json!("-"),
            };
            let mut summary = json!({
                "schema_version": 1,
                "format": format.as_str(),
                "output": output_json,
                "bytes": journal.len(),
                "fiscal_year": export.fiscal_year.year(),
                "from": export.from,
                "to": export.to,
                "chain_head": {
                    "number": export.chain_head_number,
                    "hash": export.chain_head_hash,
                },
                "counts": {
                    "vouchers": export.transactions.len(),
                    "opening_transaction": export.opening.is_some(),
                    "vouchers_folded_into_opening": export.opening.as_ref().map_or(0, |o| o.vouchers_folded),
                    "postings": export.posting_count(),
                    "accounts": export.accounts.len(),
                },
            });
            if output.is_none() {
                summary["content"] = json!(journal);
            }
            Ok(summary)
        }
    }
}

/// The journal a stdout-mode export prints verbatim in text mode.
pub(crate) fn stdout_content(value: &Value) -> Option<&str> {
    value["content"].as_str()
}

pub(crate) fn human_line(value: &Value) -> String {
    format!(
        "wrote {} journal for {}..{} to {} ({} vouchers, {} bytes)",
        value["format"].as_str().unwrap_or("?"),
        value["from"].as_str().unwrap_or("?"),
        value["to"].as_str().unwrap_or("?"),
        value["output"].as_str().unwrap_or("?"),
        value["counts"]["vouchers"],
        value["bytes"]
    )
}
