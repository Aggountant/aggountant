# Assessment: months before the mid-year move

Source: [Focused review](review.md), snapshot `4cad9a18`.

| ID | Confirmation | Likelihood | Readability | Architecture | Confidence | Decision | Evidence |
|---|---|---|---|---|---|---|---|
| F1 | CONFIRMED | OCCASIONAL | NEUTRAL | NONE | HIGH | FIX | A loan paid out and repaid is now tested and remains gross in the management question. |
| F2 | CONFIRMED | OCCASIONAL | NEUTRAL | NONE | HIGH | FIX | The filter excludes subtotal rows; the long-example comparison still checks its components. |
| F3 | CONFIRMED | OCCASIONAL | NEUTRAL | NONE | HIGH | FIX | The mid-year regression explains the 500-euro dividend through `before_move` and renders it. |
| F4 | CONFIRMED | REGULAR | NEUTRAL | NONE | HIGH | FIX | `first_program_date_from` needs a confirmed opening candidate; without one, a quiet ordinary year keeps all periods unfiled. |
| F5 | CONFIRMED | OCCASIONAL | NEUTRAL | NONE | HIGH | FIX | Periods are earlier-system only when their last day precedes the boundary. |
| F6 | CONFIRMED | OCCASIONAL | NEUTRAL | NONE | HIGH | FIX | The draft recalculates its VAT warning from the confirmed surviving opening selection. |

All six were confirmed and fixed in `4594cc1d` and the clippy follow-up. No findings were dropped and no follow-up issues were filed. The built CLI path for the issue is recorded in `result.md`.
