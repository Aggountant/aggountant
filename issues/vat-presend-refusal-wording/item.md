---
created: 2026-12-28
updated: 2027-01-02
type: bug
reporter: akonan
status: fixed
priority: normal
lane: vat-filing
lane_seq: 10
collision: [crates/process/src/file_vat.rs]
preparation: ready
closed: 2027-01-02
closed_by: agent
---

# Pre-send VAT refusal: misleading next step, replacement-only hint, JSON quotes

_Source: review of PR #37, 2026-12-28_

## Description

Three wording defects in what the check right before sending a VAT return tells the user. Verified on `main` at `0e35d95`.

**The first-return refusal points to a command that contradicts it.** Esimerkki Oy (1234567-1), period 2026-11, first return; the fresh read shows the period as `Filed`:

```
$ aggountant file-vat approve-filing --run-id fv-0000-synthetic --answer approve
VAT_FILING_NOT_FILEABLE: VERO_VAT_PERIOD_NOT_FILEABLE: the Tax Administration shows 2026-11 as already filed (status Filed); nothing was sent. Stop this Run (`… --answer reject`) and check `aggountant file-vat status --period 2026-11`; if the return was filed manually, confirm it in OmaVero and record it with `aggountant file-vat complete-manual`
$ aggountant file-vat status --period 2026-11 --json
(answers not_filed with "authority_checked": false)
```

`file-vat status` reads local records only, so right after the authority said `Filed` it answers `not_filed`. The useful next step is OmaVero and then `complete-manual`, which the message mentions second.

**The hint in `error-codes.md` covers only the replacement case.** Both pages describe `VAT_FILING_NOT_FILEABLE` as "follow the error's next step; for a changed replacement preview, reject the run, …". The first-return case (period already filed, or not offered) has no hint of its own.

**The status-change detail prints JSON quotes.** A replacement whose period status drifted is refused with

```
VAT_REPLACEMENT_BASE_CHANGED: the status of 2026-11 changed from "Processed" to "Being Processed" since preview
```

(with the quotes escaped once more in `--json` output), because the two values are formatted as JSON values rather than as strings.

## Where

- `crates/process/src/file_vat.rs:2337-2350`: the first-return message.
- `crates/process/src/file_vat.rs:2367-2374`: `state.vero_period["Status"]` and `fresh_period["Status"]` formatted with `{}`.
- `docs/user/en/reference/error-codes.md:159`, `docs/user/fi/reference/error-codes.md:160`.

## Impact

Message and documentation only; figures unaffected and nothing is sent. A user following the message literally sees `not_filed` and may take the refusal for an error.

## Suggested fix

Reword the first-return refusal to lead with OmaVero and `complete-manual`, and say that `file-vat status` shows only what aggountant has recorded. Add the first-return case to both `error-codes.md` hints. Format the two statuses with `as_str()`.

## Acceptance criteria

- [x] The first-return refusal no longer sends the user to a command that answers `not_filed`.
- [x] `VAT_FILING_NOT_FILEABLE` in `error-codes.md` (en and fi) covers the first return and the replacement.
- [x] The status-change detail prints the statuses without quotes, and a test asserts it.
