---
created: 2026-12-28
updated: 2026-12-28
type: bug
reporter: akonan
status: fixed
priority: normal
closed: 2026-12-28
closed_by: agent
---

# Run inventory errors do not name the entry, and doctor drops the resend warning

_Source: review of PR #38, 2026-12-28_

## Description

Introduced by PR #38 (`feature/doctor`, read at `9e7d8cb`); not on `main` yet, where `list` silently drops entries it cannot read (`crates/process/src/lib.rs:996-1009`).

Two findings with one cause: when the run inventory cannot read an entry under `process/runs/`, the error carries only the operating system's text.

**The entry is not named.** With a dangling symbolic link `process/runs/fv-0000-synthetic` in a made-up home:

```
$ aggountant run list --open --json
{"error_code":"PROCESS_STORE","message":"PROCESS_STORE: No such file or directory", ...}
```

`aggountant doctor` reports `FAIL process.open_runs: Run journals could not be listed.` and advises `run list --open`, which returns the same line. Neither says which entry to look at.

**The "Do not resend" warning is lost.** If the same home also holds a VAT run whose filing outcome is unknown, doctor prints `SKIPPED process.unknown_filings` instead of the warning that begins "Do not resend". The home still fails as a whole and the dispatch guard still refuses a new filing, so nothing can be sent twice; only the explanation is missing at the moment it matters most.

## Where

- `crates/process/src/lib.rs:1024-1031` (`list`): `entry.map_err(|e| ProcessError::Store(e.to_string()))`, the same for `fs::metadata(entry.path())`, and `"Run directory name is not valid UTF-8"` without the name.
- `crates/cli/src/doctor.rs:344-349` (`runs`): the `Err` arm sets no `ctx.runs`.
- `crates/cli/src/doctor.rs:357-359` (`filings`): without `ctx.runs` the check is skipped.

## Impact

Message only; figures unaffected, and the guard against a second submission is unaffected. The user is told that something in the process store is unreadable but not what, and loses the resend warning in doctor.

## Suggested fix

Put the entry's path (relative to the home) into the `PROCESS_STORE` message. In doctor, when listing fails, let `process.unknown_filings` fail with a line saying that filing outcomes could not be checked and nothing should be resent until they are, instead of `SKIPPED`.

## Acceptance criteria

- [x] A `PROCESS_STORE` error from the run inventory names the entry it could not read.
- [x] `doctor` with an unreadable entry does not report `process.unknown_filings` as skipped; it says filing outcomes are unverified and not to resend.
- [x] Tests cover a dangling link next to an unknown-outcome VAT run.

## Resolution

### 2026-12-28T17:09:07Z · @agent

Run inventory PROCESS_STORE errors now name the entry, and doctor fails process.unknown_filings with an unverified-outcomes do-not-resend message instead of skipping it; covered by dangling-link and non-UTF-8 tests.
