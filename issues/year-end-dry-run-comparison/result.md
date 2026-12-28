# Result: year-end integration and dry-run comparison

The year-end old line (32 commits) is replayed onto the reviewed year-close
branch and `year-end-dry-run-comparison` is implemented. The old commit-to-new
map and the conflict resolutions are in [plan.md](plan.md); reviews are in
[review.md](review.md), [assessment.md](assessment.md), [review-opus.md](review-opus.md)
and [assessment-opus.md](assessment-opus.md).

## What changed

### Replayed line and integration

- All 32 commits from `year-end-old-base..year-end-old-tip` were cherry-picked
  in order with their messages and authorship: chart edition data and proof,
  year-end comparatives with reclassification/entered/first-year handling and
  zero counterparts, per-year chart selection and dated routing, chart
  activation/rollback, fresh-init default B, and the issues/docs they carry.
  The map in `plan.md` names every old commit and the new commit carrying it.
- Conflict resolutions: PMA memo/subtotal semantics were reconciled so a memo
  row never adds to its parent, an empty placeholder never marks a leaf as a
  subtotal, and a shown memo row is itself non-additive (`subtotal`), making
  non-subtotal rows sum to totals in both comparison columns; `validate_seal`
  keeps the reviewed `seal_replay_or_check_period` rule while replaying a
  committed key on its original chart pin; sqlite read-only access is split
  into strict immutable chart planning (refuses WAL) and ordinary read-only
  payroll preview (reads beside a writer without migrating); docs/CHANGELOG
  entries from both lines were combined.
- Interaction tests cover: subtotal/memo/zero-row summation in both columns;
  hand-kept asset and both warnings on edition B with a comparison and B-only
  accounts named by the outside-register warning; older sealed depreciation
  replayed while closing on A and the voucher is pinned to B without changing
  sealed archives or the next comparison; and older sealed statement bytes/hash
  (old notice shape without `long_term_accounts`, no `comparison`).
- Offline payroll selects the chart of the payment date and validates each new
  proposal against the chart of its own posting date; a proposal context takes
  `Date`, and this was covered by an A-base/B-2027 test.

### Dry-run comparison and warning

- `preview_close_year` tolerates a missing comparison only when the close needs
  one: it lists every other blocker and warning, computes the current year's
  draft statements with `comparison_missing: true` and no comparison column,
  and names the blocker `comparison-required` with what to give. `start` still
  refuses before creating a run; a supplied-but-wrong comparison is still
  refused by row in preview; `compute_year_statements` and the
  `ApproveStatements` binding refuse statements with no comparison.
- `first_fiscal_year` is allowed with opening balances (a sealed prior year
  still points to the ledger comparison). When the year's opening evidence
  carries an earlier result or retained earnings on the chart's retained
  earnings account (or `2250`/`2251`), dry run and gates warn with
  `CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT`, naming the account and aggregated
  opening amount, without blocking. Later distributions do not erase the
  evidence, and split postings in the first touching voucher are summed.
- An `entered` comparison with no earlier-year ledger activity skips only the
  opening-balance cross-check; its row/balance/result checks still run and the
  comparison message records the skipped cross-check, bound to approval. A
  sealed previous year that the current layout cannot project (for example a
  legacy KPA year with `8010`) accepts `entered` adopted rows checked against
  opening balances; without them the error and dry-run `comparison-required`
  blocker name the account and remedy.
- Finnish and English guides, `close-year start --help`, error catalogue,
  status page, bundled `close-year` skill and `CHANGELOG.md` describe both
  behaviours.

## How verified

- `scripts/ci-local.sh` passed on the final tree `184199f`: stable fmt and
  clippy with warnings denied, cargo-deny, stable and MSRV 1.89 builds and
  workspace tests, and `scripts/check-user-guide.sh` including the site build
  and practice month.
- Focused tests: domain statements/PMA 28 tests and integration suite; process
  `close_year::` 101 tests including all interaction and dry-run cases; CLI
  workspace tests including the payroll A/B selection test and `close_year_cli`
  help/dry-run checks; full `cargo test --workspace` passed before the final
  gate.
- First focused review with GPT-6.3 Astra (`gpt-6-astra`, finder call
  `f4484e12c4d5447594ffecabe6a8f53c`) found two confirmed findings (warning
  lost after a distribution; payroll using the bootstrap chart), fixed in
  `1782526`; recorded receipt
  `2026-12-28-llm-review-year-end-dry-run-comparison`.
- Independent second review with Claude Opus (`claude-opus-5-6`, verifier call
  `8fdd8577acd74070946e39fadf1e7c51`) found two must-fix closing blockers and
  one warning-amount issue, all confirmed locally and fixed in `184199f`;
  recorded receipt `2026-12-28-llm-review-year-end-dry-run-comparison-opus`.
- All 32 replayed commits remain in history with their original messages and
  authorship; none was dropped.

## Decisions for later review

- **Dry-run missing-comparison marker is a preview field, not a statement
  variant.** `CloseYearPreview.comparison_missing` is true while
  `statements.comparison` stays absent and blocker `comparison-required` names
  what to give. Alternative: add a `StatementComparison::Missing` variant.
  Rejected because the sealed enum should not gain a state that could be bound
  or archived by accident; the preview field and blocker stay outside the gate.
- **First fiscal year is allowed with opening balances, warning not blocking.**
  Candidate accounts are the chart retained-earnings role plus `2250`/`2251`
  (if present), and the warning reports the aggregated opening amount or the
  summed candidate postings in the first touching voucher. Alternative: block
  `first_fiscal_year` whenever opening balance exists; rejected because a
  mid-year change of system is legitimate and the issue asks for a warning.
  Alternative: use closing net or first single posting; rejected after the
  reviews showed distributions erased the net and split postings misstated it.
- **Entered comparison with no earlier-year activity skips only the opening
  cross-check.** Row sums, balance and result-row checks still run, and the
  skipped check is recorded in `ComparisonFigures.message` so approval binds it.
  Alternative: keep refusing every entered comparison without opening
  balances; rejected because mid-year and non-calendar opening vouchers date
  inside the closing year. Alternative: accept silently; rejected because the
  approval should state what was checked.
- **Unprojectable sealed previous year takes entered adopted rows.** When PMA
  projection fails on a legacy sealed year, `entered` rows are checked against
  the opening balances; without them start names the account and remedy and
  the dry run lists `comparison-required`. Alternative: attempt a legacy KPA
  reclassification even when PMA refuses an account; impossible while the
  current layout has no row for that account, so entered adopted figures are
  the only truthful comparison.
- **Memo rows are non-additive themselves and never mark a parent subtotal.**
  A shown memo row gets `subtotal: true`; empty memo placeholders do not turn
  a leaf carrying its own postings into a subtotal. Alternative: keep the old
  commit's parent-subtotal marking; rejected because it hid a leaf's own
  postings and broke the rule that non-subtotal rows sum to totals.
- **Read-only SQLite access is split by purpose.** Chart planning uses
  immutable read-only and refuses a non-empty WAL; offline payroll preview
  uses ordinary read-only so it can read beside a writer without schema
  migration. Alternative: one shared open; rejected because either chart
  planning would create `-shm` or payroll preview would fail beside a writer.
- **Payroll context selects the chart by payment date and validates each
  proposal by its own posting date.** Alternative: bootstrap base chart;
  rejected after review because a scheduled home reported and validated the
  wrong edition. Cross-year accrual and payment proposals are each checked on
  their posting-date chart.
- **Non-calendar/zero-net prior activity uses `has_prior_activity`, not
  `opening_balance.is_none()`.** Alternative: key on the opening-balance object
  alone; rejected because a prior year netting to zero still had earlier
  activity and must keep the opening cross-check.

## Not included

No authority service calls, no real company homes, no push, no changes to the
chart data or historical sealed archives, and no dropping of any replayed
commit. The reviewer's noted old-workflow run across an upgrade was not
addressed; it is a crash-plus-upgrade residual outside this issue.
