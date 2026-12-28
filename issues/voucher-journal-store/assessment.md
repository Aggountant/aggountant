# Assessment — voucher-journal-store (R2)

- **Source review:** `history/review-voucher-journal-store.md`
- **Head assessed:** `ff2ec2564b66f60c1d87094db8980e3b65d9bbc5` (originally `6de2d7a7687a4d8d19d3892eef377e16b5494ba2`, rebased onto `feature/voucher-model` with the reviewed code unchanged)
- **Generated:** 2026-12-28T11:11:19Z

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | A subsequent write could destroy pending checkpoint recovery | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F2 | Directory fsync failures were silently ignored | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F3 | Existing rejection paths invalidated journal checkpoints | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| F4 | Journal verification stopped verifying period/year state | CONFIRMED | REGULAR | NEUTRAL | MODERATE | HIGH | FIX (with care) |
| F5 | Mutation paths inherited the creation-only VAT-correction exception | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F6 | Exact retries depended on the current chart | CONFIRMED | RARE | IMPROVES | MINOR | HIGH | FIX |
| F7 | The compatibility ordinal escaped as a real voucher number | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX (with care) |

FIX: 6   FIX (with care): 1   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1 (crates/ledger/src/store/voucher_journal.rs:apply_change): Confirmed by reading apply_change and reproduced with failpoint crash 3 then 2 on one handle; regression test a_second_write_recovers_a_failed_checkpoint_publication_first passes.
- F2 (crates/ledger/src/store/voucher_journal.rs:sync_dir): Confirmed in write_checkpoint_atomic/promote_checkpoint; plan requires directory fsync and rollback on pre-commit failure. Crash tests cover all boundaries after fix.
- F3 (crates/ledger/src/store/sqlite_fiscal.rs:transition_period): Confirmed by tracing transition_period/transition_fiscal_year/define_fiscal_year/attribute_adjustment/commit_bank_batch/record_rejection. Test unmigrated_legacy_mutations_refuse_on_a_journal_home_without_poisoning_it passes.
- F4 (crates/ledger/src/store/journal_verifier.rs:verify_journal): Confirmed by comparing journal_verifier with verify_periods/verify_fiscal_years/verify_attributions; regression test tampers a materialized period row and expects HASH_CHAIN_BROKEN.
- F5 (crates/ledger/src/store/voucher_journal.rs:build_and_apply_op): Confirmed in all three writer paths and verifier replay; new unit test creates a filed-period correction and checks VOUCHER_STATE_CONFLICT on revise/void.
- F6 (crates/ledger/src/store/voucher_journal.rs:JournalInternalChange::intent_value): Confirmed in intent_value and Ledger request methods; unit test intent_digest_does_not_depend_on_resolved_chart_version asserts invariance.
- F7 (crates/ledger/src/journal_export.rs:export_journal): Confirmed in load_mapped_snapshot/export_journal/render_hledger; test export_and_report_use_stable_journal_ids_not_shifted_ordinals checks stable IDs and no fake numeric codes after void.
