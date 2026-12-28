---
created: 2026-12-28
updated: 2026-12-28
type: improvement
status: done
priority: high
lane: voucher-model
lane_seq: 40
collision: [crates/ledger]
preparation: ready
closed: 2026-12-28
closed_by: agent
---

# Tests take voucher numbers from responses

## Problem

Many tests write down the number a voucher is expected to get and use it in later calls. They pin the numbering scheme instead of the behaviour under test, so a change in when or how numbers are assigned breaks hundreds of tests that have nothing to do with it.

## Expected

- A test that refers to a voucher later takes its number from the response that created it.
- Independent expectations stay where the number is the subject: the first number of a series, no gaps on creation, stored bytes of old vouchers.

## Acceptance criteria

- [x] The test suite passes with a test-only numbering offset of 1000, except for the tests whose subject is the number. Those are listed in `result.md`.
- [x] No product behaviour changes and no assertion is removed without a named replacement.
