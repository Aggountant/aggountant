# Assessment: VAT status before first dispatch

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Document how to continue after approval but before dispatch[^f1] | CONFIRMED | RARE | IMPROVES | NONE | HIGH | FIX — documented in both guides |
| F2 | Pending external replacement may still be invisible[^f2] | UNABLE_TO_VERIFY | — | — | — | LOW | DROP (Rule 1a: no authority evidence of the response combination) |

FIX: 1 · FIX (with care): 0 · SPIN-OFF: 0 · DISCUSS: 0 · DROP: 1

No confirmed data-integrity findings remain. The only fix from review is to show the recovery command for a still-Planned proposal. The potential pending-return response is covered by the existing visibility caveat; it does not justify changing the shared fileability rule without actual evidence.

[^f1]: `review.md`, F1. The CLI's generic resume does not dispatch a Planned VAT submission. The explicit `approve-filing` retry does, and exercises the same journal state that a read failure leaves.
[^f2]: `review.md`, F2. The public overview lists the operations but does not document this interaction; the developer portal requires sign-in. No endpoint was called.
