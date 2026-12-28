# Independent Opus review — voucher-journal-store (R2 writer and verifier)

- **Finder:** `claude-opus-5-6` (consult-llm role `finder`, call `9bb6d97c2a7c4c71846f5583920c5b34`, attempt `8b90f2d62d3349db98022a46b5bd42d5`).
- **Scope:** the independent second review required by the task, limited to the writer (`crates/ledger/src/store/voucher_journal.rs`) and verifier (`crates/ledger/src/store/journal_verifier.rs`), read in full with nearby callers and both plans. The footer of the reply noted it checked callers for the bridge's remaining number paths.
- **Verifier:** none; Opus is the independent second reader. Static review only; it ran no builds or tests.
- **Snapshot reviewed:** originally commit `6de2d7a` (first-review fixes), files attached to the request; after rebasing onto `feature/voucher-model` the same commit is `ff2ec25`, with no change to the writer or verifier.
- **Fixes:** all six confirmed candidates were addressed in `f48b967` (originally `e1d6e1c`) with focused regression tests or direct code checks. The first review's seven findings remain fixed.

## Confirmed findings

### C1 — Blank `principal` accepted, then made the journal permanently unverifiable (must-fix)

- **Location:** `voucher_journal.rs` `validate_meta`; `journal_verifier.rs` header validation.
- **Claim and evidence:** after the first review's principal relaxation, `validate_meta` accepted an empty principal while the verifier still requires a non-empty principal. A create with an empty principal would commit and later `verify_journal`/verified reports would fail permanently.
- **Local check:** confirmed by reading both functions; `validate_meta` lacked the check while verifier required it.
- **Impact:** a valid writer call could produce a permanently unverifiable append-only header.
- **Fix:** restored the non-blank principal validation in `validate_meta`; unit test `blank_header_fields_are_refused_before_writing` checks blank request ID, principal, reason and actor id leave the store unchanged and verifiable.

### C2 — Opening a missing database overwrote the trusted checkpoint (must-fix)

- **Location:** `voucher_journal.rs` `open_or_init_journal`.
- **Claim and evidence:** opening a missing fiscal database created an empty one and wrote `Checkpoint::zero()`, overwriting an existing trusted checkpoint. Total database loss would be reported as empty verified books.
- **Local check:** confirmed by reading the fresh branch; new test `missing_database_with_a_checkpoint_fails_closed_without_overwriting_it` deletes `fiscal.sqlite*` while keeping the checkpoint and expects `HASH_CHAIN_BROKEN` and unchanged checkpoint.
- **Impact:** total truncation/loss of the fiscal database was the one truncation the checkpoint could not detect.
- **Fix:** a fresh open refuses before creating the database/schema if a checkpoint or pending file exists; interrupted init is unaffected because the zero checkpoint is written only after the schema commits. Regression test passes.

### C3 — Recovery raced a writer across the COMMIT/promotion gap (must-fix)

- **Location:** `voucher_journal.rs` checkpoint recovery/promotion and journal open/read paths.
- **Claim and evidence:** recovery on a second connection could run while another connection was between durable pending publication and COMMIT, saw old DB/checkpoint with new pending, deleted the pending file as if rolled back, and then the writer's promotion silently returned success because the pending file was gone. Then DB was ahead of checkpoint with no recovery record. A late promotion could also consume another writer's pending file.
- **Local check:** confirmed by the interleaving in the cited code; `promote_checkpoint` indeed returned `Ok` when pending was missing. New unit test `promotion_requires_the_pending_file_and_the_sidecar_lock_serializes` checks missing pending errors and that a gated open blocks behind the sidecar lock.
- **Impact:** a concurrent command or report could make correct books permanently unopenable.
- **Fix:** a sidecar advisory file lock (`<fiscal.sqlite>.journal-lock`) is held across recovery, COMMIT and promotion by writers, and by opening/verifying readers; `promote_checkpoint` errors when the pending file disappears. The lock file is added to the new-home `.gitignore` pattern. Regression test passes; the crash-boundary matrix still passes.

### C4 — Shifting live ordinals still escaped in other report consumers (should-fix)

- **Location:** `voucher_journal.rs` `load_mapped_snapshot`; consumers `lib.rs` period/year lists, `domain/src/statements.rs`, `domain/src/vat/reconcile.rs`, `process/src/file_vat.rs`, `process/src/close_period.rs`.
- **Claim and evidence:** only `journal_export.rs` and `reports.rs` carried `voucher_id`; other paths still used `VoucherBody::number()` from the live-only ordinal, so voiding voucher A shifted B's number in tase-erittelyt, VAT preview and close content.
- **Local check:** confirmed by reading the bridge and callers; new integration test `bridge_creation_rank_is_stable_for_other_report_consumers` checks another voucher's year-voucher number is unchanged after voiding the first.
- **Impact:** voucher references in those projections could move between snapshots.
- **Fix:** the compatibility bridge now assigns each voucher its permanent creation rank among all registry rows ever created, including void tombstones, so void/restore never moves another reference; report/export surfaces already carry stable IDs and render them. The remaining ID-aware consumer versioning stays R6's explicit task. Regression test passes.

### C5 — Some storage errors were committed as domain refusals (should-fix)

- **Location:** `voucher_journal.rs` error handling in `apply_change`/`build_and_apply_op`.
- **Claim and evidence:** validation and correction-target lookups mapped every error to the domain-refusal rollback flag, so SQLite/masterdata/artifact `Store` failures could append and commit a rejection and advance the checkpoint.
- **Local check:** confirmed by reading the mappings; new unit test `storage_failure_during_target_validation_rolls_back_without_rejection` removes content with foreign keys off and checks rejection count stays zero while the error is `STORE_ERROR`.
- **Impact:** infrastructure failure recorded as a bookkeeping refusal and the corrupt store takes another write.
- **Fix:** `is_storage_failure` classifies `Store`, CAS, chain/corruption, audit/backup and migration errors as rollback; those never append a rejection. Regression test passes.

### C6 — Replay trusted some values the log merely asserted (should-fix)

- **Location:** `journal_verifier.rs` create/revise replay and `check_content_fields`.
- **Claim and evidence:** create took expected `final_no` from the same payload it compared against, and provenance fields (`actor`, `request_hash`, `software_version`, `natural_key`) were compared only between content and payload, never against the header, create keys or previous content. A writer defect that wrote the same wrong value in both row and payload would verify cleanly.
- **Local check:** confirmed by reading both locations; plan says R2 never sets `final_no` and the verifier must check provenance independently.
- **Impact:** a shared writer mistake could pass verification, for example injecting a confirmed number.
- **Fix:** create now expects `final_no: None`; the verifier checks content actor, request digest, software version and natural key against the header/request and (on revise) the previous content's natural key. Note changeset/checkpoint truncation tests continue to pass.

## Dropped candidates

None: all six candidates were confirmed and addressed.

## Coverage and residual uncertainty

Opus read both assigned files in full and traced call sites for checkpoint/open paths and the remaining report consumers. It ran no builds/tests; local regression tests and the full ledger suite verify the fixes. C4's remaining ID-aware format versioning for tase-erittelyt/VAT/close-content outputs is explicitly R6 scope in the epic; R2's bridge now keeps references stable and report/export surfaces already carry stable IDs. No unresolved uncertainty affects R2 data integrity after fixes.
