---
created: 2026-12-28
updated: 2026-12-28
type: improvement
status: in-progress
priority: high
lane: voucher-model
lane_seq: 30
collision: [crates/ledger]
preparation: ready
---

# Verify the books before a month or year close

## Problem

A month or year close computes and seals from books whose integrity it does not check as a whole first, and not every path that opens the store checks the store version.

## Expected

- Closing a month or a year starts with the same verification as `voucher verify` and stops with its error if it fails. Nothing is written.
- Every path that opens the fiscal store, read-only ones included, checks the store version and gives the same named error.

## Acceptance criteria

- [ ] A tampered voucher in an earlier period stops both closes before a run is created.
- [ ] A test enumerates the opening paths and shows each one refusing a store that is too old or too new.
