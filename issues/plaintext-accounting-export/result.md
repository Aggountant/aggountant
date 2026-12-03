# Result: plaintext-accounting-export

`aggountant export journal` writes the sealed vouchers of a range as an
hledger journal:

```sh
aggountant export journal --period 2026-03            # month, to stdout
aggountant export journal --period 2026-Q1            # quarter
aggountant --json export journal --fiscal-year 2026 --output 2026.journal
```

## Decisions

- **hledger first** (conductor's decision within the issue's open question).
  The writer sits behind `JournalFormat` (`crates/ledger/src/journal_export.rs`):
  the ledger builds a format-neutral `JournalExport` and a format only renders
  it, so Beancount is one more enum arm and renderer with no change to the
  command or the arithmetic. Beancount is not built.
- **A new `export` group, not `report`.** `report statements` computes a
  presentation (KPA rows, totals, HTML) for a reader; the journal is the
  vouchers themselves handed to another tool, which then computes its own
  reports. Keeping them apart leaves room for other interchange formats
  (`export …`) without stretching what `report` means. `--format hledger` is
  the format seam on the surface, defaulting to the one format.
- **The statements' view of one fiscal year.** The export takes the same
  `fiscal_year_data` projection `report statements` folds: the year's opening
  balance, its vouchers by statement year, an attributed adjustment on the
  year's last day (its sealed posting date as the `sealed_posting_date` tag).
  When the range starts after the year does, or the year has an opening
  balance, one "Avaavat saldot" transaction (tag `opening:`) dated the range's
  first day carries every account's balance on the day before. So the whole
  file's balances equal `report statements` for the range's last month
  (balance sheet and year-to-date), and `not:tag:opening` gives the range. A
  range across a fiscal-year boundary (a quarter, under a non-calendar fiscal
  year) is refused with the new `EXPORT_RANGE_SPANS_FISCAL_YEARS`.
- **Traceability.** Transaction code = voucher number; tags `voucher:`,
  `hash:` (chain hash), `document_date:`, and when present
  `sealed_posting_date:`, `corrects_vat_period:`, `attachment:`; posting tag
  `vat:` with the sealed VAT code; account `<number> <name>` from the active
  chart with an hledger `type:` declaration, so `hledger bs`/`is` and
  `check --strict` work. The header names the verified chain head.
- **Text form.** Ordered by voucher number; amounts are the sealed decimals
  (`Decimal`, never floats), at least two decimals, `.` as decimal mark
  (declared with `decimal-mark .`); columns padded to the widest name and
  amount. hledger meanings are neutralised: `:` in an account name becomes `.`
  (it would start a sub-account), `;`, control characters and whitespace runs
  in descriptions become `,` and one space. No timestamp or software version,
  so the same sealed books give the same bytes (golden test).
- **Read-only.** Sealed vouchers only, `verify` gate like the statements, no
  write to the home (tested byte for byte, including after a refused seal and a
  validated draft, which are not exported). As for every command, opening the
  ledger applies pending store migrations of an older home; on a current home
  nothing is written.
- **EUR only**, refused with the statements' `STATEMENTS` code when a non-EUR
  voucher falls in or before the range; a later one does not block an earlier
  range (review F1).

## Tests

- `crates/cli/tests/journal_export.rs` on a synthetic Esimerkki Oy home
  (cut-over opening balances on 2025-12-31, VAT purchase and sale, payment,
  credit note, export sale on an account whose name has a colon, a voucher
  after the range): a strict in-test parser checks every line, that each
  transaction balances, account declarations and voucher order; per-account
  balances are compared with `report statements` for March (month, opening
  folded from January–February), Q1, the fiscal year against December, and
  the cut-over year. When `hledger` is on PATH (or `HLEDGER` names it), it
  runs `check --strict` and `balance` on the same journals; verified locally
  with hledger 2.0 from a scratch directory (not installed). Golden file
  `tests/fixtures/journal_export/esimerkki-2026-03.journal`; byte-identical
  home; `--json` envelope; `--output` and `OUTPUT_EXISTS`; refusals.
- Unit tests in `journal_export.rs` for amount form, free-text neutralising
  and the optional tags.

## Review

`review.md` and `assessment.md` beside this file: one confirmed finding
fixed (F1), one refuted.

## Docs

User guide "Vie kirjanpito hledgeriin" / "Export the books to hledger"
(`docs/user/{fi,en}/tasks/export-journal.md`), its limits in
`reference/status.md` ("Vienti muihin ohjelmiin"), the command in
`reference/commands.md`, the new error code, and the CHANGELOG. No store
migration.
