---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
lane: year-end
lane_seq: 8
collision: [crates/process]
preparation: ready
closed: 2026-12-28
closed_by: agent
---

# The year close dry run shows the statements before anything is sealed

## Description


## Problem

The dry run lists adjustments and blockers but computes no statements. The first time the user sees the result for the year is the statements gate, when the adjustments are already in the books. A tax entry or an accrual that depends on the result has to be worked out from the December report by hand, and a mistake means a rejected run and a counter-entry.

## Expected

The dry run shows the income statement and balance sheet as they would be with the input's adjustments, depreciation and accruals included: result before taxes, taxes, profit for the year, total assets, and the notices and blockers that the real run would show. It writes nothing. The real run on the same books and input gives the same statements.

## Acceptance criteria

- [x] Esimerkki Oy example with accruals and depreciation: the dry run's statements equal the statements at the gate of the real run, row by row.
- [x] The books, run state and archive are byte for byte unchanged after a dry run, also when it shows blockers.
- [x] After a rejected run, adjustments already in the books are not counted twice.
- [x] The guide (fi, en) and the `close-year` skill tell the user to check the preview before starting.

## Resolution

### 2026-12-28T10:57:13Z · @agent

Implemented and verified; see result.md, review.md and assessment.md. Focused GPT-6.3 Astra review call 1548abc8e3754481a97ee22b488beaec returned no findings. scripts/ci-local.sh passed.
