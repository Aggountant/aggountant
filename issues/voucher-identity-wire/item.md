---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
epic: editable-vouchers
lane: voucher-model
lane_seq: 50
collision: [crates/model]
preparation: ready
closed: 2026-12-28
closed_by: agent
---

# Stable voucher ID and a numberless voucher body (R1)

## Description


Slice R1 of `issues/editable-vouchers/plan.md`: the typed voucher ID, the version snapshot, and two strict codecs that share the validated accounting fields. The existing body, its bytes and hashes do not change, and nothing in the running program writes the new body yet.

## Acceptance criteria

- [x] Golden bytes and chain hashes of existing vouchers are unchanged.
- [x] The new body has no number in any form; unknown fields, a wrong tag, a non-canonical encoding, an unbalanced body and an ID that does not match its owner are refused.
- [x] Two identical drafts get different IDs; a collision retries, exhausted entropy fails closed.
- [x] Prefix lookup needs at least eight digits and refuses an ambiguous prefix; legacy IDs are disjoint from new ones.

## Resolution

### 2026-12-28T10:28:17Z · @agent

Implemented R1 in crates/model and crates/wire: strict voucher IDs and injectable entropy, version snapshots, shared validated voucher fields, and the numberless voucher-v2 body with strict codecs; legacy golden bytes/hash unchanged. Both focused-review findings were fixed in 73624c6, and scripts/ci-local.sh passed. See result.md, review.md and assessment.md.
