# Independent second review: year-end income tax (statutory rules and vectors)

- **Reviewer:** Claude Opus (`claude-opus-5-6`), role `verifier`, native call `bb30f5a3102d4a82b8c49bdc97022703`, wrapper attempt `32e141d263d24a0ea48c3a8e1659818f`.
- **Snapshot:** commit `ef4e5dab` after the first review's fixes, reviewed against `1c98daac`; the fixes for this review are in `df2d6fe2`.
- **Independence:** fresh thread and independent model, after the first review's fixes. This is the mandatory independent check because the computation decides sealed figures and a tax liability.
- **Coverage:** statutory rules, synthetic vectors, the implementation diff, data and tests. The reviewer read the code and the Finlex sources but ran no builds or tests; the host verified every candidate locally. The reviewer confirmed the rates, loss periods and all five vectors T1, T2, T5, T6a/T6b and T11 to the cent; it could not independently confirm the exact EVL 42 § and 1556/1995 10 § paragraphs or the absence of a rounding rule anywhere, so those citations remain as stated with their sources.

## F5 — A prepayment paid with last year's residual tax was taken as a hand-booked tax entry (high)

- **Location:** `crates/process/src/close_year.rs` (`inspect_manual_tax_postings`), `income-tax-account-rules.json`.
- **Claim:** A bank payment covering both last year's residual tax (2761) and this year's prepayment (8900) touched an accrual counterpart and was classified as a manual closing entry, so no closing tax was proposed. A refund set off against a prepayment did the same.
- **Evidence:** any 8900 posting with a 2761, 2760, 1751 or 1750 counterpart counted as manual regardless of side or accompanying bank account.
- **Impact:** the year could close without booking the rest of the tax liability.
- **Fix:** vouchers containing a payment account are treated as prepayments/settlements, and a credit to the refund receivable against a tax expense debit is treated as a set-off. The mixed-payment test now uses the residual-tax payment with a bank account.

## F6 — `not_computed` after a rejected run accepted the earlier program tax voucher (high)

- **Location:** `crates/process/src/close_year.rs` (`planned_natural_keys`, `run_seal_adjustments`).
- **Claim:** An existing `closeyear:<year>:tax` voucher was added to planned keys regardless of mode, so rerunning with `not_computed` and adding a manual tax correction could book both the earlier computed tax and the correction.
- **Evidence:** planned keys included the existing tax key whenever there was no new proposal, disabling the unplanned-voucher guard.
- **Impact:** double-booked tax could be sealed with the statements saying the program did not compute it.
- **Fix:** the existing program tax key is covered only in computed mode. `not_computed` now blocks on the sealed tax voucher and tells the preparer to rerun in computed mode and correct the difference with a correction. Tested by a rejected computed run followed by `not_computed` with a manual correction.

## F7 — The negative-equity warning ignored the proposed tax (medium)

- **Location:** `crates/process/src/close_year.rs` (`close_year_warnings_for`).
- **Claim:** The warning projected depreciation, accruals and corrections but not the proposed tax entry, while the statements did include it.
- **Evidence:** equity positive before tax and negative after a proposed 1 000,00 tax gave no warning in the dry run or first gate.
- **Impact:** the preparer missed a negative-equity warning the sealed statements would show.
- **Fix:** the proposed tax voucher is added to the warning projection when not yet attributed. Tested with equity turning from 500,00 to -500,00 after the proposed tax.

## F8 — Impairment of operating assets and extraordinary costs were deducted without asking (medium)

- **Location:** `crates/domain/data/income-tax-account-rules.json` (`general_accounts`).
- **Claim:** 6100, 6110, 6120 and 8650 were not classified, although EVL allows an extra write-down only under conditions and extraordinary costs need their nature judged; 8800/8820 also needed an answer.
- **Evidence:** a qualifying or non-qualifying write-down on 6110 was silently treated as deductible; the program could not know the statutory conditions.
- **Impact:** an unasked tax adjustment could lower tax incorrectly.
- **Fix:** 6100, 6110, 6120, 8650, 8800 and 8820 are general accounts asked about by name in the second edition; the preparer states the non-deductible amount and reason or zero.

## F9 — Later years were accepted without a confirmed rate edition (medium)

- **Location:** `crates/domain/data/income-tax-rules.json`.
- **Claim:** Open-ended `tax_year_to: null` rules made 2028 and later use 18 % as confirmed, contrary to the rule that a year without a confirmed edition is refused.
- **Evidence:** `compute_income_tax(2028, ...)` succeeded with the bundled table; only 2025 was tested as missing.
- **Impact:** an un-updated binary would silently continue an old rate if the law changed.
- **Fix:** the rate, entertainment and loss rules now end at tax year 2027; a 2028 test requires `INCOME_TAX_RATE_UNCONFIRMED`. The next year's edition is added with its source before use.

## F10 — One ownership answer covered all loss years (low)

- **Location:** `crates/domain/src/income_tax.rs` (`IncomeTaxInput`, loss processing).
- **Claim:** TVL 122 § applies to each loss separately; one top-level `ownership_change` could forfeit or deduct losses from years with different ownership histories.
- **Evidence:** two loss years with one forfeited could not be represented truthfully.
- **Impact:** taxable income could be overstated or understated for earlier losses.
- **Fix:** `ownership_change` is on each `income_tax.losses[]` entry and is asked for each loss year; forfeited losses are shown individually and deducted losses use the remaining taxable income. Tested with one forfeited and one deducted loss year.

## Checked and correct

The reviewer confirmed the rates and loss periods against L 1099/2026, TVL 117 § 2 mom, TVL 119 § 1 mom, VML 3 §, EVL 8 §/16 §, VML 33 § and Act 1556/1995, and confirmed the T1, T2, T5, T6a/T6b and T11 vectors to the cent. It noted that the fiscal-year model forbids two fiscal years ending in the same calendar year; the code keys tax year by the fiscal year's end date, so if that restriction is lifted both would use that year's rule.

## Dropped candidates

None; all six candidates were confirmed locally and fixed.

## Remaining risk

The exact paragraph numbers for EVL 42 § and Act 1556/1995 10 § and the absence of a rounding rule anywhere were not independently verified from the primary text by the reviewer; they remain cited with their sources. The next tax year requires a new dated edition before it can be computed.
