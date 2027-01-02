---
created: 2027-01-02
updated: 2027-01-02
type: bug
status: in-progress
priority: high
provenance: other
provenance_detail: task brief from taskfleet run 01mbabej0a2h9z2ftne38gm019
source_ref: taskfleet:01mbabej0a2h9z2ftne38gm019/year-close-review-fixes
originating_run: 01mbabej0a2h9z2ftne38gm019
originating_run_kind: spinoff
assignee: agent
---

# Year close: settle the review of pull request #51

## Description

# Year close: settle the review of pull request #51

The branch is rebased onto `main`. The maintainer review of PR #51 found gaps that are fixed before the merge, because the second chart edition is never changed after it. Do all of it in this run.

## Acceptance criteria

- [ ] Edition B has an income account "Muut rahoitustuotot" (other financial income, PMA row IS-10d) next to 8000 in number order without colliding with either edition, and the `8010` refusal hint names it. The plan's account list, the edition's hash and every pin are updated. Edition A stays byte-identical. Long-term accounts for loan receivables, D5, D6 and D11 are not added; the data stays easy to extend with them.
- [ ] A false `first_fiscal_year` is refused when the ledger itself shows an earlier fiscal year whose activity is not merely the company's own opening balance at the start; a genuine start, including an opening voucher dated on the last day before the first fiscal year or inside it, still passes, with a warning where refusal is not proven.
- [ ] Entered previous-year figures are compared with the opening balances also when the opening voucher is dated inside the closing year.
- [ ] Period report rows for 4200, 4300 and 8840 under edition B show them on the rows where the year's statements have them. Statements of a year on edition A do not change.
- [ ] An "of which" comparison row larger than, or without, its parent is refused. The other two smaller review points (no long-term/short-term split in entered figures, and a sealed comparison hash mismatch for another reason than a recognised older layout ending silently `sealed`) are recorded as issues if fixing them is not small.
- [ ] Records: commit references in `issues/chart-activate-command/` are corrected to commits that exist on the branch, and `issues/bundled-chart-edition-activation` is set to its true implemented state (removing its plan as the plan itself asks).
- [ ] A test proves the month close's wrong-sign balance notices work for a fiscal year on edition B.
- [ ] The ordinary path works: a made-up home on edition B, a dividend on current assets booked to the new account, year closed with entered previous-year figures; the statements show it on IS-10d.
- [ ] User guide (fi/en), `--help`, error catalogue, bundled skills and `CHANGELOG.md` match the behaviour; `scripts/ci-local.sh` and `scripts/check-user-guide.sh` are green; final diff reviewed with GPT-6.3 Astra and assessed findings stored beside the issue; `result.md` records decisions and verification and the issue is closed.
