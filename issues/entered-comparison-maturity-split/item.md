---
created: 2027-01-02
updated: 2027-01-02
type: improvement
status: untriaged
priority: normal
provenance: other
provenance_detail: 'maintainer review of pull request #51'
source_ref: taskfleet:01mbabej0a2h9z2ftne38gm019/review-finding:entered-maturity-split
originating_run: 01mbabej0a2h9z2ftne38gm019
originating_run_kind: spinoff
review_source: maintainer-review
---

# Entered previous-year figures cannot carry the long/short maturity split

## Description

# Entered previous-year figures cannot carry the long/short maturity split

## Problem

In a `close-year` `comparison` of kind `entered` (`pma.rs`), every entered row has
`presentation.long_term = None` and `short_term = None`. A company entering adopted
previous-year statements has no way to give the split. A loan of 5000.00 on `2500`
therefore shows as long-term in the current column but without the split in the
previous-year column.

## Expected

An entered comparison must accept and preserve the long-term/short-term split for
rows that carry it, show it in the comparison column and refuse an invalid split
(non-numeric, negative, exceeding the row amount, or on a row without maturity
disclosure) by name. Update the input help, guide, skill and tests.

## Context

Found in the maintainer review of pull request #51 (previous year's figures, point
5) and filed from taskfleet run 01mbabej0a2h9z2ftne38gm019 because the input shape
change is not small enough for the review-fixes run.
