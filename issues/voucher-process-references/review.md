# Focused review — voucher-process-references (R5)

- **Reviewer:** `gpt-6-astra` (consult-llm role `finder`, call `36f957dad09d4ba9942e848371de4895`, attempt `834de5ef40c14b17a5bba333b0321d84`).
- **Scope:** first required focused review of the R5 implementation (process references and dependency gates, journal year attribution and year seal, independent verifier, process integration and tests) against `issues/editable-vouchers/plan.md`, `issues/voucher-process-references/item.md` and `plan.md`.
- **Snapshot reviewed:** commit `f1d9e66` (diff against `feature/voucher-model`); static review only, no builds or tests run.
- **Outcome:** four findings (F1-F4), all confirmed and fixed in `f3731f2` with regression tests. The independent second review then checked the fixes and the named risk areas.

## Findings and fixes

### F1 — Permanent dependencies could be released through the public writer (must-fix)
`build_release_dependency` and the process-year verifier allowed releasing any dependency kind. Only an obligation is resolvable; releasing a payroll, attribution or other permanent dependency removed its protection. Both writer and verifier now permit release only for `Obligation`, with negative tests for payroll and attribution releases.

### F2 — Natural-key reuse silently discarded newly requested dependencies (must-fix)
The process-reuse path returned existing current entries without recording the supplied binding or dependencies, so a repeated hunt could mark a candidate matched without a matched-receipt protection. Reuse now checks every requested dependency against the current live entries; missing dependencies on a single current entry are recorded atomically in a `process.adopt` changeset with the new pending process effect, and ambiguous split or empty documents are refused with a message naming the recorded run to resume.

### F3 — Legacy attribution rows were folded without proving their frozen boundary (must-fix)
The verifier loaded the current legacy table without checking that it was a frozen prefix. Every journal changeset header now has to bind the same `attribution_head`, the changeset itself must keep the legacy head unchanged, and the final legacy table count/head must equal that bound prefix; an append after the frozen prefix is refused. A migrated home whose legacy rows precede the first journal changeset is still folded.

### F4 — Same-year replay of a legacy attribution looked in the wrong table (should-fix)
`existing_attribution` built its replay from `journal_attribution` even when the attribution came from the frozen legacy numeric table. Replay now constructs the outcome from the owning table (including the snapshot API's result lookup) and does not insert a duplicate journal row.

## Coverage

The finder examined process effect storage and completion, dependency release and reuse, dependency gates on generic changes, year attribution/sealing, legacy/new attribution folding, verifier replay, process integrations and tests. It raised no other defect in those areas; its four findings are covered above. Static review only; the caller ran the local test suites and gate after the fixes.
