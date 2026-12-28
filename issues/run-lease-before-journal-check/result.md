# Result: no run directory from a mistyped run id

Every workflow command now opens the Run's journal before taking its lease.
`acquire_lease` no longer calls `create_dir_all`; it validates the journal with
`open_journal` and returns `RUN_NOT_FOUND` for a missing Run (or
`JOURNAL_CORRUPT` for state without a journal) without creating anything.
Only commands that start a new Run call the private `create_run_lease`, which
creates the directory and then writes the lease. This covers `file-vat`,
`close-year`, `run-payroll`, `hunt-receipts`, `capture-receipt`, `file-wage`,
`file-wage correction` and `file-wage employer-report`, including the
deterministic Run ids those workflows start.

An empty directory left by an earlier version is not a Run and is ignored by
`run list`, `file-vat status`, `file-vat start` and `doctor` (the first issue's
discovery rule). No files under `crates/process/src/file_vat/` changed.

## Decisions for later review

- **One helper for new Runs, one guard for existing Runs:** `create_run_lease`
  creates the directory; `acquire_lease` requires `open_journal` to succeed
  first. Alternative: make each start call `create_dir_all` before
  `acquire_lease`, as `close-period` did. Reason: a single named path for
  "starting a Run" is easier to audit and no caller can accidentally recreate a
  mistyped id.
- **Use `open_journal` as the existence check inside `acquire_lease`:**
  alternative was a separate `journal.exists()` check. Reason: it reuses the one
  rule for what is a Run, so a directory with state but no journal is refused
  with `JOURNAL_CORRUPT` rather than treated as missing or overwritten with a
  lease.
- **No cleanup or deletion command for directories already left:** they are
  empty and ignored. Alternative: remove them on discovery. Reason: discovery is
  read-only, and removing a directory that could hold evidence is not a read.

## Verified

- Process unit test `leasing_requires_an_existing_journal_and_creates_no_directory`
  covers a mistyped id (no directory) and state without a journal (no lease
  written, `JOURNAL_CORRUPT`).
- CLI test `an_unfiled_period_needs_no_credentials` asserts a refused
  `file-vat reconcile` on an unknown id leaves no directory, while an empty
  directory still does not affect status, discovery or doctor.
- All 289 `aggountant-process` integration tests and the 9
  `file_vat_status_cli` tests passed.

## Final verification

- Full local gate passed after the review fix: format, Clippy, cargo-deny, stable
  and Rust 1.89 builds and tests, and the bilingual user-guide and site check
  with the practice month.
- Review report and assessment are beside this issue (`review.md`,
  `assessment.md`, `assessment.json`).
