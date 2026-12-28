//! Read-only export of sealed vouchers to a plain text accounting journal.
//!
//! The export is the statement view of one fiscal year, the same one
//! `monthly_statements_report` folds: its opening balance, its vouchers by
//! statement year (an attributed adjustment carries the date it is reported
//! on), and nothing that is not sealed. A range that starts after the fiscal
//! year's first day gets one opening transaction holding every account's
//! balance on the day before, so a journal tool's balances over the whole file
//! equal the report's year-to-date and balance-sheet figures, and the range's
//! own transactions equal the report's figures for the range.
//!
//! [`JournalExport`] is the format-neutral content; a [`JournalFormat`] only
//! renders it and does no bookkeeping arithmetic.

use std::collections::{BTreeMap, BTreeSet};

use crate::store::FiscalStore;
use crate::{voucher_read, FiscalYearData, Ledger, LedgerError};
use aggountant_model::{AccountKind, Date, FiscalYear, OpeningBalanceSource, PeriodId};
use rust_decimal::Decimal;

/// The dates a journal export covers.
#[derive(Debug, Clone)]
pub enum JournalRange {
    /// A calendar month (`YYYY-MM`) or quarter (`YYYY-Qn`).
    Period(PeriodId),
    /// A whole fiscal year, by its label (the calendar year it ends in).
    FiscalYear(i32),
}

/// One posting line. `amount` is signed: debit positive, credit negative.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalPosting {
    pub account: String,
    pub amount: Decimal,
    pub vat_code: Option<String>,
}

/// One sealed voucher as a journal transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalTransaction {
    pub voucher_number: u64,
    pub voucher_hash: String,
    /// The date the statements put the voucher on.
    pub date: Date,
    pub document_date: Date,
    /// The sealed posting date, when it differs from `date` (an adjustment
    /// attributed to an earlier fiscal year is reported on that year's last day).
    pub sealed_posting_date: Option<Date>,
    pub description: String,
    pub corrects_vat_period: Option<PeriodId>,
    pub attachment_ref: Option<String>,
    pub postings: Vec<JournalPosting>,
}

/// Account balances on the day before the range starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalOpening {
    /// Dated the range's first day.
    pub date: Date,
    /// The fiscal year's own opening source, when it has one.
    pub source: Option<OpeningBalanceSource>,
    /// Sealed vouchers of the fiscal year before the range, folded in.
    pub vouchers_folded: u64,
    /// One posting per account with a nonzero balance, by account number.
    pub postings: Vec<JournalPosting>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalAccount {
    pub id: String,
    pub name: String,
    pub kind: AccountKind,
}

/// Everything a journal format renders, in a fixed order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalExport {
    pub fiscal_year: FiscalYear,
    pub from: Date,
    pub to: Date,
    pub currency: String,
    /// The verified chain head the export was read at.
    pub chain_head_number: u64,
    pub chain_head_hash: String,
    /// Every account the journal posts, by account number, named from the
    /// active chart (as the statements name them).
    pub accounts: Vec<JournalAccount>,
    pub opening: Option<JournalOpening>,
    /// Sealed vouchers dated in the range, by voucher number.
    pub transactions: Vec<JournalTransaction>,
}

impl JournalExport {
    pub fn posting_count(&self) -> usize {
        self.opening.as_ref().map_or(0, |o| o.postings.len())
            + self
                .transactions
                .iter()
                .map(|t| t.postings.len())
                .sum::<usize>()
    }
}

impl Ledger {
    /// Read the sealed vouchers of `range` as a journal. Read-only: it writes
    /// nothing, and it refuses unless the whole fiscal hash chain verifies, as
    /// the statements do.
    pub fn export_journal(&self, range: &JournalRange) -> Result<JournalExport, LedgerError> {
        let (fiscal_year, from, to) = match range {
            JournalRange::FiscalYear(year) => {
                let fiscal_year = self.fiscal_year(*year)?;
                (fiscal_year, fiscal_year.start(), fiscal_year.end())
            }
            JournalRange::Period(period) => {
                let (first_month, _) = period.month_bounds();
                let from = Date::from_ymd(period.year(), first_month.into(), 1)?;
                let to = period.last_date();
                let fiscal_year = self.fiscal_year_of(from)?;
                if !fiscal_year.contains(to) {
                    return Err(LedgerError::ExportRangeSpansFiscalYears(format!(
                        "period {period} ({from}..{to}) is not inside one fiscal year: fiscal \
                         year {} runs {}..{}; export each fiscal year's part separately",
                        fiscal_year.year(),
                        fiscal_year.start(),
                        fiscal_year.end()
                    )));
                }
                (fiscal_year, from, to)
            }
        };

        let verified = self.verify()?;
        let FiscalYearData {
            fiscal_year: data_year,
            opening_balance,
            vouchers,
            chart_version: presentation_version,
            ..
        } = self.fiscal_year_data(fiscal_year.year())?;
        debug_assert_eq!(data_year, fiscal_year);

        let eur = crate::eur();
        let mut before: BTreeMap<String, Decimal> = BTreeMap::new();
        // Each used account keeps the chart edition its original voucher was pinned
        // to; opening-balance entries use the presentation selection.
        let mut account_pins: BTreeMap<String, String> = BTreeMap::new();
        if let Some(opening) = &opening_balance {
            for posting in opening.postings() {
                let account = posting.account.as_str().to_string();
                account_pins
                    .entry(account.clone())
                    .or_insert_with(|| presentation_version.clone());
                *before.entry(account).or_default() += posting.signed_amount();
            }
        }

        // Exact sealed identities, read and integrity-checked once from one snapshot.
        let mut wanted: BTreeSet<u64> = BTreeSet::new();
        let mut in_range = Vec::new();
        let mut vouchers_folded = 0u64;
        for voucher in &vouchers {
            let date = voucher.posting_date();
            // A later voucher contributes nothing, so it cannot refuse the export,
            // just as it cannot refuse an earlier month's statements.
            if date > to {
                continue;
            }
            for posting in voucher.postings() {
                if posting.amount.currency() != &eur {
                    return Err(LedgerError::Statements(
                        aggountant_domain::DomainError::Statements(format!(
                            "voucher {} posts {} but the journal export is EUR-only, as \
                             the statements are",
                            voucher.number(),
                            posting.amount.currency()
                        )),
                    ));
                }
            }
            if date < from {
                vouchers_folded += 1;
                for posting in voucher.postings() {
                    let account = posting.account.as_str().to_string();
                    account_pins
                        .entry(account.clone())
                        .or_insert_with(|| voucher.chart_version().to_string());
                    *before.entry(account).or_default() += posting.signed_amount();
                }
            } else {
                wanted.insert(voucher.number());
                in_range.push(voucher);
            }
        }
        in_range.sort_by_key(|voucher| voucher.number());

        let mut sealed = BTreeMap::new();
        for stored in &self.fiscal.verification_snapshot()?.vouchers {
            if wanted.contains(&stored.number) {
                sealed.insert(stored.number, voucher_read::decode_view(stored)?);
            }
        }

        let mut used: BTreeSet<String> = BTreeSet::new();
        let mut transactions = Vec::with_capacity(in_range.len());
        for projected in in_range {
            let view = sealed.get(&projected.number()).ok_or_else(|| {
                LedgerError::Store(format!(
                    "sealed voucher {} vanished between two reads of the fiscal store",
                    projected.number()
                ))
            })?;
            let original = &view.body;
            let postings = projected
                .postings()
                .iter()
                .map(|posting| {
                    let account = posting.account.as_str().to_string();
                    used.insert(account.clone());
                    account_pins.insert(account.clone(), original.chart_version().to_string());
                    JournalPosting {
                        account,
                        amount: posting.signed_amount(),
                        vat_code: posting.vat_code.as_ref().map(|c| c.as_str().to_string()),
                    }
                })
                .collect();
            transactions.push(JournalTransaction {
                voucher_number: view.number,
                voucher_hash: view.voucher_hash.clone(),
                date: projected.posting_date(),
                document_date: original.document_date(),
                sealed_posting_date: (original.posting_date() != projected.posting_date())
                    .then(|| original.posting_date()),
                description: original.description().to_string(),
                corrects_vat_period: original.corrects_vat_period().cloned(),
                attachment_ref: original.attachment_ref().map(|hash| hash.to_hex()),
                postings,
            });
        }

        let opening_postings: Vec<JournalPosting> = before
            .into_iter()
            .filter(|(_, amount)| !amount.is_zero())
            .map(|(account, amount)| {
                used.insert(account.clone());
                JournalPosting {
                    account,
                    amount,
                    vat_code: None,
                }
            })
            .collect();
        let opening = (!opening_postings.is_empty()).then(|| JournalOpening {
            date: from,
            source: opening_balance.as_ref().map(|o| o.source().clone()),
            vouchers_folded,
            postings: opening_postings,
        });

        let mut charts_by_pin: BTreeMap<String, BTreeMap<String, (String, AccountKind)>> =
            BTreeMap::new();
        let accounts = used
            .into_iter()
            .map(|id| {
                let pin = account_pins.get(&id).ok_or_else(|| {
                    LedgerError::Store(format!(
                        "journal export lost the pinned chart of used account {id}"
                    ))
                })?;
                if !charts_by_pin.contains_key(pin) {
                    let chart = self.chart_at_version(pin)?.into_iter().map(|account| {
                        (
                            account.id.as_str().to_string(),
                            (account.name, account.kind),
                        )
                    }).collect();
                    charts_by_pin.insert(pin.clone(), chart);
                }
                let (name, kind) = charts_by_pin[pin].get(&id).cloned().ok_or_else(|| {
                    LedgerError::AccountNotFound(format!(
                        "account {id} posted in the export range is absent from its pinned chart_version {pin}"
                    ))
                })?;
                Ok(JournalAccount { id, name, kind })
            })
            .collect::<Result<Vec<_>, LedgerError>>()?;

        Ok(JournalExport {
            fiscal_year,
            from,
            to,
            currency: eur.as_str().to_string(),
            chain_head_number: verified.head_number,
            chain_head_hash: verified.head_hash,
            accounts,
            opening,
            transactions,
        })
    }
}

/// A plain text accounting format the export can be written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalFormat {
    /// hledger journal.
    Hledger,
}

impl JournalFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hledger => "hledger",
        }
    }

    pub fn render(self, export: &JournalExport) -> String {
        match self {
            Self::Hledger => render_hledger(export),
        }
    }
}

/// An amount in the journal's fixed form: `.` as the decimal mark, at least two
/// decimals, the exact sealed value otherwise (never rounded).
fn journal_amount(amount: Decimal) -> String {
    let mut amount = amount;
    if amount.scale() < 2 {
        amount.rescale(2);
    }
    amount.to_string()
}

/// Free text on one journal line. hledger ends a description or account name
/// at `;` (comment) and an account name at two spaces or a tab, so control
/// characters and whitespace runs become one space and `;` becomes `,`. The
/// sealed text itself is reachable through the voucher number and hash.
fn one_line(text: &str) -> String {
    let replaced: String = text
        .chars()
        .map(|c| match c {
            ';' => ',',
            c if c.is_control() || c.is_whitespace() => ' ',
            c => c,
        })
        .collect();
    replaced
        .split(' ')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `1910 Pankkitili`. The number keeps the name unique and stable; `:` would
/// start an hledger sub-account, so it becomes `.` (`EU:n` → `EU.n`).
fn hledger_account_name(account: &JournalAccount) -> String {
    format!(
        "{} {}",
        account.id,
        one_line(&account.name).replace(':', ".")
    )
}

fn hledger_type(kind: AccountKind) -> &'static str {
    match kind {
        AccountKind::Asset => "A",
        AccountKind::Liability => "L",
        AccountKind::Equity => "E",
        AccountKind::Income => "R",
        AccountKind::Expense => "X",
    }
}

fn opening_source_tags(source: &OpeningBalanceSource) -> String {
    match source {
        OpeningBalanceSource::PriorFiscalYear {
            prior_year,
            source_head_hash,
            ..
        } => format!(
            ", opening_source:prior_fiscal_year, prior_year:{prior_year}, source_head_hash:{}",
            source_head_hash.to_hex()
        ),
        OpeningBalanceSource::ExternalCutover {
            prior_year,
            source_head_hash,
            ..
        } => format!(
            ", opening_source:external_cutover, prior_year:{prior_year}, source_head_hash:{}",
            source_head_hash.to_hex()
        ),
    }
}

/// Render an hledger journal. The text is a pure function of the export, so the
/// same sealed books give the same bytes.
pub fn render_hledger(export: &JournalExport) -> String {
    let names: BTreeMap<&str, String> = export
        .accounts
        .iter()
        .map(|account| (account.id.as_str(), hledger_account_name(account)))
        .collect();
    let all_postings = export
        .opening
        .iter()
        .flat_map(|o| o.postings.iter())
        .chain(export.transactions.iter().flat_map(|t| t.postings.iter()));
    let (name_width, amount_width) = all_postings.fold((0, 0), |(n, a), posting| {
        (
            n.max(names[posting.account.as_str()].chars().count()),
            a.max(journal_amount(posting.amount).len()),
        )
    });
    let currency = &export.currency;
    let posting_line = |out: &mut String, posting: &JournalPosting| {
        let name = &names[posting.account.as_str()];
        let pad = name_width - name.chars().count();
        out.push_str(&format!(
            "    {name}{:pad$}  {:>amount_width$} {currency}",
            "",
            journal_amount(posting.amount),
        ));
        if let Some(code) = &posting.vat_code {
            out.push_str(&format!("  ; vat:{code}"));
        }
        out.push('\n');
    };

    // Blocks are separated by one blank line: header, directives, account
    // declarations, then one block per transaction.
    let fy = &export.fiscal_year;
    let mut blocks: Vec<String> = Vec::new();
    blocks.push(format!(
        "; aggountant journal export (hledger)\n\
         ; fiscal year {} ({}..{}), range {}..{}\n\
         ; sealed vouchers only, read at chain head #{} {}\n\
         ; amounts in {currency}: debit positive, credit negative\n",
        fy.year(),
        fy.start(),
        fy.end(),
        export.from,
        export.to,
        export.chain_head_number,
        export.chain_head_hash
    ));
    blocks.push("decimal-mark .\n".to_string());
    blocks.push(format!("commodity 1000.00 {currency}\n"));
    if !export.accounts.is_empty() {
        blocks.push(
            export
                .accounts
                .iter()
                .map(|account| {
                    format!(
                        "account {}  ; type:{}\n",
                        names[account.id.as_str()],
                        hledger_type(account.kind)
                    )
                })
                .collect(),
        );
    }

    if let Some(opening) = &export.opening {
        let mut block = format!(
            "{} * Avaavat saldot  ; opening:, fiscal_year:{}, vouchers_folded:{}{}\n",
            opening.date,
            fy.year(),
            opening.vouchers_folded,
            opening
                .source
                .as_ref()
                .map(opening_source_tags)
                .unwrap_or_default()
        );
        for posting in &opening.postings {
            posting_line(&mut block, posting);
        }
        blocks.push(block);
    }

    for transaction in &export.transactions {
        let mut tags = format!(
            "voucher:{}, hash:{}, document_date:{}",
            transaction.voucher_number, transaction.voucher_hash, transaction.document_date
        );
        if let Some(date) = transaction.sealed_posting_date {
            tags.push_str(&format!(", sealed_posting_date:{date}"));
        }
        if let Some(period) = &transaction.corrects_vat_period {
            tags.push_str(&format!(", corrects_vat_period:{period}"));
        }
        if let Some(attachment) = &transaction.attachment_ref {
            tags.push_str(&format!(", attachment:{attachment}"));
        }
        let description = one_line(&transaction.description);
        let separator = if description.is_empty() { "" } else { " " };
        let mut block = format!(
            "{} * ({}){separator}{description}  ; {tags}\n",
            transaction.date, transaction.voucher_number
        );
        for posting in &transaction.postings {
            posting_line(&mut block, posting);
        }
        blocks.push(block);
    }
    blocks.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_keep_their_exact_value_with_at_least_two_decimals() {
        let cases = [
            ("100", "100.00"),
            ("-1234.5", "-1234.50"),
            ("0.01", "0.01"),
            ("-0.005", "-0.005"),
            ("1000000.00", "1000000.00"),
        ];
        for (input, expected) in cases {
            let decimal: Decimal = input.parse().unwrap();
            assert_eq!(journal_amount(decimal), expected, "{input}");
        }
    }

    /// The tags that only some vouchers carry, which the CLI fixtures do not
    /// reach: an attributed adjustment's sealed date, a VAT correction's period,
    /// an attachment, an empty description and an amount with three decimals.
    #[test]
    fn optional_voucher_facts_become_tags() {
        let date = |text: &str| Date::parse(text).unwrap();
        let export = JournalExport {
            fiscal_year: FiscalYear::calendar(2026).unwrap(),
            from: date("2026-12-01"),
            to: date("2026-12-31"),
            currency: "EUR".into(),
            chain_head_number: 9,
            chain_head_hash: "ab".repeat(32),
            accounts: vec![
                JournalAccount {
                    id: "1910".into(),
                    name: "Pankkitili".into(),
                    kind: AccountKind::Asset,
                },
                JournalAccount {
                    id: "7780".into(),
                    name: "Muut liiketoiminnan kulut".into(),
                    kind: AccountKind::Expense,
                },
            ],
            opening: None,
            transactions: vec![JournalTransaction {
                voucher_number: 9,
                voucher_hash: "cd".repeat(32),
                date: date("2026-12-31"),
                document_date: date("2027-01-15"),
                sealed_posting_date: Some(date("2027-01-20")),
                description: "".into(),
                corrects_vat_period: Some(PeriodId::parse("2026-11").unwrap()),
                attachment_ref: Some("ef".repeat(32)),
                postings: vec![
                    JournalPosting {
                        account: "7780".into(),
                        amount: "0.125".parse().unwrap(),
                        vat_code: None,
                    },
                    JournalPosting {
                        account: "1910".into(),
                        amount: "-0.125".parse().unwrap(),
                        vat_code: None,
                    },
                ],
            }],
        };
        let text = render_hledger(&export);
        let expected_head = format!(
            "2026-12-31 * (9)  ; voucher:9, hash:{}, document_date:2027-01-15, \
             sealed_posting_date:2027-01-20, corrects_vat_period:2026-11, attachment:{}\n\
             \x20   7780 Muut liiketoiminnan kulut   0.125 EUR\n\
             \x20   1910 Pankkitili                 -0.125 EUR\n",
            "cd".repeat(32),
            "ef".repeat(32)
        );
        assert!(text.ends_with(&expected_head), "{text}");
    }

    #[test]
    fn free_text_stays_on_one_line_without_comment_marks() {
        assert_eq!(
            one_line("  Lasku;\n123\t\tAlv  25,5 %  "),
            "Lasku, 123 Alv 25,5 %"
        );
        assert_eq!(
            hledger_account_name(&JournalAccount {
                id: "3300".into(),
                name: "Myynti, vienti EU:n ulkopuolelle".into(),
                kind: AccountKind::Income,
            }),
            "3300 Myynti, vienti EU.n ulkopuolelle"
        );
    }
}
