---
created: 2026-12-28
updated: 2026-12-28
type: bug
status: fixed
priority: high
lane: year-end
lane_seq: 6
collision: [crates/process]
preparation: ready
assignee: agent
closed: 2026-12-28
closed_by: agent
---

# A rejected year close can be run again and sealed

## Problem

A rejected year close leaves its adjustments in the books and the year open, so a new run is the way to finish. Two ordinary situations break that:

1. The first month of the next fiscal year is closed between the runs, for example for its VAT return. The new run computes a new posting date for the adjustments that are already sealed, every replay ends in `IDEMPOTENCY_KEY_REUSE`, and leaving them out ends in `CLOSE_YEAR_BLOCKED`. No input can seal the year.
2. An amount of an already sealed adjustment is changed in the new run's input. The gate answer is recorded first and the sealing fails after it, so the run stays `running` with no open gate: resume fails the same way and reject returns `GATE_NOT_OPEN`.

Nothing prevents two open runs for the same year either.

## Expected

- A new run reuses the posting date of an adjustment that is already sealed and attributed to the same year.
- A changed amount is refused before the gate opens or while it is still open, naming the voucher and telling the user to add a new adjustment for the difference. The run stays answerable.
- One open year close per fiscal year; starting another names the existing run and how to continue or reject it.

## Acceptance criteria

- [x] Reject, close the next January, rerun with the same input: the year is sealed, and the earlier vouchers are not duplicated.
- [x] The same with an additional adjustment in the new run.
- [x] A changed amount leaves no stuck run; the original input still seals the year afterwards.
- [x] A second open run for the same year is refused; a crash between gate answer and sealing can still be resumed.

## Resolution

### 2026-12-28T10:28:25Z · @agent

Implemented and verified; see result.md, review.md and assessment.md. Review findings fixed in 771e6c1 and 05fdc9a.
