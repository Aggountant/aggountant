# Focused review: year-end income tax (first review)

- **Finder:** GPT-6.3 Astra (`gpt-6-astra`), role `finder`, native call `970c4bd13b0f4d08acec5b1fc1ac8d87`, wrapper attempt `43b7ceb0debd4155a5b0f064309a690e`.
- **Snapshot:** the uncommitted implementation working tree of `year-end-income-tax` against `1c98daac`; the fixes are in commit `ef4e5dab`.
- **Coverage:** the full diff, new data files, the issue text and local checks; the finder ran no builds or tests. The host verified every candidate against the working tree and tests.
- **Risk:** silently wrong sealed figures, an unapproved tax entry, or a broken rerun/correction path.

## F1 — A rejected close could not correct an already-booked computed tax (must-fix, high)

- **Location:** `crates/process/src/close_year.rs` (`plan_income_tax`, `changed_sealed_adjustment`, `planned_natural_keys`).
- **Claim:** After a rejected run has sealed the computed tax voucher, a new run with changed figures cannot proceed. Planning treated the old voucher as a changed new proposal; supplying a manual correction made the old tax key unplanned, so the run blocked.
- **Evidence:** the new run recalculated the same `closeyear:<year>:tax` key from changed books, rejected changed figures, and dropped the key when a manual correction suppressed the proposal. `assert_no_unplanned_close_year_vouchers` then refused the sealed tax voucher.
- **Impact:** a company had no path after a rejected run to correct the tax through a new voucher, contrary to the immutable-correction rule.
- **Fix:** an existing tax voucher is treated as an already-booked entry: the new computation compares it with the calculated tax and reports the difference, the sealed voucher stays in the plan, and a separate correction can record the difference. Tested by closing with a missing expense and a tax reversal correction.

## F2 — Income tax was not checked against books changed while the gate was open (must-fix, high)

- **Location:** `crates/process/src/close_year.rs` (`assert_state_adjustments_unchanged`, `run_seal_adjustments`, `assert_statements_binding`).
- **Claim:** The tax computation ran only at start/preview. The approval checks validated adjustment drafts and projected fresh statements, but did not recompute the tax from the books; statement projection copied the stored calculation.
- **Evidence:** the public Ledger API allows reopening an unfiled period. A new expense sealed there while the adjustments gate waited would change the result but leave the stale tax entry to be sealed.
- **Impact:** a sealed year could book tax against a profit that no longer existed.
- **Fix:** the income tax is recomputed from the current books and compared with the bound calculation before the adjustments approval, before sealing adjustments and before the final statements binding; a mismatch blocks with a message to reject the gate and start a new run. Tested by reopening and re-sealing Q4 with a new expense before approval.

## F3 — Account 8360 was incorrectly treated as universally non-deductible (must-fix, high)

- **Location:** `crates/domain/data/income-tax-account-rules.json` and `crates/domain/src/income_tax.rs`.
- **Claim:** The broad account 8360 (impairment of non-current investments) was automatically added back as non-deductible under EVL 42 §, although not every investment impairment is non-deductible.
- **Evidence:** the account name and statement mapping do not restrict it to shares; EVL 42 § and the Tax Administration guidance distinguish qualifying impairments. The automatic rule silently overstated taxable income.
- **Impact:** a deductible impairment would increase tax without an account question.
- **Fix:** 8360 is now a general account asked about by name; the preparer gives the non-deductible portion and reason. Tested with both a zero non-deductible answer and a missing answer.

## F4 — An unrelated liability posting made a prepayment look like a hand-booked tax entry (should-fix, high)

- **Location:** `crates/process/src/close_year.rs` (`inspect_manual_tax_postings`).
- **Claim:** Any liability or equity posting in a voucher that touched account 8900 made the whole tax posting look like a hand-booked closing-tax entry, suppressing the proposed entry.
- **Evidence:** a mixed prepayment voucher with a VAT liability debit was classified as manual, leaving the tax short-booked.
- **Impact:** no closing tax entry was proposed for an ordinary mixed payment.
- **Fix:** hand-booked tax entries are recognised through the chart data's explicit tax-accrual counterpart accounts, with a payment-account voucher treated as a prepayment. Tested by a mixed payment voucher.

## Dropped candidates

None; all four candidates were confirmed locally and fixed.

## Coverage and residual risk

The host ran the domain income tax tests, the close-year process suite and the focused CLI tests; the final gate runs the full workspace. Residual risk is the boundary of the bundled tax data for future tax years and future chart editions, which is guarded by refusing a year without a confirmed edition.
