# Review: cli-version-command

Evidence-gated review (`/llm-review`) of the slice's commit (`HEAD~1..HEAD`
at review time: `crates/`, the command reference pages and CHANGELOG).

- Finder: gpt-6-astra (one call, `--task review`, diff attached with
  `build.rs` and `crates/cli/tests/exit_codes.rs`). Verifier: not called.
  Model calls: 1.
- Rigor: routine. The command is read-only, opens no company home and
  writes nothing, so the surface is not high-risk; a clean finder result
  needed no false-negative probe.
- Scope: `crates/cli/src/version.rs`, the `main.rs` and `skill.rs` wiring,
  the ledger's new `FISCAL_STORE_SCHEMA_VERSION` / `PII_STORE_SCHEMA_VERSION`
  and `migrations::latest_version`, `crates/cli/tests/version_cli.rs`, read
  against `build.rs` (the `git describe --always --dirty --long --abbrev=40`
  stamp and its `unknown-no-git` fallback).

## Findings

None. The finder answered "No findings."

## Self-review

Checked locally before the review call:

- The describe parser takes the last `-` segment, so a tag name containing
  `-` (`release-candidate-0-g<sha>`) still yields the SHA; a 40-hex value
  that is a bare `<sha>` (no tag in history) is recognised; anything else
  becomes `commit: null` with `build_provenance.kind: "tarball"`. Unit tests
  cover each shape.
- `--version`, `-V`, `--version --json` and `--json --version` print the same
  bytes and exit code as `version` / `version --json` (CLI test). A
  `--version` after another global flag (`--home x --version`) still reaches
  clap's own version text; the canon only requires the leading positions.
- The store schema versions are derived from the migration lists the stores
  apply, so they cannot drift from what `open` migrates to.

## Dropped candidates

None proposed.

## Residual risk

`build.rs` writes the same `unknown-no-git` fallback when a git checkout
fails to stamp as when there is no git; this slice reports both as
`tarball`. That fallback predates the slice.
