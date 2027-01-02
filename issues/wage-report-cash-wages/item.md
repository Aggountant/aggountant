---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
lane: wage-reporting
lane_seq: 5
collision: [crates/process/src/file_wage.rs]
preparation: ready
closed: 2026-12-28
closed_by: agent
---

# Earnings payment report for a computed cash wage

## Problem

`payroll compute` calculates a TyEL-insured employee's pay and lists the report lines with their due dates, but the report itself has to be typed into the Incomes Register's e-service. `file-wage` files only tax-free travel allowances. The employer's separate report refuses a month with wages (`EMPLOYER_REPORT_WAGES_UNSUPPORTED`).

## Expected

- An earnings payment report (record type 100) for one computed payment: income types 201 and 221 as computed, deductions 402, 413 and 414 as positive amounts, pension insurance (act, provider code, arrangement number), occupational class (TK10), payment date and earnings period.
- The program derives every amount from the calculation. The user never retypes one, and a report cannot disagree with the payment voucher in the books.
- The due date is the fifth calendar day after the payment date, moved to the next working day (Act on the Incomes Information System 53/2018, section 12). The travel report's due date does not change.
- Preview, approval bound to the exact content, submission, status check, replacement and cancellation use the existing `file-wage` path and its rules: an uncertain submission is never resent.
- The employer's separate report (record type 101) for a month with wages: the health insurance contribution is computed once from the month's total base, not summed from rounded payments. It refuses when the program cannot know that every payment of the month is included.
- Reports for allowances and no-payment months stay as they are.

## Not included

YEL owners, fringe benefits, recovery of overpaid wages, holiday compensation, fetching tax cards, payments. Nothing is submitted to an authority during development.

## Acceptance Criteria

- [x] Esimerkki Oy, wage 500.00 + Sunday premium 500.00 paid 8 January 2027: lines 201 500.00, 221 500.00, 402 125.00, 413 73.00, 414 7.40; due 13 January 2027. January's separate report: 18.70, due 5 February 2027.
- [x] Two payments of 100.25 in one month give a contribution of 3.75, not 3.74.
- [x] The messages validate against the bundled schemas. If the 2027 schemas are not bundled, the result says how they were checked.
- [x] Missing occupational class or pension details are refused by name before approval. A changed amount needs a new approval.
- [x] A lost reply, a duplicate reference and a rejected report behave as they do for allowances, tested against local responses only.
- [x] Personal data never reaches arguments, logs, the ledger or git-tracked files.
- [x] Guide (fi, en), help and the `tuntipalkka` skill describe the path, including that the e-service remains an alternative and that one report must not be given through both.

## Resolution

### 2026-12-28T10:40:27Z · @agent

Implemented and verified using synthetic local responses, bundled and official 2027 schemas, and the full local gate. The evidence and limits are in result.md; no submission endpoint was used.
