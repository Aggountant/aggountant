# Assessment — voucher-number-at-close (R3)

- **Source review:** `issues/voucher-number-at-close/review.md`
- **Head assessed:** `ed4b3c7` (the first-review fixes; original implementation snapshot `0392a18`)
- **Generated:** 2026-12-28T12:19:26Z

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Historical posting gates could use a stale transition boundary | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| F2 | Process sealing replaced the checked approval image with a fresh one | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F3 | A stale approval after a crash left the close unrecoverably answered | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F4 | An inactive month row split an active quarter preview ranking | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F5 | Close replay did not validate predecessor ownership | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |

FIX: 5   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1 (crates/ledger/src/store/journal_numbering_verifier.rs:verify_numbering): Confirmed in replay_all/numbering replay; exact period_head check added and verifier_rejects_a_stale_period_head_on_a_voucher_changeset passes.
- F2 (crates/process/src/lib.rs:run_seal): Confirmed by tracing the two reads in run_seal; preview now carries approval from the same read and run_seal binds it with content hash.
- F3 (crates/process/src/lib.rs:answer_seam): Confirmed in answer_seam/resume; process test a_stale_approved_journal_close_can_be_rejected_and_refreshed passes.
- F4 (crates/ledger/src/store/voucher_numbering.rs:membership_period_for_date): Confirmed with rejected January then closing Q1; preview_uses_active_quarter_not_an_inactive_month_remnant passes.
- F5 (crates/ledger/src/store/journal_numbering_verifier.rs:verify_numbering): Confirmed in numbering replay; verifier_rejects_a_close_that_changes_the_owning_run passes.
