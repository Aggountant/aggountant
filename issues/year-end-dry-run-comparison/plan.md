# Plan: replay the year-end line and implement the dry-run comparison

## Part 1 — replay `year-end-old-base..year-end-old-tip`

All 32 commits were cherry-picked in order onto the reviewed year-close branch, each keeping its message and authorship. Conflicts were resolved by meaning; clean picks are listed without a note.

| Old commit | Subject | New commit | What changed in meaning or resolution |
|---|---|---|---|
| `438400c` | issues: file year-end-comparatives | `0395e1d` | Clean replay; no semantic change. |
| `3b54480` | feat(chart-edition): freeze A and prepare additive edition B | `5d1e881` | Conflicts in `pma.rs`, its tests and `CHANGELOG.md` were additive; both sides kept. The chart-edition proof compiles against the reviewed PMA policy with the memo/subtotal changes. |
| `d6dff32` | fix(chart-edition): close review findings before landing | `99a05af` | Clean replay; no semantic change. |
| `3e28c10` | issues: close chart-edition-data with result, review and assessment | `a79f3a5` | Clean replay; no semantic change. |
| `103d4ef` | issues: file vat-unfiled-warning-before-cutover | `ed4e722` | Clean replay; no semantic change. |
| `7648c5c` | docs(issues): plan year-end comparatives storage and binding | `b9837f6` | Clean replay; no semantic change. |
| `9b513e7` | feat(close-year): show previous year figures beside year-end statements | `84b5a11` | Merged the reviewed hand-kept-asset and dry-run statement code with the comparison feature: imports are the union, `CloseYearInput` carries both `comparison` and the hand-kept asset rules, and the existing tests keep both reviewed asset cases and the new comparison input. |
| `a335ff0` | docs: describe year-end comparatives in guide, help and skill | `53f79b3` | Guide, error catalogue and `CHANGELOG.md` conflicts kept the reviewed hand-kept-asset, maturity and error wording and added the comparison paragraphs and rows. |
| `02a9d99` | fix(close-year): require comparison dates to precede the closing year | `4420f8b` | Clean replay; no semantic change. |
| `f3d00d3` | fix(statements): keep the subtotal marker of a memo row's parent | `2b7a569` | Meaning refined: the old commit marked a parent subtotal even for an empty memo placeholder child, which conflicts with the reviewed rule that a leaf carrying its own postings is not a subtotal. Memo rows still never add to their parent; a shown memo row is itself marked non-additive (`subtotal`) while an empty placeholder does not turn a leaf into a subtotal, so summing non-subtotal rows gives the totals in both comparison columns. |
| `47e0654` | fix(close-year): match entered dates to the defined previous year | `8232a23` | Clean replay; no semantic change. |
| `9d0b5b7` | fix(close-year): recognize every earlier KPA layout version | `443a0e5` | Import conflict kept the reviewed plural `legacy_depreciation_lines` API plus the chart-specific KPA policy lookup. |
| `54d9f69` | fix(close-year): complete comparison rows and accept memo disclosures | `ee38d78` | Clean replay; no semantic change. |
| `f507dea` | fix(close-year): keep approved zero rows in the next comparison | `d4122af` | Import conflict kept `AssetSource` and the reviewed `legacy_depreciation_lines` names beside `retain_approved_zero_rows`. |
| `21598ef` | issues: close year-end-comparatives with result, review and assessment | `10adee2` | Clean replay; no semantic change. |
| `24af441` | wip(chart-per-year): selector reading and dated routing | `3048805` | Clean replay; no semantic change. |
| `d8b299f` | test(chart-per-year): cover selection, mixed VAT, attribution, bank boundary | `96e82ad` | Clean replay; no semantic change. |
| `f54a174` | fix(chart-per-year): preserve committed replays on original pins; document selection | `6acb351` | `Ledger::validate_seal` conflict merged the reviewed `seal_replay_or_check_period` refactor with replaying a committed natural key on its original chart pin. Integration also adapted `voucher_proposal_context` to the per-year chart API (bootstrap base plus exact snapshot) because the chart-per-year commit removed the undated accessors it used. |
| `81059a5` | fix(chart-per-year): route close-year and comparisons through year selection | `8cd79fe` | Import conflict kept `AssetSource` and the reviewed plural depreciation replay helper beside the year-selected chart helpers. |
| `88f5018` | fix(chart-per-year): prove selected edges against the home's role overrides | `b64a5cb` | Clean replay; no semantic change. |
| `4c353d3` | fix(chart-per-year): address independent review findings and record reviews | `6c08f1b` | Clean replay; no semantic change. |
| `a927673` | style: format chart-per-year changes | `f14a62e` | Formatting import conflict kept the same reviewed names and added `kpa_policy_version_for_chart`. |
| `c40beed` | issues: close chart-per-year-reads with result and reviews | `69d813c` | Clean replay; no semantic change. |
| `1f8cff4` | issues: file year-end-dry-run-comparison | `416280a` | Clean replay; no semantic change. |
| `9384f16` | docs(chart-activate): plan activation, rollback and publication stops | `e113c00` | Clean replay; no semantic change. |
| `b09c7f6` | feat(chart-activate): expose reviewed activation and rollback commands | `4e50606` | `CHANGELOG.md` conflict kept the reviewed hourly-wage and hand-kept-asset entries, added the chart activation entry and kept one updated second-edition entry. |
| `2f72591` | fix(chart-activate): address first review findings | `f24abdf` | `sqlite_fiscal.rs` conflict: kept the reviewed chart-activation immutable read-only open (refuses a missing database and an uncheckpointed WAL). Integration split the offline payroll preview onto its own ordinary read-only open so it still reads beside a live writer without migrating, while chart planning stays immutable. |
| `e7823ca` | fix(chart-activate): address second review findings | `605ae16` | Clean replay; no semantic change. |
| `a8c0d7d` | docs(chart-activate): record reviews and assessments | `d759f92` | Clean replay; no semantic change. |
| `87bd260` | feat(chart-init): default a fresh home to the second chart edition | `350c336` | `CHANGELOG.md` conflict kept the reviewed entries and added the fresh-init second-edition entry. |
| `8f58ca7` | docs(chart-activate): record result and close the issue | `cb80b08` | Clean replay; no semantic change. |
| `1f86540` | issues: file chart-edition-missing-accounts | `b828208` | Clean replay; no semantic change. |

The integration and Part 2 commits after the replay are `81556b7` (conflict
follow-ups, interactions and the dry-run comparison implementation),
`1782526` (first-review fixes) and `184199f` (independent-review fixes). They
also add one test for each interaction found:

- subtotal rule, memo rows and explicit zero rows: non-subtotal rows sum to the
  balance-sheet totals in both the current and comparison columns;
- a hand-kept asset and both of its warnings on the second chart edition, with a
  previous-year comparison, and B-only fixed-asset accounts named in the
  outside-register warning;
- an older sealed depreciation line replayed while the closing year is edition A
  and the adjustment is pinned to edition B, leaving the sealed year's archive
  bytes, hash and the following year's comparison unchanged;
- statements sealed before the maturity-notice and comparison changes keep their
  exact bytes and hash (old notice shape without `long_term_accounts`, no
  `comparison`).

## Part 2 — `year-end-dry-run-comparison`

Design:

- Only `preview_close_year` tolerates a missing comparison. When the close needs
  the previous year's comparison (prior year not sealed, opening position
  available) and the input omits it, the dry run adds a named blocker
  `comparison-required: ...` and computes the current year's statements with no
  comparison, setting `comparison_missing: true` on the preview. Every other
  blocker, warning and draft statement stays visible. `start_close_year` keeps
  strict validation and refuses before creating a run; a supplied-but-wrong
  comparison is still refused by row in the dry run. `compute_year_statements`
  and the `ApproveStatements` binding refuse statements with no comparison, so
  nothing without one reaches a gate, seal or archive.
- `{"kind":"first_fiscal_year"}` is allowed when opening balances exist (the
  prior sealed year still refuses it and points to the ledger comparison). When
  the year's ledger balances carry an earlier year's result or retained earnings
  (the chart's retained-earnings account, 2250, or the result account 2251, from
  an opening balance or a current-year opening voucher), dry run and gates emit
  the non-blocking warning `CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT` naming the
  account and balance. The warning uses the aggregated opening balance amount
  when one exists, otherwise the summed postings within the first voucher that
  touches the account, so later distributions and split postings do not hide or
  misstate the opening evidence.
- An `entered` comparison whose ledger has no earlier-year activity (for example
  a mid-year change whose opening voucher is dated inside the closing year)
  skips only the opening-balance cross-check; its own row sums, balance and
  result-row check still run, and `ComparisonFigures.message` records the
  skipped cross-check so approval binds it. If a sealed previous year cannot be
  projected in the current PMA layout (for example a legacy KPA sealed year with
  `8010`), an `entered` comparison for that year is accepted and checked
  against the opening balances; without it start refuses naming the account and
  the dry run lists `comparison-required` with that remedy.
