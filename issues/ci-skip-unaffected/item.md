---
created: 2026-12-03
updated: 2026-12-12
type: improvement
reporter: akonan
status: open
priority: normal
related: ['@ci-faster-runs']
lane: ci
lane_seq: 1
---

# Hosted CI: skip jobs whose inputs a pull request does not touch

_Source: .github/workflows/ci.yml_

## Description

Every pull request runs the whole matrix, including pull requests that change
only issue files or prose. An `issues: triage` pull request ran all seven
jobs (about 6 Linux and 4 macOS runner-minutes, 15 minutes wall-clock).

## Plan

A `changes` job lists the paths the pull request changes
(`git diff --no-renames --name-only base...head`) and sets two outputs; the
other jobs read them in a job-level `if`. Workflow-level `paths:` is not used,
because a workflow that does not start reports no `ci` check and blocks the
merge. Pushes to `main` and manual runs always run everything, since they also
refresh the caches.

The path sets, decided from what each job reads ("when in doubt, run"):

- `rust` (the test matrix, `fmt + clippy`, `cargo-deny`): every path except
  `issues/**`, `site/**`, `docs/**` outside `docs/user/`, and `*.md` or
  `LICENSE` outside `crates/`, `skills/` and `docs/user/`. `skills/` is
  bundled by `crates/cli/src/skill.rs`; `docs/user/*/reference/error-codes.md`
  is compiled into the CLI and read by its tests; the workflow file, scripts,
  manifests and the lockfile fall in "every other path".
- `guide` (`user guide`): every path except `issues/**`. It builds the binary
  (so it runs whenever `rust` does), reads `docs/user/` and `site/`, and its
  link check follows guide links into the rest of the repository with their
  anchors (today `CONTRIBUTING.md`), so Markdown anywhere can break it.

The `ci` gate accepts a skipped job only when its output said to skip it.

### Simplicity

- One shell `case` classifier in the workflow, no third-party filter action
  (whose negated globs are easy to get wrong).
- Two outputs, not one per job: `test`, `fmt + clippy` and `cargo-deny` read
  the same inputs.
- Deliberately left out: narrowing `docs/user/` to the error-code pages that
  the Rust code reads; a future `include_str!` of another guide page would then
  be skipped silently.

## Acceptance

- A commit that changes only `issues/**` skips every job but `changes` and
  `ci`, and `ci` passes.
- A code commit runs every job.
