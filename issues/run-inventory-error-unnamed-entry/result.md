# Result: named run inventory errors and no skipped filing warning

Run inventory errors from `list` and `open_journal` now carry the entry's path
relative to the company home, for example `process/runs/dangling` for a
dangling symbolic link or `process/runs/not-utf8-…` for a non-UTF-8 name, so
`run list`, `file-vat status`, `file-vat start`, the dispatch guard and the
message a user is pointed to all say which entry failed.

In `doctor`, a failed run listing sets a context flag instead of leaving
`ctx.runs` unset. `process.unknown_filings` then reports `fail` with "Filing
outcomes are unverified because the run journals could not be listed." and
"Do not resend" as the next step, instead of `skipped`. `process.open_runs`
still fails and its advice names `run list --open`, whose error now names the
entry.

## Decisions for later review

- **Relative path in the message:** the error carries the path under the home
  (`process/runs/<entry>`), falling back to the full path only if it is outside
  the home. Alternative: always print the absolute path. Reason: it names the
  entry without making the message depend on where the home sits, and keeps
  home paths out of ordinary output.
- **Non-UTF-8 entry name:** the path display is lossy plus the explicit phrase
  "run directory name is not valid UTF-8", rather than omitting the name.
  Alternative: print only the OS error. Reason: the owner still needs to find
  the directory, and the lossy text keeps enough of the name to locate it.
- **Severity of `process.unknown_filings` when listing fails:** `fail`, not
  `warn`, with the do-not-resend fix. Alternative: `warn` as for an uncertain
  filing found in the journal. Reason: the check could not verify any filing,
  not even those whose journals are readable, and doctor exits 1 either way
  because `process.open_runs` failed.
- **Doctor's `process.open_runs` message stays generic:** the entry name is in
  the `run list` error the fix suggestion tells the owner to run. Alternative:
  copy the raw store error into the doctor report. Reason: doctor's other
  diagnostics deliberately avoid echoing raw paths and errors; naming the entry
  at the command the report points to keeps that boundary.

## Verified

- CLI test `unreadable_run_inventory_refuses_status_and_dispatch` asserts a
  dangling link and a non-UTF-8 name both produce `PROCESS_STORE` naming the
  entry for `run list`, `file-vat status` and `file-vat approve-filing`, with no
  outbox attempt.
- CLI test `doctor_unlisted_run_inventory_still_warns_not_to_resend_unknown_filings`
  first shows the normal `warn` for an unknown-outcome VAT run, then adds a
  dangling link: `run list --open` names `process/runs/dangling`, doctor exits
  1, `process.open_runs` fails and `process.unknown_filings` fails (not
  skipped) saying outcomes are unverified and not to resend.

## Final verification

- Full local gate passed after the review fix: format, Clippy, cargo-deny, stable
  and Rust 1.89 builds and tests, and the bilingual user-guide and site check
  with the practice month.
- Review report and assessment are beside this issue (`review.md`,
  `assessment.md`, `assessment.json`).
