---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
epic: editable-vouchers
lane: voucher-model
lane_seq: 60
collision: [crates/ledger]
preparation: ready
closed: 2026-12-28
closed_by: agent
---

# Voucher registry, version history and change log in the fiscal store (R2)

## Description


Slice R2 of `issues/editable-vouchers/plan.md`: the schema, one atomic writer, replay by request ID and natural key, an independent verifier, live and history reads, and checkpoints outside the store. Activation is gated: ordinary homes keep the current store version and format until slice R8, and nothing converts them by accident.

## Acceptance criteria

- [x] With the gate off, every existing test passes unchanged and a home written by this build is readable by the previous one.
- [x] With the gate on, a new synthetic home can create, revise, void and restore vouchers through the one writer, and every existing report reads the live state.
- [x] The verifier recomputes the registry, keys and links from the change log with code of its own, and reports tampered metadata, a wrong content pointer, a missing operation, an orphan content row and a truncated log (against a checkpoint).
- [x] An exact retry returns the recorded result; the same request ID with another intent, a stale base version and a stale correction target are refused, and a refusal changes nothing except the rejection log.
- [x] A crash at every write boundary leaves either the whole change or nothing.
- [x] The cost of the added checks on a normal posting is measured on 1 000 and 4 000 vouchers and recorded.
