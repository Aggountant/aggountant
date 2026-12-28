---
created: 2026-12-28
updated: 2026-12-28
type: improvement
status: done
priority: high
related: ['@chart-edition-missing-accounts']
preparation: ready
lane: chart-edition
lane_seq: 95
collision: [crates/ledger/data]
closed: 2026-12-28
closed_by: agent
---

# Second chart edition: an account for the reserve fund

## Description

Edition B leaves the row "Vararahasto" (BS-LAIV2, PMA Annex V) to a company's own chart. Older limited companies still carry a reserve fund, and after the edition is published an account cannot be added to it. The maintainers decided to include it.

## Acceptance criteria

- [x] Edition B has an equity account `Vararahasto` mapped to BS-LAIV2 in the annual layout and to the right monthly row, numbered between the neighbouring reserve accounts.
- [x] A balance on it is shown on its own row, a zero balance shows nothing, and an entered comparison may use the row.
- [x] Edition A is unchanged; the proof that B contains A passes; B's digest is updated everywhere it is pinned.
- [x] The plan's table, the list of rows without an account, the account counts in the guide and the changelog are updated.

## Resolution

### 2026-12-28T16:38:09Z · @agent

Implemented edition B account 2030 Vararahasto with mappings, digest updates, guide/changelog/plan updates and focused tests; full local gate and focused GPT-6.3 Astra review passed (review.md, assessment.md, result.md).
