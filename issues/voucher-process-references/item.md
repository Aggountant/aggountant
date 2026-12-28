---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
epic: editable-vouchers
lane: voucher-model
lane_seq: 90
collision: [crates/process]
preparation: ready
blocked_by: ['@voucher-reversal-conversion']
closed: 2026-12-28
closed_by: agent
---

# Receipts, payroll and year close refer to vouchers by ID (R5)

## Description

Slice R5 of `issues/editable-vouchers/plan.md`: process effects, obligations, matches and year attribution refer to a voucher by its exact entry snapshot instead of its number, with producer and dependency gates that survive a crash. The journal operations for rebooking and later evidence exist from R4a; this slice makes the processes use them.

## Acceptance criteria

- [x] The R5 row's completion criterion and required tests hold, each with a test.
- [x] A crash between posting and its dependent effect is completed on resume, never repeated and never lost.
- [x] A voucher that a process produced or that an open effect depends on cannot be changed, undone, split or merged past that dependency; the refusal names the run or obligation and the way forward.
- [x] A resumed or repeated run finds its voucher by the original key also after the voucher was edited, and reports the current entries. It never posts again and never takes a retired entry for the current one.
- [x] The independent verifier folds old and new attributions and refuses a second one for the same voucher.
- [x] A fiscal year can be closed and sealed on a journal home, with the same figures as on a legacy home with the same books.
- [x] With the gate off nothing changes.

## Resolution

### 2026-12-28T15:06:42Z · @agent

Implemented R5 in full: journal process effect/adoption/completion/release ops with atomic producer/run/snapshot/pending records and dependency protection across all generic changes; journal year attribution (frozen legacy prefix plus ID/snapshot ops), fiscal-year definition and sealing with bound source/opening snapshots; independent process/year verifier; gate-on capture, hunt, intake, obligation, payroll-context and close-year integration with legacy behavior unchanged. Two required reviews (gpt-6-astra focused, claude-opus-5-6 independent) confirmed and all ten findings were fixed; scripts/ci-local.sh green. Details and decisions in result.md, review*.md and assessment*.md.
