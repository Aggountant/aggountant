# Assessment — voucher-edit-process-output (R5a) focused review

- **Source review:** `issues/voucher-edit-process-output/review.md`
- **Head assessed:** `0fe3903`; findings fixed in `d68ca14`.
- **Generated:** 2026-12-28T19:45:00Z

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Undo verification does not require released dependencies to be restored | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| F2 | Reconciliation silently drops missing obligation records, hiding close blockers | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX |
| F3 | Dependency-bearing edits break nested undo | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| F4 | Split changes an obligation's amount/counterparty without its required disposition | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F5 | Replay accepts receipt release during edit, despite the void-only rule | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |

FIX: 5   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1: Confirmed; undo now requires every dependency transferred/released by the target to be restored, with a tamper test.
- F2: Confirmed; missing/unreadable process records fail closed with the dependency identifier instead of hiding a close blocker.
- F3: Confirmed; nested undo recognizes the current live representative of the target output slot while still refusing later payments or non-undone edits.
- F4: Confirmed; split requires an explicit Follow or Settle when the selected part changes the obligation amount/currency/counterparty.
- F5: Confirmed; replay checks that receipt releases and `ended` obligations occur only in voids and `settled` only on replacements.
