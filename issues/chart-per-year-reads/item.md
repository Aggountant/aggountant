---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: in-progress
priority: high
related: ['@bundled-chart-edition-activation']
lane: chart-edition
lane_seq: 70
collision: [crates/ledger]
preparation: ready
blocked_by: ['@chart-edition-data']
---

# Every reader and writer asks for the chart of a date or year (slice 2)

## Description


Slice 2 of `issues/bundled-chart-edition-activation/plan.md`: a strict per-year selection that the program can read, and every reader and writer routed through it. No command creates a selection yet.

## Acceptance criteria

- [ ] The acceptance text of delivery step 2 in the plan holds, each part with a test.
- [ ] No undated chart lookup remains in accounting code.
