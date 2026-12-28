# Result — parallel reads inspection failure

## What changed

- **The inspection rule (`crates/ledger/src/store/read_only.rs`):** the
  non-mutating SQLite inspection now compares the main database file stamp
  instead of every SQLite side file stamp. Side files are transient shared
  state managed by SQLite: a reader may create or remove `-wal`/`-shm`, and a
  writer may append to the WAL. A WAL that existed when copied must still be a
  prefix of the current WAL after the copy (append-only growth is valid; a
  reset or overwrite would mix WAL generations with one main database and is
  refused as `Changed`). A rollback journal keeps its before/after stamp check.
  `doctor` shares this corrected inspection and still refuses when the main
  database or journal really changed; its snapshot consistency guarantee is
  preserved without treating a reader's side files as a broken store.
- **Pre-open schema check (`crates/cli/src/main.rs`, `crates/cli/src/doctor.rs`):**
  when a concurrent writer really moves the main file during the CLI's
  pre-open probe, the schema and trial-marker guards read the schema through a
  live read-only connection (`probe_fiscal_schema_live`) instead of being
  skipped. Commands that do not open the ledger (`home upgrade`) therefore
  still refuse an incompatible store. An idle old store is still refused before
  any live connection touches the home.
- **Tests:** `crates/cli/tests/it/parallel_reads.rs` starts real processes on
  both an ordinary and a trial home, ten rounds of six parallel readers and ten
  rounds of four readers beside two writers; it failed with
  `STORE_INSPECTION_FAILED` on the old build and passes now. A unit test in
  `read_only.rs` pins WAL prefix growth versus overwrite.

## Decisions for later review

- **WAL prefix check, not side-file stamps.** Comparing all side-file stamps
  would keep rejecting parallel reads; ignoring all side-file changes could
  accept a copied old WAL prefix over a newer main DB. Checking that the copied
  WAL remains a prefix of the current WAL is the smallest rule that accepts
  append-only growth and rejects a WAL generation reset; the journal keeps its
  exact stamp check.
- **`doctor` shares the fix.** The corrected rule is the same consistency rule
  doctor needs: a snapshot is refused when the main DB or journal changes or a
  WAL generation is overwritten, while readers' side-file lifecycle is normal
  SQLite activity. Keeping a second strict rule would only duplicate the
  inspection and fail doctor on harmless parallel reads.
- **Live read-only schema probe on `Changed`.** When the main file changed
  during the pre-open check, reading the schema through a live read-only
  connection preserves the schema and trial-markers guards for every command
  instead of assuming a later ledger open will check. An idle old store never
  reaches this path and is refused without touching the home.

## How it was verified

- The new parallel-process test failed on the pre-fix build in round 0 with
  `STORE_INSPECTION_FAILED` and passes after the fix (ordinary and trial homes,
  all-reader and reader-beside-writer mixes).
- Focused tests passed: `aggountant-ledger` unit `read_only::`, ledger
  `store_migration::` (byte-unchanged old-store refusal, backup/restore), and
  `aggountant` CLI `parallel_reads::` and `trial_voucher_commands::`.
- Full `scripts/ci-local.sh` passed on the final tree, including fmt, Clippy
  `-D warnings`, cargo-deny, stable and MSRV builds/tests, and the user-guide
  check.
- No authority service or real company home was contacted or used.

## What was not done or is not covered

- No store schema or journal storage change; no new migration.
- The WAL-reset race is pinned by a prefix-check unit test and reasoning from
  SQLite's file format; the process test exercises parallel readers and writers
  but cannot force every interleaving of a checkpoint and WAL reset.
- Doctor remains strict about a real main-database or journal change; a
  concurrent writer can still make `doctor` report `Changed`, as before.

## Review

One focused `/llm-review` by `gpt-6-astra` (call
`76e8e5eed74848c6947a65b569239e7d`, attempt
`f6da06ece2aa48b9a1feced6ad7c39b3`, role finder) found F1 (WAL generation
reset under the copied WAL) and F2 (the `Changed` early return skipped schema
guards for commands such as `home upgrade`). Both were confirmed locally and
fixed in `7f3ffe5f`; [review.md](review.md) and
[assessment.md](assessment.md) are beside the issue. Model-performance receipt
`2026-12-28-llm-review-parallel-reads-inspection-failure`.

## Acceptance criteria

- [x] Any number of parallel reads on a trial home and on an ordinary home succeed, as does a read beside a writer.
- [x] The check still changes nothing in a home it refuses, and still refuses a store of another schema.
- [x] A test starts several real processes at once, many times, on both kinds of home, with a read-only and a writing mix. It fails without the fix.
- [x] `doctor` keeps its own strict inspection, or shares the fix; the reason is written down.
