---
created: 2026-11-10
updated: 2026-12-22
type: improvement
status: done
priority: high
lane: wage-reporting
lane_seq: 30
collision: [crates/cli/src/main.rs, crates/ledger/src/employee.rs]
related: ['@employee-store-plaintext-help']
closed: 2026-12-22
---

# Complete and edit payees in a private terminal form

## Problem

Registering a payee requires passing their identity code and IBAN through JSON; the lookup prints both in clear text. A travel-only payee should not need an invented tax card or payment account.

## Acceptance Criteria

- [x] The agent prepares a gitignored draft without a Finnish identity code or IBAN and hands over `employee edit <id>`. The id may be a name. Keep `employee add` on stdin for automation.
- [x] Lomake opens a single card for a draft, an existing record, or a new person. Arrows navigate and Enter moves to the next unresolved field. No initial relationship, ownership, or payment choice is guessed. The save screen names the confirmer; later changes to claimant facts go through `claimant`.
- [x] Travel-only payees may omit tax card and IBAN. For wage payees, missing details have a reason. Payroll refuses either missing detail. Older builds refuse every form-saved record because of the payment declaration, without a schema migration.
- [x] `employee show` masks the identity code and IBAN in text and JSON. Explicit reveal requires a terminal and cannot be combined with JSON. Ctrl-O reveals only typed values in the form and hides them on leaving the field or after 20 seconds without typing. Clear values go to the alternate screen, not to ordinary command output; this is not protection against same-user programs or screen recording.
- [x] `--lang fi|en` overrides the locale. The full form uses the alternate screen and redraws only changed cells. Only resizing moves the frame, fields or keys; inapplicable rows remain dimmed with a reason. A PTY test checks both languages at 80 and 40 columns.
- [x] Check both terminal streams before opening the form. Handle paste, validate identity codes without echoing errors, flush unread input, and restore the terminal on normal exit, panic unwind and the handled signals (INT, TERM, HUP, QUIT, TSTP, USR1/2, ALRM, VTALRM, PROF, XCPU, XFSZ and externally delivered ABRT). Leave one masked result line. Esc or Ctrl-C keeps valid non-secret draft changes but does not save to the register.
- [x] Update both user guides, the payee-entry skill and the changelog; review the personal-data boundary before landing and remove the prototypes.

## Comments

### 2026-11-24T20:00:41Z · @worker

ADR-11 makes the employee register the claimant register for expense claims, including people who are not employees. A travel-only claimant must not need an invented withholding percentage. Dated claimant facts share the personal-data store.

## Resolution

### 2026-12-22T10:23:28Z · @issuectl

Delivered the Lomake terminal form, masked public views, gitignored drafts, and optional travel-only payment details. The PTY matrix, both Rust toolchains and all local CI gates passed. The review, assessment, and remaining terminal constraints are recorded beside this issue.
