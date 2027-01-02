# Assessment: year-end integration and dry-run comparison (first review)

Review: [review.md](review.md). Both findings were confirmed locally, fixed in `1782526`, and covered by regression tests.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Opening retained earnings could be cancelled out of the first-year warning | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (fixed in `1782526`) |
| F2 | Offline payroll still selected the bootstrap chart after activation | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (fixed in `1782526`) |

FIX: 2   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

F1: the warning now records the first opening evidence of an earlier result or retained earnings instead of the closing net, and a distribution test keeps the warning naming `2250`.
F2: `voucher_proposal_context` selects the chart of the payment date and validates each new proposal against the chart of its own posting date; an A-base/B-2027 payroll test covers it.
