# Result: year-end statement preview

`close-year start --dry-run` now returns `statements`, the income statement and
balance sheet as they would be with the input's depreciation, accruals and
corrections included. The preview calls the real run's statement projection
(`project_year_statements`): planned vouchers are overlaid on the books in
memory using the closing year's effective date, and the same projection is used
by the real run at `ApproveStatements`. The dry run reports the result before
taxes, taxes, profit for the year and total assets through the statement rows,
with the same warnings, maturity notice and blockers as the real run. It writes
nothing to the books, run state or archive.

An adjustment already attributed to the year from a rejected run is recognised
by its natural key and is not added a second time; a new run with the same input
reaches equal statement bytes. A statement figure the layout cannot classify is
listed in `blockers` as `statements-refused`, naming the account, and a failed
balance-sheet identity as `statements-unbalanced`, so the dry run names the
refusal that would stop the first approval. When the previous year is still
open and the opening position cannot be built, `statements` is absent and the
existing `previous-year-not-sealed` blocker explains why.

The user guide (Finnish and English task and readiness pages), `close-year`
`--help`, the error catalogue, the bundled `close-year` skill and `CHANGELOG.md`
describe the projected statements and tell the user to check the preview before
starting.

## How verified

- `scripts/ci-local.sh` passed: fmt, clippy, cargo-deny, stable and MSRV 1.89
  builds and tests, user-guide check including the site build and practice month.
- `cargo test -p aggountant-process --test it close_year::` passed (66 tests),
  including row-by-row equality of the preview with the real run's
  `ApproveStatements` gate for the Esimerkki Oy fixture with accruals,
  depreciation and a tax accrual; byte-for-byte unchanged home (books, runs,
  archive) before and after a blocked preview and a preview whose previous year
  is open; no double-counting after a rejected run; the named statement refusal;
  non-calendar and all other close-year tests.
- `cargo test -p aggountant --test it close_year_cli::` passed (7 tests),
  including JSON dry-run output containing `statements` and creating no run.
- Review: one focused `/llm-review` with GPT-6.3 Astra (`gpt-6-astra`) on commit
  `4cf507b` (rebased as `f8aa072` with the same diff), call ID
  `1548abc8e3754481a97ee22b488beaec`, returned no findings;
  review and assessment are in `review.md` and `assessment.md`. Model receipt:
  `2026-12-28-llm-review-year-end-statement-preview`.

## Decisions for later review

- **One shared projection, not a second statement calculation.** The preview
  uses `project_year_statements(state, true)`, overlaying the planned vouchers
  on the books in memory; the real run uses the same helper with the sealed
  chain. Alternative: call the statement gate's code path only after temporarily
  sealing vouchers or duplicate the fold in the preview. Rejected because a
  separate calculation could drift from the approved bytes, and the preview must
  write nothing.
- **Statement refusal is a named blocker, not a swallowed omission or a
  dry-run error.** An unclassifiable figure becomes `statements-refused: ...`
  naming the account, and an unbalanced result becomes `statements-unbalanced`;
  `would_start` is then false because the first approval would refuse the same
  input. Alternative: return the `STATEMENTS` error from the dry run or leave
  `statements` absent. Rejected because the dry run exists to collect blockers
  and show the rest of the figures before starting, while silently omitting the
  refusal would hide it until the first approval.
- **Project statements even when an adjustment period or month is blocked.**
  The preview builds the projection state with the closing year's effective
  date when the next open period is unavailable, so statement figures are
  available while months or the target period are still unresolved. Alternative:
  project only when `close-year start` could start. Rejected because the
  previous preview already computes depreciation and blockers before the year is
  startable, and the statements use the same attributed-year projection.
- **Keep the top-level `maturity_notice` beside `statements`.** The preview also
  carries the maturity notice at its old field as well as inside `statements`.
  Alternative: remove the top-level field. Rejected because existing preview
  consumers and tests read it, and the value comes from the same projected
  statements.
- **No new error code.** The preview reuses `STATEMENTS` and the existing
  blocker string vocabulary; the error catalogue names `statements-refused`.
  Alternative: a new `CLOSE_YEAR_PREVIEW_BLOCKED` code. Rejected because the
  underlying refusal is already `STATEMENTS` and the start blockers use string
  items rather than new codes.

## Not included

No official financial statements document, comparative columns, chart edition
activation, store migration or change to the sealing/approval sequence. The
preview does not show tase-erittelyt or liitetiedot; those remain at their gates
after the adjustments are approved.
