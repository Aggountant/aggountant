---
created: 2026-12-01
updated: 2026-12-01
type: bug
status: fixed
priority: high
lane: ir-evidence
lane_seq: 10
collision: [crates/cli/src/wage.rs, crates/broker/src/tulorekisteri.rs]
closed: 2026-12-01
---

# complete-manual refuses the Incomes Register reference in the form the e-service shows

## Problem

The Incomes Register e-service shows a report's delivery and report
references as hyphenated GUIDs (`8-4-4-4-12`). `file-wage complete-manual`,
`file-wage correction complete-manual` and `file-wage employer-report
complete-manual` accept `--ir-delivery-id` / `--ir-report-id` only as 32 hex
characters without hyphens, so a user or agent copying the value from the
e-service is refused and has to strip the hyphens by hand. A hand edit of an
identifier that becomes permanent evidence is exactly the step that should not
be manual.

Reported from a production deployment while recording a report given in the
e-service.

## Expected

- Every command that takes an Incomes Register (or Vero) identifier as
  e-service evidence accepts the e-service's hyphenated GUID form and the
  32-character form, case-insensitively, and stores the one canonical form the
  program already uses. Anything else is refused as today, with a hint that
  shows both accepted forms.
- Stored records, hashes and earlier evidence are unchanged; an identifier
  recorded before reads and compares equal to the same value given hyphenated.
- `--help` examples and the guide's e-service steps show the form the
  e-service displays.

## Acceptance criteria

- [x] Tests for each `complete-manual` entry point with the hyphenated,
      uppercase and 32-character forms; malformed values still refused.
- [x] A home with evidence recorded by the previous build reads unchanged.
- [x] Other identifier inputs taken from an e-service (grep for the 32-hex
      checks in `crates/`) are reviewed and listed in the result.

## Decisions

### 2026-12-01T20:47:58Z · @conductor

Product owner 2026-12-01 forwarded this production report for action; accepted and scheduled.

## Resolution

### 2026-12-01T21:04:07Z · @issuectl

Hyphenated and any-case references accepted at every complete-manual entry point, normalised by one parser; earlier evidence unchanged and compared case-insensitively. See result.md, review.md, assessment.md.
