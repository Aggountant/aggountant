# Result: chart edition data (slice 1)

A is frozen and B is prepared as an additive edition that nothing selects yet.

- `crates/ledger/data/fi-general-2026.json` is unchanged and remains the only
  bootstrap chart. `crates/ledger/data/statement-account-roles.json` is
  unchanged legacy A evidence; its whole-file hash still feeds prior-year
  openings for A.
- `crates/ledger/data/fi-general-2026-02.json` is the second edition of
  `fi-general-2026`, with `chart_date` `2026-12-28` and the proposed
  accounts (40 in all after `@chart-edition-missing-accounts`,
  `@chart-edition-reserve-fund` and `@year-close-review-fixes`). `data/PROVENANCE.md` records its origin and the full production
  version `fi-general-2026@a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06`.
- The accounts are mapped in `crates/domain/data/pma-rows.json` and in the
  B-only period policy in `crates/domain/data/kpa-rows.json`. The legacy KPA
  policy and version stay unchanged for A and for any third-party chart sharing
  a number; the B policy has version `2026-02` and is selected by exact chart
  version.
- Both editions are registered in `BUNDLED_CHARTS` with A -> B as the reviewed
  successor. The bundled VAT and settlement registries carry exact B entries
  and keep emitting the A-only root tables for a home bootstrap. B's complete
  role metadata is frozen in
  `crates/ledger/data/chart-roles/a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06.json`
  (`schema_version`, `chart_version`, `vat`, `settlement`,
  `retained_earnings_account`), with retained earnings on 2250 and 2251 still
  refused and derived.
- The production proof (`verify_additive_edition`) compares the actual chart,
  roles, settlement, retained-result evidence and PMA/KPA mappings of the
  registered pair, including home/installed copies against the frozen bundled
  sidecar. It uses the existing snapshot, account, kind, disjointness, VAT and
  settlement validators and refuses every mutated proof dimension instead of
  checking a hand-written exception list.
- `home upgrade` stages only missing material: both chart snapshots, the frozen
  B sidecar, and root role files from the home's own bootstrap edition. A
  missing sidecar whose frozen roles conflict with the home's own root table is
  reported `Unavailable` and not written, so the existing selection keeps
  opening. Existing differing files are left untouched; the retired A VAT
  extension still applies only to legacy A. `init` stages both snapshots and
  the B sidecar while still selecting A.
- The user guide (Finnish and English upgrade pages), `CHANGELOG.md` and the
  masterdata ownership rules in `crates/ledger/AGENTS.md` and
  `crates/domain/AGENTS.md` describe the additive staging and the frozen A
  evidence.

## How verified

- On the final tree, `scripts/ci-local.sh` passed: fmt, clippy, cargo-deny,
  stable and MSRV 1.89 builds and tests, and the user-guide check including the
  practice month.
- `crates/ledger/tests/it/chart_edition_data.rs` passed, covering the golden
  old home with two sealed years, external opening, nonzero carry, monthly
  report and VAT evidence surviving upgrade byte for byte; the previous home
  layout reading the unchanged root files with only B snapshot and sidecar
  added; fresh staging and no-op upgrade; interrupted staging retry; malformed
  or conflicting staged material; custom and retired home tables; B's
  canonical sidecar projection hash; the conflicting-root-table sidecar
  refusal; and a balance-only company-chart prior year keeping the legacy
  evidence hash.
- `crates/domain/src/chart_edition/tests.rs` and the PMA proof tests passed,
  covering the bundled A -> B proof, every mutated proof dimension (chart
  superset, name/kind, VAT roles, settlement, retained result, PMA row,
  maturity, contra/opposite, refusal, KPA row and additions), every new
  account's row and maturity, mixed long/short subtotals, both impairment
  signs, both full and abridged renderings, the separate capital-loan
  presentation, and B's periodic KPA mapping including 8020, 8310, 8360, 8370
  and 8910 without changing third-party charts.
- Every proposed account was checked against `crates/domain/data/pma-rows.json`
  and the cited law (PMA 1753/2015 ch. 2 §§1, 4–6, Annexes I and V; KPL
  1336/1997 ch. 4 §6 for 1751/2761; OYL 624/2006 ch. 12 §2 and KPL ch. 5 §5c
  for the separate capital-loan presentation). All rows and maturity terms
  agree with the table; no lawful reading differed, so no row was changed.
- Review: one focused `/llm-review` with GPT-6.3 Astra (`gpt-6-astra`) on commit
  `3b54480` against `feature/year-end`, call
  `603d218b07e54923b94afe6260ebca89`, found F1 (upgrade installed a conflicting
  sidecar), F2 (balance-only company-chart home gained a retained-role
  requirement) and F3 (the production PMA proof compared the policy with
  itself). All three were confirmed locally, fixed in `d6dff32`, and have
  regression tests; review and assessment are in `review.md` and
  `assessment.md`.

## Decisions for later review

- **Frozen A PMA evidence in a data file, not an inline test snapshot.** Added
  `crates/domain/data/pma-rows-a.json` as A's pma-1 baseline and pointed the
  production proof at it. Alternative: keep the proof against the current
  `pma-rows.json` and rely on mutation tests. Rejected because the production
  call was then comparing the policy with itself (review F3); freezing the
  evidence lets the proof catch a moved old mapping or maturity term. Any
  future edition extends `pma-rows.json` and never edits the frozen A baseline.
- **B's periodic policy is a versioned derivation scoped by exact chart
  version.** `kpa-rows.json` keeps the unchanged legacy rows and adds a
  `chart_policies` entry naming B, derived with version `2026-02`. Alternative:
  add 8020/8310/8360/8370/8910 to the legacy rows. Rejected because a
  third-party chart sharing one of those numbers would inherit the mapping.
- **Single-edition sidecar separate from the root role tables.** B's roles are
  installed as `chart-roles/<digest>.json` and loaded for its exact version;
  the root tables keep their A-only legacy shape and bytes. Alternative: make
  the root tables multi-version for every home. Rejected because existing
  homes may have company-approved role files and because A's role bytes and
  statement evidence must stay unchanged. A home table and a sidecar naming
  the same version must agree; a conflict is refused, and upgrade does not
  install a conflicting missing sidecar.
- **`init` stages B's snapshot and sidecar without selecting B.** Both editions
  are proven and B is staged so a fresh home has the bundled material ready,
  while `chart_version` remains single-version A and the root tables remain
  A-only. Alternative: stage B only through `home upgrade`. Rejected because a
  fresh home would then need a later upgrade solely to obtain bundled material;
  staging does not select B and leaves `init`'s active-chart contract as before.
- **Prior-year opening evidence by target version.** A keeps the legacy
  whole-file `statement-account-roles.json` hash; B uses the canonical
  `{schema_version, chart_version, retained_earnings_account}` projection of
  its sidecar, checked against the bundled definition. A balance-only prior
  year on a company chart without a registered role definition keeps the
  legacy hash because no result rolls. Alternative: hash the growing registry
  or always require a retained-earnings role. Rejected because it would change
  old closes or break balance-only company-chart homes (review F2).
- **Upgrade keeps the old selection usable when its own root table conflicts
  with the planned B sidecar.** The sidecar is reported `Unavailable` with the
  conflict reason and not written. Alternative: refuse the whole upgrade or
  rewrite the company table. Rejected because the existing selection is valid
  and must keep opening, and company masterdata is never rewritten (review F1).
- **No selector, CLI command or v2 `chart_version` format in this slice.**
  Activation, rollback, `chart list --at`, reader/writer date routing and fresh
  `init` defaulting to B remain for later slices of the plan. The guide changes
  are limited to what `home upgrade` now stages.

## Not included

No `chart` activation/edition/rollback commands, no multi-entry schedule
format, no change to `init`'s selected chart, no date-based chart selection in
reporting, VAT expansion, bank import or journal export, and no change to
higher-slice close-year or process code.
