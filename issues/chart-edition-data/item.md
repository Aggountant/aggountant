---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: in-progress
priority: high
related: ['@bundled-chart-edition-activation']
lane: chart-edition
lane_seq: 60
collision: [crates/ledger]
preparation: ready
---

# Second bundled chart edition, prepared but not selectable (slice 1)

## Description


Slice 1 of `issues/bundled-chart-edition-activation/plan.md`: freeze the current chart edition and its evidence, add the additive second edition with its accounts, roles and row mappings, the build-time proof that it contains the first with the same meaning, and staging through `home upgrade`. Nothing selects the new edition yet, and `init` still creates the current one.

## Acceptance criteria

- [ ] The acceptance text of delivery step 1 in the plan holds, each part with a test.
- [ ] A home upgraded with this build is still usable by the previous build, because its selected chart has not changed.
- [ ] Statements, reports and hashes of existing homes are byte for byte unchanged.
