# Cash wage report employee check

## What changed

- `payroll compute` now looks up `report_employee_id` in the home's employee register through a new read-only ledger lookup. An unknown ID is refused with `EMPLOYEE_NOT_FOUND`, naming the employee-register/e-service choices, before any voucher or payslip is made. The lookup creates no register file; without `report_employee_id`, compute is unchanged and still works with no register.
- When the input has `payslip.employee.name`, compute compares it with the stored name ignoring case and surrounding or repeated spaces. A mismatch adds a warning to `calculation.warnings` that names `payslip.employee.name` and shows the stored name. It does not refuse, because a changed or shortened name can be correct.
- Cash wage previews and correction previews (new report, replacement and cancellation) plus `file-wage correction status` carry a display-only `employee_name` beside `report.employee_id`. The process reads it from the employee register each time the view is shown. It is not added to `WageReport`, `wage.json`, the journal, the ledger, the approval hash or the outbox. Travel report output is unchanged.
- A stored name that itself contains an identity code or account number is shown as `[redacted]`, using the existing employee display policy moved to `aggountant_model::sensitive` and shared with the employee CLI. Raw names remain internal only for the name comparison.
- No wage figure, voucher text, report payload, approval digest or authority message changed.

- When the register no longer has the employee, status and cancellation leave `employee_name` out instead of failing, so a filed report can still be read and cancelled.

## Verification

- Tried by hand in a made-up home with two employees: an unknown ID is refused, the other employee's ID warns with the stored name, the right ID gives no warning, and the preview shows the name. After `start` the name was only in the employee register.

- Focused CLI tests cover the ordinary matching-name path, lenient whitespace/case matching, the mismatch warning in both languages' output fields, the unknown-ID refusal and no register creation, and stored-name redaction in compute and a cash preview.
- Process tests cover the stored employee name in new, replacement and cancellation cash report views, including the existing assertion that no name or identity code reaches `wage.json`, the journal, fiscal SQLite or the outbox.
- Review by GPT-6 Astra (finder call `f1133f4fb17d4c21a53b44e31accdbb5`, continuation `4a54339642e34d18a7c9765daba2e049`) found one must-fix privacy issue (stored names could echo an identity code); fixed in `2c788206` and confirmed resolved by the continuation. See [review.md](review.md) and [assessment.md](assessment.md). Model-performance receipt: `2027-01-02-llm-review-cash-wage-report-employee-check`.
- `scripts/ci-local.sh` passed (fmt, clippy, cargo-deny, stable and MSRV 1.89 builds and tests, and the user-guide check including the site build and practice month). The standalone `bash scripts/check-user-guide.sh` check is part of that run and passed.

## What was not done

- No authority service was contacted and no real company home was used; all fixtures are synthetic.
- No independent second model review was called; the change is a focused routine slice and the continuation verified the one finding.
- Cancellation and replacement display the same stored-name helper as new reports and were covered by process tests for the name; the HETU-bearing redaction regression test covers compute and a new-report preview directly.

## Decisions for later review

- **Display field name and shape:** put `employee_name` at the top level of `WagePreview`, `WageCorrectionPreview` and `WageReportStatus` rather than inside `report`. Alternative: nested `employee: {id, name}` or a field on `WageReport`. Reason: `WageReport` is the domain/run-state value serialized to `wage.json` and hashed for approval; an output-only sibling guarantees the name cannot enter storage or the digest.
- **Scope to cash reports:** `employee_name` is emitted only when `report.cash.is_some()`, omitted otherwise. Alternative: show it for travel reports too. Reason: the issue is the cash wage identity binding; travel output stays byte-for-byte unchanged.
- **Redaction belongs in `model`:** moved the existing employee display detector to `aggountant_model::sensitive` and reused it from CLI and process. Alternative: duplicate a check in each surface, or validate names on `employee add` only. Reason: one rule protects both old imported records and new output, and the domain crate still only computes.
- **Check after domain validation:** register lookup runs after `hourly_pay::compute` has validated the input, so a malformed identity-code-like ID still gets the domain's own `INVALID_HOURLY_PAY` message. Alternative: check the register first. Reason: keeps existing validation precedence and avoids lookup error messages for invalid IDs.
- **Lenient comparison:** collapse whitespace and lowercase Unicode text; do not strip accents or punctuation. Alternative: full Unicode case-fold or fuzzy matching. Reason: matches the issue's stated case and whitespace leniency without hiding real name differences.
- **Issue scheduling:** filed through `issuectl intake file` and left unlaned with `originating_run`/`originating_run_kind`, as the taskfleet run policy requires worker-created issues be born unlaned even though the brief named the `wage-reporting` lane. Triage can place it in that lane.
