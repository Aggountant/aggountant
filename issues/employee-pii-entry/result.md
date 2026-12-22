# Result: complete a payee in your own terminal

An agent can prepare `employee draft <id> --json` from known, non-secret facts
and hand over its `employee edit <id>` command. Lomake takes the identity code
and, if needed, the IBAN on the alternate screen. The person confirms the first
claimant facts as part of saving; later changes use `claimant`. `employee show`
is masked in both output formats; terminal-only reveal is temporary. Stdin
`employee add` remains available to automation.

Travel-only payees can omit both payment details. Wage payees can record why a
detail is not yet available. Payroll parks before approval if either is absent,
and before a new voucher if a required detail was removed while approval waited.
`file-wage` travel reporting works without either detail.

## Verification

- `scripts/ci-local.sh` passed: fmt, clippy, cargo-deny, stable and Rust 1.89.0
  builds and tests, and the bilingual guide/site/practice-month checks.
- The CLI test drives a real PTY in Finnish and English at 80 and 40 columns.
  It checks the fixed frame, field labels and keys during choices, invalid
  input, paste, reveal and hide; only a terminal resize moves them. It also
  checks terminal-mode restoration, unread input, signal cancellation, masked
  lookup, stale-draft refusal and first-fact persistence.
- An isolated tmux smoke test verified an actual alternate buffer, Ctrl-O and
  hiding after 20 seconds. Native macOS terminals, screen readers and session
  recorders were not tested. No live authority filing was performed.
- The focused privacy review and its evidence-based assessment are in
  [review.md](review.md) and [assessment.md](assessment.md). The reviewer
  receipt was verified. The prototypes were removed in the implementation commit.

## Decisions for later review

- Drafts are private, locally gitignored files under `intake/employee-drafts`,
  not another PII table. Employee and first claimant facts commit in one SQLite
  transaction; the draft is discarded afterwards. If draft cleanup fails, the
  result says that it is still present. There is no cross-file transaction.
- The existing employee JSON remains readable. Missing IBAN or tax card is
  encoded as `null`, and payment declarations as one optional field. Older
  readers reject those records instead of treating absent details as valid.
  No SQLite schema version was added.
- The form requires an enabled alternate screen and room for the card. It
  refuses known incompatible terminal types and asks for a resize when the
  window is too small; it does not switch into an ordinary-screen input form.
  Screen sharing and session recording can still capture values you reveal.
- The first relationship and part-owner assertion can share one effective date
  and one named confirmer. Existing facts are locked in the form. An id may be
  a name and can appear in the command history.
- Crossterm handles keys, paste and resize notifications; raw-mode restore and
  input flush use the inherited terminal descriptor. Cargo-deny and the 1.89.0
  gate passed. No fallback input is taken from a controlling terminal.
