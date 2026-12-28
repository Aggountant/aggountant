# Review — voucher-change-commands (R7) independent review

- **Verifier:** `claude-opus-5-6` (call `5d21753b0543481992cd589763943f2e`, attempt `68505890a5684db69a95128ce6483c76`, role verifier)
- **Mode:** independent `/llm-review` on the named R7 gate: trial opening, stale views, dry run versus apply, and outputs after a change
- **Head reviewed:** `95531ee89b7a2f01e229a377c79bad4c4699e0`
- **Generated:** 2026-12-28T19:20:00Z

## Previous findings checked

Both focused findings (`F1` approval binding and `F2` replayed dry-run impact) are confirmed fixed: the approval hash now binds the input and journal head, the writer checks the head inside its lock after target validation, and a replayed dry run reports no change.

## Findings

### 1. Recording a voided voucher again reports success though nothing is in the books

**Severity:** should-fix · **Confidence:** high
**Location:** `crates/ledger/src/store/voucher_journal.rs:6496` (`read_sealed_voucher`), `crates/ledger/src/lib.rs:2779-2841` (`seal_journal`)

- **Claim:** A replayed seal of a voided document returns `SealedVoucher` with no state, so `voucher seal` and `capture-receipt record` say a voucher was sealed although it is retired.
- **Evidence:** `validate_seal` refused the same key as retired, while `seal_journal` returned the stored original with `replayed=true`.
- **Failure mode:** Repeating a receipt after voiding it prints `sealed ... (replayed=true)` and the expense/VAT stay missing.
- **Fix:** Add the entry state and the document's live numbers to the seal result and say in the human output that the voucher is retired and how to restore it. Fixed in `b942234` with a regression.

### 2. `doctor` reports every healthy trial home as broken

**Severity:** should-fix · **Confidence:** high
**Location:** `crates/cli/doctor.rs:225`

- **Claim:** `fiscal_store` expects the normal schema v9, so a v13 trial home fails `store.fiscal` and skips the chain check.
- **Failure mode:** Following the guide's first troubleshooting step tells a trial user their binary is wrong.
- **Fix:** Read the trial marker, expect the journal schema on a trial home, and report marker/store disagreement. Fixed in `b942234` with a CLI test.

### 3. A dry run asks for a statement when no statement can help

**Severity:** should-fix · **Confidence:** high
**Location:** `crates/cli/src/voucher_change.rs:635-660`, `crates/ledger/src/store/voucher_process.rs:1440-1870`

- **Claim:** Every `DEPENDENCY_PROTECTED` became an `applicable:false` request for a statement, including period moves and permanent blocks, and messages showed Rust names instead of JSON.
- **Failure mode:** An agent adds `follow` then `settle` to a cross-month edit and gets the same refusal.
- **Fix:** Separate missing statements (`DEPENDENCY_STATEMENT_REQUIRED`) from impossible changes (`DEPENDENCY_PROTECTED`), put the JSON field names in the message, and add the new code to the error catalogue. Fixed in `b942234` with regressions.

### 4. Statements and fields an action ignores are accepted and shown

**Severity:** should-fix · **Confidence:** high
**Location:** `crates/cli/src/voucher_change.rs:563` and action builders

- **Claim:** Undo, rebook and evidence accepted and displayed dependency statements they never passed to the ledger; `edit` silently chose `receipt` over `draft`.
- **Failure mode:** An approved undo showed a statement that did not release the obligation, after which it still blocked the close.
- **Fix:** Validate allowed fields per action, refuse conflicting or ignored fields with `INVALID_CHANGE_REQUEST`, and show only statements that apply. Fixed in `b942234` with regressions.

### 5. Error catalogue and bank refusal do not match the code

**Severity:** should-fix · **Confidence:** high
**Location:** `docs/user/{fi,en}/reference/error-codes.md`, `crates/ledger/src/store/voucher_journal.rs:4108`

- **Claim:** `CHANGE_PREPARATION_CHANGED` described only changed input; `VOUCHER_STATE_CONFLICT` gave a case now returning stale; `BANK_LINK_CONFLICT` was undocumented and pointed at a non-existent CLI bank command; Finnish `TRIAL_HOME_INVALID` contained a malformed word.
- **Failure mode:** The next agent follows a wrong diagnosis or looks for a command that does not exist.
- **Fix:** Correct both language tables, add `BANK_LINK_CONFLICT`, and change the refusal text to state the trial limitation. Fixed in `b942234`.

## Checked without a finding

- Trial gate, no conversion either way, authority refusals, stale-snapshot messages, dry-run figures and all four output number projections.
- Guide pages match each other in facts and trial labelling.

## Unresolved uncertainty

None.
