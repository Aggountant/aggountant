---
created: 2026-12-06
updated: 2026-12-28
type: bug
status: fixed
priority: normal
related: ['@intake-feature-aggountant-1630db2e4a06', '@run-state-without-journal-blocks-vat']
commits:
- hash: cd303e3ef1e62f1893babaea8d77d39c599660b0
  summary: 'issues: file run-lease-before-journal-check'
lane: process-runs
lane_seq: 10
collision: [crates/process]
preparation: ready
closed: 2026-12-28
closed_by: agent
---

# Workflow commands still create a run directory for a mistyped run id

_Source: review of pull request 16, 2026-12-06_

## Description

`run resume`, `run answer` and `run migrate` now open the journal before taking the lease, so a mistyped run id no longer leaves an empty run directory behind. The workflow-specific commands still take the lease first: the `acquire_lease` calls followed by `open_journal` in `crates/process/src/file_vat.rs`, `close_year.rs`, `run_payroll.rs`, `hunt_receipts.rs`, `capture_receipt.rs`, `file_wage.rs`, `file_wage_correction.rs` and `file_employer_report.rs`. `acquire_lease` calls `create_dir_all` on the run directory, so a command of those workflows given a mistyped id would leave a directory that `run list` reports as an unreadable run and `run list --open` keeps, with no command to remove it.

Found by reading the code; not reproduced. No books are affected: the stray entry is noise in `run list`.

One fix covers every caller: `acquire_lease` refuses a run whose journal does not exist instead of creating the directory, and only the commands that start a new run create it.

## Resolution

### 2026-12-28T17:08:14Z · @agent

acquire_lease now requires the existing journal and never creates the directory; explicit create_run_lease is used only by commands that start a Run, covering every workflow command.
