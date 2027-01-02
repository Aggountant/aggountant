# Assessment: year-end income tax (independent second review)

Review: [review-opus.md](review-opus.md). Every finding was confirmed locally and fixed; the statutory rates, loss periods and all five vectors were verified to the cent.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F5 | A prepayment paid with last year residual tax was taken as a hand-booked tax entry | CONFIRMED | REGULAR | IMPROVES | NONE | HIGH | FIX (fixed in `df2d6fe2`) |
| F6 | not_computed after a rejected run accepted the earlier program tax voucher | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (fixed in `df2d6fe2`) |
| F7 | The negative-equity warning ignored the proposed tax | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (fixed in `df2d6fe2`) |
| F8 | Impairment of operating assets and extraordinary costs were deducted without asking | CONFIRMED | OCCASIONAL | IMPROVES | NONE | MED | FIX (fixed in `df2d6fe2`) |
| F9 | Later years were accepted without a confirmed rate edition | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (fixed in `df2d6fe2`) |
| F10 | One ownership answer covered all loss years | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (fixed in `df2d6fe2`) |

FIX: 6   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

## Fixes recorded here

- **F5 — A prepayment paid with last year residual tax was taken as a hand-booked tax entry.** Confirmed locally against the new entry trigger; fixed in df2d6fe2 with payment-account exclusion and receivable set-off handling, and the mixed-payment test now uses 2761 plus 1910.
- **F6 — not_computed after a rejected run accepted the earlier program tax voucher.** Confirmed locally; fixed in df2d6fe2 with a test that not_computed after a rejected run is blocked and names computed mode.
- **F7 — The negative-equity warning ignored the proposed tax.** Confirmed locally: equity 500,00 before a 1 000,00 proposed tax gave no warning; fixed in df2d6fe2 and tested with -500,00 named.
- **F8 — Impairment of operating assets and extraordinary costs were deducted without asking.** Confirmed locally: a balance on 6110 computed without INCOME_TAX_INPUT_REQUIRED; fixed in df2d6fe2 by adding 6100, 6110, 6120, 8650, 8800 and 8820 as general questions. Exact statutory paragraphs remain as cited in the review.
- **F9 — Later years were accepted without a confirmed rate edition.** Confirmed locally: compute_income_tax(2028, ...) succeeded; fixed in df2d6fe2 with tax_year_to/loss_year_to 2027 and a 2028 refusal test.
- **F10 — One ownership answer covered all loss years.** Confirmed locally: two loss years with different answers could not be represented; fixed in df2d6fe2 with per-loss ownership_change, per-loss lines and a mixed test.
