---
created: 2026-12-22
updated: 2026-12-22
type: bug
status: fixed
priority: high
preparation: ready
lane: vat-filing
lane_seq: 1
collision: [crates/process/src/file_vat.rs]
closed: 2026-12-22
---

# Check the authority's period status again right before a VAT return is sent

## Problem

`file-vat start` asks the Tax Administration whether the period can still be filed (`GetVATPeriods`), but `approve-filing` does not ask again. If the company home was restored from a backup taken after the preview and before the filing, the restored home still shows the open approval gate. Approving it can send a return that was already filed. The same holds for a gate left open while the return was filed by hand in OmaVero.

## Expected

Immediately before the first dispatch, after approval and before the intent is written to the outbox, read the authority's state again. If the period is no longer fileable, or the return being replaced is no longer the one that was previewed, send nothing and say what to do. If the state cannot be read, send nothing; the approval can be retried.

## Acceptance Criteria

- [x] A home copied while the gate is open refuses to send after the original has filed.
- [x] A first return and a replacement are both covered.
- [x] A failed read leaves no dispatch attempt, and a retry works.
- [x] One extra period status read per first dispatch, plus one return read for a replacement; no polling or waiting.
- [x] The guide states the remaining limit: a return may not be visible during the authority's processing delay, and how long the API status service lags has not been tested. Do not approve from a restored copy if the original may have filed.

## Resolution

### 2026-12-22T07:10:05Z · @issuectl

The shared first-dispatch guard now rechecks the authority for first and replacement returns and leaves failed reads retryable without an outbox attempt. The restored-home, replacement, timeout, and crash tests and the local CI gates passed. See result.md for the documented visibility limit, back-up guide handoff, and Incomes Register observations.
