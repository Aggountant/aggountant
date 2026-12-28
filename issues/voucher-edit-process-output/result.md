# Result — voucher-edit-process-output (R5a)

## What changed

Slice R5a makes process-produced vouchers changeable without dropping the
protections that still matter. The gated journal is now schema v13 on fresh
gate-on homes (no converter for v12; gate-off homes keep schema v9 and their
existing code paths).

- **Dependency disposition and transfer model (`voucher_process.rs`,
  `voucher_journal.rs`, schema v13):** only `Obligation` and `MatchedReceipt`
  dependencies are transferable. `DependencyDisposition` (with optional
  `ObligationDisposition::Follow|Settle`, `MatchedReceiptDisposition::Follow|
  Unmatch|Discard`, a split `transfer_target_index`, and per-dependency
  `target_indices`) is passed through companion Ledger methods
  (`edit_voucher_with_dependencies`, `split_voucher_with_dependencies`,
  `merge_vouchers_with_dependencies`, `void_voucher_with_dependencies`,
  `dismiss_bank_event_with_dependencies`); the existing methods use the default
  and preserve existing call sites. Completed process effects remain permanent
  provenance and no longer protect their voucher; pending effects still refuse
  and name the run and resume key. Changing the payable (VAT-expansion source
  sums when both drafts carry expansions, otherwise total debit; mixed
  expansion/no-expansion counts as changed) or counterparty (`buyer_vat_id`) of
  an open-obligation voucher requires an explicit Follow or Settle; split and
  merge set the same requirement for the named part/survivor. A move to another
  posting period with an open obligation or matched receipt is refused. Merge
  refuses joining two different receipts or two different obligations by name.
  Void requires an obligation end (`Settle { reason }`) and receipt
  `Unmatch`/`Discard` with reasons; refusal messages name what to add. Payroll,
  attribution, correction, proposal and year-close dependencies remain closed to
  generic change.
- **Changeset operations:** null-id `dependency.transfer`,
  `dependency.release` and `dependency.restore` ops are written in the same
  changeset as the voucher retire/reverse/create ops, with the same savepoint,
  intent digest, rejection log, sidecar lock and checkpoint crash points.
  `voucher_dependency` becomes the append-only-verified projection of current
  attachment/state (`last_cs`, `released_cs`, `release_action`,
  `release_reason`); evidence, bank links, natural-key lookup and undo
  restoration follow the fresh entries.
- **Undo:** reads the target's dependency transfers/releases, refuses later
  payment/other dependency changes or bank links/filings recorded meanwhile,
  restores each dependency to the recreated prior-slot entry (including after a
  release that ended an obligation), and accepts nested undo through the slot's
  current live representative while the slot still originates from the target.
- **Process files follow the journal (`journal_refs.rs`, `intake.rs`,
  `obligation.rs`, `hunt_receipts.rs`):** reconciliation applies the journal's
  dependency state to obligation and intake files idempotently, applies a
  receipt release once keyed by its changeset so a later discard sticks, fails
  closed when a journal dependency has no process record, and is a no-op on
  gate-off or unreadable non-journal homes. Re-hunting and approving a natural
  key whose voucher was voided and released is refused before recording the
  gate answer, naming the undo-or-new-transaction path. Obligation resolve
  records settled resolution fields only on journal homes; gate-off JSON stays
  byte-compatible.
- **Independent verifier (`journal_process_verifier.rs`,
  `journal_verifier.rs`, `journal_numbering_verifier.rs`):** replays every
  transfer, release and restoration, checks the release's operation shape
  (receipt release and obligation `ended` only in a void; `settled` only with a
  replacement), requires every dependency changed by an undo target to be
  restored, and rejects open dependencies on retired/changed entries, missing
  release reasons, another-document transfers and tampered projections.

## How verified

- Full `scripts/ci-local.sh` passed through the required memory-queued wrapper:
  stable fmt, clippy `-D warnings`, cargo-deny, user-guide check (site build and
  practice month), and stable + MSRV workspace build/tests. All 56 test-binary
  result groups passed with 0 failures.
- Focused suites: ledger integration 248 passed + ledger unit 75 passed (22
  tests in `voucher_process_refs.rs` plus the new crash-boundary unit test);
  process integration 309 passed (9 tests in `journal_process_refs.rs`,
  including the four requested E2E journal-home flows and process-file
  reconciliation after stale files). Existing R4a/R3/R2/R5 suites remain green.
- Randomized source-document oracle extended with process-produced voucher
  edits and voids (with Follow/Settle/end dispositions), alongside existing
  create/complete/release/attribution year-seal coverage.
- Reviews (stored beside the issue):
  - Focused `/llm-review` with `gpt-6-astra` (call
    `651bd0f7dd574a3cb3195b7493edd69f`, attempt
    `4d896352e4c2450d85973c8ebe30459b`, role finder at head `0fe3903`) found
    five confirmed defects F1–F5 (undo restore completeness, fail-closed
    reconciliation, nested undo, split payable statement, void-only receipt
    release in replay). All fixed in `ea76c8e` with regression tests;
    `review.md`, `assessment.md`/`.json`.
  - Independent `/llm-review` with `claude-opus-5-6` (call
    `05ad9f100589463d94f42ffa9fa72d62`, attempt
    `deffe6320bd14e188892949c87cab34a`, role verifier at head `ea76c8e`)
    confirmed F1–F5 hold and found four further confirmed defects V1–V4
    (unmatch release replay/discard/approve dead end, reverse-charge payable
    comparison, bank-link dismissal dead end, gate-off fiscal probe). All fixed
    in `7aba265` with regression tests; `review-opus.md`,
    `assessment-opus.md`/`.json`.
  - Model-performance corpus entries logged with receipts
    `2026-12-28-llm-review-voucher-edit-process-output-focused-review` and
    `2026-12-28-llm-review-voucher-edit-process-output-independent-review`;
    `review-quality.py status` shows both calls `logged` with those receipts.
- No failed or incomplete tool, command, review or gate step occurred.

## What was not done or not covered

- No R6 consumer/report work, no R7 user commands, no R8 v9 migration; the gate
  stays closed for real homes and schema v13 is fresh-home only (v12 trial
  stores are not converted).
- No user-guide, `--help`, error-catalogue, bundled-skill or `CHANGELOG.md`
  change: no user command exposes the gate or the existing
  `DEPENDENCY_PROTECTED` code.
- `crates/process/src/close_year.rs` was not touched; year-close output stays
  protected.
- Reinstating a bank event after a dependency-releasing dismissal recreates the
  owner entry without re-opening the released dependency; undo of a generic
  void restores entries and dependencies together. A new match generation for
  a voided natural key is out of scope; approval of the same key is refused
  with the undo-or-new-transaction path.

## Decisions for later review

1. **Companion methods instead of new request fields.** Dispositions travel via
   `DependencyDisposition` companion Ledger methods so the 85 existing request
   literals stay unchanged and existing default behavior stays safe. The
   alternative was adding fields to every request struct and updating all
   callers; the companion keeps the API smaller and separates “change a
   voucher” from “state what happens to its debt”.
2. **Payable, not total debit, is the debt comparison.** VAT-expanded drafts
   sum expansion source amounts (net for reverse charge, gross for domestic);
   unexpanded drafts use total debit; an incomparable mixed pair requires a
   statement. This catches reverse-charge-to-domestic corrections whose total
   debit is identical while the amount owed changes. Full chart-role netting of
   tagged self-assessed VAT legs would need the role table in the store planner;
   the mixed-case refusal is the fail-closed alternative.
3. **Counterparty is the structured `buyer_vat_id`; description is free text.**
   The model has no other structured counterparty field, and the issue explicitly
   allows description corrections without changing the debt. Alternative:
   treating description as counterparty would block harmless description fixes
   on obligated receipts.
4. **Period move compares posting year/month.** Any posting-date change to
   another month with an open obligation/matched receipt is refused; a
   quarter-only home moving within the same quarter is therefore refused
   conservatively. The alternative of resolving the home's active period kind
   would require reading period rows in the planner; refusing earlier cannot
   silently move a debt.
5. **Process file release is applied once keyed by changeset.** A later discard
   decision stands and re-hunt approval of a voided natural key is refused before
   recording the gate answer. The alternative of allowing a new booking on the
   same key would conflict with the permanent natural-key binding and would need
   a match-generation design outside R5a.
6. **Missing process records fail closed on readable journal homes, while
   reconciliation ignores unreadable/non-journal fiscal stores.** This keeps
   close blockers visible after a crash between the journal commit and the
   process-file write without changing gate-off reads.
7. **Bank dismissal accepts void dispositions through a companion method.**
   `BankExceptionRequest` stays unchanged for existing callers.
   `dismiss_bank_event_with_dependencies` runs `plan_void_dependencies` and
   releases in the same changeset, removing the void/dismissal dead end for a
   bank-linked matched receipt. Reinstatement remains a recreation without
   dependency restoration as above.

## Acceptance criteria

- [x] A completed run does not protect the voucher it produced. A pending effect still does, and the refusal names the run to resume.
- [x] An edit of a captured or matched voucher (account, VAT, description, split of the amount over accounts) is allowed in an open period. Its obligation, matched receipt, attachment, bank link and natural key follow to the new entry in the same changeset.
- [x] On a split the dependencies follow the part the request names; on a merge they are joined on the survivor, and a merge that would join two different receipts or obligations into something untrue is refused by name.
- [x] Changing the amount or the counterparty of a voucher with an open obligation is refused unless the request states what happens to the obligation: it follows with the new amount, or it is settled. Nothing about a debt changes silently.
- [x] A duplicate can be voided in one request: the request says that the obligation ends with the voucher and that the receipt returns to the unmatched ones or is discarded, with the reason. Without that the void is refused, and the message says what to add.
- [x] A move to another period while an obligation is open is refused as the plan says.
- [x] Undo restores entries and dependencies together, also after a transfer and after a void that ended an obligation. A payment or a filing recorded meanwhile refuses the undo.
- [x] Payroll, attributed, correction and year-close vouchers stay protected as they are.
- [x] The process files (runs, intake, obligations) and the journal never disagree after a crash at any point of the above; resume converges without posting again.
- [x] The independent verifier replays every transfer, release and restoration and refuses a dependency that points to a retired entry, vanished without a reason or was transferred to an entry of another document.
- [x] End-to-end tests on a journal home: capture a receipt with the wrong account and correct it; capture the same invoice twice and void one; match a receipt to a bank entry and change its VAT treatment; pay the obligation after an edit.
- [x] With the gate off nothing changes.
