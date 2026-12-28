---
created: 2026-12-28
updated: 2026-12-28
type: improvement
status: in-progress
priority: high
related: ['@chart-edition-missing-accounts']
preparation: ready
lane: chart-edition
lane_seq: 95
collision: [crates/ledger/data]
---

# Second chart edition: an account for the reserve fund

## Description

Edition B leaves the row "Vararahasto" (BS-LAIV2, PMA Annex V) to a company's own chart. Older limited companies still carry a reserve fund, and after the edition is published an account cannot be added to it. The maintainers decided to include it.

## Acceptance criteria

- [ ] Edition B has an equity account `Vararahasto` mapped to BS-LAIV2 in the annual layout and to the right monthly row, numbered between the neighbouring reserve accounts.
- [ ] A balance on it is shown on its own row, a zero balance shows nothing, and an entered comparison may use the row.
- [ ] Edition A is unchanged; the proof that B contains A passes; B's digest is updated everywhere it is pinned.
- [ ] The plan's table, the list of rows without an account, the account counts in the guide and the changelog are updated.
