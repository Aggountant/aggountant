# Result: bundled chart edition activation

Implemented in three slices, now landed and reviewed:

- `@chart-edition-data` froze edition A and prepared the additive edition B
  snapshot, frozen role sidecar, registry entries, PMA/KPA mappings and proof.
- `@chart-per-year-reads` made the selector the per-fiscal-year authority and
  routed every reader and writer through the selected edition, including VAT,
  statements, reports, journal export, bank imports and attributed adjustments.
- `@chart-activate-command` added `chart editions`, `chart activate` and
  `chart rollback`, the process preflight, read-only planning, atomic
  publication, rollback evidence and the fresh-`init` default to edition B.

The plan's checklist is implemented and its invariants live in the code,
`crates/ledger/AGENTS.md`, `crates/domain/AGENTS.md` and the user guide. Per its
own instruction, `plan.md` is removed now that the implementation landed.
