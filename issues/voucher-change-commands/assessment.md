# Assessment — voucher-change-commands (R7) focused review

- **Source review:** `issues/voucher-change-commands/review.md`
- **Head assessed:** `9e7e67789b3979eec9f4f3e7369574c9003d6a75`; findings fixed in `95531ee`.
- **Generated:** 2026-12-28T18:35:00Z

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Approval does not bind the previewed book state | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX (with care) |
| F2 | Replayed dry runs calculate a fictitious financial change | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX (with care) |

FIX: 0   FIX (with care): 2   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1: Confirmed; bind the approved hash to the previewed journal head under lock while keeping request idempotency separate, and add a CLI state-drift regression.
- F2: Confirmed; make a replayed dry run report no change against current books and add a replay-after-undo regression.
