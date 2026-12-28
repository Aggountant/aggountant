# Result: explicit store migration with a verified backup

Implemented the full issue. A newer binary no longer migrates `fiscal.sqlite`
inside an ordinary open; `aggountant home migrate --dry-run` reports pending
schema steps, unfinished runs and unresolved submissions without writing, and
`home migrate --apply` backs up and verifies the whole home before migrating
in one transaction. The migration framework now supports table-rebuilding
steps with foreign keys off, one transaction, foreign-key and voucher-chain
verification before the version stamp. No new store version is introduced.

## What changed

- **Ledger migration framework** (`crates/ledger/src/store/migrations.rs`):
  migration steps carry a description and rebuild flag; pending steps are
  planned from `user_version`; `apply` runs all pending SQL in one
  `BEGIN IMMEDIATE` transaction, checks foreign keys and a store verification
  hook, stamps `user_version` last and commits. Failures and uncommitted
  disconnects roll back to the old store.
- **Explicit open and migration paths** (`sqlite_fiscal.rs`, `lib.rs`): normal
  opens, read-only opens and the voucher proposal context refuse an older store
  with `STORE_MIGRATION_REQUIRED`, naming `home migrate --dry-run` and
  `--apply`; a newer store is refused as before. A fresh empty store
  initializes on `init`; a pre-created empty file also initializes.
  `SqliteFiscalStore`/`Ledger` expose the plan, backup path choice, backup and
  explicit migration; the backup includes the whole home, uses SQLite's online
  backup API for `fiscal.sqlite`, `masterdata/pii.sqlite` and
  `integration/outbox/outbox.db`, copies run state, artifacts, master data,
  hidden files and git state, and verifies every SQLite copy (integrity, foreign
  keys, version, table counts, schema-independent fiscal chain) and the file
  manifest before promoting the staged directory.
- **Shared non-mutating inspection** (`crates/ledger/src/store/read_only.rs`,
  `doctor` and library openers): one implementation opens an immutable
  read-only connection when no WAL/journal exists and a private copy outside the
  home otherwise. Doctor and the library opening/refusal paths both use it, so
  an old home is not checkpointed or given sidecars by a read command.
- **CLI `home migrate`** (`crates/cli/src/home.rs`): `--dry-run` and `--apply`
  are required modes; optional `--backup-dir` must be an existing directory
  outside the home. Output names pending steps, backup contents/destination,
  unfinished runs by id, unresolved outbox attempts and run-journal unresolved
  filings; apply reports the verified backup path and is idempotent.
  `existing_home` refuses an older store for every other command; `doctor`
  reports the migration with that command. Error codes
  `STORE_MIGRATION_REQUIRED`, `BACKUP_FAILED`, `BACKUP_UNVERIFIED` and
  `STORE_MIGRATION_FAILED` are in both guide tables.
- **Tests**: ledger unit tests for the migration framework (single transaction,
  FK check, verification hook before version stamp, test-only rebuild step,
  failure rollback and retry), ledger integration tests for old-store refusal,
  whole-home backup, uncheckpointed-WAL backup/restore and stale partial
  backup, process test for legacy receiptless filing journals, and CLI tests
  for byte-unchanged read commands, dry-run report, apply/idempotency, backup
  directory refusal, failed migration rollback/backup retention and doctor/newer
  store behavior.
- **Documentation**: `docs/user/{fi,en}/tasks/{upgrade,back-up-and-restore}.md`,
  `concepts/company-home.md`, `reference/{commands,error-codes,status}.md`,
  `troubleshooting.md`, `CHANGELOG.md` and the `aggountant-init` skill prose.

## Decisions for later review

- **Command surface:** `aggountant home migrate --dry-run|--apply
  [--backup-dir DIR]` under the existing `home` group. Alternatives considered:
  a top-level `migrate` or `store migrate`. Chosen because the command maintains
  an existing company home alongside `home upgrade`, and avoids confusion with
  `run migrate`.
- **Fiscal store only for explicit migration:** PII masterdata keeps its
  existing lazy open-time migration and reference masterdata keeps `home
  upgrade`. The issue and file scope name the fiscal store; changing PII would
  alter existing behaviour tested for homes without claims. The home backup
  still copies the PII and outbox stores safely through the same SQLite API.
- **Backup destination:** a required `--backup-dir` versus an automatic sibling
  default; chosen default sibling `<home>-backup-v<from>-to-v<to>` with next
  free suffix (including `.partial` left by a crash), plus optional existing
  `--backup-dir` outside the home. This satisfies "backs up before migrating"
  without an extra approval step and refuses paths inside the home.
- **Backup verification:** SQLite backup copies are opened read-only and check
  integrity, foreign keys, schema version and table row counts; the fiscal copy
  also checks its voucher chain using only columns present in every schema
  version, because current verification cannot read an older schema. Non-store
  files are verified by path, kind, size and symlink target; content is copied
  by `fs::copy`. Alternatively the backup could be a raw directory copy with
  sidecars, but that would not reliably include uncommitted WAL content.
- **Failure reporting and stages:** errors carry distinct codes and CLI
  `details.stage` values `inspect`, `backup`, `verify_backup`, `migrate`;
  staged backups use `<destination>.partial` and are promoted only after
  verification. The verified backup is kept if migration rolls back.
  Transaction version stamping moved from after each step to once after all
  steps, FK checks and chain verification, so "version last" holds literally.
- **Refusal scope:** `existing_home` checks the fiscal version for every other
  home command (including `home upgrade`), while `doctor`, `home migrate`,
  `init` and home-less meta commands remain available. Alternatives: check only
  in `Ledger::open`, which would let journal-only commands run on an old home.
- **Unresolved submissions:** the dry run reports both outbox attempts whose
  latest attempt is in-flight/unknown and run-journal filings classified by the
  process engine's existing `journal_authority_outcome` (including terminal
  runs and legacy `MALFORMED`/`HTTP_2xx` rejections), rather than adding a new
  classification list.
- **Fresh empty fiscal file:** a `user_version == 0` database with no tables is
  allowed through write-open (initializing as fresh), while read-only opens keep
  refusing it as needing migration. This restores the documented fresh-store
  exception after review finding F3.
- **Concurrent writer during preflight:** when the non-mutating inspection sees
  the home change while it reads (another command writing), it falls through to
  the live open's own version check rather than refusing a current store; an
  idle old home is still refused before any live connection. The final gate's
  concurrent seal tests identified the race; fixed in `17467bb` and verified by
  repeating those five tests.
- **Unrelated toolchain lint:** stable Clippy 1.101 initially flagged
  `manual_range_patterns` in `crates/model/src/newtype.rs` on the branch base;
  the branch carried a one-line fix, and after rebasing onto the updated
  `feature/voucher-model` source branch that equivalent change was already
  there, so the final diff carries no model change.

## Review

One focused review by `gpt-6-astra` (two concurrent finder calls of the same
prompt, both recovered and logged, plus one same-thread continuation with the
exact diff) and local adjudication. Findings F1 (library refusal could touch an
old home's WAL), F2 (legacy run-journal unresolved submissions omitted) and F3
(pre-created empty fiscal file refused) were confirmed locally and fixed in
`98bcacd`, `b8b0729`, `ce972bc`; the final gate then exposed the concurrent
writer race fixed in `17467bb`; see [review.md](review.md) and
[assessment.md](assessment.md). Assessment receipt
`2026-12-28-llm-review-explicit-store-migration` verified for all three call
IDs. No independent verifier was called; local snapshot and unit tests settled
all three findings.

## How it was verified

- `scripts/ci-local.sh` passed on Linux with `CARGO_TARGET_DIR` under
  `history/` (exit 0 after all fixes including `17467bb`, and again after
  rebasing onto the `feature/voucher-model` tip): fmt, Clippy `-D warnings`,
  cargo-deny, stable and Rust 1.89.0 builds and full workspace tests, and the
  user-guide check (bilingual links, site build, practice month).
- `bash scripts/check-user-guide.sh` also passed separately: 41 page pairs,
  site build and practice month.
- New focused tests: ledger unit migration tests (including table rebuild,
  FK violation rollback, verifier failure rollback, dropped transaction);
  `crates/ledger/tests/it/store_migration.rs` (byte/metadata snapshot around
  WAL-home refusals, whole-home backup contents, uncheckpointed-WAL restore,
  stale partial, backup path inside home); `store_migration_cli.rs` (read
  commands leave an old home unchanged, dry-run names runs/submissions,
  apply/idempotent, failed migration rollback and retry, doctor/newer store);
  `unresolved_submissions_names_a_legacy_receiptless_success` in process.
- No authority service or real company home was contacted or used; all
  fixtures are synthetic Esimerkki Oy material.

## What was not done or is not covered

- No new store schema version; the rebuilding step is test-only as specified.
- No general backup command beyond the migration's pre-backup; restoring a
  migration backup is documented and tested by copying the backup directory and
  migrating the restored home, not by an automatic restore command.
- Concurrent writers during backup/migration are not handled beyond the
  existing single-user assumption; the inspection detects changed file stamps
  and backup verification fails safe if copies disagree.
- WAL/journal inspection temporary copies are cleaned on normal exit and on
  caught failures; a process killed mid-copy can leave a private temporary
  directory outside the home, matching the existing `doctor` behaviour tracked
  in `immoderately-lacking-hall`.
- Review and gate tooling notes: two early wrapper invocations had malformed
  arguments and made no model call; the overlapping background finder call's
  output was recovered from the native event log and accounted for. One
  intermediate `ci-local.sh` run after the rebase failed in the unrelated
  `aggountant-vero-vat-api-mock` service tests with `EAGAIN` (temporary
  resource shortage under host load); rerunning that crate and then the full
  script passed. All required review and gate steps completed; no required
  step is incomplete.

## Acceptance criteria

- [x] A read command leaves an old home byte for byte unchanged.
- [x] A crash at each stage (backup, during the step, before commit) leaves a
  home that opens with the old version or can be migrated again.
- [x] A backup taken while the WAL has uncheckpointed content restores to the
  same books, and the restore is tested.
- [x] Unfinished runs and unresolved submissions are named in the dry run.
- [x] The guide (fi, en) covers upgrading and restoring.
