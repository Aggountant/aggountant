---
created: 2026-12-22
updated: 2026-12-29
type: improvement
status: open
priority: high
provenance: ai-review
source_ref: taskfleet:01mafd208hp7y8j01gnm9gr0xx/review-finding:pr38-6-artifacts
review_source: ai-review
originating_run: 01mafd208hp7y8j01gnm9gr0xx
originating_run_kind: spinoff
assessment_classification: CONFIRMED
assessment_outcome: SPIN_OFF
review_severity: smaller
review_target: 'PR #38 (aggountant doctor)'
lane: home-backup
preparation: ready
---

# Doctor does not detect missing artifacts referenced by sealed vouchers

## Description

## Problem

`aggountant doctor` checks only whether it can open `artifacts/`. If a backup restore leaves the directory in place but misses its contents, a sealed voucher can reference a missing receipt without any failing or skipped check. The voucher chain verifies the recorded reference, not the presence of the blob. The guide scopes `store.artifacts` to directory access; this is a gap in diagnosis, not a bug in chain verification.

## Evidence

Initialized a synthetic Esimerkki Oy home, attached a fictional receipt and sealed a voucher that referenced it. Removed just the stored blob, leaving its directory intact. The built `doctor --json` returned exit 0 with `store.artifacts=ok`, `ledger.voucher_chain=ok`, and `summary.fail=0`.

## Expected

Add a read-only check for missing artifacts referenced by sealed vouchers so an incomplete restore is visible. An empty artifact directory in a home with no such references is normal. Do not repair or delete anything or expose attachment identifiers in the summary.
