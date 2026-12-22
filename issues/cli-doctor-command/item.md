---
created: 2026-11-10
updated: 2026-12-22
type: improvement
status: done
priority: normal
labels: [cli-canon]
lane: cli-canon
lane_seq: 50
collision: [crates/cli/src/main.rs]
closed: 2026-12-22
---

# Add a read-only doctor self-diagnostic

## Problem

There is no cheap way for an agent to ask whether aggountant and the current
home are healthy and correctly configured. `aggountant doctor` is an
unrecognized subcommand. The AI-first CLI canon (§18) expects a read-only
self-diagnostic.

## Expected

A read-only `doctor` that checks the resolved home and its configuration (for
example: home resolution and source, store opens and verifies, chart activated,
installed skills match the binary, Vero.fi configuration readable). `--json`
emits per-check `{id, status, message, fix_suggestion}` plus a
`summary{ok, warn, fail}`; the exit code is 1 when any check fails. `--fix` is
optional and only for repairs that are safe to automate.

## Acceptance criteria

- [x] `aggountant doctor --json` reports each check and a summary.
- [x] Exit code 1 on a failed check, 0 otherwise.
- [x] `doctor` writes nothing; no `--fix` is provided.
- [x] Documented in `docs/user/`.

## Resolution

### 2026-12-22T07:06:29Z · @issuectl

Implemented read-only doctor with per-check JSON, exit 1 on failures, offline store and filing diagnostics, and bilingual guidance. Synthetic before/after tests cover current stores, SQLite side files and older schemas. Local CI passed; the focused review and its assessment are beside the issue.
