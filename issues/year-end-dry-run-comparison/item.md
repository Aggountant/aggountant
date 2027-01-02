---
created: 2026-12-28
updated: 2026-12-28
type: improvement
status: done
priority: high
preparation: ready
lane: year-end
lane_seq: 5
collision: [crates/process/src/close_year.rs]
assignee: agent
closed: 2026-12-28
closed_by: agent
---

# Year-end dry run without the previous year's figures still shows blockers and drafts

## Description

`close-year start --dry-run` stops with `STATEMENTS: comparison is required` when the input does not say what the previous year was. The dry run exists to show where the close stands: before the comparison was added it listed every blocker and the draft statements for the same input. Now the preparer sees neither until the previous year's rows have been typed in, often months before the adopted figures are at hand.

A second gap is in the explicit answer. `{"kind":"first_fiscal_year"}` is accepted without a remark in a home whose opening balances came from an earlier system and include retained earnings, so a wrong answer omits the statutory comparison column silently.

## Acceptance criteria

- [x] A dry run without `comparison`, where one is needed, reports a named blocker that says what to give, together with every other blocker, the warnings and the current year's draft statements marked as lacking the comparison.
- [x] `close-year start` without it still refuses before creating a run, and no statements can be approved without a comparison.
- [x] A comparison that is given but wrong is still refused by row, in the dry run too.
- [x] Declaring the first fiscal year in a home whose opening balances contain an earlier year's result or retained earnings gives a warning that names the account, in the dry run and at the statements gate. It does not block, because a mid-year change of system in a first fiscal year is legitimate.
- [x] Guide in both languages, help, error catalogue and skill describe both.
