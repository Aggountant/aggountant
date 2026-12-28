# Assessment — voucher-number-at-close (R3) independent Opus review

- **Source review:** `issues/voucher-number-at-close/review-opus.md`
- **Head assessed:** `2a85d2d` (after the independent-review fixes)
- **Generated:** 2026-12-28T12:23:52Z

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Any unrelated journal write invalidated an open close approval | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| F2 | The stale-approval recovery changed behaviour on gate-off homes | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F3 | Per-voucher previews could name a period that cannot be closed | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| F4 | seal_period assigned permanent numbers without an approval | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | MED | FIX |
| F5 | The journal close gate displayed creation ranks as voucher numbers | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |

FIX: 5   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1 (crates/process/src/close_period.rs:content_hash): Confirmed in content hash path; process test journal_close_gate_ignores_unrelated_posting_and_hides_bridge_numbers passes.
- F2 (crates/process/src/lib.rs:answer_seam): Confirmed in answer_seam; legacy_approved_crash_still_refuses_reject_and_resume_seals and journal stale tests pass.
- F3 (crates/ledger/src/store/voucher_numbering.rs:membership_period_for_date): Confirmed by Q1 sealed/April preview and reopened Q1/month cases; previews_follow_year_wide_active_coverage passes.
- F4 (crates/ledger/src/lib.rs:seal_period): Confirmed in apply_period_transition_request; journal_seal_period_without_explicit_approval_refuses passes.
- F5 (crates/process/src/close_period.rs:close_period_content_in): Confirmed in close_period_content_in; journal close gate test asserts both None and preview present.
