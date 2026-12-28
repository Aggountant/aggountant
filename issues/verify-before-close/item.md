---
created: 2026-12-28
updated: 2026-12-28
type: improvement
status: done
priority: high
lane: voucher-model
lane_seq: 30
collision: [crates/ledger]
preparation: ready
closed: 2026-12-28
closed_by: agent
---

# Verify the books before a month or year close

## Problem

A month or year close computes and seals from books whose integrity it does not check as a whole first, and not every path that opens the store checks the store version.

## Expected

- Closing a month or a year starts with the same verification as `voucher verify` and stops with its error if it fails. Nothing is written.
- Every path that opens the fiscal store, read-only ones included, checks the store version and gives the same named error.

## Acceptance criteria

- [x] A tampered voucher in an earlier period stops both closes before a run is created.
- [x] A test enumerates the opening paths and shows each one refusing a store that is too old or too new.

## Resolution

### 2026-12-28T10:49:15Z · @agent

Implemented verify-before-close: month and year close previews/starts read one verified BookSnapshot and refuse a broken chain with HASH_CHAIN_BROKEN before creating a run; close content and plan checks use the same snapshot; opening paths are covered by the enumerating old/new-store test; guide and CHANGELOG updated. Review with gpt-6-astra returned no findings (receipt 2026-12-28-llm-review-verify-before-close verified); scripts/ci-local.sh green.
