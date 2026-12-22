---
created: 2026-12-22
updated: 2026-12-22
type: bug
status: open
priority: high
preparation: ready
lane: vat-filing
lane_seq: 1
collision: [crates/process/src/file_vat.rs]
---

# Check the authority's period status again right before a VAT return is sent

## Problem

`file-vat start` asks the Tax Administration whether the period can still be filed (`GetVATPeriods`), but `approve-filing` does not ask again. If the company home was restored from a backup taken after the preview and before the filing, the restored home still shows the open approval gate. Approving it can send a return that was already filed. The same holds for a gate left open while the return was filed by hand in OmaVero.

## Expected

Immediately before the first dispatch, after approval and before the intent is written to the outbox, read the authority's state again. If the period is no longer fileable, or the return being replaced is no longer the one that was previewed, send nothing and say what to do. If the state cannot be read, send nothing; the approval can be retried.

## Acceptance criteria

- [ ] A home copied while the gate is open refuses to send after the original has filed.
- [ ] A first return and a replacement are both covered.
- [ ] A failed read leaves no dispatch attempt, and a retry works.
- [ ] One extra status read per dispatch; no polling or waiting.
- [ ] The guide states the remaining limit: a filing sent moments ago may not yet be visible to the authority's status service.
