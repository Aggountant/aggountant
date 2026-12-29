---
created: 2026-12-22
updated: 2026-12-29
type: bug
status: wontfix
priority: normal
provenance: ai-review
source_ref: taskfleet:01mafd208hp7y8j01gnm9gr0xx/review-finding:pr38-6-snapshot-interrupt
review_source: ai-review
originating_run: 01mafd208hp7y8j01gnm9gr0xx
originating_run_kind: spinoff
assessment_classification: CONFIRMED
assessment_outcome: SPIN_OFF
review_severity: smaller
review_target: 'PR #38 (aggountant doctor)'
closed: 2026-12-29
closed_by: agent
---

# Doctor leaves a SQLite snapshot behind when interrupted

## Description

## Problem

`aggountant doctor` makes a private SQLite copy under the system temporary directory when an idle fiscal, personal-data or outbox store has a nonempty WAL or a rollback journal. `crates/cli/src/doctor.rs` relies on `TempDir` dropping. An operator who presses Ctrl-C during a slow copy or check can leave a copy containing company data outside the company home's normal retention and backup controls. Mode 0700 limits access but does not remove the data.

## Evidence

Initialized a synthetic Esimerkki Oy home with a committed nonempty WAL. Sent SIGINT to the built binary during its first snapshot copy (held at `copy_file_range` with a syscall tracer). The command ended on SIGINT and the 0700 snapshot directory still contained a copy of the fiscal database.

## Expected

Handle a normal interrupt so temporary database and side files are removed without modifying the company home. Keep cleanup scoped to the current process's own private directory and document what can still remain after an uncatchable kill or a crash.

## Resolution

### 2026-12-29T06:14:15Z · @agent

The copy is readable only by the user, and the whole check takes well under a second on a real-sized home. Reopen if the check starts to take seconds or a leftover copy is found.
