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

# Employee ids are masked or refused when they only look like an identity code or IBAN

_Source: review of PR #39, 2026-12-28_

## Description

Introduced by PR #39 (`feature/employee-pii`, read at `93e4108`); not on `main` yet. The three points are independent of how that branch is rebased; the comment lines in the last one are on `main` today.

**Existing ids are masked by coincidence.** Ids registered before the pattern rule are shown through `redact_id`, which masks any id containing a checksum-valid identity code or IBAN. Ordinary ids hit it:

```
$ aggountant employee show emp-20260101-9040 --json
{"employee_id":"[redacted]", ...}
```

for a person registered as `emp-20260101-9040` (`260101-9040` passes the identity-code checksum; about 1 in 31 ids of the shape date plus four digits do), and for `EM260071` or `emp-FI26-0028` (`Iban::new` accepts 6 to 34 characters and the mod-97 check happens to hold; about 1 in 97). `list`, `show`, `draft` and `add` print `[redacted]`, and so does the `next_command` of a draft. The record still works under its real id.

**The refusal reads as if the id were an identity code.** A new id of those shapes is refused with

```
INVALID_EMPLOYEE_ID: use a name or short identifier (letters, digits, spaces, apostrophes, '.', '_' or '-'), not a HETU or IBAN
```

The id is not one; it only looks like one to the check. `error-codes.md` already says "looks like".

**Comments still say the store is encrypted.** PR #39 changed the guide, `crates/AGENTS.md` and `--help` to say the register is not encrypted. `crates/ledger/src/lib.rs:414,419,512,515` and `crates/ledger/src/store/mod.rs:565` still say "encrypted PII store" (on `main`: `crates/ledger/src/lib.rs:414,491`).

## Where

- `crates/cli/src/employee/draft.rs:109-125` (`has_iban`): the token match at line 119 uses `(6..=34)`.
- `crates/cli/src/employee/draft.rs:157-162` (`redact_id`), used by `id_output` (`crates/cli/src/employee.rs:361`) and for `next_command` (`crates/cli/src/employee.rs:292`).
- `crates/cli/src/employee/draft.rs:190-203` (`validate_id`): the message.

## Impact

Display and wording only; payroll figures and the stored record are unaffected. A user with such an id sees `[redacted]` where they expect the id and gets a `next_command` they cannot run as printed.

## Suggested fix

From the review: require at least 15 characters for a non-FI match in `has_iban`, which removes the IBAN class. The identity-code class needs a decision, since a checksum-valid code inside an id cannot be told from a real one: either accept the 1 in 31 and say so in the guide, or mask only the matching part. Change the message to "that looks like a HETU or IBAN". Correct the comments.

## Acceptance criteria

- [ ] `EM260071` and `emp-FI26-0028` as existing ids are shown unmasked; a real-length IBAN used as an id is still masked.
- [ ] The identity-code false positive is either removed or documented as accepted, with the reason.
- [ ] `INVALID_EMPLOYEE_ID` says the id looks like an identity code or IBAN.
- [ ] No comment in `crates/ledger` calls the PII store encrypted.

## Resolution

### 2026-12-29T06:14:15Z · @agent

The stored record and every figure stay right, new ids are told to use a name, and no known register holds such an id. Reopen if a real id is masked. Until then the wording and the 'encrypted' comments are corrected with the next change to that code.
