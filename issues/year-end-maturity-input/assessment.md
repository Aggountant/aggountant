# Assessment: evidenced maturity splits

Source: [Focused review](review.md), snapshot `98c1c5d2`.

| ID | Confirmation | Likelihood | Readability | Architecture | Confidence | Decision | Evidence |
|---|---|---|---|---|---|---|---|
| F1 | CONFIRMED | OCCASIONAL | NEUTRAL | NONE | HIGH | FIX | The payable fixture round-trips verification and next-year construction without carrying the BS-LD subtotal. |
| F2 | CONFIRMED | OCCASIONAL | NEUTRAL | NONE | HIGH | FIX | A scheduled payable now opens the loans question with the 4,000.00 long-term total and accepts its repayment schedule. |
| F3 | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | HIGH | FIX | Removing the archive still carries the prior split from run state; a malformed archive is refused. |

All three were confirmed and fixed in `559fcef7`. No findings were dropped and no follow-up issues were filed.
