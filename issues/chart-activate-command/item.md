---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
related: ['@bundled-chart-edition-activation']
lane: chart-edition
lane_seq: 80
collision: [crates/ledger]
preparation: ready
blocked_by: ['@chart-per-year-reads']
closed: 2026-12-28
closed_by: agent
---

# Activate and undo a chart edition for a fiscal year (slice 3)

## Description


Slice 3 of `issues/bundled-chart-edition-activation/plan.md`: the reviewed activate and rollback commands, guide, skill, and the new edition as the default of a new home.

## Acceptance criteria

- [x] The acceptance text of delivery step 3 in the plan holds, each part with a test.

## Resolution

### 2026-12-28T13:38:37Z · @agent

Implemented activation/rollback commands, preflight, read-only planning, atomic publication and fresh-init B default in a separate last commit; full local CI gate and two independent reviews passed. See result.md.
