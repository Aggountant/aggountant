---
created: 2026-12-28
updated: 2026-12-28
type: bug
status: open
priority: normal
related: ['@outbox-unresolved-attempt-fence']
preparation: ready
lane: process-runs
---

# doctor does not see an uncertain send that only the outbox knows

## Description

`aggountant doctor` counts uncertain filings from the run journals. A home restored without `process/` can hold an uncertain send only in the outbox. `file-vat status` and `file-vat start` see it and refuse, but `doctor` reports no uncertain filing.

## Acceptance criteria

- [ ] `doctor` counts an unresolved outbox attempt that no run accounts for and warns not to send again, with the same next step as `file-vat status`.
- [ ] The outbox is read without changing it, as `doctor` reads the other stores.
- [ ] A test with a copied home whose `process/` is missing.
