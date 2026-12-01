---
created: 2026-12-01
updated: 2026-12-01
type: bug
status: open
priority: normal
lane: unlaned
collision: [crates/cli/src/reports.rs]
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

- [ ] `report statements --json` returns the report as an object; golden test.
- [ ] Non-JSON formats and `--output` unchanged; tests.
- [ ] CHANGELOG notes the output change.

## Decisions

### 2026-12-01T20:47:58Z · @conductor

Product owner 2026-12-01 forwarded this production report for action; accepted and scheduled.
