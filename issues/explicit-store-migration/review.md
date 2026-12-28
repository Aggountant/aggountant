# Focused review: explicit store migration

Snapshot: originally committed branch `b3fcf21..4e5f385` for the two finder
calls, and `b3fcf21..464844f` plus the full diff for the same-thread
continuation; the continuation finding F3 was fixed in `be19358`. The branch
was later rebased onto `feature/voucher-model`; the same commits are
`d1667aa..7b6b718` (fixes `98bcacd`, `b8b0729`, `ce972bc`, `17467bb`).

Model: `gpt-6-astra` (GPT-6.3 Astra), three native calls through
`review-quality.py`:

- finder `f7276a416c77484ba12849437a4ac472` (a concurrent background call of
  the same prompt; its output was recovered from the native event log and
  accounted for),
- finder `1f4baf4965da4131995b47d76b951bc8`,
- continuation `57a95788334343628663410f8696b3cc`, answering the context request
  with the actual diff and checking the two fixes.

No separate verifier was called: every candidate was settled by local evidence
and a focused test before or after the call. Model assessment receipt
`2026-12-28-llm-review-explicit-store-migration` was verified for all three
call IDs.

Scope: library and CLI opening/refusal paths on an old store, non-mutating WAL
inspection, backup and restore of the whole home, transactional migration with
foreign keys off and chain verification before the version stamp, table
rebuild support, dry-run reporting of unfinished runs and unresolved
submissions, newer-store refusal, and guide/help/error-code consistency.

## F1 — Must-fix: library refusal paths could modify the old home

Confirmed, high confidence. At `crates/ledger/src/store/sqlite_fiscal.rs` the
first implementation queried `user_version` on a live read/write connection in
`SqliteFiscalStore::open` and on an ordinary read-only connection in
`open_read_only`. A committed WAL left by a crashed process could be
checkpointed or receive sidecars merely by opening and closing the live store,
so a refusal could change files despite saying nothing was changed. The CLI
preflight did not protect library callers.

Local evidence: a new regression in
`crates/ledger/tests/it/store_migration.rs` creates a v8 home with committed
WAL frames and no other SQLite connection, snapshots lengths, timestamps and
bytes, calls both `Ledger::open` and `Ledger::voucher_proposal_context`, and
asserts the homes are byte- and metadata-identical. Fix `98bcacd` moved one
non-mutating inspection implementation (`crates/ledger/src/store/read_only.rs`)
into the ledger, used it before every live open, and made doctor reuse it. The
continuation confirmed the fix against the diff. The final local gate then
exposed a concurrent-writer race in that preflight: when another command changed
the home while it read, it returned `Changed` to an ordinary open. `17467bb`
falls through to the live open's version check on that race (read-only opens
retain the live check too); the five concurrent seal/reopen tests were repeated
green. This was a local gate finding, not a review finding.

## F2 — Should-fix: unresolved run-journal submissions were omitted from the dry run

Confirmed, high confidence. `unresolved_submissions()` in
`crates/cli/src/home.rs` read only the outbox, while existing process
classification treats a legacy receiptless-success filing (`MALFORMED…`,
`HTTP_2…`) or an interrupted dispatch recorded only in a run journal as
`OutcomeUnknown`. A home with such a journal and no unknown outbox attempt
showed only a run summary, not the potentially accepted submission.

Local evidence: `unresolved_submissions_names_a_legacy_receiptless_success` in
`crates/process/src/file_vat/tests.rs` reproduces both legacy journal shapes
and checks the run id, effect key, code and reconcile command through the new
`ProcessEngine::unresolved_submissions`, which reuses
`journal_authority_outcome`. Fix `b8b0729` includes those rows in the dry-run
and text output beside outbox attempts. The continuation confirmed it.

## F3 — Should-fix: a pre-created empty fiscal file was treated as needing migration

Confirmed, high confidence. Found by the continuation in the new preflight:
`refuse_unless_openable` rejected `user_version == 0` even with no application
tables, although the existing fresh-store rule allows `init` to initialize
that state. A pre-created or interrupted empty `fiscal.sqlite` therefore got
`STORE_MIGRATION_REQUIRED`, whose suggested backup could not verify a missing
`vouchers` table.

Local evidence: unit test
`an_existing_empty_fiscal_file_initializes_as_fresh` creates an empty database
file and checks `SqliteFiscalStore::open` stamps schema v9 and creates the
`vouchers` table. Fix `ce972bc` allows the fresh empty case through the
write-open preflight while keeping the read-only refusal.

## Unresolved and dropped findings

None. Both finder calls requested the committed diff, which was supplied to the
same-thread continuation; no other concrete candidate was raised and none was
dropped. The continuation did not run builds or tests; local tests settled its
finding and all fixes.

## Coverage and simplicity

The review covered the changed ledger opening and migration modules, the CLI
home/doctor command, process unresolved-submission classification, tests and
guide. The landed code keeps one SQLite inspection implementation shared by
doctor and the library, one migration transaction and one verification hook;
the test-only rebuilding step exercises SQLite's twelve-step procedure without
adding a production schema version. Out of scope as stated in the issue: live
concurrent writers, a general backup command, and PII store migration policy
(which remains its existing lazy migration).
