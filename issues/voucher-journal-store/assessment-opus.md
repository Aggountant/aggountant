# Assessment — voucher-journal-store (R2) independent Opus review

- **Source review:** `history/review-voucher-journal-store-opus.md`
- **Head assessed:** `f48b967efa0495eaf29aae3e211b08b995d00869` (originally `e1d6e1c82007f41a57b852bd600a5d0a3e9ace69`, rebased onto `feature/voucher-model` with the reviewed code unchanged)
- **Generated:** 2026-12-28T11:18:21Z

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Blank principal accepted then made journal unverifiable | CONFIRMED | RARE | IMPROVES | MINOR | HIGH | FIX |
| F2 | Opening a missing database overwrote the trusted checkpoint | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F3 | Checkpoint recovery raced a writer across commit and promotion | CONFIRMED | OCCASIONAL | NEUTRAL | MODERATE | HIGH | FIX (with care) |
| F4 | Shifting live ordinals still escaped in other report consumers | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX (with care) |
| F5 | Some storage errors were committed as domain refusals | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F6 | Replay trusted values the log merely asserted | CONFIRMED | RARE | IMPROVES | MINOR | MED | FIX |

FIX: 4   FIX (with care): 2   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1 (crates/ledger/src/store/voucher_journal.rs:validate_meta): Confirmed reading validate_meta and verifier header validation; blank_header_fields_are_refused_before_writing passes.
- F2 (crates/ledger/src/store/voucher_journal.rs:open_or_init_journal): Confirmed in the version 0/tables 0 branch; missing_database_with_a_checkpoint_fails_closed_without_overwriting_it passes.
- F3 (crates/ledger/src/store/voucher_journal.rs:recover_checkpoint): Confirmed by the stated interleaving and silent Ok in promote_checkpoint; promotion_requires_the_pending_file_and_the_sidecar_lock_serializes and crash-boundary tests pass.
- F4 (crates/ledger/src/store/voucher_journal.rs:load_mapped_snapshot): Confirmed reading bridge and callers; bridge_creation_rank_is_stable_for_other_report_consumers passes with permanent creation rank including tombstones.
- F5 (crates/ledger/src/store/voucher_journal.rs:build_and_apply_op): Confirmed in error mappings; storage_failure_during_target_validation_rolls_back_without_rejection passes.
- F6 (crates/ledger/src/store/journal_verifier.rs:replay_all): Confirmed in create/revise replay; verifier now checks final_no None and provenance independently, existing tamper/truncation tests pass.
