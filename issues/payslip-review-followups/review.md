# Focused review: payslip review follow-ups

Base `69ea896f`; the finder reviewed `cfc33a53` with the complete diff and the
repository at that commit. The review was routine. The finder proposed three
candidates; each was checked against the code with focused regressions and
fixed in `a03dae7a`. No independent verifier was called; no unresolved finding
remained after the local checks. The finder ran no builds or tests and touched
no company home.

| Role | Model | Call ID |
| --- | --- | --- |
| Finder | `gpt-6-astra` | `2dab1f3a5bbd418ba894a481ffe39ea4` |

## F1 — Must fix: an IBAN with an appended suffix escaped detection

`crates/domain/src/payslip.rs`, `contains_bank_account_number`. Checking only
at text boundaries or the end of a token let an account number with a suffix,
such as `FI2112345600000785202701`, pass because the whole token failed the
checksum. The fix checks a valid IBAN prefix at its country-specific length
(and keeps the full-token check for unlisted shapes). Regressions now refuse
the suffixed account in the unit test and a pay reference with the same shape
in the CLI test, without echoing the value.

## F2 — Must fix: grouped identifier variants still reached the document

`crates/domain/src/payslip.rs`, `contains_personal_identity_code` and
`contains_bank_account_number`. Hyphens around a letter marker
(`010101-A-123N`) and separators inside the IBAN header (`FI 21 …`,
`FI-21-…`) bypassed the guards even after lowercase and group separators were
accepted elsewhere. The personal identity parser now treats a leading hyphen
as a grouping separator when a letter marker follows it, and the IBAN scanner
allows grouping separators in its header. Regressions cover these values in
the unit test and the CLI refusal test.

## F3 — Should fix: a phone number could borrow its checksum letter from a word

`crates/domain/src/payslip.rs`, `contains_personal_identity_code`. Removing
all whitespace before checking a separatorless code let
`010 190 900 palkka-asiat` become `010190900P…`, borrowing the first letter of
the next word as a valid check character. The parser now scans the original
text directly, keeps the digit groups contiguous, and requires a word boundary
after a separatorless code. The contact is accepted in a CLI regression while
standalone `010190900P` is still refused.

## Dropped candidates and coverage

No candidate was dropped. The finder read the complete diff from `69ea896f` to
`cfc33a53` and the changed code, tests, guide, help, error catalogue, skill and
changelog. The host reproduced F1–F3 with focused tests and fixed them in
`a03dae7a`. No independent verifier was called because no critical boundary
remained after those local checks; the finder did not review the later fix
commit. No issue was filed.

## Reading of the final code

The pull request review found that ordinary addresses and some pay references
were still refused, and that `a03dae7a` had had no independent reading. After
the fix in `631e0f69`, `gpt-6-astra` (call `28c32c3c78574e73a584766be072891f`)
read the guards as they then were. It read the file without the diff and ran
no tests. Findings:

- Fixed: dashes typed for the century marker passed; eleven IBAN countries were
  missing from the table, among them Oman.
- Left for a later issue: a space inside the last group of an identity code
  (`010190-900 P`) passes, and a phone number shaped like a code with the
  individual number 000 is refused.
- Simplicity: the account number scan could validate once at the end instead of
  at every separator. Left as it is, because the result is the same.
