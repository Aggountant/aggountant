---
created: 2026-11-11
updated: 2026-12-01
type: feature
reporter: jari
status: open
priority: normal
preparation: ready
lane: capture
lane_seq: 2
collision: [crates/process, skills/capture-receipt]
---

# Approve a month's prepared vouchers in one hash-bound batch

## Description

Every receipt is approved on its own. A month can hold dozens, and approving
them one by one is heavy.

Produce a monthly manifest of the prepared items (source facts, proposals,
control totals and each preparation's hash) and bind one explicit approval to
that manifest. If any item changed after the manifest was made, nothing is
sealed until the user looks again; define the partial-result behaviour
deterministically.

## Acceptance Criteria

- [ ] One approval seals all items of an unchanged manifest.
- [ ] A changed item after the manifest stops the whole batch with the item named.
- [ ] Each sealed voucher keeps its own preparation hash.

## Comments

### 2026-11-28T06:23:57Z · @worker

ADR-12 (`docs/site/adr-12-open-items.md`, Proposed 2026-11-28): the monthly manifest carries no payment-schedule facts and no settlement proposals. A schedule is not a voucher, and settlements are approved in the bank import, which is already one approval. If expense-claim approvals ever join a batch, each stays its own approval entry naming its approver.

### 2026-12-01T21:05:36Z · @worker

ADR-12 was rewritten on 2026-12-01 as the general open-item model. Correction to the note of 2026-11-28: the part saying the monthly manifest carries no settlement proposals is withdrawn, because ADR-12 does not decide it and the earlier note narrowed this issue without the product owner; whether a month's manifest shows the import's settlement proposals is this issue's own design. The other part stands, for the reason that the manifest lists prepared vouchers and a payment schedule is a dated fact that books nothing (ADR-12 section 5).
