# Year-end comparatives

## Where the comparison is stored and how approval binds it

The comparison is a field on `Statements`: `comparison: Option<StatementComparison>`,
serialized only when present (`skip_serializing_if = "Option::is_none"`, with
`#[serde(default)]` for old bytes). A new close always writes one:

- `sealed` — previous fiscal year sealed in this program under the current layout;
- `reclassified` — previous fiscal year sealed under the earlier KPA layout and
  recomputed account by account in the current PMA layout, with a notice that
  the earlier sealed statements are unchanged;
- `entered` — the adopted statements of the previous year, which was kept
  outside the program, entered as close input and checked;
- `first_fiscal_year` — the company's explicitly stated first fiscal year, with a
  message that there is no comparison.

Keeping the field inside `Statements` makes the comparison part of the exact
bytes `ApproveStatements` binds (`Statements::statements_hash`), part of the
`SealYear` statement hash, and part of the archived `tilinpaatos.json`
statement. A changed comparison changes the hash and cannot be approved on an
old gate; a new close needs a new approval. Older sealed statements deserialize
with no comparison and re-serialize to the same bytes and hash, so old seals
verify and render as before. No fiscal-store schema change is needed: the
previous year's figures are recomputed from the ledger, and a previous year's
layout is identified from its sealed `statements_hash` (trying the earlier KPA
layout with the available provenance) and from its archive provenance when
present.

## Input

`close-year` stdin gains optional `comparison`:

- omitted when the previous year is sealed in the program: figures come from
  the ledger and supplying input is refused;
- `{"kind":"first_fiscal_year"}` states explicitly that the company has no
  previous fiscal year; it is refused when a previous year is sealed or has
  opening balances;
- `{"kind":"entered","fiscal_year":2025,"start":"...","end":"...","rows":[{"row_id":"IS-1","amount":{"amount":"10000.00","currency":"EUR"}}]}`
  gives the adopted statements of a previous year kept outside the program.
  Missing input is never treated as a first fiscal year. Dates are optional for
  a calendar prior year and required when the fiscal calendar cannot supply the
  previous year's dates.

Entered rows are checked against the current PMA hierarchy: unknown or duplicate
row ids are refused, supplied subtotals and running totals must equal the rows
they add up to, the balance sheet must balance, the result row must agree with
the balance-sheet result row, and every balance-sheet row must agree with the
opening balances (the prior result is checked through its roll into retained
earnings). A refusal names the row id.

## Recompute from the ledger

For a sealed previous year, `project_year_statements` reads that year's
`fiscal_year_data`, projects it with the current layout, and copies its rows,
result and totals into the comparison. If the previously sealed year used the
earlier KPA layout, the current-layout projection becomes the `reclassified`
comparison; the old sealed statements and archive are not rewritten. The
comparison includes the previous year's period when that year was not a
calendar year, so a year of another length is shown as it was with its dates.

## Code and checks

- `domain`: comparison types, entered-row validation, opening-balance check,
  `Statements.comparison`; existing `compute_statements` keeps producing bytes
  without a comparison for old callers.
- `process`: comparison resolution shared by dry run and real run
  (`project_year_statements`), validation at start and preview, state input,
  archive/gate output.
- `cli`: `close-year start` input help, error catalogue if no new code, bundled
  `close-year` skill.
- `docs/user/fi` and `en`: explain the comparison column and how to give the
  previous year's figures in the first year; `CHANGELOG.md`.
- tests: two consecutive years equal row by row; entered figures accepted and
  refused row by row for a balance item, subtotal and result; reclassified
  previous layout with old seal/archive unchanged and still verifying; old
  sealed home still verifies and renders byte-for-byte; first fiscal year
  explicit; missing input refused; non-calendar prior year dates.

No schema change, no chart data edits, no correction of earlier years through
equity, no history import, notes or signed document.
