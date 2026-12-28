---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
related: ['@hourly-wage-calculation']
preparation: ready
lane: payroll
closed: 2026-12-28
closed_by: agent
---

# Payslip document for a computed wage

## Description

The program computes an hourly or weekly wage but gives the employee nothing. The employer must give a payslip that shows the amount of the pay and how it was determined (Employment Contracts Act 2:16).

Three layouts were compared as a prototype on the branch `prototype/payslip` (`issues/hourly-wage-calculation/prototypes/round-1/`). The chosen one is **Maksu**: it leads with the net pay and its date, explains each deduction in words, and leaves out the employer's own costs. The prototype's README lists the required content and what each field needs.

## Acceptance criteria

- [x] A command writes the payslip of a computed wage as one self-contained HTML file in the Maksu layout, from the same result that proposes the vouchers. No figure is computed twice.
- [x] Employer, employee, period, payment date, tax card, insurer and the year's totals are given or read from the home; a missing required fact is refused by name.
- [x] No personal identity code and no bank account number on the page, in the output or in an error.
- [x] It reads well on a phone (390 px) and prints on one A4 page for the examples of the prototype, including two income-tax parts, a supplement and weekly pay.
- [x] The file says which calculation it belongs to, so that a corrected wage gets a corrected payslip instead of a second different one with the same reference.
- [x] Finnish text; guide in both languages, the `tuntipalkka` skill and the changelog.

## Resolution

### 2026-12-28T16:19:29Z · @agent

Implemented payroll compute --payslip from the same calculation that proposes the vouchers, with the Maksu layout, private home file, calculation identity and refusals recorded in result.md. Review, assessment, rendered example images and the green local gate are recorded beside the issue.
