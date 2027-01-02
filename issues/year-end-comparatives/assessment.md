# Assessment: year-end comparatives

Review: [review.md](review.md). Every finding was confirmed locally and fixed in
this branch; the final finder call on the rebased tree returned no findings.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | [Entered comparison dates need not immediately precede the closing year](review.md#finding-f1--entered-comparison-dates-need-not-immediately-precede-the-closing-year) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (rule 5): fixed in this branch with a regression test. |
| F2 | [Rows appearing in only one year had no explicit counterpart](review.md#finding-f2--rows-appearing-in-only-one-year-had-no-explicit-counterpart) | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX (rule 5): fixed in this branch with a regression test. |
| F3 | [A memo row cleared its parent subtotal marker](review.md#finding-f3--a-memo-row-cleared-its-parent-subtotal-marker) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (rule 5): fixed in this branch with a regression test. |
| F4 | [Entered dates could contradict a defined shorter previous year](review.md#finding-f4--entered-dates-could-contradict-a-defined-shorter-previous-year) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (rule 5): fixed in this branch with a regression test. |
| F5 | [Valid adopted memo disclosures were rejected against opening balances](review.md#finding-f5--valid-adopted-memo-disclosures-were-rejected-against-opening-balances) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (rule 5): fixed in this branch with a regression test. |
| F6 | [Approved zero rows disappeared from the next comparison](review.md#finding-f6--approved-zero-rows-disappeared-from-the-next-comparison) | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX (rule 5): fixed in this branch with a regression test. |

FIX: 6   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

## Fixes recorded here

- **F1 and F4 — date checks.** Entered comparison dates must match the previous
  year the fiscal calendar defines and end the day before the closing year
  starts; external dates remain allowed when the calendar cannot establish a
  prior year. Both are pinned in `close_year.rs` tests.
- **F2 and F6 — explicit row counterparts.** Both row sets are aligned in pinned
  layout order with zero counterparts; zero rows carry no maturity split, and
  approved zero rows from the hash-verified archive or run state are kept when
  the next close recomputes the previous year. The tests cover both directions
  and a third close.
- **F3 — memo parent subtotal.** A memo child still marks its parent as a
  subtotal without adding to it, and statements without a comparison keep their
  exact bytes and hash.
- **F5 — memo disclosures accepted.** Non-additive memo rows are accepted in an
  entered comparison without being compared to ledger opening accounts.

No finding survived unfixed, and no follow-up issue is staged. The source review
is `review.md` beside the issue.
