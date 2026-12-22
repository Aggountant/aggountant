---
created: 2026-11-11
updated: 2026-12-22
type: task
reporter: jari
status: done
priority: normal
preparation: ready
lane: home-backup
lane_seq: 1
collision: [docs/user]
closed: 2026-12-22
---

# Back up and restore the company home's state outside git

## Description

The company home is a git repository, but some state lives outside git, for
example the broker outbox that records what was sent to an authority and
whether an answer arrived. Losing it means aggountant no longer knows whether a
filing already went out, which can lead to a duplicate submission.

Document which files a backup must contain and test that a restored home
keeps that state, while secrets (certificates, keys) and raw source data stay
under their own explicit policy. Runtime databases are not moved into git.

## Acceptance Criteria

- [x] The user guide (fi and en) lists exactly what a backup must include and what it must not.
- [x] A test restores a home with a pending outbox entry and the filing is still fenced.

## Resolution

### 2026-12-22T06:33:56Z · @issuectl

Documented the complete company-home backup, separate secret and source handling, and the limits of older copies. The CLI regression verifies that a restored unknown VAT attempt is still fenced and can be reconciled without a resend. The focused review, local CI and guide check passed.
