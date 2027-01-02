---
created: 2027-01-02
updated: 2027-01-02
type: bug
status: untriaged
priority: high
provenance: other
provenance_detail: 'maintainer review of pull request #51'
source_ref: taskfleet:01mbabej0a2h9z2ftne38gm019/review-finding:sealed-comparison-unrecognised-hash
originating_run: 01mbabej0a2h9z2ftne38gm019
originating_run_kind: spinoff
review_source: maintainer-review
---

# A ledger comparison with an unrecognised sealed hash is silently shown as current

## Description

# A ledger comparison with an unrecognised sealed hash is silently shown as current

## Problem

When the previous fiscal year is sealed, `close-year` recomputes its statements
from the ledger. If the recomputed `statements_hash()` differs from the sealed
hash, the code recognises only a documented older KPA layout and otherwise returns
the recomputed figures as `StatementComparison::Sealed` with no message. It never
compares the recomputed figures with the statements adopted and archived for that
year. A hash that differs for another reason therefore ends as `sealed` without a
notice (found by reading `close_year.rs`, not reproduced on a binary).

## Expected

A ledger-derived previous-year comparison must be checked against the statements
adopted for that year. A hash mismatch that is not a recognised older layout must
not silently pass as `sealed`; refuse by name or give an explicit notice/message
bound into approval (choose the loud refusal where the books cannot prove the
adopted figures). Cover an unrecognised hash mismatch and a missing/mismatched
archive with tests, and update the guide, error catalogue and skill.

## Context

Found in the maintainer review of pull request #51 (previous year's figures, point
5) and filed from taskfleet run 01mbabej0a2h9z2ftne38gm019 because settling the
comparison semantics is wider than the review-fixes run.
