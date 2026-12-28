---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
related: ['@bundled-chart-edition-activation']
lane: chart-edition
lane_seq: 70
collision: [crates/ledger]
preparation: ready
blocked_by: ['@chart-edition-data']
closed: 2026-12-28
closed_by: agent
---

# Every reader and writer asks for the chart of a date or year (slice 2)

## Description


Slice 2 of `issues/bundled-chart-edition-activation/plan.md`: a strict per-year selection that the program can read, and every reader and writer routed through it. No command creates a selection yet.

## Acceptance criteria

- [x] The acceptance text of delivery step 2 in the plan holds, each part with a test.
- [x] No undated chart lookup remains in accounting code.

## Resolution

### 2026-12-28T12:49:01Z · @agent

Implemented slice 2: strict per-year selector reading, dated routing of all accounting readers/writers, exact-pin replay/roles and cross-edition comparisons, with tests for delivery step 2. Full local CI gate and user-guide check passed; two external reviews' findings fixed and recorded. See result.md, plan.md, review.md, review-opus.md and assessment files.
