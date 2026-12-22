# Focused review: `aggountant doctor`

Snapshot: `2a7087d..58b27cb` (pre-merge commits).
Finder: `gpt-6-astra`, call `946c1cba40a54f8d9588052933cd10f6`.
Same-thread exact-diff continuation: `86aa8216fe2445fcae52fa1ce9486b27`.

Scope: misleading success, implicit store writes or migrations, uncertain filing
state, private data in output, usability of suggestions, and regressions in reused
paths. This was one focused review, with the exact patch supplied on request.
## F1: The chart-failure hint omitted the required preview flag

Should fix, high confidence. At `crates/cli/src/doctor.rs:287` in `0d52285`, the
hint advised running `home upgrade` without `--apply`, but did not name the
required `--dry-run` option. Either mode is required by the argument group in
`crates/cli/src/home.rs:40`, so the suggested bare command fails exactly when
someone needs to diagnose absent role data. The local check caught this before
the continuation; the reviewer confirmed it against the exact patch.
`58b27cb` names the read-only form and adds a test that follows the hint.

## Unresolved and dropped findings

None. The offline-home assumption is explicit. No concurrent snapshot support
was inferred. The review did not execute builds or tests; local verification
covered both toolchains and compared files and metadata on synthetic homes.

## Simplicity and coverage

The CLI keeps an ordered list of checks, with one diagnostic SQLite opener.
It reuses the verifier, store queries and versions, chart reader, Run fold and
filing classifications, and readiness evaluators. It does not introduce a
plugin interface, automatic repair, a writable diagnostic mode, or a new
workspace dependency. The focused review reached the CLI dispatch, database
and Run read paths, authority status handling, tests, and guide. There were no
remaining confirmed findings in the reviewed snapshot. Both model assessment
entries were recorded and their receipt verified.
