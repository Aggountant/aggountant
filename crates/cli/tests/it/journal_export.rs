//! `export journal` through the built binary, on a synthetic Esimerkki Oy home:
//! the journal is sealed-only, read-only, pinned byte for byte, and its account
//! balances equal `report statements` for the same range. A strict parser here
//! checks every line, that every transaction balances and the per-account sums;
//! when an `hledger` binary is on PATH (or named by `HLEDGER`), hledger checks
//! the same journal too.

use crate::common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_aggountant"))
}

fn run(home: &Path, args: &[&str], stdin: &str) -> (i32, String, String) {
    let mut child = bin()
        .arg("--home")
        .arg(home)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    common::feed_stdin(&mut child, stdin.as_bytes());
    let output = child.wait_with_output().unwrap();
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

fn ok(home: &Path, args: &[&str]) -> String {
    let (code, stdout, stderr) = run(home, args, "");
    assert_eq!(code, 0, "{args:?}: {stderr}");
    stdout
}

fn error_code(stderr: &str) -> String {
    serde_json::from_str::<Value>(stderr.trim()).unwrap()["error_code"]
        .as_str()
        .unwrap()
        .to_string()
}

fn posting(account: &str, side: &str, amount: &str, vat: Option<&str>) -> String {
    let vat = vat.map_or(String::new(), |code| format!(r#","vat_code":"{code}""#));
    format!(
        r#"{{"account":"{account}","amount":{{"amount":"{amount}","currency":"EUR"}},"side":"{side}"{vat}}}"#
    )
}

fn seal(home: &Path, key: &str, date: &str, description: &str, postings: &[String]) -> u64 {
    let input = format!(
        r#"{{"draft":{{"document_date":"{date}","posting_date":"{date}","description":{},"postings":[{}]}},"natural_key":"{key}"}}"#,
        serde_json::to_string(description).unwrap(),
        postings.join(",")
    );
    let (code, stdout, stderr) = run(home, &["--json", "voucher", "seal"], &input);
    assert_eq!(code, 0, "seal {key}: {stderr}");
    serde_json::from_str::<Value>(&stdout).unwrap()["number"]
        .as_u64()
        .unwrap()
}

/// Esimerkki Oy moving to aggountant at the turn of 2026: opening balances
/// dated 2025-12-31, then a purchase and sales with VAT, a payment, a credit
/// note, an export sale (an account name with a colon) and an April sale after
/// the March range.
fn esimerkki_home() -> (tempfile::TempDir, Vec<u64>) {
    let home = common::initialized_home();
    let h = home.path();
    let numbers = vec![
        seal(
            h,
            "opening-2025",
            "2025-12-31",
            "Avaavat saldot edellisestä ohjelmasta",
            &[
                posting("1910", "debit", "5000.00", None),
                posting("2000", "credit", "2500.00", None),
                posting("2250", "credit", "2500.00", None),
            ],
        ),
        seal(
            h,
            "purchase-2026-01",
            "2026-01-15",
            "Ohjelmistolisenssi, Fiktiivinen Ohjelmisto",
            &[
                posting(
                    "7690",
                    "debit",
                    "100.00",
                    Some("purchase-domestic-standard"),
                ),
                posting("1763", "debit", "25.50", None),
                posting("1910", "credit", "125.50", None),
            ],
        ),
        seal(
            h,
            "sale-1001",
            "2026-02-03",
            "Myyntilasku 1001; konsultointi\nhelmikuu",
            &[
                posting("1700", "debit", "1255.00", None),
                posting("3000", "credit", "1000.00", Some("sales-domestic-standard")),
                posting("2939", "credit", "255.00", None),
            ],
        ),
        seal(
            h,
            "payment-1001",
            "2026-02-20",
            "Maksu laskulle 1001",
            &[
                posting("1910", "debit", "1255.00", None),
                posting("1700", "credit", "1255.00", None),
            ],
        ),
        seal(
            h,
            "credit-1002",
            "2026-03-05",
            "Hyvityslasku 1002 laskulle 1001",
            &[
                posting("3000", "debit", "200.00", Some("sales-domestic-standard")),
                posting("2939", "debit", "51.00", None),
                posting("1700", "credit", "251.00", None),
            ],
        ),
        seal(
            h,
            "export-1003",
            "2026-03-12",
            "Vientimyynti 1003",
            &[
                posting("1700", "debit", "480.00", None),
                posting("3300", "credit", "480.00", Some("sales-export-goods")),
            ],
        ),
        seal(
            h,
            "sale-1004",
            "2026-04-02",
            "Myyntilasku 1004",
            &[
                posting("1700", "debit", "627.50", None),
                posting("3000", "credit", "500.00", Some("sales-domestic-standard")),
                posting("2939", "credit", "127.50", None),
            ],
        ),
    ];
    (home, numbers)
}

// ---------------------------------------------------------------------------
// A strict parser for exactly the journal subset the export writes.
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct Txn {
    opening: bool,
    voucher: Option<u64>,
    tags: String,
    /// (account number, cents, vat code)
    postings: Vec<(String, i64, Option<String>)>,
}

#[derive(Debug)]
struct Journal {
    /// account number → hledger type letter
    accounts: BTreeMap<String, char>,
    txns: Vec<Txn>,
}

fn cents(amount: &str) -> i64 {
    let (negative, digits) = match amount.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, amount),
    };
    let (whole, fraction) = digits
        .split_once('.')
        .unwrap_or_else(|| panic!("amount {amount:?} has no decimal point"));
    assert!(
        !whole.is_empty()
            && whole.bytes().all(|b| b.is_ascii_digit())
            && fraction.len() == 2
            && fraction.bytes().all(|b| b.is_ascii_digit()),
        "amount {amount:?} is not a plain two-decimal number"
    );
    let value = whole.parse::<i64>().unwrap() * 100 + fraction.parse::<i64>().unwrap();
    if negative {
        -value
    } else {
        value
    }
}

fn is_date(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

fn account_id(name: &str, declared: &BTreeMap<String, String>) -> String {
    assert!(!name.contains("  ") && !name.contains(';') && !name.contains(':'));
    let id = name.split(' ').next().unwrap().to_string();
    assert!(id.bytes().all(|b| b.is_ascii_digit()), "{name:?}");
    assert_eq!(
        declared.get(&id).map(String::as_str),
        Some(name),
        "posting account {name:?} is not declared with that exact name"
    );
    id
}

fn parse_journal(text: &str, from: &str, to: &str) -> Journal {
    assert!(text.ends_with('\n') && !text.ends_with("\n\n"));
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    let mut accounts = BTreeMap::new();
    let mut txns: Vec<Txn> = Vec::new();
    let mut in_txn = false;
    let (mut decimal_mark, mut commodity) = (false, false);
    for line in text.lines() {
        if line.is_empty() {
            in_txn = false;
            continue;
        }
        if let Some(rest) = line.strip_prefix("    ") {
            assert!(in_txn, "posting outside a transaction: {line:?}");
            let (body, vat) = match rest.split_once("  ; ") {
                Some((body, comment)) => {
                    let code = comment.strip_prefix("vat:").expect("posting tag is vat:");
                    assert!(code
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
                    (body, Some(code.to_string()))
                }
                None => (rest, None),
            };
            let body = body.strip_suffix(" EUR").expect("amount in EUR");
            let (name, amount) = body.rsplit_once("  ").expect("two spaces end the account");
            let id = account_id(name.trim_end(), &names);
            let txn = txns.last_mut().unwrap();
            txn.postings.push((id, cents(amount.trim_start()), vat));
            continue;
        }
        in_txn = false;
        if line.starts_with("; ") {
            assert!(txns.is_empty(), "comment line after transactions: {line:?}");
        } else if line == "decimal-mark ." {
            decimal_mark = true;
        } else if line == "commodity 1000.00 EUR" {
            commodity = true;
        } else if let Some(rest) = line.strip_prefix("account ") {
            let (name, kind) = rest.split_once("  ; type:").expect("account type");
            let kind = kind.chars().next().unwrap();
            assert!("ALERX".contains(kind) && rest.ends_with(kind), "{line:?}");
            let id = name.split(' ').next().unwrap().to_string();
            assert!(names.insert(id.clone(), name.to_string()).is_none());
            accounts.insert(id, kind);
        } else if is_date(&line[..10.min(line.len())]) {
            let date = &line[..10];
            assert!(from <= date && date <= to, "{date} outside {from}..{to}");
            let rest = line[10..].strip_prefix(" * ").expect("cleared mark");
            let (head, tags) = rest.split_once("  ; ").expect("transaction tags");
            let opening = head == "Avaavat saldot";
            let voucher = if opening {
                assert!(txns.is_empty(), "opening transaction must come first");
                assert_eq!(date, from, "opening is dated the range's first day");
                assert!(tags.starts_with("opening:, fiscal_year:"), "{tags}");
                None
            } else {
                let code = head.strip_prefix('(').unwrap();
                let (number, _) = code.split_once(')').unwrap();
                let number: u64 = number.parse().unwrap();
                let mut tag_parts = tags.split(", ");
                assert_eq!(tag_parts.next(), Some(format!("voucher:{number}").as_str()));
                let hash = tag_parts.next().unwrap().strip_prefix("hash:").unwrap();
                assert!(hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
                assert!(tag_parts
                    .next()
                    .unwrap()
                    .strip_prefix("document_date:")
                    .is_some_and(is_date));
                Some(number)
            };
            txns.push(Txn {
                opening,
                voucher,
                tags: tags.to_string(),
                postings: Vec::new(),
            });
            in_txn = true;
        } else {
            panic!("unexpected journal line {line:?}");
        }
    }
    assert!(decimal_mark && commodity);
    let numbers: Vec<u64> = txns.iter().filter_map(|t| t.voucher).collect();
    assert!(
        numbers.windows(2).all(|w| w[0] < w[1]),
        "vouchers are ordered by number: {numbers:?}"
    );
    for txn in &txns {
        assert!(txn.postings.len() >= 2, "{txn:?}");
        let sum: i64 = txn.postings.iter().map(|(_, amount, _)| amount).sum();
        assert_eq!(sum, 0, "transaction does not balance: {txn:?}");
    }
    Journal { accounts, txns }
}

impl Journal {
    /// Signed (debit-positive) cents per account over the selected transactions.
    fn sums(&self, include: impl Fn(&Txn) -> bool) -> BTreeMap<String, i64> {
        let mut sums = BTreeMap::new();
        for txn in self.txns.iter().filter(|t| include(t)) {
            for (account, amount, _) in &txn.postings {
                *sums.entry(account.clone()).or_default() += amount;
            }
        }
        sums.retain(|_, amount| *amount != 0);
        sums
    }

    /// The same sums with the statements' normal sign (assets and expenses
    /// debit-positive, the rest credit-positive), limited to `kinds`.
    fn normal(&self, include: impl Fn(&Txn) -> bool, kinds: &str) -> BTreeMap<String, i64> {
        self.sums(include)
            .into_iter()
            .filter(|(account, _)| kinds.contains(self.accounts[account]))
            .map(|(account, amount)| {
                let sign = if "AX".contains(self.accounts[&account]) {
                    1
                } else {
                    -1
                };
                (account, sign * amount)
            })
            .collect()
    }
}

/// Account amounts (normal sign) of the report's rows, optionally skipping one row.
fn report_accounts(rows: &Value, skip_row: Option<&str>) -> BTreeMap<String, i64> {
    let mut out = BTreeMap::new();
    for row in rows.as_array().unwrap() {
        if Some(row["row_id"].as_str().unwrap()) == skip_row {
            continue;
        }
        for account in row["accounts"].as_array().unwrap() {
            let amount = cents(account["amount"].as_str().unwrap());
            if amount != 0 {
                let previous = out.insert(account["account"].as_str().unwrap().to_string(), amount);
                assert!(previous.is_none());
            }
        }
    }
    out
}

fn report(home: &Path, period: &str) -> Value {
    let stdout = ok(
        home,
        &[
            "report",
            "statements",
            "--period",
            period,
            "--company",
            "Esimerkki Oy",
        ],
    );
    serde_json::from_str(&stdout).unwrap()
}

/// The balance sheet at the range's end and the fiscal year's result to date
/// come from the whole journal; `range_income` is compared with the range's
/// own transactions when the range is the report's month.
fn assert_matches_report(journal: &Journal, report: &Value, month_is_range: bool) {
    let sections = &report["sections"];
    assert_eq!(
        journal.normal(|_| true, "ALE"),
        report_accounts(&sections["balance"]["rows"], Some("BS-TILIKAUDEN-TULOS")),
        "balance sheet"
    );
    assert_eq!(
        journal.normal(|_| true, "RX"),
        report_accounts(&sections["year_to_date_income"]["rows"], None),
        "year-to-date income statement"
    );
    if month_is_range {
        assert_eq!(
            journal.normal(|t| !t.opening, "RX"),
            report_accounts(&sections["month_income"]["rows"], None),
            "month income statement"
        );
    }
}

fn hledger() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("HLEDGER") {
        return Some(PathBuf::from(path));
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("hledger"))
        .find(|candidate| candidate.is_file())
}

/// When hledger is available it must accept the journal under `--strict` and
/// report the same per-account balances as the parser.
fn check_with_hledger(text: &str, journal: &Journal) {
    let Some(hledger) = hledger() else {
        eprintln!("hledger not found; the strict parser alone checked the journal");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("export.journal");
    std::fs::write(&file, text).unwrap();
    let check = Command::new(&hledger)
        .arg("-f")
        .arg(&file)
        .args(["check", "--strict"])
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "hledger check --strict: {}",
        String::from_utf8_lossy(&check.stderr)
    );
    let balances = Command::new(&hledger)
        .arg("-f")
        .arg(&file)
        .args(["balance", "--flat", "--no-total", "-O", "csv"])
        .output()
        .unwrap();
    assert!(balances.status.success());
    let mut from_hledger = BTreeMap::new();
    for line in String::from_utf8(balances.stdout).unwrap().lines().skip(1) {
        let fields: Vec<&str> = line.split("\",\"").collect();
        let account = fields[0].trim_start_matches('"');
        let amount = fields[1].trim_end_matches('"');
        let id = account.split(' ').next().unwrap().to_string();
        let amount = amount.strip_suffix(" EUR").unwrap_or(amount);
        from_hledger.insert(id, if amount == "0" { 0 } else { cents(amount) });
    }
    from_hledger.retain(|_, amount| *amount != 0);
    assert_eq!(from_hledger, journal.sums(|_| true), "hledger balances");
}

fn export(home: &Path, range: &[&str]) -> String {
    let mut args = vec!["export", "journal"];
    args.extend_from_slice(range);
    ok(home, &args)
}

#[test]
fn journal_balances_equal_report_statements() {
    let (home, numbers) = esimerkki_home();
    let h = home.path();

    // A month after the first period: the opening transaction carries the
    // cut-over balances and January-February.
    let text = export(h, &["--period", "2026-03"]);
    let march = parse_journal(&text, "2026-03-01", "2026-03-31");
    assert!(march.txns[0].opening);
    assert!(
        march.txns[0]
            .tags
            .contains("vouchers_folded:3, opening_source:external_cutover, prior_year:2025"),
        "{}",
        march.txns[0].tags
    );
    assert_eq!(
        march
            .txns
            .iter()
            .filter_map(|t| t.voucher)
            .collect::<Vec<_>>(),
        vec![numbers[4], numbers[5]]
    );
    assert_eq!(
        march.txns[1].postings[0],
        ("3000".into(), 20000, Some("sales-domestic-standard".into())),
        "a credit note debits sales"
    );
    assert_matches_report(&march, &report(h, "2026-03"), true);
    check_with_hledger(&text, &march);

    // A quarter: the opening is the fiscal year's own (the cut-over) only.
    let text = export(h, &["--period", "2026-Q1"]);
    let q1 = parse_journal(&text, "2026-01-01", "2026-03-31");
    assert!(q1.txns[0].tags.contains("vouchers_folded:0"));
    assert_matches_report(&q1, &report(h, "2026-03"), false);
    check_with_hledger(&text, &q1);

    // The whole fiscal year against December.
    let text = export(h, &["--fiscal-year", "2026"]);
    let year = parse_journal(&text, "2026-01-01", "2026-12-31");
    assert_eq!(year.txns.iter().filter(|t| t.voucher.is_some()).count(), 6);
    assert_matches_report(&year, &report(h, "2026-12"), false);
    check_with_hledger(&text, &year);

    // The cut-over year itself: one opening voucher, no opening transaction.
    let text = export(h, &["--fiscal-year", "2025"]);
    let first = parse_journal(&text, "2025-01-01", "2025-12-31");
    assert!(!first.txns[0].opening);
    assert_eq!(first.txns.len(), 1);
    check_with_hledger(&text, &first);
}

#[test]
fn journal_matches_the_golden_file() {
    let (home, _numbers) = esimerkki_home();
    let text = export(home.path(), &["--period", "2026-03"]);
    let golden = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/journal_export/esimerkki-2026-03.journal"
    );
    if std::env::var_os("AGGOUNTANT_BLESS").is_some() {
        std::fs::write(golden, &text).unwrap();
    }
    assert_eq!(
        text,
        std::fs::read_to_string(golden).unwrap(),
        "the journal text is a format; rerun with AGGOUNTANT_BLESS=1 only for an intended change"
    );
}

fn home_snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let relative = path.strip_prefix(root).unwrap().to_path_buf();
            if path.is_dir() {
                out.insert(relative, None);
                walk(root, &path, out);
            } else {
                out.insert(relative, Some(std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn export_writes_nothing_to_the_home_and_skips_unsealed_input() {
    let (home, numbers) = esimerkki_home();
    let h = home.path();
    // A refused seal leaves a rejection record, never a voucher.
    let (code, _, _) = run(
        h,
        &["--json", "voucher", "seal"],
        r#"{"draft":{"document_date":"2026-03-20","posting_date":"2026-03-20","description":"Ei täsmää","postings":[{"account":"1910","amount":{"amount":"10.00","currency":"EUR"},"side":"debit"},{"account":"3000","amount":{"amount":"9.00","currency":"EUR"},"side":"credit"}]},"natural_key":"unbalanced"}"#,
    );
    assert_ne!(code, 0);
    // A validated draft is not stored at all.
    let (code, _, stderr) = run(
        h,
        &["--json", "voucher", "validate"],
        r#"{"draft":{"document_date":"2026-03-21","posting_date":"2026-03-21","description":"Luonnos","postings":[{"account":"1910","amount":{"amount":"10.00","currency":"EUR"},"side":"debit"},{"account":"3000","amount":{"amount":"10.00","currency":"EUR"},"side":"credit"}]},"natural_key":"draft-only"}"#,
    );
    assert_eq!(code, 0, "{stderr}");

    let before = home_snapshot(h);
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("march.journal");
    let text = export(h, &["--period", "2026-03"]);
    ok(
        h,
        &[
            "--json",
            "export",
            "journal",
            "--fiscal-year",
            "2026",
            "--output",
            file.to_str().unwrap(),
        ],
    );
    ok(h, &["--json", "export", "journal", "--period", "2026-Q2"]);
    assert_eq!(
        before,
        home_snapshot(h),
        "the export changed the company home"
    );

    assert!(!text.contains("Ei täsmää") && !text.contains("Luonnos"));
    let march = parse_journal(&text, "2026-03-01", "2026-03-31");
    assert_eq!(
        march
            .txns
            .iter()
            .filter_map(|t| t.voucher)
            .collect::<Vec<_>>(),
        vec![numbers[4], numbers[5]]
    );
}

#[test]
fn json_envelope_output_file_and_refusals() {
    let (home, _numbers) = esimerkki_home();
    let h = home.path();
    let text = export(h, &["--period", "2026-03"]);

    let envelope: Value = serde_json::from_str(&ok(
        h,
        &["--json", "export", "journal", "--period", "2026-03"],
    ))
    .unwrap();
    let verify: Value = serde_json::from_str(&ok(h, &["--json", "voucher", "verify"])).unwrap();
    assert_eq!(
        envelope,
        serde_json::json!({
            "schema_version": 1,
            "format": "hledger",
            "output": "-",
            "bytes": text.len(),
            "fiscal_year": 2026,
            "from": "2026-03-01",
            "to": "2026-03-31",
            "chain_head": { "number": verify["head_number"], "hash": verify["head_hash"] },
            "counts": {
                "vouchers": 2,
                "opening_transaction": true,
                "vouchers_folded_into_opening": 3,
                "postings": 12,
                "accounts": 9,
            },
            "content": text,
        })
    );

    // `--output -` is stdout; a file gets the same bytes and is never overwritten.
    assert_eq!(
        export(
            h,
            &["--period", "2026-03", "--output", "-", "--format", "hledger"]
        ),
        text
    );
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("march.journal");
    let file_s = file.to_str().unwrap();
    let summary: Value = serde_json::from_str(&ok(
        h,
        &[
            "--json", "export", "journal", "--period", "2026-03", "--output", file_s,
        ],
    ))
    .unwrap();
    assert_eq!(summary["output"], file_s);
    assert!(summary.get("content").is_none());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    let line = ok(
        h,
        &[
            "export",
            "journal",
            "--period",
            "2026-04",
            "--output",
            &format!("{file_s}.2"),
        ],
    );
    assert!(
        line.starts_with("wrote hledger journal for 2026-04-01..2026-04-30 to "),
        "{line}"
    );
    let (code, _, stderr) = run(
        h,
        &[
            "--json", "export", "journal", "--period", "2026-03", "--output", file_s,
        ],
        "",
    );
    assert_eq!((code, error_code(&stderr)), (1, "OUTPUT_EXISTS".into()));

    for (args, expected) in [
        (vec!["--period", "2026-3"], "INVALID_PERIOD_ID"),
        (vec!["--period", "2026-Q5"], "INVALID_PERIOD_ID"),
    ] {
        let mut full = vec!["--json", "export", "journal"];
        full.extend(args);
        let (code, _, stderr) = run(h, &full, "");
        assert_eq!(
            (code, error_code(&stderr)),
            (1, expected.to_string()),
            "{full:?}"
        );
    }
    let (code, _, stderr) = run(
        h,
        &[
            "export",
            "journal",
            "--period",
            "2026-03",
            "--fiscal-year",
            "2026",
        ],
        "",
    );
    assert_ne!(code, 0);
    assert!(stderr.contains("cannot be used with"), "{stderr}");
}

#[test]
fn a_quarter_across_a_fiscal_year_boundary_is_refused() {
    let home = common::initialized_home();
    let h = home.path();
    ok(
        h,
        &[
            "--json",
            "fiscal-year",
            "define",
            "--start",
            "2025-02-01",
            "--end",
            "2026-01-31",
        ],
    );
    let (code, _, stderr) = run(
        h,
        &["--json", "export", "journal", "--period", "2026-Q1"],
        "",
    );
    assert_eq!(
        (code, error_code(&stderr)),
        (1, "EXPORT_RANGE_SPANS_FISCAL_YEARS".into()),
        "{stderr}"
    );
    let (code, _, stderr) = run(
        h,
        &["--json", "export", "journal", "--fiscal-year", "2024"],
        "",
    );
    assert_eq!(
        (code, error_code(&stderr)),
        (1, "FISCAL_YEAR_UNDEFINED".into()),
        "{stderr}"
    );
    // Its months are fine one at a time, and an empty range is an empty journal.
    let empty = ok(h, &["export", "journal", "--period", "2026-01"]);
    let journal = parse_journal(&empty, "2026-01-01", "2026-01-31");
    assert!(journal.txns.is_empty() && journal.accounts.is_empty());
    ok(h, &["export", "journal", "--period", "2026-02"]);
}

#[test]
fn a_later_foreign_currency_voucher_does_not_block_an_earlier_range() {
    let (home, _numbers) = esimerkki_home();
    let h = home.path();
    let march_before = export(h, &["--period", "2026-03"]);
    seal(
        h,
        "usd-transfer",
        "2026-05-04",
        "Siirto dollaritilille",
        &[
            r#"{"account":"1920","amount":{"amount":"10.00","currency":"USD"},"side":"debit"}"#
                .to_string(),
            r#"{"account":"1910","amount":{"amount":"10.00","currency":"USD"},"side":"credit"}"#
                .to_string(),
        ],
    );
    let march_after = export(h, &["--period", "2026-03"]);
    // Only the chain head in the header moves.
    let body = |text: &str| text.lines().skip(3).collect::<Vec<_>>().join("\n");
    assert_eq!(body(&march_before), body(&march_after));
    for range in [["--period", "2026-05"], ["--fiscal-year", "2026"]] {
        let mut args = vec!["--json", "export", "journal"];
        args.extend(range);
        let (code, _, stderr) = run(h, &args, "");
        assert_eq!(
            (code, error_code(&stderr)),
            (1, "STATEMENTS".into()),
            "{stderr}"
        );
    }
}
