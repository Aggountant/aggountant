# Assessment of the activation plan review

All four findings are confirmed and addressed in `plan.md`. These are design changes, not claims about shipped behavior.

| Id | Decision | Evidence and revision |
|---|---|---|
| F1 | FIX | No partial assignment escape for a normal full statement. `bank_event.rs:590–680` already has indexed requests and builds. Pin expansion, approval and sealing per entry; test overlapping replay across New Year. |
| F2 | FIX | `snapshot_path` uses only the chart digest; extending roles cannot create a distinct edition path. Retain the A-only retired-file path, freeze B, test both fresh and upgraded homes. This avoids a second multi-file replacement protocol. |
| F3 | FIX | Walked the schedule A → B in 2027 with a B voucher, then requested 2026. Neither append nor undo can do it. Permit just the last edge to start earlier; prove the added interval and preserve existing rollback evidence. |
| F4 | FIX | Both trace lookups call the global policy and journal export asks for undated accounts. Pass the selected policy through and use exact pins for names. Add both to slice 2. |

Local data check: parsed the proposed table against `fi-general-2026.json`, `pma-rows.json` and `kpa-rows.json`. All 19 ids are new and distinct, each row exists with the corresponding nature, and only 8020, 8310, 8360, 8370 and 8910 lack legacy period coverage. Compared presentation with Finlex PMA 1753/2015 Annexes I and V; the separate capital-loan line is additional detail, not a numbered Annex V row (OYL 624/2006 ch. 12 §2). No tax-deductibility conclusion follows from this check.

Simplicity: keep one selector, existing canonical snapshots, role parsers and calendar, and one date resolver. The old role file stays separate because its exact bytes are evidence. The plan avoids a second fiscal authority, per-voucher rewrites, a generic mapping engine and a second activation path for SIE4. The remaining proof is behavioral: compare old artifacts and interrupt publication in the implementation tests.
