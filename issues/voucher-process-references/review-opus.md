# Independent review — voucher-process-references (R5)

- **Reviewer:** `claude-opus-5-6` (consult-llm role `verifier`, call `495fe3229b5e48f090bcde8db8a8da8e`, attempt `d00792c37594436fa6d34ae66f4dd565`).
- **Scope:** required independent second review of dependency gates, crash recovery, year attribution/sealing and the independent verifier after the focused-review fixes, against the epic plan, item and plan.
- **Snapshot reviewed:** commit `f3731f2` (after F1-F4 fixes); static review only, no builds or tests run.
- **Outcome:** six further findings (V1-V6), all confirmed and fixed in `a47043a` with regression tests. The first four findings were confirmed fixed; no generic change path bypassing the dependency gate was found.

## Findings and fixes

### V1 — The verifier judged past year definitions by today's active quarters (must-fix)
Year-definition replay queried the current `period` table instead of the period state at that changeset, so a valid sequence of two non-calendar definitions followed by an active calendar-year quarter could fail verification irreversibly. Replay now checks active periods from the header-bound `period_states` at each changeset; an integration test covers the two-definition then quarter-close sequence.

### V2 — A repeated capture run with an obligation could never succeed (should-fix)
The focused reuse rule required the exact obligation dependency id from the new run, so a new run reusing the voucher could not adopt its obligation dependency. The writer now validates a missing dependency against the current single live entry and records it atomically with a pending process effect in a `process.adopt` changeset (verified by the independent verifier); split or retired documents refuse with the recorded run named. Refusal text also names the process effect to resume when one exists.

### V3 — The verifier trusted the seal's own list of required periods (should-fix)
Year-transition replay iterated only the payload's `required_sealed_periods`. The writer now derives the year's coverage from its calendar and active periods before sealing, and the verifier independently derives the same month/quarter set from the replayed calendar and historical period states, requiring exact equality and every period Sealed.

### V4 — A missing payroll dependency passed verification (should-fix)
Create replay rejected payroll dependencies without a payroll key but did not require a payroll dependency for every `hourly-pay:` key. Replay now builds the expected payroll dependencies for every such key and compares ids, references and kinds both ways, like corrections.

### V5 — Hunting a matched transaction again erased its match record (should-fix)
`Intake::upsert` reset a matched candidate to Pending and dropped its pinned voucher reference, and a later discard overwrote it. A matched candidate is now returned unchanged by upsert, and discard leaves an already matched candidate matched with its voucher reference. Covered by the rehunt-and-discard process test.

### V6 — Gate-off homes got a changed intake format (should-fix)
`matched_voucher` was serialized as `null` on gate-off homes, changing the intake JSON and previous-binary compatibility. It is now skipped when absent; a gate-off test checks the serialized candidate omits the field.

## Test gaps addressed after this review

The process capture and hunt crash tests now append the gate answer to the run journal and call the `resume_*` functions rather than `answer_*`, exercising crash recovery on the journal home. The V1 definition sequence, V2 reuse adoption, V5 rehunt/discard and V6 gate-off JSON shape have focused tests. Static review only; the caller ran the local test suites and gate after the fixes.
