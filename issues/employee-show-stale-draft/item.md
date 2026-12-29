---
created: 2026-12-28
updated: 2026-12-29
type: bug
reporter: akonan
status: wontfix
priority: normal
closed: 2026-12-29
closed_by: agent
---

# employee show fails for a registered person when a stale draft file exists

_Source: review of PR #39, 2026-12-28_

## Description

Introduced by PR #39 (`feature/employee-pii`, read at `93e4108`); not on `main` yet.

`employee show` reads the draft file of the id before it shows the registered record, and a draft that no longer parses or validates fails the whole command. With a person registered as `matti-esimerkki` in a made-up home and a leftover draft file from an earlier version of the form:

```
$ aggountant employee show matti-esimerkki --json
{"error_code":"EMPLOYEE_DRAFT_CORRUPT","message":"the employee draft cannot be read; discard it and prepare a new draft", ...}
```

The registered record is intact and is not shown. A draft that parses but no longer validates fails the same way with `INVALID_EMPLOYEE_DRAFT`.

## Where

- `crates/cli/src/employee.rs:188-192`: `drafts.read(id)?` runs for a registered id too.
- `crates/cli/src/employee.rs:228-231`: `form_with_record(...)?` on the draft, after the record has been masked into `out`.
- `crates/cli/src/employee/draft.rs:266-281` (`Drafts::read`).

## Impact

Message only; the register and payroll figures are unaffected. The way out exists (`employee draft <id> --discard`) and the first of the errors names it, but a read of a registered person should not depend on a scratch file.

## Suggested fix

For a registered id, show the record and report the unreadable draft as a field of the output (for example `draft_error` with the code and the discard command) instead of failing.

## Acceptance criteria

- [ ] `employee show` of a registered id succeeds when its draft file is corrupt, invalid or stale, and says so in the output with the discard command.
- [ ] `employee show` of an id that has only a draft still fails with the draft's own error.
- [ ] A test covers both.

## Resolution

### 2026-12-29T06:14:15Z · @agent

The form has not been released, so no draft of an earlier form exists; the register is intact and one command discards the draft. Reopen if the draft format changes or someone meets this.
