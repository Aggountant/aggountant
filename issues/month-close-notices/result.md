# Result: month-close notices

The month close now reports two findings as non-blocking notices in
`content.notices` of the run preview and the `ApproveClose` gate:

- `CLOSE_VAT_UNCOMPUTABLE` when the period's VAT computation refuses the
  derived figures (for example sales VAT negative because credit notes exceed
  sales). The notice names the reason, the sales and purchase VAT figures and
  `vat-negative-period-filing`, and its message says the return cannot be
  computed as such: if VAT is filed for a longer period, these figures count
  only as part of it. When this notice is present, `locks` no longer says the
  VAT return is made from these figures.
- `CLOSE_WRONG_SIGN_BALANCE` for a receivable or payable account whose closing
  balance is on the opposite side of its normal balance, with the account and
  amount. Which accounts count comes from the chart and the PMA statement
  layout (`crates/domain/data/pma-rows.json` with
  `crates/domain/src/statements/pma.rs`): receivable rows, debt rows and the
  long-term receivables row; accounts with an explicit opposite-side row and
  accumulated depreciation are excluded. No account numbers are hard-coded in
  the classification.

Only a refusal from `compute_derived_vat_filing` becomes a notice. Ledger,
store and masterdata errors from `vat_period_vouchers` and
`derive_period_filing_figures` keep their own error codes.

When opening balances are unavailable, the sign check is skipped (to avoid
flagging a current-year payment of a previous year's invoice) and
`balance_sheet.opening_note` says that the receivable and payable sign check
was not made. `ready` and `next_command` of the preview are unchanged by a
notice, and notices are separate from `blockers` in `--json`. Nothing refuses
starting or approving the close.

The guide in Finnish and English (`close-month` and the error-code catalogue),
`--help`, `CHANGELOG.md` and the bundled `capture-receipt` skill describe the
notices.

## How verified

- `CARGO_TARGET_DIR=history/target CARGO_BUILD_JOBS=4 ... heavy.sh bash
  scripts/ci-local.sh` passed: fmt, clippy, cargo-deny, stable and MSRV builds
  and tests, and the user-guide check including site build and practice month.
- `crates/cli/tests/it/close_period_cli.rs`:
  `a_month_with_only_a_credit_note_closes_with_a_vat_notice`,
  `wrong_sign_balances_are_noticed_and_do_not_block_the_month_close`,
  `a_supplier_prepaid_one_month_and_invoiced_the_next_closes_both_months`,
  `a_payment_of_last_years_payable_says_the_sign_check_was_not_made`.
- `crates/domain/src/statements/pma/tests.rs`:
  `receivable_and_payable_accounts_are_recognised_from_the_layout`, including
  that accumulated depreciation and legitimate opposite-side accounts
  (VAT/accrual/overdraft) are not included.
- `explain_cli` passes with the new error-catalogue rows.
- Review: `review.md` beside this file (GPT-6.3 Astra, finder plus one
  same-thread continuation with the complete diff; no findings), assessment in
  `assessment.md` / `assessment.json`. `assess-models` receipt
  `2026-12-28-llm-review-month-close-notices` verified `logged` for both calls.

### Notice frequency on a synthetic year

A synthetic 2025 year of Esimerkki-style monthly books was run through the
built binary: 12 monthly sales of 1,000.00 on account, 12 purchases of 500.00
on account, payments one month later, one July credit note of 200.00 (smaller
than July's sales) and one supplier prepayment of 600.00 in May invoiced in
June. Previewing all twelve months produced 0 VAT notices and 1 wrong-sign
notice (May only; June cleared it). The targeted tests add a credit-note-only
month (one VAT notice) and a duplicate payment (one wrong-sign notice); all of
those months still closed.

## Decisions for later review

- **VAT period is the closed period, with conditional wording.** In aggountant
  the closed period is the filing period: months and quarters cannot mix in a
  year and `file-vat` needs that same period sealed. There is no offline filing
  frequency setting and no year period type. The alternative was to add a
  stored frequency or group by a voucher's quarter; the parent decided not to
  add a setting and to word the notice conditionally for a company that files
  VAT for a longer period. Acceptance criterion 3 was reworded to match.
- **Wrong-sign accounts come from the PMA layout, not the legacy KPA rows.**
  The month close projection itself still uses the existing KPA layout; the
  notice classification uses the statutory PMA rows because only those
  distinguish long-term receivables from other investments and know which
  accounts have an opposite-side presentation row. The alternative was the old
  coarse KPA rows plus an account-number exception for 1250; that would repeat
  account numbers in code and miss layout changes.
- **Unavailable openings are explained in `opening_note`.** The alternative was
  a separate field or a new notice code. Appending to the existing note keeps
  one explanation in text and JSON and also names why the check was skipped.
  A gate opened on an older build whose content had an opening note will see a
  content change and need rejection and restart if approved after upgrading.
- **Notices live in `content.notices`.** Putting them in the bound content means
  the `ApproveClose` gate hash covers them and preview and gate show the same
  array; duplicating them top-level on the preview was left out to keep one
  home. `blockers` remains the separate top-level blocking list.

## Not done

- `file-vat` and the negative-period VAT computation are unchanged;
  `file-vat preview` still refuses a negative period with `VAT_CURRENCY` under
  `vat-negative-period-filing`.
- Year-end close behaviour is unchanged.
- No filing-frequency setting was added.
