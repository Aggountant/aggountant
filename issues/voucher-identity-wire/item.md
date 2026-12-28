---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: in-progress
priority: high
epic: editable-vouchers
lane: voucher-model
lane_seq: 50
collision: [crates/model]
preparation: ready
---

# Stable voucher ID and a numberless voucher body (R1)

## Description


Slice R1 of `issues/editable-vouchers/plan.md`: the typed voucher ID, the version snapshot, and two strict codecs that share the validated accounting fields. The existing body, its bytes and hashes do not change, and nothing in the running program writes the new body yet.

## Acceptance criteria

- [ ] Golden bytes and chain hashes of existing vouchers are unchanged.
- [ ] The new body has no number in any form; unknown fields, a wrong tag, a non-canonical encoding, an unbalanced body and an ID that does not match its owner are refused.
- [ ] Two identical drafts get different IDs; a collision retries, exhausted entropy fails closed.
- [ ] Prefix lookup needs at least eight digits and refuses an ambiguous prefix; legacy IDs are disjoint from new ones.
