---
created: 2027-01-02
updated: 2027-01-02
type: bug
status: fixed
priority: high
provenance: other
provenance_detail: task brief from taskfleet run 01mbabej0a2h9z2ftne38gm019
source_ref: taskfleet:01mbabej0a2h9z2ftne38gm019/year-close-review-fixes
originating_run: 01mbabej0a2h9z2ftne38gm019
originating_run_kind: spinoff
assignee: agent
closed: 2027-01-02
closed_by: agent
---

# Year close: settle the review of pull request #51

## Description

The branch is rebased onto `main`. The maintainer review of PR #51 found gaps that are fixed before the merge, because the second chart edition is never changed after it. The maintainer then extended the scope to add the long-term accounts before the edition is frozen. All of it is done in this run.

## Acceptance criteria

- [x] Edition B has an income account "Muut rahoitustuotot" (other financial income, PMA row IS-10d) next to 8000 in number order without colliding with either edition, and the `8010` refusal hint names it. Edition B also has one long-term account for B.II.4 loan receivables, D5 advances received and D6 trade payables, in the long-term part of each row; the other liabilities row already had a long-term account (2560) so no second one was added, and this is recorded in result.md. The plan's account list, the edition's hash and every pin are updated. Edition A stays byte-identical.
- [x] A false `first_fiscal_year` is refused when the ledger itself shows an earlier fiscal year whose activity is not merely the company's own opening balance at the start; a genuine start, including an opening voucher dated on the last day before the first fiscal year or inside it, still passes, with a warning where refusal is not proven.
- [x] Entered previous-year figures are compared with the opening balances also when the opening voucher is dated inside the closing year, without folding later same-day transactions into the opening.
- [x] Period report rows for 4200, 4300 and 8840 under edition B show them on the rows where the year's statements have them. Statements of a year on edition A do not change.
- [x] An "of which" comparison row without its parent is refused, and a non-financial "of which" row larger than its parent is refused. The other two smaller review points (no long-term/short-term split in entered figures, and a sealed comparison hash mismatch for another reason than a recognised older layout ending silently `sealed`) are recorded as issues (`entered-comparison-maturity-split`, `sealed-comparison-unrecognised-hash`).
- [x] Records: commit references in `issues/chart-activate-command/` are corrected to commits that exist on the branch, and `issues/bundled-chart-edition-activation` is set to its true implemented state (removing its plan as the plan itself asks).
- [x] A test proves the month close's wrong-sign balance notices work for a fiscal year on edition B.
- [x] The ordinary path works: a made-up home on edition B, a dividend on current assets booked to the new account, year closed with entered previous-year figures; the statements show it on IS-10d.
- [x] Each new long-term account is posted alone in a test checking kind, side, row, long-term split and the maturity notice's long-term list; the numbers and names are in result.md under "Decisions for later review".
- [x] User guide (fi/en), `--help`, error catalogue, bundled skills and `CHANGELOG.md` match the behaviour; `scripts/ci-local.sh` and `scripts/check-user-guide.sh` are green; final diff reviewed with GPT-6.3 Astra and assessed findings stored beside the issue; `result.md` records decisions and verification and the issue is closed.

## Resolution

### 2027-01-02T05:28:57Z · @agent

Implemented all review fixes and the scope-change chart edition accounts; full local gate green after the review fixes, review and assessment stored beside the issue; see result.md.
