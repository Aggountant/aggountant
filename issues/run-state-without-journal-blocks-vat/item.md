---
created: 2026-12-28
updated: 2026-12-28
type: bug
reporter: akonan
status: fixed
priority: high
related: ['@run-lease-before-journal-check']
lane: process-runs
lane_seq: 1
closed: 2026-12-28
closed_by: agent
---

# A run directory with files but no journal blocks file-vat status and start

_Source: review of PR #38, 2026-12-28_

## Description

Introduced by PR #38 (`feature/doctor`, read at `9e7d8cb`); not on `main` yet, where the VAT scan skips a run directory without a journal (`crates/process/src/file_vat/status.rs:616-622`).

A directory under `process/runs/` that holds anything other than `lease` but has no journal is now reported as a corrupt Run, and the VAT commands stop on it whatever period they were asked about. With a made-up home for Esimerkki Oy (1234567-1):

```
$ mkdir -p process/runs/rp-0000-synthetic && echo '{}' > process/runs/rp-0000-synthetic/payroll_intent.json
$ aggountant file-vat status --period 2026-11 --json
{"error_code":"JOURNAL_CORRUPT","message":"JOURNAL_CORRUPT: Run rp-0000-synthetic has state files but no journal", ...}
$ echo $?
2
```

`file-vat start` exits the same way and `aggountant doctor` fails `process.open_runs`. The same happens when the only file in a leftover empty run directory is a stray `.DS_Store`. The message names no next step, and no command removes or sets aside the directory.

No refused command creates this state, since refusals happen before any state write. It takes a crash between the state write and the first journal append; an `rp-` directory then never heals because its id is random. The `.DS_Store` case is the one a macOS user could plausibly reach by opening `process/runs` in Finder after a refused lease left an empty directory (@run-lease-before-journal-check).

## Where

- `crates/process/src/lib.rs:1339-1362` (`open_journal`): every directory entry other than `lease` returns `JournalCorrupt("Run {run_id} has state files but no journal")`.
- `crates/process/src/lib.rs:1033-1038` (`list`): such a directory is kept as a Run id.
- `crates/process/src/file_vat/status.rs:614-615` (`file_vat_filing_runs`): `read_run_fold(&run_id)?` propagates the error before the workflow or period of the entry is known.

## Impact

`file-vat status` and `file-vat start` are blocked for every period until the user moves the directory away by hand, which nothing tells them to do. Figures and already filed returns are unaffected, and the refusal is on the safe side (nothing is sent), but a return cannot be started from aggountant while the directory is there.

## Relation to @run-lease-before-journal-check

Different defect. That issue is about `acquire_lease` creating an empty directory for a mistyped run id; an empty directory is skipped after PR #38. This one is about how a directory with content but no journal is treated once it exists. Fixing the lease order removes one way a `.DS_Store` directory can arise, not the dead end.

## Suggested fix

From the review: the error says what to do (keep the directory as evidence, move it out of `process/runs`), and a dotfile does not count as a state file.

## Acceptance criteria

- [x] `JOURNAL_CORRUPT` for a run directory without a journal names the directory and a next step that keeps it as evidence.
- [x] A run directory whose only entries are `lease` and dotfiles is treated as an empty directory, not as a Run.
- [x] `error-codes.md` (en and fi) describes the case and the next step.
- [x] Tests cover a state file without a journal and a lone `.DS_Store`, for `file-vat status`, `file-vat start` and `doctor`.

## Resolution

### 2026-12-28T17:07:13Z · @agent

A run directory without a journal is still refused, now naming the directory and a working next step; lease and dotfiles alone no longer make a Run. Documented JOURNAL_CORRUPT and covered status, start and doctor.
