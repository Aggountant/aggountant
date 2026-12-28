# Review — voucher-edit-process-output (R5a) independent review

- **Reviewer:** `claude-opus-5-6` (call `05ad9f100589463d94f42ffa9fa72d62`, attempt `deffe6320bd14e188892949c87cab34a`, role verifier)
- **Mode:** independent `/llm-review` after the first-review fixes (`d68ca14`); local evidence checking by the host agent
- **Head reviewed:** `d68ca14` (fixes landed in `0e0123e`)
- **Generated:** 2026-12-28T20:30:00Z

## First-review fixes

The reviewer confirmed by reading that F1–F5 hold: undo requires every dependency
restored, missing process records fail closed, nested undo follows the slot's
logical origin, split requires an obligation disposition when the chosen part
changes the debt, and replay restricts receipt releases/ended obligations to
voids.

## Findings

### V1 — A receipt returned with `Unmatch` can never leave `pending`, and it blocks the year close

**Severity:** must-fix · **Confidence:** high
**Location:** `crates/process/src/journal_refs.rs:410-426`, `crates/process/src/intake.rs:246,172`, `crates/process/src/hunt_receipts.rs:493,551`

- **Claim:** reconciliation reapplied an unmatched release on every read, undoing
  a later discard; rehunting the same natural key then opened a gate whose
  approval could never seal because the key still binds the voided voucher.
  `Pending` candidates also blocked `close-year`.
- **Fix:** a release is applied once, keyed by `status_changeset = released_cs`;
  later discard decisions stand and `upsert` preserves the release marker.
  Approving a released/voided natural key is refused before the gate answer is
  recorded, naming the undo-or-new-transaction path. Covered in
  `void_matched_receipt_unmatch_and_discard_reconcile_intake`.

### V2 — Correcting reverse charge to domestic VAT changes the debt without a statement

**Severity:** must-fix · **Confidence:** high on behaviour, medium-high on contract
**Location:** `crates/ledger/src/store/voucher_process.rs:1366-1380`

- **Claim:** comparing total debit treats reverse-charge net 100 + self-assessed
  VAT 25.50 and domestic gross 125.50 as equal though the payable changes from
  100.00 to 125.50.
- **Fix:** compare payable: when both drafts carry VAT expansions, sum the
  expansion source amounts; when both are unexpanded use total debit; an
  incomparable expansion/no-expansion pair requires a statement. Covered by
  `reverse_charge_to_domestic_vat_change_requires_obligation_statement`.

### V3 — A matched receipt with a bank link cannot be removed, and the two refusals point at each other

**Severity:** should-fix · **Confidence:** high on behaviour, medium on contract
**Location:** `crates/ledger/src/store/voucher_journal.rs:3947-3959`, `crates/ledger/src/store/voucher_journal_bank.rs:2680-2689`

- **Claim:** void refused an active bank link pointing at bank dismissal, while
  dismissal refused an open matched receipt pointing at void with a disposition.
- **Fix:** `dismiss_bank_event_with_dependencies` accepts the same void
  dispositions; dismissal plans/releases the dependencies in one changeset and
  the verifier accepts the release in that voucher changeset. Covered by the
  bank-match E2E test, which dismisses the linked receipt with `Unmatch`.

### V4 — Gate-off process-file reads began probing the fiscal store

**Severity:** should-fix · **Confidence:** high
**Location:** `crates/process/src/journal_refs.rs:266-276`

- **Claim:** obligation/intake reads now called `inspect_fiscal_schema`; an
  unreadable fiscal store failed reads that previously worked on gate-off homes.
- **Fix:** reconciliation ignores an unreadable/absent or non-journal fiscal
  store and is a no-op, preserving gate-off behavior; a readable journal home
  still reconciles and fails closed on missing records.

## Unresolved uncertainty

None after local checks and fixes.

## Dropped candidates

None (0 dropped).

## Coverage

Read the writer, dependency planners, undo, bank dismissal, process
reconciliation, both verifiers and tests; the host agent ran focused ledger and
process suites and the full ledger/process integration suites after the fixes.
