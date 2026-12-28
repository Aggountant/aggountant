---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: open
priority: high
lane: year-end
lane_seq: 8
collision: [crates/process]
preparation: ready
---

# The year close dry run shows the statements before anything is sealed

## Description


## Problem

The dry run lists adjustments and blockers but computes no statements. The first time the user sees the result for the year is the statements gate, when the adjustments are already in the books. A tax entry or an accrual that depends on the result has to be worked out from the December report by hand, and a mistake means a rejected run and a counter-entry.

## Expected

The dry run shows the income statement and balance sheet as they would be with the input's adjustments, depreciation and accruals included: result before taxes, taxes, profit for the year, total assets, and the notices and blockers that the real run would show. It writes nothing. The real run on the same books and input gives the same statements.

## Acceptance criteria

- [ ] Esimerkki Oy example with accruals and depreciation: the dry run's statements equal the statements at the gate of the real run, row by row.
- [ ] The books, run state and archive are byte for byte unchanged after a dry run, also when it shows blockers.
- [ ] After a rejected run, adjustments already in the books are not counted twice.
- [ ] The guide (fi, en) and the `close-year` skill tell the user to check the preview before starting.
