# Focused review — voucher-number-at-close (R3)

- **Finder:** `gpt-6-astra` (consult-llm role `finder`, call `17f0efa481704852868e7a2ee99cef44`, attempt `5aebfb0fc391429abf6c6bd42227b8b9`).
- **Verifier:** none called in this focused pass; the independent second review by `claude-opus-5-6` of the writer, verifier and gate parts is the separate required step after these fixes.
- **Snapshot reviewed:** branch commits `30513a4..0392a18` (the R3 implementation and its tests) with the issue item, both plans, the epic plan and the R2 result/assessments. The finder read the diff and code, and ran no builds or tests.
- **Risk / gate:** production bookkeeping data integrity: this slice assigns permanent voucher numbers and adds period-transition changesets and an independent numbering verifier. Each finding was checked against the actual code before fixing.
- **Fixes:** all five confirmed findings were fixed in `ed4b3c7`, with regression tests noted below.

## Confirmed findings

### C1 — Historical posting gates could use a stale transition boundary (must-fix)

- **Location:** `crates/ledger/src/store/journal_numbering_verifier.rs`; `crates/ledger/src/store/journal_verifier.rs`.
- **Claim and evidence:** the main replay only required header `period_head` bindings to be monotone and advanced historical period state to the caller-claimed prefix. A voucher changeset after a close could claim the pre-close head, be checked against `Closing` instead of `Sealed`, and (with a recorded closing authority) slip past the historical posting gate.
- **Local check:** confirmed by reading the header/pre-prefix replay in both modules. The numbering verifier now requires every changeset's `period_head` to equal the exact transition head established by all preceding changesets, and test `verifier_rejects_a_stale_period_head_on_a_voucher_changeset` checks the refusal.
- **Impact:** a self-consistent log with a stale boundary could validate an edit that the real sealed state forbids.
- **Fix:** exact `period_head` continuity is checked before each changeset's operations; all journal changesets bind the pre-transition head as before.

### C2 — Process sealing replaced the checked approval image with a fresh one (must-fix)

- **Location:** `crates/process/src/lib.rs` `run_seal`; `crates/ledger/src/store/voucher_numbering.rs`.
- **Claim and evidence:** `run_seal` recomputed and checked the gate content, then separately called `period_close_approval` again. If another period closed between the two reads, the fresh approval carried the increased `H`, so the writer accepted it and assigned numbers different from the approved preview. The supplied `close_inputs_hash` was carried through but was never the source of the membership/H comparison.
- **Local check:** confirmed by tracing the two reads in `run_seal`; a controlled interleaving before the second read would pass the fresh `H`.
- **Impact:** the user-approved preview could disagree with the numbers assigned at seal.
- **Fix:** `PeriodClosePreview` now embeds the exact `PeriodCloseApproval` computed in the same read as its preview; `run_seal` clones that approval and binds the content hash, so a changed `H` or membership makes the transaction refuse as stale. Test `two_periods_compete_for_h_and_stale_approval_refuses_without_numbers` covers the ledger side.

### C3 — A stale approval after a crash left the close unrecoverably answered (must-fix)

- **Location:** `crates/process/src/lib.rs` `answer_seam` and `run_seal`.
- **Claim and evidence:** `GateAnswered(approve)` is journalled before sealing. If a crash happened before sealing and another period then changed `H`, resume returned `CLOSE_CONTENT_CHANGED`, but `answer` refused every answer to an already-answered gate, so the period stayed `Closing` under a stranded run with no recovery path.
- **Local check:** confirmed by tracing `answer_seam`'s answered-gate refusal and `resume`'s approved-but-unsealed branch.
- **Impact:** an approved close interrupted at the documented crash seam could permanently block the period.
- **Fix:** `answer` may now record `reject` for an approved-but-unsealed `ApproveClose` gate whose period is still `Closing` under that run; rejecting restores the period to Open so a fresh close shows the new preview. Other re-answers (including reject followed by approve) remain refused. Process test `a_stale_approved_journal_close_can_be_rejected_and_refreshed` covers crash, other close, stale resume, reject and reclose.

### C4 — An inactive month row split an active quarter's preview ranking (should-fix)

- **Location:** `crates/ledger/src/store/voucher_numbering.rs` `membership_period_for_date`.
- **Claim and evidence:** per-voucher previews selected a month whenever any month row existed, even an inactive Open remnant left by a rejected close, while an active quarter was the coverage that would actually close. January and February then got different preview periods and ranks than `period_close_preview(2026-Q1)` and the close assignment.
- **Local check:** confirmed by the rejected-January-then-closing-Q1 sequence; regression test `preview_uses_active_quarter_not_an_inactive_month_remnant` asserts both per-voucher previews and the period preview agree.
- **Impact:** list/show previews could show estimates from a different period than the close that assigns numbers.
- **Fix:** active coverage (`state != Open || vat_filed`) wins over inactive remnants using the existing overlap rules, and an inactive month remnant no longer splits an active quarter.

### C5 — Close replay did not validate predecessor ownership (must-fix)

- **Location:** `crates/ledger/src/store/journal_numbering_verifier.rs`.
- **Claim and evidence:** the numbering replay tracked per-period sequence and hash but not the owning run or state. A self-consistent log with `Open → Closing` owned by run A followed by `Closing → Sealed` owned by run B passed, even though the transition rules require the closing owner's authority.
- **Local check:** confirmed by the replay state; test `verifier_rejects_a_close_that_changes_the_owning_run` constructs a consistent A-owned begin and B-owned seal and checks refusal.
- **Impact:** the independent verifier could accept a close transition made by a foreign run.
- **Fix:** the numbering verifier now tracks each period's state and owner, checks from-state continuity and legal edges, and requires the predecessor owner for owner-bound edges (`Closing → Sealed/Open`, `Sealed → Open/Closing`).

## Dropped candidates

None: 5 candidates were examined, all 5 were confirmed locally and fixed. The finder's report was complete; the separate Opus writer/verifier/gate review is recorded in `review-opus.md`.

## Coverage and residual uncertainty

Read: the R3 diff, issue item and both plans, epic plan sections on numbers/storage/progress, R2 result/assessments, and nearby callers in ledger/process. Verified locally after fixes: focused ledger integration tests (preview, two-period H, concurrency, move/void/restore, empty/rejected close, owner posting, legacy quarter, VAT self-edge, reclose, preview quarter remnant), ledger unit tests (crash/refusal boundaries and verifier tampering), process close-period journal tests, and the full `aggountant-ledger` and `aggountant-process` suites. The full workspace gate is run separately on the final tree. Outside scope remains R4-R8 as the issue defines; no unresolved uncertainty affecting R3 correctness remained after these fixes.
