---
created: 2026-12-28
updated: 2027-01-02
type: feature
status: done
priority: normal
provenance: other
source_ref: taskfleet:01may1dj0pehf4x93kw79p62dw/chart-edition-activation
originating_run: 01may1dj0pehf4x93kw79p62dw
originating_run_kind: spinoff
closed: 2027-01-02
closed_by: agent
---

# Activate a bundled chart edition at a fiscal-year boundary

## Description

## Problem

An existing company cannot start using accounts introduced in a new bundled chart edition. `chart` only reads, and `home upgrade` adds snapshots without selecting them. Replacing the two reference files by hand is not an adoption path: `GitMasterDataRefStore` checks `chart-of-accounts.json` and `chart_version` as a pair, and an interruption between writes can leave the company unable to open its books.

## Expected

Implement explicit fiscal-year-bound activation as described in ADR-8. Preserve all chart snapshots and role mappings used by sealed vouchers. Decide and test what happens to external cut-over openings (whose provenance pins the target chart), reports that currently read the active chart for a selected fiscal year, and unfinished close-year runs. A synthetic company must be able to seal its last year on the old chart, activate a bundled successor for its next year and use the new accounts, without changing its prior-year reports or verification evidence. Test the interrupted activation path before allowing it on an existing home.

## Resolution

### 2027-01-02T05:18:21Z · @agent

All three delivery slices landed (@chart-edition-data, @chart-per-year-reads, @chart-activate-command); the plan is removed as it asked. Current edition B has 40 additions over A (138 accounts).
