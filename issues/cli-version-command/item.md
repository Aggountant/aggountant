---
created: 2026-11-10
updated: 2026-12-06
type: improvement
status: done
priority: normal
labels: [cli-canon]
lane: cli-canon
lane_seq: 0
collision: [crates/cli/src/main.rs]
closed: 2026-12-03
closed_by: claude-opus-5-5
commits:
- hash: '1834464'
  summary: 'cli: aggountant version, the canon drift contract'
- hash: 90617829fb0ab39252a95757a59f8618c069d9b8
  summary: 'issues: close cli-version-command'
- hash: e51f448c3bf5f12332da611a70eac55c5b4f388b
  summary: 'issues: cli-version-command result, review and assessment'
- hash: ba4d9886d2aa8fd1b82868169725cce8d807f6fc
  summary: 'cli: aggountant version, the canon drift contract'
---

# Add a version --json subcommand

## Problem

`aggountant version --json` fails with `unrecognized subcommand 'version'`; only
clap's `--version` text exists. The AI-first CLI canon lists `version` as a
lifecycle verb with a JSON drift contract (package version, commit, schema
versions).

Without it, release tooling cannot match a built binary to the commit it was
built from, so a README command check against the built binary cannot run, and
skills have no machine-readable way to read the binary's commit. The commit is
already embedded at build time (`AGGOUNTANT_GIT_COMMIT`, used for provenance in
`crates/process/src/lib.rs`).

## Expected

A `version` subcommand that emits the canon's JSON envelope: package version,
git commit, JSON contract version and the number of bundled skills.

## Acceptance criteria

- [ ] `aggountant version --json` returns the envelope with exit code 0.
- [ ] Text output without `--json` stays human-readable.
- [ ] A CLI test asserts the fields.

## Resolution

### 2026-12-03T19:21:21Z · @claude-opus-5-5

Done: aggountant version (text, --json drift contract, leading --version alias). See result.md.
