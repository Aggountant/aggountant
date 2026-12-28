---
created: 2026-12-28
updated: 2026-12-28
type: bug
status: fixed
priority: high
related: ['@year-end-hand-kept-assets']
preparation: ready
lane: year-end
assignee: agent
closed: 2026-12-28
closed_by: agent
---

# Year close: settle the remaining review findings

## Description

What the review of the year-close pull request asks for beyond @year-end-hand-kept-assets, which gave a way through for assets depreciated outside the program and still needs a second reader.

## Acceptance criteria

- [x] `year-end-hand-kept-assets` is reviewed in place and closed with result, review and assessment. A carried asset without a class for which nothing is booked this year gives a named warning in the dry run and at the gate. An asset that is not depreciated at all does not have to name depreciation accounts. An already sealed adjustment that rounded up by the earlier rule has a way through.
- [x] Every message that names a remedy names one that works; a test follows each remedy literally. A long first year is covered as well as a short one.
- [x] The maturity notice lists long-term accounts too and says that the instalment due within a year must be reclassified. Investments (`1800`, `1810`) are no longer listed as receivables.
- [x] Depreciation takes the cent remainder in the last plan year.
- [x] A leaf row that carries its own postings is not marked `subtotal`, so that summing the non-subtotal rows gives the totals.
- [x] A balance on fixed-asset accounts outside the register's scope gives a named warning.
- [x] The guide in both languages says what to do with a stock change, dividend or impairment that has no account of its own, and with a wrong-side balance that is refused.
- [x] The review records of `year-end-blocking-checks` and `year-end-rerun-after-reject` are told apart and cite commits that exist on the branch. The month-not-ended rule is written once.

## Resolution

### 2026-12-28T14:36:55Z · @agent

Implemented and verified in c31cfa8, d4f2473, cf6fe06, 1b030c9 and ac86e18; see result.md, review.md and assessment.md. Full local gate passed.
