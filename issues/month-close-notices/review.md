# Review: month-close notices

- Skill: `/llm-review`, rigor **routine**.
- Scope: the implementation diff `4e77aa8..9b0b346` (16 files): month-close
  notices and VAT-period selection, the receivable/payable classification in
  the PMA layout, CLI rendering and help, tests, guide in both languages,
  error catalogue, bundled skill and changelog.
- Finder: `gpt-6-astra` (`--task review`), call
  `e4d95302baf1459bb86d3932e09bc9b4`, followed by one same-thread continuation
  `998c6be9dd8743ae96a394eb1206839c` after the finder requested the complete
  diff. The continuation received `git diff 4e77aa8 HEAD` and confirmed that
  `crates/process/src/close_year.rs` is unchanged and the shared statement
  changes only add classification helpers.
- Verifier: not called. This is a routine review with no persisted-data or
  irreversible authority boundary, and local tests settled the changed paths.
- Snapshot: commit `9b0b346` on `feature/month-close-notices`, based on
  `4e77aa8`.

## Findings

No findings. The finder reported "No findings." both before and after receiving
the complete diff. It noted only that it did not execute builds or tests, as
requested.

## Dropped candidates

None; the finder proposed no candidates.

## Coverage

Read: the complete diff, the issue specification, `close_period.rs`,
`close_notice.rs`, `file_vat.rs`, `statements.rs`, `statements/pma.rs`, the CLI
`close_period_cli.rs` tests, both `close-month` guide pages, the error catalogue,
the `capture-receipt` skill and the changelog. Locally tested during the slice:
the PMA classification test, all nine `close_period_cli` tests, `explain_cli`,
and a synthetic 2025 year through the built binary to count notices. Outside
the reviewed diff: existing year-close behaviour was left untouched, and the
final full workspace gate runs after this review.
