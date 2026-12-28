# Result: voucher-number-at-close

## What changed

- Added the R3 close-numbering modules
  `crates/ledger/src/store/voucher_numbering.rs` and
  `crates/ledger/src/store/journal_numbering_verifier.rs`, keeping the edits in
  `voucher_journal.rs` and `journal_verifier.rs` to dispatch so a parallel slice
  can rebase. The existing period-transition validation was extracted as
  `transition_period_in_tx` in `sqlite_fiscal.rs` and shared by legacy and
  journal homes; fiscal-year definition/sealing and attribution still refuse on
  journal homes (R5/R8).
- Conditional preview: `Ledger::period_close_preview` computes `H` over all
  registry rows (including void tombstones) and ranks each live unnumbered member
  of a posting period by `(posting_date, created_cs, created_idx)` with
  `~<period>:<H+rank>` labels; no preview is stored or reserved. Per-voucher
  `JournalVoucherView.preview` is a separate read-only object resolved through
  the calendar year's active month/quarter coverage (same overlap rules as
  transitions). Preview labels are never accepted by `VoucherId`, never stored in
  content/registry, and never appear in exports/reports; close content displays
  the preview and hides the compatibility creation-rank numbers.
- Close approval and permanent numbers: `PeriodCloseApproval` binds period,
  expected transition predecessor `(state, owner, period head seq/hash)`, `H`,
  ordered live `(id, version, content_hash, existing final number or null)`
  including already numbered members, and optional close-inputs hash.
  `seal_period_with_approval` writes one `period_change` changeset containing the
  exact `period.transition` op/header binding and one ordered `number.assigned`
  op per ranked live unnumbered member, updating registry `final_no` null→H+rank
  in the same immediate transaction with no new content or version. It rechecks
  ownership, period gates, the independent journal verifier and the approval
  under the lock; stale approval, overflow and mismatches refuse without a
  transition or numbers (only a rejection record). Exact request-ID retries
  replay the committed transition/assignments before inspecting current state.
  `Ledger::seal_period` on a journal home refuses `Closing→Sealed` without an
  explicit approved image (legacy homes unchanged).
- Period transitions on journal homes: begin close, reject close, seal (approved),
  reopen and VAT filing/replacement each append a `period_change` changeset
  recording the exact transition row sequence/hash, period, from/to, owner,
  filing fields, header predecessor head and, for seals, old `H`/close-inputs
  hash. Open→Closing/Closing→Open/Sealed→Open/Sealed→Closing ownership rules,
  mixed month/quarter coverage and sealed-year guards use the shared validation.
- Owner postings while Closing: added `create_voucher_with_authority` and
  `revise_voucher_with_authority`; the operation/intent records
  `(authority run_id, period)`, the writer checks the gate under the lock, and
  the verifier replays the historical owner check against period transitions.
- Independent verifier: `journal_numbering_verifier.rs` independently reads
  changesets/content/period transitions and replays them in order. It enforces
  exact `period_head` continuity on every changeset, claims every period
  transition exactly once with matching header/op/`after_period` fields,
  recomputes period transition hashes, from-state continuity, legal edges and
  predecessor ownership on owner-bound edges, and recomputes `H`, membership and
  rank order for every close. It refuses omitted, duplicate, early, reassigned
  and swapped numbers even when the resulting set is dense, and compares final
  registry `final_no` values both ways. The main verifier dispatches
  `period_change`/`period.transition`/`number.assigned` and accepts historical
  owner-authorized Closing postings.
- Process close integration: preview/approval is embedded in
  `ClosePeriodContent.numbering` on journal homes; the content hash binds the
  approved image but excludes the informational global changeset snapshot head,
  so unrelated postings do not invalidate an approved close. `run_seal` uses the
  approval from the content it checked against the gate (never a fresh re-read).
  A stale approved-but-unsealed journal close can be rejected with
  `run answer --gate ApproveClose --answer reject` and reclosed with a fresh
  preview; legacy homes keep their existing behavior. Added
  `ProcessEngine::open_with_gate` for library/tests; no CLI path enables the gate.
- Added `NumberAssignmentConflict` (`NUMBER_ASSIGNMENT_CONFLICT`) for stale
  close approval/overflow/explicit-approval refusal and updated the CLI error
  classifier exhaustively. No user guide, `--help`, skill or `CHANGELOG.md`
  change: no user command exposes the journal gate in R3.

## How it was verified

- `cargo test -p aggountant-ledger`: 202 tests passed (1 ignored cost test),
  including the new `crates/ledger/tests/it/voucher_numbering.rs` suite:
  preview ordering/leakage, two periods competing for H, concurrent closes,
  stale approval, move/void/restore, tied dates, empty/rejected close changeset
  boundaries, owner postings while Closing, legacy quarter close/reopen without
  double numbering, VAT filing/replacement self-edges, simulated reclose
  retaining numbers, active year-wide preview coverage, and explicit-approval
  refusal. Unit tests cover crash points 1–4 and 11–14 for close writes and
  refusals, verifier rejection of dense swapped/omitted/duplicate/early/
  reassigned numbers, stale period heads and ownership changes, and existing R2
  crash/checkpoint/refusal tests still pass. The randomized source-document test
  was extended with close/reject/reopen operations and checks the model's
  permanent numbers and preview labels after every step.
- `cargo test -p aggountant-process`: 295 tests passed, including journal close
  gate preview/numbering, unrelated-posting approval stability, stale-approval
  crash recovery reject/reclose, legacy gate-off crash behavior and bridge-number
  hiding.
- Reviews (both stored beside the issue):
  - Focused `/llm-review` with `gpt-6-astra` (call
    `17f0efa481704852868e7a2ee99cef44`, attempt
    `5aebfb0fc391429abf6c6bd42227b8b9`) found five confirmed defects (stale
    period-head prefix in replay, process approval re-read, stale crash recovery
    wedge, inactive month splitting quarter preview, missing predecessor-owner
    verification); all fixed in `ed4b3c7` (`review.md`, `assessment.md`/`.json`).
  - Independent second `/llm-review` with `claude-opus-5-6` on writer, verifier
    and gate parts (call `a92ed25ba18c4b20be407447874c79b5`, attempt
    `ebe065bf144d4bff8e1e765661ad4cb3`) checked the first fixes and found five
    confirmed should-fix defects (unrelated changeset head invalidating close
    approval, stale-reject behavior leaking to legacy, incomplete year-wide
    preview coverage, journal `seal_period` bypassing approval, bridge creation
    ranks shown as numbers); all fixed in `2a85d2d` and the non-blocking
    `after_period` replay gap was closed too (`review-opus.md`,
    `assessment-opus.md`/`.json`).
  - Model-performance receipt `2026-12-28-llm-review-voucher-number-at-close`;
    `status` shows both calls `logged`.
- Final workspace gate: `scripts/ci-local.sh` passed on the final tree after the
  last code commit `2a85d2d` and its result/issue commit, including fmt, clippy
  `-D warnings`, cargo-deny, user-guide check, and stable/MSRV/macOS-equivalent
  workspace build and tests (run through the machine's memory-queued wrapper as
  required).

## Decisions for later review

1. **No schema additions in R3.** Period transitions and number assignments use
   the existing v10 `period`/`period_transition`/`changeset`/`changeset_op`/
   `voucher_registry` tables. `period_change` changesets use header kind
   `period_change` with a `period_transition` binding object; `period.transition`
   has a null op id and `number.assigned` is one op per ranked member. Legacy v9
   schemas and gate-off code paths stay unchanged.
2. **Explicit approval for journal close.** `seal_period_with_approval` is the
   only journal path that writes `Closing→Sealed`; `Ledger::seal_period` refuses
   it with `NUMBER_ASSIGNMENT_CONFLICT` on journal homes instead of silently
   building a fresh approval. Process close uses the approval embedded in the
   preview it verified against the gate; legacy `seal_period` remains unchanged.
   This removes the earlier convenience path because it bypassed the
   approved-image and request-ID replay contract.
3. **Informational snapshot head is not part of close content hash.** The
   preview's global changeset `snapshot_head` is displayed but excluded from
   `ClosePeriodContent::content_hash`, while the embedded approval's period
   predecessor, `H`, ordered members and close-inputs hash remain bound. This
   prevents an unrelated posting elsewhere from invalidating an open close, while
   another period close changing `H` or an owner posting changing membership
   still makes approval stale.
4. **Year-wide active coverage for previews.** Per-voucher preview resolution
   treats any active month or quarter row in the calendar year as the year's
   coverage before falling back to local remnants, matching the period
   transition overlap rules. A Q1-sealed year previews April/May in Q2, and an
   inactive reopened Q1 row does not override a closed January month.
5. **Journal owner postings are recorded, not implicit.** `create_voucher_with_
   authority` / `revise_voucher_with_authority` record `(run_id, period)` in the
   op payload/intent digest; the verifier checks the historical period owner.
   Void/restore remain authority-less and refuse in Closing because the issue
   specifies owner postings and the legacy writer has no owner void path.
6. **Stale close recovery is journal-only.** `run answer --answer reject` is
   allowed for an approved-but-unsealed journal close still owned by that run
   (to recover from `CLOSE_CONTENT_CHANGED` after a crash); legacy homes keep
   refusing second answers and resume completes their approved seal.
7. **`PeriodVouchers` first/last numbers are null on journal homes.** The R2
   compatibility ordinal is never surfaced as a close-gate voucher number;
   `numbering` carries the conditional preview/approval instead. R6 owns the
   final consumer projection.
8. **Verifier breadth beyond the minimum.** The independent numbering replay also
   verifies exact `period_head` continuity on all changesets, transition
   `after_period` views, transition state/edge/owner rules, and final registry
   `final_no` equality. The main verifier still performs its full derived-state
   comparison; no numbering/ranking logic was added there.
9. **Error and documentation scope.** `NUMBER_ASSIGNMENT_CONFLICT` was added to
   the ledger error catalogue and the CLI exhaustive classifier only; the user
   guide error table and `CHANGELOG.md` were not changed because no user command
   enables the gate (R7/R8 document it then).

## What was not done or not covered

- No R4–R8 work: no bank facts/link changes, process references/attribution,
  ID-aware consumer format versioning, user commands, or real-home migration.
  Fiscal-year definition/sealing and attribution still refuse with
  `JOURNAL_NOT_ENABLED` on journal homes; R3 period tests do not need non-calendar
  year definitions.
- No user guide, `--help`, bundled-skill or `CHANGELOG.md` change: no CLI path
  enables the journal gate.
- No real or legacy home was converted; gate-off homes stay schema v9 and their
  existing tests pass unchanged. The full gate confirms the legacy period
  transition refactor preserves the v9 behavior.
- The process close gate was not benchmarked; R3 has no cost requirement, and the
  writer's added verification runs only on a close transition, not on every
  voucher posting.

## Acceptance criteria

- [x] The behaviour in "What the number promises" and the R3 row's required tests hold, each with a test.
- [x] A preview is never accepted as a reference and never appears in an export or a permanent field.
- [x] The independent verifier recomputes membership, order and the previous maximum from the state at that time, and refuses omitted, duplicate, early, reassigned and swapped numbers, also when the resulting series is dense.
- [x] A crash or a retry leaves either an open period without numbers or a closed one with all of them.
- [x] With the gate off nothing changes.

## Failed or incomplete tool/review steps

None. Both required external reviews returned complete, both model-performance
calls verified `logged` with their receipts, and no required step was skipped.
