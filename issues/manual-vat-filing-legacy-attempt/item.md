---
created: 2026-12-29
updated: 2026-12-29
type: bug
status: fixed
priority: high
provenance: ai-review
source_ref: taskfleet:01mb05vf2fjt8vv2870a73ynve/review-finding:manual-vat-filing-legacy-attempt
originating_run: 01mb05vf2fjt8vv2870a73ynve
originating_run_kind: spinoff
review_source: ai-review
related: ['@outbox-unresolved-attempt-fence']
preparation: ready
closed: 2026-12-29
closed_by: agent
---

# A period filed by hand before the outbox fence must keep a way out

## Description

## Problem

A period filed by hand before the outbox fence can be left with no way out after the upgrade. Start on a version before the fence (tests imitate it by dropping `outbox_resolutions`):

1. A VAT send for 2026-Q1 times out. Two "not found" answers a bank day apart close the Run as not filed.
2. The return is filed in OmaVero and recorded with `file-vat complete-manual` without `--remote-status-evidence-ref`, which was allowed because the Run was closed.
3. The home is opened with the fence in place.

`file-vat status` now reports `outcome_unknown` for the filed period with no way out:

- `complete-manual` with remote evidence fails with `PERIOD_TRANSITION_CONFLICT`.
- `complete-manual` with the original arguments fails with `OUTCOME_UNKNOWN`.
- `reconcile --run-id` on the closed Run says there is no pending filing to recheck.
- `complete-manual --replacement`, which the message suggests, succeeds and records a second filing that was never made. Status stays `outcome_unknown`, and a real replacement return is blocked for good.

See `pending_vat_recovery_message` in `crates/process/src/file_vat/recovery.rs` and `record_manual_vat` in `crates/process/src/file_vat.rs`.

## Expected

A pending attempt in a slot that already has a manual filing without remote evidence can be settled without recording another filing by repeating `complete-manual` with the original channel and evidence reference plus a remote status evidence reference. The evidence is stored durably and the recorded filing is not rewritten.

While a pending attempt belongs to a slot that already has a filing, no message suggests `--replacement`, and `complete-manual --replacement` is refused before anything is recorded, naming the settling command. A genuine replacement works once the slot is settled, including a filing in a later slot.

The recovery message shows the exact command to run, including the original channel and evidence references recorded in the books, both for this case and where the manual filing already has remote evidence.

The guide in both languages says that after the upgrade a period adopted through `reconcile` can show `outcome_unknown` until `reconcile` is run once more, and describes this case.

## Acceptance criteria

- [x] A failing test reproduces the case through the public process API.
- [x] Repeating `complete-manual` with the original channel and evidence plus remote status evidence settles the slot without another filing, stores the evidence durably, and leaves the recorded filing unchanged.
- [x] Recovery guidance names the exact settling command with the recorded channel and evidence references, never suggesting `--replacement` while the slot is pending.
- [x] `complete-manual --replacement` is refused before recording anything while the slot is pending, for both the first and a later slot, and works after settlement.
- [x] A kept process-level test proves stale absence evidence cannot release a second retry after a timeout.
- [x] Both language guides describe the upgrade status and the manual-filing case.

## Known limit

A blocked payroll resend parks with `OUTBOX_DISPATCH_BLOCKED` and has no reconcile command; it is unreachable while `run-payroll` refuses earlier. Recorded in `result.md`.

## Resolution

### 2026-12-29T06:15:15Z · @agent

A pending outbox attempt in a slot with a manual filing now settles by repeating complete-manual with the recorded channel and evidence plus remote-status evidence. The evidence is stored with the outbox resolution, the recorded filing stays unchanged, bogus --replacement is refused before recording, and recovery messages print the exact command. The guide covers legacy reconcile and manual-filing upgrades. Full ci-local gate passed; review and assessment are beside the issue.
