---
created: 2026-12-29
updated: 2027-01-02
type: bug
status: fixed
priority: normal
collision: [crates/process/src/file_vat.rs]
preparation: ready
lane: vat-filing
lane_seq: 30
closed: 2027-01-02
closed_by: agent
---

# complete-manual says too quietly that it recorded nothing

_Source: review of PR #48, 2026-12-29_

From the review of PR #48. `file-vat complete-manual` answers with `outcome` (`recorded`, `settled` or `already_recorded`) and exits with success in all three.

- A real later replacement that reuses the evidence reference of an older replacement on the same channel records nothing. Only `outcome` and the text line say so, and neither the guide nor the skills mention `outcome`.
- When an already recorded filing is repeated with a different `--remote-status-evidence-ref`, the new reference is dropped without a word.

## Acceptance criteria

- [x] The guide (en and fi) and the `vero-fi` skill tell the agent to read `outcome`, and that each replacement needs its own evidence reference.
- [x] A repeat whose remote status evidence differs from the recorded one says that the new reference was not stored.
- [x] A test covers the differing reference.
