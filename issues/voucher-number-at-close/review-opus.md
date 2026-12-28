# Independent Opus review — voucher-number-at-close (R3 writer, verifier and gate)

- **Reviewer:** `claude-opus-5-6` (consult-llm role `verifier`, call `a92ed25ba18c4b20be407447874c79b5`, attempt `ebe065bf144d4bff8e1e765661ad4cb3`).
- **Scope:** the independent second review required by the task, on the writer (`voucher_numbering.rs` and its dispatch in `voucher_journal.rs`/`sqlite_fiscal.rs`), the independent verifier (`journal_numbering_verifier.rs`, `journal_verifier.rs`), and the approval/preview/gate APIs including process close integration (`ledger/src/lib.rs`, `period.rs`, `process/src/lib.rs`, `close_period.rs`). Read against the item, both plans, the epic plan, R2 result/assessments and the first review.
- **Verifier:** this call is the independent second reader; no further verifier was called.
- **Snapshot reviewed:** commits `30513a4..e45a450` (implementation plus first-review fixes `ed4b3c7`); static review only, no builds or tests run.
- **Fixes:** all five should-fix findings were fixed in `2a85d2d` with regression tests; the non-blocking `after_period` gap was also closed there.

## Confirmed findings

### 1 — Any unrelated journal write invalidated an open close approval (should-fix)

- **Location:** `crates/process/src/close_period.rs` `numbering` in hashed content; `crates/ledger/src/store/voucher_numbering.rs` `period_close_preview`.
- **Claim and evidence:** the close content hash included the informational global `snapshot_head`, which moves on every accepted journal changeset. Posting a February voucher while January's gate waited therefore changed January's content hash even though H, membership and figures were unchanged, and approval returned `CLOSE_CONTENT_CHANGED`.
- **Local check:** confirmed by the content serialization and hash path; a process test now opens January's gate, creates a February voucher, and approves.
- **Impact:** normal unrelated postings repeatedly invalidated close approvals and contradicted the preview/gate hash equality.
- **Fix:** `ClosePeriodContent::content_hash` clears the informational `snapshot_head` before hashing (the approval image, H and ordered members remain bound); test `journal_close_gate_ignores_unrelated_posting_and_hides_bridge_numbers` passes.

### 2 — The stale-approval recovery changed behaviour on gate-off homes (should-fix)

- **Location:** `crates/process/src/lib.rs` `answer_seam`.
- **Claim and evidence:** allowing `reject` on an approved-but-unsealed close did not require the journal gate, so a legacy home could now reject after `CrashAfterGateAnswer`, whereas before every second answer was refused and resume completed the approved seal.
- **Local check:** confirmed by reading the condition; a legacy test now asserts the reject is refused and resume seals.
- **Impact:** violated the R3 rule that gate-off homes change in no way.
- **Fix:** the recovery reject is allowed only when `ledger.journal_enabled()`; test `legacy_approved_crash_still_refuses_reject_and_resume_seals` passes and journal recovery remains covered by `a_stale_approved_journal_close_can_be_rejected_and_refreshed`.

### 3 — Per-voucher previews could name a period that cannot be closed (should-fix)

- **Location:** `crates/ledger/src/store/voucher_numbering.rs` `membership_period_for_date`.
- **Claim and evidence:** the previous fix only looked at the month and quarter containing the date. With Q1 Sealed, April and May had no rows and both previewed in their own month with the same rank, although Q2 is the closable quarter; with Q1 reopened and January closed as a month, February still saw the inactive Q1 row.
- **Local check:** confirmed by the overlap implementation and year-wide active-coverage rule; test `previews_follow_year_wide_active_coverage` checks both sequences.
- **Impact:** per-voucher previews could show estimates from a period that cannot be closed, disagreeing with the close assignment.
- **Fix:** preview resolution now checks the calendar year's active coverage (any active month or quarter row) before falling back to local remnants, using the same coverage rules as period transitions.

### 4 — `Ledger::seal_period` assigned permanent numbers without an approval (should-fix)

- **Location:** `crates/ledger/src/lib.rs` `seal_period`; `voucher_numbering.rs` `ApprovalMode::Fresh`.
- **Claim and evidence:** on a journal home the familiar `seal_period` built a fresh approval inside the writer and generated a random request ID, so it could never be stale and could not replay by request ID. Process already used the approved path, leaving the old method as a future bypass.
- **Local check:** confirmed that only the legacy branch of process `run_seal` calls it; test `journal_seal_period_without_explicit_approval_refuses` checks the journal refusal.
- **Impact:** a later journal caller could assign irreversible numbers outside a previewed approval.
- **Fix:** the `ApprovalMode::Fresh` path was deleted; a journal `Closing → Sealed` transition without an explicit approved image now refuses with `NUMBER_ASSIGNMENT_CONFLICT` and points to `seal_period_with_approval`. Legacy homes keep their existing `seal_period`.

### 5 — The journal close gate displayed creation ranks as voucher numbers (should-fix)

- **Location:** `crates/process/src/close_period.rs` `PeriodVouchers` first/last number.
- **Claim and evidence:** on a journal home `v.number()` is the compatibility creation rank, so close content could show `first_number: 2` beside a preview `~2026-01:1`, approving a contradictory image.
- **Local check:** confirmed in `close_period_content_in`; test `journal_close_gate_ignores_unrelated_posting_and_hides_bridge_numbers` checks both fields are null while the preview is present.
- **Impact:** the approved close image could name a rank as a voucher number.
- **Fix:** when the journal is enabled, `first_number` and `last_number` are `None`; the count and numbering preview/approval carry the real information.

## First-review fixes checked

C1 exact `period_head` continuity, C2 approval from the same preview read, C3 journal-only recovery reject, C4 active quarter over inactive month remnant, and C5 owner-bound period edges were all judged correct; C2 was over-broad (finding 1), C3 leaked to legacy (finding 2) and C4 was incomplete year-wide (finding 3), all fixed above. The reviewer also noted the numbering verifier did not check `after_period`; that gap was closed in `2a85d2d` and is verified by the existing numbering tests.

## Dropped candidates

None; five candidates were confirmed locally and fixed. No must-fix defects were found in number assignment or verifier acceptance.

## Coverage and residual uncertainty

Read: R3 writer/verifier/gate diff, issue item, both plans, epic plan number/proof rules, first review/assessment and R2 result/assessments, plus process close flows and ledger tests. Verified locally after fixes: ledger integration tests (12 numbering cases), ledger unit tests (crash/refusal boundaries, verifier tampering/ownership/period-head), process close-period tests (30 cases including legacy gate-off), and the full `aggountant-ledger` and `aggountant-process` suites from the first pass. The final workspace gate runs separately on the rebased tree. Outside scope remains R4-R8; no unresolved uncertainty affecting R3 correctness remained.
