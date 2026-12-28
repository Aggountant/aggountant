# Focused review — voucher-journal-store (R2)

- **Finder:** `gpt-6-astra` (consult-llm role `finder`, call `e6ec6b2e9e2e4bfdbb03494847a1ffb9`, attempt `ceb0242744174297808064e89ffba881`).
- **Verifier:** none called; the focused review is routine one-finder, and each confirmed finding was settled locally by reading the cited code and adding a regression test (all listed below). The stronger independent Opus review of the writer and verifier is a separate required step.
- **Snapshot reviewed:** originally branch commits `f1fc16d` and `e29da4b` against base `9e90141`; diff stored in `history/voucher-journal-store.diff` (7 233 lines). After rebasing onto `feature/voucher-model` the same commits are `14f6326` and `687b71d` against base `360c829`; the rebase resolved only a test merge in `monthly_reports.rs`, so the reviewed code is unchanged. The finder read the diff, `issues/voucher-journal-store/plan.md`, the slice item and the epic plan; it ran no builds or tests.
- **Risk / gate:** production bookkeeping data integrity: the journal decides whether books can be silently wrong or lose committed changes at a crash. Findings were checked against the actual code and the repository tests before adjudication.
- **Fixes:** all seven confirmed findings were fixed in `ff2ec25` (originally `6de2d7a`); each has a focused regression test or local check noted below.

## Confirmed findings

### C1 — A subsequent write could destroy pending checkpoint recovery (must-fix)

- **Location:** `crates/ledger/src/store/voucher_journal.rs` — `apply_change` / checkpoint promotion.
- **Claim and evidence:** `apply_change` never recovered an existing pending checkpoint before overwriting it, and promotion errors were ignored. A write that committed but failed promotion left pending N+1; a second write on the same handle could overwrite pending with N+2 and then roll back, leaving DB=N+1, checkpoint=N, pending=N+2 — an unrecoverable disagreement.
- **Local check:** confirmed by reading the writer sequence and reproduced with the failpoint test `a_second_write_recovers_a_failed_checkpoint_publication_first` (crash point 3, then point 2 on one handle).
- **Impact:** an acknowledged committed change could become unopenable after a later failed write.
- **Fix:** every writer/refusal path now runs `recover_checkpoint` before opening a transaction; promotion errors propagate; pending is kept until the trusted checkpoint is durably published. Regression test passes.

### C2 — Directory fsync failures were silently ignored (must-fix)

- **Location:** `crates/ledger/src/store/voucher_journal.rs` — `write_checkpoint_atomic`, `sync_dir`, `promote_checkpoint`.
- **Claim and evidence:** `sync_dir` discarded directory open and `sync_all` errors, so a failed pre-commit checkpoint publication could still commit SQLite data without a durable pending/trusted checkpoint.
- **Local check:** confirmed by reading `sync_dir` and its callers; the plan requires temp-file + fsync + rename + directory fsync and rollback on pre-commit failure.
- **Impact:** a system crash after a committed write could leave committed data without recoverable checkpoint publication, making the home fail closed.
- **Fix:** `sync_dir` returns `Result`; `write_checkpoint_atomic` propagates failures (pre-commit failure rolls back); promotion writes and fsyncs the new checkpoint while keeping the durable pending file until success. Regression coverage: checkpoint crash tests and the C1 scenario.

### C3 — Existing rejection paths invalidated journal checkpoints (must-fix)

- **Location:** `crates/ledger/src/lib.rs` period/year/attribution paths; `crates/ledger/src/store/sqlite_fiscal.rs` `record_rejection` and legacy mutations.
- **Claim and evidence:** period-transition and other legacy refusal paths still appended rejections directly and committed without publishing the journal checkpoint. Calling `begin_close` twice on a journal home would advance the rejection log past the trusted checkpoint and make verification/reopen fail.
- **Local check:** confirmed by tracing `transition_period`, `transition_fiscal_year`, `define_fiscal_year`, `attribute_adjustment`, `commit_bank_batch`, `record_rejection` and the journal verification path.
- **Impact:** ordinary refusals could poison a journal home.
- **Fix:** unmigrated legacy mutations on a journal home refuse with `JOURNAL_NOT_ENABLED` before writing; shared `record_rejection` is checkpoint-aware. Regression test `unmigrated_legacy_mutations_refuse_on_a_journal_home_without_poisoning_it` passes and verifies the journal afterward.

### C4 — Journal verification stopped verifying period/year state (must-fix)

- **Location:** `crates/ledger/src/store/journal_verifier.rs` — verification/replay; `crates/ledger/src/lib.rs` verification dispatch.
- **Claim and evidence:** the new verifier checked referenced transition hash columns only; it did not recompute/fold the existing period, fiscal-year or attribution chains, and the journal branch bypassed the legacy checks. A materialized period row changed to `Open` without changing its transition log passed verification.
- **Local check:** confirmed by reading the verifier and comparing against `verify_periods`/`verify_fiscal_years`/`verify_attributions`; the new regression test `vat_corrections_are_creation_only_and_period_state_is_verified` tampers the materialized period row and expects `HASH_CHAIN_BROKEN`.
- **Impact:** a tampered period state could pass verification and let later writes treat a closed period as open.
- **Fix:** the independent verifier now recomputes and folds period transitions, fiscal-year transitions and attributions against materialized rows, reports their counts through `VerifyReport`, and uses header-bound verified period/year prefixes during replay to check posting/VAT gates against the state at each changeset. Regression test passes.

### C5 — Mutation paths inherited the creation-only VAT-correction exception (must-fix)

- **Location:** `crates/ledger/src/store/voucher_journal.rs` revise/void/restore; `crates/ledger/src/store/journal_verifier.rs` replay.
- **Claim and evidence:** revise, void and restore reused `posting_gate_refusal`, whose `corrects_vat_period` branch treats a sealed, filed period as permission to create a correction. A later-period VAT correction could therefore be revised, have its VAT attribution removed, or be voided while its filed target was sealed.
- **Local check:** confirmed by reading all three writer paths and the shared gate; the new test creates a filing transition, creates a VAT correction, and checks revise/void refusals with `VOUCHER_STATE_CONFLICT`.
- **Impact:** figures in a filed target period's return could change through an existing correction without a replacement return.
- **Fix:** the creation-only exception is enforced at create only; revise, void and restore refuse existing or newly introduced VAT-period corrections, and the verifier replays the same guard. Regression test passes.

### C6 — Exact retries depended on the current chart (should-fix)

- **Location:** `crates/ledger/src/lib.rs` create/revise request path; `crates/ledger/src/store/voucher_journal.rs` intent digest.
- **Claim and evidence:** public requests did not carry a chart version, but the writer resolved the active chart on every invocation and included it in the intent digest. Retrying an accepted request after switching chart editions changed the digest and was refused as ID reuse instead of replaying.
- **Local check:** confirmed by reading `intent_value` and the Ledger request methods; unit test `intent_digest_does_not_depend_on_resolved_chart_version` now asserts the digest is invariant to resolved chart version.
- **Impact:** an already-completed operation became unrecoverable through its documented retry if masterdata changed in between.
- **Fix:** the intent digest covers caller-supplied intent (kind, actor, principal, reason, target/bases, draft, keys, producer, policy); the accepted content still binds the resolved chart version. Regression test passes.

### C7 — The compatibility ordinal escaped as a real voucher number (must-fix)

- **Location:** `crates/ledger/src/store/voucher_journal.rs` compatibility bridge; `crates/ledger/src/journal_export.rs`; `crates/ledger/src/reports.rs`; `crates/ledger/src/snapshot.rs`.
- **Claim and evidence:** the report bridge assigned dense live ordinals to legacy bodies; `export_journal` returned them as `JournalTransaction.voucher_number` and rendered `(n)` / `voucher:n`. Voiding voucher A shifted B from 2 to 1, presenting an unconfirmed ordinal as a permanent number and changing references between snapshots.
- **Local check:** confirmed by reading `load_mapped_snapshot`, `export_journal` and `render_hledger`; new test `export_and_report_use_stable_journal_ids_not_shifted_ordinals` creates A and B, exports, voids A, exports again, and checks stable IDs and absence of fake numeric codes in hledger and HTML report output.
- **Impact:** exports/reports identify different vouchers across snapshots despite R2 having no final numbers.
- **Fix:** the bridge now exposes `voucher_id` on journal export/report rows, sets the legacy numeric field to 0 on gate-on homes, and renders/prints the stable ID instead of `#n` / `voucher:n`; gate-off output is unchanged (`voucher_id` omitted). Regression test passes.

## Dropped candidates

None: 7 candidates were examined and all 7 were confirmed locally and fixed.
The finder's report was complete and no second-model verification call was needed for
this routine finding set; the separate Opus review of the writer and verifier is
recorded in `review-opus.md`.

## Coverage and residual uncertainty

Read: the full diff against original base `9e90141`, `issues/voucher-journal-store/plan.md`,
the slice item and relevant epic plan sections, plus callers in `lib.rs`,
`sqlite_fiscal.rs`, `journal_export.rs`, `reports.rs` and the ledger tests.
Verified locally after fixes: `voucher_journal` unit and integration tests,
`journal_crash_tests`, `review_fix_tests`, and the full `aggountant-ledger` test
suite; `scripts/ci-local.sh` is run separately as the final gate.
Outside scope: R3-R8 seams (number assignment at close, bank facts, process
references, consumer format versioning, user commands, real-home migration) are
left to their slices as the issue requires; this review treats their absence as
deliberate. No unresolved uncertainty affecting R2 correctness remained after the
fixes.
