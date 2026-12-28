---
created: 2026-12-28
updated: 2026-12-28
type: improvement
status: done
priority: high
lane: voucher-model
lane_seq: 20
collision: [crates/ledger]
preparation: ready
closed: 2026-12-28
closed_by: agent
---

# Migrate the books only on request, with a verified backup

## Problem

Any command that opens the books migrates the fiscal store when the binary is newer, also a command that only reads. The user does not see it happen, nothing takes a backup first, and an older binary cannot open the result. A coming store version rebuilds tables, which SQLite does safely only with foreign keys switched off outside the transaction and checked before commit.

## Expected

- A command shows whether the home needs a migration and what it would do (dry run), and performs it when asked to.
- Before migrating it backs up the whole company home, not only `fiscal.sqlite`: the store through SQLite's backup mechanism so that WAL content is included, plus run state, outbox, artifacts and master data. The backup is opened and verified before the migration starts, and its path is reported.
- Every other command on an old store stops with one named error that says which command to run. It changes nothing. A new, empty home needs no separate step.
- The migration framework supports a step that rebuilds a table: foreign keys off, one transaction, foreign key and chain verification before commit, version last. A failure leaves the old store usable.
- A home newer than the binary is refused as today.

No new store version is introduced here. The framework is tested with synthetic homes of the earlier versions and a test-only rebuilding step.

## Acceptance criteria

- [x] A read command leaves an old home byte for byte unchanged.
- [x] A crash at each stage (backup, during the step, before commit) leaves a home that opens with the old version or can be migrated again.
- [x] A backup taken while the WAL has uncheckpointed content restores to the same books, and the restore is tested.
- [x] Unfinished runs and unresolved submissions are named in the dry run.
- [x] The guide (fi, en) covers upgrading and restoring.

## Resolution

### 2026-12-28T10:33:08Z · @agent

Implemented explicit fiscal store migration: home migrate --dry-run/--apply with a verified whole-home backup (SQLite backup API including WAL), one transactional migration with foreign keys off and chain verification before version stamp, shared non-mutating opening-path refusal, dry-run reporting of unfinished runs and unresolved outbox/journal submissions, doctor reuse, tests, bilingual guide and changelog. Review findings F1-F3 fixed; final ci-local gate green; review receipt 2026-12-28-llm-review-explicit-store-migration verified.
