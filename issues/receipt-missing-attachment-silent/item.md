---
created: 2026-12-01
updated: 2026-12-01
type: bug
status: fixed
priority: high
lane: capture
lane_seq: 0
collision: [crates/process, skills/capture-receipt]
closed: 2026-12-01
closed_by: worker
---

# Receipt dry-run accepts a missing attachment without notice

## Problem

`capture-receipt record --dry-run` accepts `"attachment_ref": null` without
any notice, so a batch of receipts can be reviewed and sealed without their
evidence, and a sealed voucher cannot gain its attachment afterwards. In a
production deployment a script read the wrong key from `artifact attach`
(which returns `artifact_ref`, while the receipt input calls the field
`attachment_ref`), and every dry-run of the batch passed with null
attachments. It was noticed only by inspecting the inputs, before sealing.

## Expected

- The dry-run and the preview report whether the receipt has evidence
  (`attachment_present: false`, as `voucher validate` already does) and give a
  warning that names the receipt; the human-readable summary says it too.
- Sealing a receipt without an attachment requires an explicit statement that
  the receipt has no evidence and why (for example a receipt the user says is
  lost), recorded on the voucher, rather than a silent null. Decide in the
  slice whether that is a refusal without the statement or a warning bound to
  the approval; refusal is preferred if no existing caller relies on null.
- One name for the same thing: `artifact attach` output and the receipt input
  use the same key (accept the other as an alias for compatibility), so the
  mismatch cannot recur.
- Bank import and other inputs that take an attachment reference are checked
  for the same silent-null behaviour.

## Acceptance criteria

- [x] Dry-run of a receipt with a null or missing attachment reports it;
      test with a synthetic batch where one receipt lacks evidence.
- [x] Sealing without evidence follows the rule above, with tests.
- [x] The key name is consistent between `artifact attach` and the receipt
      input; the old key still works.
- [x] Skill `capture-receipt` and the guide state the rule.
- [x] Existing sealed vouchers and their hashes are unchanged.

## Decisions

### 2026-12-01T20:47:58Z · @conductor

Product owner 2026-12-01 forwarded this production report for action; accepted and scheduled.

## Resolution

### 2026-12-01T21:04:05Z · @worker

Refusal without attachment or stated reason; dry-run reports attachment_present and names the receipt; artifact attach prints attachment_ref with artifact_ref kept. See result.md.
