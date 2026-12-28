---
created: 2026-12-28
updated: 2026-12-28
type: bug
status: fixed
priority: high
lane: year-end
lane_seq: 5
collision: [crates/process]
preparation: ready
assignee: agent
closed: 2026-12-28
closed_by: agent
---

# Month and year close refuse to seal figures that are known to be wrong

## Problem

A sealed fiscal year cannot be opened again, yet the program seals figures it could know to be wrong:

1. A month and a fiscal year can be closed before they have ended. Transactions of the remaining days are then refused and the hint sends them to the next open period, which can be the wrong fiscal year.
2. The asset register and the ledger are never compared. Example (Esimerkki Oy): machines C 4 000.00 and D 2 000.00 were bought in 2025 and that year was closed. D is sold on 30 June 2026 with ordinary vouchers, but the closing input does not name D as removed. The run depreciates D by 375.00 and seals the year; the balance sheet shows tangible assets of 1 875.00 while the register says 3 375.00. A register item that the books do not contain is accepted too.
3. Depreciation of an item is rounded half up, which can exceed the tax maximum by a cent.
4. The run says nothing about negative equity or about VAT periods that have not been filed.

## Expected

- Closing a month or a fiscal year whose last day has not passed is refused, naming the date from which it is possible. The current date is injectable so tests do not depend on the clock.
- The year close refuses when the register does not match the balances of the fixed asset accounts. The message gives account, ledger balance, register value and difference, and says what to check. A company with fixed asset balances and no register gets the same refusal with guidance.
- Depreciation per item rounds down to the cent: 2 812.50 x 25 % = 703.12.
- Negative equity and unfiled VAT periods are warnings, visible in the dry run and at the gate. They do not stop the close, because the figures are correct.
- The dry run shows the same blockers as the real run.

## Not included

A balance on the wrong side of its account: `statutory-statement-rows` presents it on the opposite row. Asset disposals, tax book values and fiscal years other than 12 months.

## Acceptance criteria

- [x] The example above is refused before anything is sealed, and passes when D is named as removed.
- [x] Closing a period on its last day is refused and on the following day accepted, for a month and a year, including a fiscal year that is not a calendar year.
- [x] 2 812.50 x 25 % gives 703.12; years sealed earlier still verify.
- [x] Warnings and blockers have stable codes and appear in the guide's error reference (fi, en).

## Resolution

### 2026-12-28T10:28:25Z · @agent

Implemented and verified; see result.md, review.md and assessment.md. Review finding fixed in 938557c; register-scope docs in 6e654e8 and 5956b29.
