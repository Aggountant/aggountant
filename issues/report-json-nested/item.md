---
created: 2026-12-01
updated: 2026-12-01
type: bug
status: fixed
priority: normal
lane: unlaned
collision: [crates/cli/src/reports.rs]
closed: 2026-12-01
closed_by: worker
---

# report --json returns the report as an escaped string

## Problem

`report statements --json` without an output file returns the report as an
escaped JSON string inside a `content` field, so every consumer has to parse
twice. Reported from a production deployment.

## Expected

With `--json` and a JSON report format, the report is a nested object in the
envelope. Other formats (text, CSV, HTML) keep a string field. The file
output (`--output PATH`) is unchanged. Check the other `report` subcommands
for the same pattern and fix them the same way.

## Acceptance criteria

- [x] `report statements --json` returns the report as an object; golden test.
- [x] Non-JSON formats and `--output` unchanged; tests.
- [x] CHANGELOG notes the output change.

## Decisions

### 2026-12-01T20:47:58Z · @conductor

Product owner 2026-12-01 forwarded this production report for action; accepted and scheduled.

## Resolution

### 2026-12-01T20:52:54Z · @worker

report statements --json nests native-json reports as an object in `report`; see result.md.
