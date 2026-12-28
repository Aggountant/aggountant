# Plan: explicit store migration

## Command surface

```
aggountant [--home DIR] home migrate --dry-run [--backup-dir DIR]
aggountant [--home DIR] home migrate --apply   [--backup-dir DIR]
```

`home migrate` is the one command that opens an older fiscal store for
updating. The mode flag is required, as on `home upgrade`.

- `--dry-run` reads the home through the same private-copy inspection `doctor`
  uses and writes nothing. Its JSON carries `schema_version: 1`, `dry_run: true`,
  `needs_migration`, `fiscal{from_version, to_version, steps[]}` (each step has
  `version`, `kind` = `additive|rebuild`, `description`), and
  `backup{required, path, taken, verified, contents[]}`. It also names every
  unfinished run (`unfinished_runs`: run id, workflow, period, status, open
  gate or journal error) and every unresolved submission (`unresolved_submissions`:
  outbox service, effect key, attempt, outcome and code, or a run's unresolved
  disposition when a journal records one). A home that is current reports
  `needs_migration: false` and empty steps; a home written by a newer binary is
  refused with the same downgrade error as today.
- `--apply` repeats the inspection, and when there are pending steps makes one
  verified backup, then migrates the fiscal store in one transaction. It reports
  `migrated`, the backup path and whether it was verified, and the applied
  steps. On a current home it is a no-op with `migrated: false`.
- `--backup-dir DIR` places the backup in an existing directory outside the
  home. Without it the backup is a new sibling directory of the home named
  `<home-name>-backup-v<from>-to-v<to>`. An existing directory, or a leftover
  `.partial`, makes the next free suffix (`-2`, `-3`, …) be chosen. A
  destination inside the home, or a home inside the destination, is refused.

Every other command that takes a company home (except `doctor`, `home migrate`,
`init`, `version`, `skill`, `explain`, `config`) checks the fiscal store version
before doing any work and stops with `STORE_MIGRATION_REQUIRED` and exit code 1.
That error names `aggountant home migrate --dry-run` and `--apply`, says nothing
was changed, and suggests no reset. The same refusal exists in `Ledger::open`,
`SqliteFiscalStore::open`, `SqliteFiscalStore::open_read_only` and
`Ledger::voucher_proposal_context` for callers outside the CLI. A fresh store
(`user_version == 0` with no tables) is initialized to the latest version
without a separate step (`init`); a home newer than the binary is refused as
today.

`aggountant doctor` keeps its read-only inspection and reports an older fiscal
schema as needing migration with the `home migrate --dry-run` / `--apply`
suggestion; its PII and outbox checks keep their existing wording. The
migration command reuses doctor's private-copy inspection helper for reading the
store version and the outbox, so a dry run or a refusal never touches the home.

## Backup contents

The backup is one directory outside the company home containing the whole home
as it was before migration:

- `fiscal.sqlite`, through SQLite's online backup API from an open connection,
  so committed WAL content is included without relying on a raw `-wal` copy;
- `masterdata/pii.sqlite` and `integration/outbox/outbox.db` when present, each
  through the same SQLite backup API;
- a recursive copy of everything else in the home, preserving directories,
  regular files (with permissions) and symlinks: `process/` run journals and
  state, `artifacts/`, `masterdata/`, `knowledge/`, `intake/`, `archive/`,
  other `integration/` files, hidden files and `.git/` if the home is a git
  repository. The source SQLite stores and their `-wal`/`-shm`/`-journal`
  sidecars are not copied raw, because the online backup replaces them.

The backup is assembled in `<final>.partial` next to its final path, verified,
and only then renamed into place. Verification opens every backed-up SQLite
database and checks `PRAGMA integrity_check`, `PRAGMA foreign_key_check`, the
schema version and every user table's row-count manifest against the source;
the fiscal backup's voucher chain and head hash are also verified with a
schema-independent chain check (so an older schema can still be verified). The
non-store file tree must match its source manifest in paths, kinds and sizes.
The verified backup path is reported; the backup is kept if migration fails.

## Migration framework

`Migration` gains a human-readable `description` and `rebuilds_tables` flag.
Pending steps are planned from the current version; `apply` remains the single
transactional path for pending steps and now:

1. puts `PRAGMA foreign_keys` OFF before opening the transaction (the table
   rebuild procedure requires it and the pragma is a no-op inside a transaction);
2. runs every pending step's SQL in one `BEGIN IMMEDIATE` transaction;
3. runs `PRAGMA foreign_key_check` and the store's verification hook (for the
   fiscal store: the full voucher, rejection, period, fiscal-year and
   attribution verification) inside the transaction;
4. stamps `PRAGMA user_version` to the latest step's version only after those
   checks, and commits.

Any failure or rollback before the commit leaves the old schema and data, and
the next run can migrate again. A test-only rebuilding migration exercises the
twelve-step rebuild path and the failure cases.

## Failure stages

The command reports the stage in the message and, where useful, `details`:

1. **inspect** — no home, unreadable store, newer store, or pre-framework
   store: nothing has been changed.
2. **backup** — writing the staging directory or a SQLite backup fails: the
   staging directory is removed when the failure is caught and the home is
   unchanged; a crash leaves only a `<final>.partial` directory next to the
   home, which the next run ignores by choosing a new suffix.
3. **verify_backup** — any database or file manifest check fails: the staging
   directory is not promoted, the home is unchanged and `BACKUP_UNVERIFIED` is
   returned.
4. **migrate** — the backup has been promoted and reported in the error; the
   single migration transaction rolls back on any SQL, foreign-key or chain
   verification failure, leaving the old store usable. Retrying is safe.
5. **after commit** — a crash after commit leaves the new version current; the
   next run reports up to date and takes no new backup.

## Tests

- `migrations.rs`: the framework's single transaction, foreign-key check,
  verification hook before version stamp, test-only table rebuild preserving
  rows, failing SQL and failing verification rolling back, retry succeeds, and
  foreign keys are off during the transaction.
- `ledger` integration tests: a synthetic v8 (and an earlier) home opens only
  through the migration plan; `Ledger::open`, read-only open and proposal
  context refuse with `STORE_MIGRATION_REQUIRED`; a newer store is refused as
  before; migration advances the schema and keeps vouchers/chain; a backup
  taken while a reader holds uncheckpointed WAL restores to a home that migrates
  to the same books; the backup contains run state, outbox, artifacts and
  masterdata files; a stale `.partial` backup can be retried.
- CLI integration tests: read commands leave an old home byte for byte
  unchanged and return the named error; `home migrate --dry-run` leaves the
  home untouched and names pending runs and unresolved outbox submissions;
  `--apply` backs up, migrates, reports the verified path and is idempotent on a
  second run; `--backup-dir` and refusal of a destination inside the home;
  doctor reports the migration with the new suggestion; newer store refusal.
- Existing tests that expected an older store to migrate on first normal open
  are updated to migrate explicitly and assert the new refusal before it.

## Guide and changelog

`docs/user/{fi,en}/tasks/upgrade.md` replaces the warning that the first command
migrates automatically with the explicit dry-run/apply flow, the verified backup
and retry stages. `tasks/back-up-and-restore.md` describes the migration backup
and restoring it, `concepts/company-home.md` notes that an older store is not
opened by other commands, `reference/commands.md` lists `home migrate`,
`reference/error-codes.md` adds the new codes in both languages,
`reference/status.md` updates the no-backup-command limitation to name the
migration backup, and `troubleshooting.md` explains `STORE_MIGRATION_REQUIRED`.
`CHANGELOG.md` gains one Unreleased entry; `--help` documents the same surface.
