# Assessment: employee personal data

Implementation checked at `a343d6d`. See [review.md](review.md).

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Malformed legacy tax card in masked view (`review.md:10`) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (Rule 5; applied) |
| F2 | Incomplete edit erased a prepared draft value (`review.md:19`) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (Rule 5; applied) |
| F3 | Accepted draft silently discarded a claimant change (`review.md:27`) | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (Rule 5; applied) |
| F4 | Draft accepted a partial identity code in a public field (`review.md:46`) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (Rule 5; applied) |
| F5 | Echo stayed enabled during home I/O (`review.md:53`) | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (Rule 5; applied) |
| F6 | Alternate screen can be disabled by the terminal (`review.md:61`) | CONFIRMED | RARE | NEUTRAL | MINOR | HIGH | DROP (Rule 1b: unsupported configuration; no portable check) |
| F7 | Signal could be lost while saving (`review.md:71`) | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (Rule 5; applied) |
| F8 | Unknown id preselected a different payee (`review.md:79`) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (Rule 5; applied) |
| F9 | A no-op cancellation created a draft (`review.md:86`) | CONFIRMED | REGULAR | IMPROVES | NONE | HIGH | FIX (Rule 5; applied) |

FIX: 8 · FIX (with care): 0 · SPIN-OFF: 0 · DISCUSS: 0 · DROP: 1

The drop is the proposal to guarantee alternate-screen isolation for terminals
that ignore the very mode the form requires. The supported-terminal requirement
is documented; the opaque terminal capability is not treated as verified.

## Maintainer review of PR #39

| Point | Verification and disposition |
| --- | --- |
| 1. Legacy ids | **Confirmed; fixed.** The previous `add`, `draft` and `edit` gates applied to existing ids, and `list` used the draft heuristic. The regression test seeds old-format rows for a date/serial id, punctuation, a long id and checksum-valid HETU/IBAN ids. It covers replacement, draft, lookup, selection, form save and payroll preview. Only valid secrets and unsafe display text are redacted; a masked id remains visible in the alternate-screen picker. |
| 2. Terminal promise and permissions | **Confirmed; fixed.** Both terminal descriptors and `TERM` are evidence of an interactive display, not who operates it. `IdentityCipher` writes plaintext. The help, guide and instructions now state the actual boundary. Unix creation and reopening restrict the database and sidecars to 0600; a store test verifies this and reads a record back. |
| 3. Signal cleanup | **Confirmed; fixed for the small extension.** The old guard registered only five handlers. Added ordinary asynchronously delivered termination signals including the reported USR1, ALRM and ABRT; the PTY test sends them while a synthetic value is visible. The acceptance criteria no longer promise all catchable signals or recovery from `abort()` or synchronous faults. |
| 4. Cancellation | **Confirmed; wording fixed.** Keyboard cancellation already writes only valid draft changes, without saving the register or retaining typed HETU/IBAN. Raw process signals do not update the draft. |
| 5. Draft text | **Confirmed; improved deliberately, not exhaustive.** The free-text check now recognises common spacing, dots and dashes. The structural absence of the fields remains the actual draft boundary. |
| 6. Finnish IBAN length | **Confirmed; fixed at form validation.** A synthetic 17-character FI value passes mod-97 alone and is now refused in the form. Stored records remain readable. |
| 7. Lenient add | **Confirmed in part; kept.** `add` does not validate stored payment values or interpret `payment.kind`. The preflight validates HETU and withholding, but checking only for a non-blank IBAN does not validate its checksum. Requiring wage-payee inputs and deciding how the declaration relates to a wage intent belong at the payroll boundary. Neither policy was broadened in this change. |
| 8. Downgrade | **Confirmed; documentation fixed.** `Form::submission` always sets `payment`; the old `EmployeeState` denies unknown fields. The guide and changelog say all form-saved records fail in older builds and list masked `show --json` under breaking changes. |
| 9. Coverage and error help | **Confirmed; fixed.** `EDIT_NEEDS_TERMINAL` and the existing missing-payment codes were already documented; the missing rows now feed `explain` in both languages. The PTY test covers the 20-second expiry and `TERM` rejection. List masking, the form's FI length check and the payment re-drive's missing-IBAN guard have regression tests. No panic is injected into the CLI; the guard's `Drop` restore path is unchanged. |
| 10. Simplicity | **Confirmed in part.** The nearest-id suggestion and unrelated payroll text were removed; `run_payroll.rs` was not changed. The missing-detail reasons are part of the accepted partial wage-payee workflow, not dead fields. Sharing the expense-claim writer would change its permissions, temp-file and ignore-update semantics for no current benefit. The draft's century markers intentionally recognise incomplete values; the checksum path uses the existing model parser. |

The municipality rebase is correct: the form emits only first relationship
and ownership assertions with `workplace_municipality: None`; `prepare_fact`
rejects caller-supplied municipality snapshots and derives them only for
workplace assertions. `save_employee_edit` applies `prepare_fact` and the same
insert as the claimant path in the employee transaction. The PTY verifies
first-fact persistence and later draft refusal.

## Follow-up diff assessment

| # | Finding | Confirmation | Likelihood | Readability | Architecture | Confidence | Recommendation |
| --- | --- | --- | --- | --- | --- | --- | --- |
| F1 | A grouped foreign IBAN after a label could appear in legacy-id output (`draft.rs`, `has_iban`) | CONFIRMED: `employee list` printed the synthetic labelled id against the first fix | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (Rule 5; applied and covered in the PTY suite) |
| F2 | Omitting effect errors from the payroll text summary regresses main (`main.rs`, `human_line`) | INCORRECT against main: its summary is the same; only unrelated text added in this PR was reverted | — | — | — | — | DROP (Rule 1a) |
| F3 | Underscore-grouped accounts escape the filters (`draft.rs`) | CONFIRMED: the new-id allowlist accepted underscores while both detection paths split on them | RARE | IMPROVES | NONE | HIGH | FIX (Rule 5; share separator recognition and cover both paths) |
| F4 | A stricter rule for new `employee add` ids was not called out | CONFIRMED: input that used to pass may now receive `INVALID_EMPLOYEE_ID` for a new payee | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (Rule 5; changelog) |
| F5 | The masking boundary was not clear for payroll and vouchers | CONFIRMED: existing payroll uses the original id in effect and voucher keys | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (Rule 5; bilingual guidance, not a payroll behavior change) |
| F6 | Stores unable to set Unix modes cannot open | CONFIRMED by the open path; no incompatible filesystem was tested | RARE | IMPROVES | NONE | MED | FIX (Rule 5; fail closed with actionable text and check the resulting mode) |

FIX: 5; DROP: 1. No follow-up issue staged. The independent verification and
review record are in [review-pr39-follow-up.md](review-pr39-follow-up.md).

The follow-up reuses the register lookup, model checksum parsers, claimant
preparation and payment re-drive. It does not add a separate identifier system,
a new draft framework or a payroll policy. The grouped-secret fix scans plausible
spans at word boundaries; new-id rejection remains separate from legacy redaction.
No new issue was filed.
