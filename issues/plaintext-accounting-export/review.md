# Review: plaintext-accounting-export

Evidence-gated review (`/llm-review`) of the slice's diff before commit
(`crates/` and the guide pages).

- Finder: gpt-6-astra (one call, `--task review`). Verifier: claude-fable-5-2
  (one batched call). Model calls: 2.
- Rigor: routine. The surface is high-risk in the data-integrity sense (it
  presents the books as the ledger: a wrong sign, a missing or doubled
  voucher would mislead silently), so the verifier was also asked whether
  the export's voucher partition can disagree with `report statements`.
- Scope: `crates/ledger/src/journal_export.rs`, `crates/cli/src/export.rs`,
  the `reports.rs` and `main.rs` wiring, the tests, the guide pages; read
  against `fiscal_year_data`, `redate_into_year`, `monthly_statements_report`
  and `decode_view`.

## F1 (should-fix): a later foreign-currency voucher blocked an earlier range

Location: `crates/ledger/src/journal_export.rs`, `Ledger::export_journal`,
the voucher loop.

Claim: the EUR check ran over every voucher of the fiscal year before the
date partition, so a non-EUR voucher sealed in May refused a March export,
although it contributes nothing to March and `report statements` for March
works (the report filters `posting_date <= end` first).

Evidence: reproduced locally. A balanced untagged USD transfer seals through
`voucher seal`; afterwards `export journal --period 2026-03` refused while
`report statements --period 2026-03` succeeded.

Impact: an export refused for an unrelated later voucher. Not silently wrong,
but the command was unusable for earlier ranges.

Fix: vouchers after the range are skipped before the currency check; a
non-EUR voucher inside the range or before it is refused with the
statements' own code `STATEMENTS` (it was `STORE_ERROR`, a system error).
Regression test
`a_later_foreign_currency_voucher_does_not_block_an_earlier_range`.

## Refuted

- **Export migrates an older home on open** (finder, should-fix).
  `Ledger::open` applies pending store migrations and recreates missing
  `artifacts/` before the export runs. Verifier: refuted as a defect of this
  change. It is the only open path in the code base and every read command
  (`report statements`, `voucher show`, `voucher verify`) reaches it the same
  way; migration on open is the store's documented design, a current schema
  takes a no-write path, and the open-time recreation of `artifacts/` is
  recorded in `existing_home` as accepted. On a current home the export
  writes nothing (tested byte for byte).
- **Partition can drop or double a voucher** (asked of the verifier as the
  high-risk boundary). Refuted with line evidence: export and report take
  the same `fiscal_year_data` set and the same effective
  `posting_date()`; `> to` is excluded, `< from` folded into the opening,
  the rest are transactions, so opening plus transactions equal the
  report's year-to-date set, and the transactions equal the month set for a
  month range. Attributed adjustments re-dated to the year end are in both
  or neither; a voucher attributed to an earlier year reaches both only
  through the shared opening balance.

Dropped without a model: none.

## Coverage and residual risk

Tested: the strict in-test parser and hledger 2.0 (`check --strict`,
`balance`) on month, quarter, fiscal-year and cut-over-year exports of a
synthetic home with VAT, a credit note and an opening balance; balances
compared with `report statements`; golden text; home byte-identical after
exports. Not exercised end to end: an attributed adjustment and
`corrects_vat_period` through a real close-year or filed VAT return (both
need long fixtures); their tags are covered by a render unit test, and their
selection is the report's own `fiscal_year_data`.
