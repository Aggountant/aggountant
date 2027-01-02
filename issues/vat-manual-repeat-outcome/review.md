# Review: VAT filing three message fixes

- **Finder:** gpt-6-astra (role `finder`, call `c44802b1c87a417082a7f2507c4db49c`)
- **Verifier:** not called; routine rigor and local evidence settled the one
  candidate finding, with no mandatory independent gate.
- **Snapshot:** diff `69ea896f..de778483`; the finding below was fixed in
  `3452ca8d`, with the retry wording refined in `764271db`.
- **Risk:** routine; messages, journal event and manual completion response,
  with no figure, authority call or sending condition changed.

## F1 — should-fix, confidence high: retry guidance drops the restored-home safety warning

**Location:** `crates/process/src/lib.rs:464-473`

**Claim:** The new `VAT_STATUS_UNKNOWN` branch of `Fold::next` says this run's
approval attempt sent nothing and directs approving the same run again when
the status read returns. It removed the restored-home warning the fallback
message retained.

**Evidence:** The refusal event proves only that this run's approval stopped
before dispatch. A restored journal cannot show whether the original home
submitted later, and the pre-send read cannot rule that out while the
authority's status lags. The fallback message (`lib.rs:451-457`) kept the
warning; the new branch dropped it.

**Impact:** Restoring a home after a failed pre-send read and then following
`run show`'s retry command could submit a return the original home already
filed once authority processing catches up.

**Fix:** Keep the single approve command, say that this approval attempt sent
nothing, and retain the restored-copy caveat and OmaVero check. Fixed in
`3452ca8d` and `764271db`; `crates/cli/tests/it/file_vat_cli.rs` asserts the failed-read
guidance still warns about a restored copy.

## Unresolved uncertainty

None found.

## Dropped candidates

0 candidates were dropped.

## Coverage

Read the complete committed diff and the surrounding VAT filing, journal fold,
CLI text rendering, catalogue and guide text. The finder did not run builds or
tests; focused process and CLI file-VAT tests were run locally, and the full
local gate was run separately.
