# Assessment — voucher-edit-process-output (R5a) independent review

- **Source review:** `issues/voucher-edit-process-output/review-opus.md`
- **Head assessed:** `d68ca14`; findings fixed in `0e0123e`.
- **Generated:** 2026-12-28T20:45:00Z

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| V1 | A receipt returned with Unmatch can never leave pending and blocks the year close | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX |
| V2 | Correcting reverse charge to domestic VAT changes the debt without a statement | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| V3 | A matched receipt with a bank link cannot be removed and the refusals point at each other | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| V4 | Gate-off process-file reads began probing the fiscal store | CONFIRMED | RARE | IMPROVES | MINOR | HIGH | FIX |

FIX: 4   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- V1: Confirmed; releases apply once per changeset, discard sticks, re-hunt approve refuses before recording, and close-year sees decided candidates.
- V2: Confirmed; payable comparison uses expansion source amounts and treats an incomparable mixed draft as changed.
- V3: Confirmed; bank dismissal accepts Unmatch/Discard/Settle dispositions and releases in the same changeset.
- V4: Confirmed; gate-off process reads no longer fail on an unreadable fiscal store because reconciliation is a no-op outside a readable journal home.
