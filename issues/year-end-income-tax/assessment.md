# Assessment: year-end income tax (first review)

Review: [review.md](review.md). Every finding was confirmed locally and fixed in this branch; the independent second review follows.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | A rejected close could not correct an already-booked computed tax | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX (fixed in `ef4e5dab`) |
| F2 | Income tax was not checked against books changed while the gate was open | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX (fixed in `ef4e5dab`) |
| F3 | Account 8360 was incorrectly treated as universally non-deductible | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (fixed in `ef4e5dab`) |
| F4 | An unrelated liability posting made a prepayment look like a hand-booked tax entry | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (fixed in `ef4e5dab`) |

FIX: 4   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

## Fixes recorded here

- **F1 — A rejected close could not correct an already-booked computed tax.** Confirmed locally: changed figures hit CLOSE_YEAR_ADJUSTMENT_CHANGED or the old key became unplanned. Fixed in ef4e5dab; a rejected run with a missing expense and a tax reversal correction closes with the original voucher only and difference 0.00.
- **F2 — Income tax was not checked against books changed while the gate was open.** Confirmed locally: a Q4 reopen and new expense before approving adjustments left the stale 2 000,00 tax. Fixed in ef4e5dab; assert_income_tax_unchanged blocks with CLOSE_YEAR_BLOCKED and a test covers the reopened period.
- **F3 — Account 8360 was incorrectly treated as universally non-deductible.** Confirmed locally against the account name and EVL 42 §/Vero guidance; fixed in ef4e5dab and tested with a missing answer and a zero non-deductible answer.
- **F4 — An unrelated liability posting made a prepayment look like a hand-booked tax entry.** Confirmed locally with a mixed payment voucher; fixed in ef4e5dab and then strengthened in df2d6fe2 for a bank payment covering 2761 and 8900 and for a receivable set-off.
