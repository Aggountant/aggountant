---
created: 2026-12-22
updated: 2026-12-22
type: bug
status: fixed
priority: high
preparation: ready
lane: vat-filing
lane_seq: 2
collision: [crates/broker/src/broker.rs, crates/process/src/file_vat.rs]
closed: 2026-12-22
---

# An unresolved send in the outbox does not stop a new dispatch

## Problem

A second dispatch is stopped by the run journal (`process/runs/`), not by the outbox. Found in the review of the backup guide: with a VAT filing parked with an unknown outcome, copy the home and remove `process/` but keep the outbox. `file-vat status` says `not_filed`, `file-vat start` opens a new approval, and approving it sends again. The same outbox key then holds two attempts. The home still held the record of a send with an unknown outcome.

`Broker::submit` replays a recorded success but deliberately lets a new call through after an unknown attempt.

## Expected

An unresolved attempt recorded in the outbox for the same effect stops a new dispatch, whichever run asks for it. The way forward is to find out the outcome. A deliberate retry stays possible only where the existing rules allow it, after the authority has answered.

## Acceptance criteria

- [ ] The case above refuses to send and names the next step.
- [ ] `file-vat status` does not say `not_filed` when the outbox holds an unresolved attempt for the period.
- [ ] The rule covers every channel that submits to an authority, or the issue's result says why one differs.
- [ ] Transport retries inside one call and the approved recovery paths still work.

## Resolution

### 2026-12-22T10:15:13Z · @issuectl

The broker now fences unresolved sends independently of the run journal. VAT status and dispatch share recovery guidance; confirmed absence permits only the explicitly bound retry. The copied-home, recovery, upgrade, and retry cases passed local CI and the focused reviews.
