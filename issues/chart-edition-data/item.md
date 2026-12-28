---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
related: ['@bundled-chart-edition-activation']
lane: chart-edition
lane_seq: 60
collision: [crates/ledger]
preparation: ready
closed: 2026-12-28
closed_by: agent
---

# Second bundled chart edition, prepared but not selectable (slice 1)

## Description


Slice 1 of `issues/bundled-chart-edition-activation/plan.md`: freeze the current chart edition and its evidence, add the additive second edition with its accounts, roles and row mappings, the build-time proof that it contains the first with the same meaning, and staging through `home upgrade`. Nothing selects the new edition yet, and `init` still creates the current one.

## Acceptance criteria

- [x] The acceptance text of delivery step 1 in the plan holds, each part with a test.
- [x] A home upgraded with this build is still usable by the previous build, because its selected chart has not changed.
- [x] Statements, reports and hashes of existing homes are byte for byte unchanged.

## Resolution

### 2026-12-28T11:55:22Z · @agent

Implemented slice 1: A frozen, additive B prepared with its accounts, roles and row mappings, build/open/upgrade proof, and additive staging through home upgrade. No selector or command added. Full gate green; GPT-6.3 Astra review findings fixed with regression tests. See result.md, review.md and assessment.md.
