---
created: 2027-01-02
updated: 2027-01-02
type: bug
status: fixed
priority: normal
provenance: other
provenance_detail: task brief for cash wage report employee check
source_ref: taskfleet:01mbarnw6taewcc6atab8q40ft/brief:cash-wage-report-employee-check
originating_run: 01mbarnw6taewcc6atab8q40ft
originating_run_kind: spinoff
review_source: task-brief
closed: 2027-01-02
closed_by: agent
commits:
- hash: '93696119'
  summary: 'issues: start cash wage report employee check'
- hash: cc1a91e1
  summary: 'fix(payroll): check and show the cash report employee'
- hash: 2c788206
  summary: 'fix(payroll): redact sensitive stored names in cash report views'
---

# Cash wage report: show whose identity code the report goes under

## Description

## Problem

`report_employee_id` is typed into the `payroll compute` input, and nothing checks that it names an employee in the home's register or shows whose identity the report will be filed under. With employees `emp-1` (Aino Mallikas) and `emp-2` (Matti Malli), the example calculation whose payslip names Aino Mallikas and `report_employee_id: "emp-2"` computes without a warning and seals; `file-wage preview --cash` then succeeds showing only `employee_id: "emp-2"`, so the wage is filed under Matti Malli's identity code. The ID is frozen into the sealed voucher text, so a later correction cannot change it.

The same root lets `report_employee_id: "emp-9"` (no such employee) seal without complaint; the preview then fails with `EMPLOYEE_NOT_FOUND`, and that payment can only be reported in the e-service.

## Expected

- `payroll compute` refuses a `report_employee_id` that is not in the home's employee register with `EMPLOYEE_NOT_FOUND`, saying to add the employee or leave the ID out and report in the e-service. Without `report_employee_id` nothing changes, including a home without an employee register.
- `payroll compute` whose `payslip.employee.name` differs from the stored employee name gives a warning naming `payslip.employee.name` and showing the stored name, before anything is sealed. The comparison ignores case and surrounding or repeated whitespace. It warns rather than refuses because a changed or shortened name can be right.
- The preview and approval view for new, replacement and cancellation reports of a cash wage show the stored employee name beside the employee ID. The name is read from the employee register when shown. It never enters the ledger, the run journal, `wage.json`, the approval digest, logs or any git-tracked file. The identity code is never shown.
- No wage figure, voucher text or message sent to the authority changes.

## Acceptance Criteria

- [x] Compute the example for a registered employee gives no name warning; seal, preview and see that employee's name beside the ID.
- [x] The other employee's ID gives a warning at compute naming `payslip.employee.name` and the stored name; fixing the ID clears it.
- [x] An unknown `report_employee_id` is refused by `payroll compute` with `EMPLOYEE_NOT_FOUND` and the two ways forward, without creating an employee register.
- [x] Preview and approval views show the stored name for new, replacement and cancellation cash wage reports without writing it to the ledger, journal, `wage.json`, approval digest or tracked files, and never show the identity code.
- [x] Guide (fi, en), `--help`, error catalogue, `tuntipalkka` skill and CHANGELOG are updated together.

## Resolution

### 2027-01-02T08:55:21Z · @agent

Implemented and verified: payroll compute refuses an unknown report_employee_id and warns when the payslip name differs from the stored one; cash new/replacement/cancellation previews and status show the stored, redacted name as display-only output. Full local gate passed; GPT-6 Astra review and assessment are beside the issue.
