---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
lane: year-end
lane_seq: 9
collision: [crates/domain/src/statements.rs]
preparation: ready
closed: 2026-12-28
closed_by: agent
---

# Year-end statements carry the previous year's figures

## Description


## Problem

The Accounting Act (1336/1997, chapter 3 section 1) requires the previous fiscal year's figure beside every item of the income statement and balance sheet. The program's year-end statements have one column. A company in its first year with the program has the previous year only in the financial statements it adopted before.

## Expected

- Every row and subtotal of the statements shows the previous fiscal year's figure, in the dry run, at the gate and in the archive.
- When the previous year is sealed in the program, its figures come from the ledger. If it was sealed with an earlier row layout, they are recomputed account by account with the current layout; the sealed statements themselves do not change, and the output says that the comparison was reclassified.
- In the first year with the program the user gives the rows of the adopted financial statements as input. The program checks that they add up, that the balance sheet agrees with the opening balances, and that the result agrees with equity, and refuses by row when they do not.
- A company's very first fiscal year has no comparison and says so. The user states that explicitly; missing input is not taken as a first year.
- The comparison is part of what is approved and sealed. A changed comparison needs a new approval.
- A previous year of another length is shown as it was, with its dates.

## Not included

Correcting an error of an earlier year through equity, importing history, notes, the signed document.

## Acceptance criteria

- [x] Two consecutive years in the program: the second year's comparison equals the first year's statements row by row.
- [x] First year with entered figures: accepted when they agree, refused naming the row when a balance sheet item, a subtotal or the result differs from the opening balances.
- [x] A previous year sealed with the earlier layout gives a reclassified comparison, and its sealed statements still verify.
- [x] Years sealed before this change still verify and render as before.
- [x] The guide (fi, en) and the `close-year` skill tell how to give the figures in the first year.

## Resolution

### 2026-12-28T12:28:38Z · @agent

Implemented and verified; see result.md, review.md and assessment.md. Final GPT-6.3 Astra review call 827258a054ff47bca4a51a9fed73309a returned no findings; all six review calls logged under receipt 2026-12-28-llm-review-year-end-comparatives. scripts/ci-local.sh passed.
