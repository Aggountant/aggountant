---
created: 2026-12-22
updated: 2026-12-22
type: feature
status: open
priority: high
preparation: ready
lane: payroll
lane_seq: 10
---

# Compute an employee's hourly wage: payslip and voucher proposals

## Problem

Esimerkki Oy pays its first cash wage: an hourly employee insured under TyEL, work done in December, paid on 8 January. aggountant cannot compute it. `run-payroll` uses placeholder rates that never expire, one withholding percentage and no accrual period, so its net pay would be wrong without saying so.

## Expected

A read-only command takes the hours, the pay lines and the tax card and returns every figure of the wage, how each was computed, and the vouchers to seal. A person checks the figures, pays the wage and reports it. The program computes only the case it knows and refuses the rest by name.

## Scope

- **Input (JSON on stdin):** payment date, earnings period, pay lines (hours and hourly rate; supplement hours with their percentage), the tax card for the payment year (basic and additional percentage, income ceiling, validity, earnings already counted against it), the employer's total TyEL percentage, and the accident insurance percentage if known. A person is a caller-chosen label. No identity code and no IBAN.
- **Output:** each pay line; withholding split at the income ceiling; the employee's TyEL and unemployment insurance contributions; net pay; the employer's health insurance contribution, and its TyEL, unemployment and accident insurance shares, marked as estimates; the rate, its status and its source for every statutory figure; the amounts and due dates of what is paid and reported afterwards, with the Incomes Register income type codes.
- **Payslip figures:** return total deductions; each withholding band's base, rate and amount; the tax card's validity, ceiling remaining after payment and whether this payment crossed it. If the caller provides totals before this payment, return the payment year's gross, withholding, TyEL, unemployment insurance, net and payment count after this payment. If earlier totals are not provided, explicitly mark the year's totals unavailable rather than assuming zero. The payslip renderer does not do arithmetic. Holiday compensation remains out of scope.
- **Voucher proposals** in the shape `voucher validate` and `voucher seal` accept. When the earnings period and the payment date fall in different fiscal years: the accrual at year end, and the payment-date voucher that reverses it and records the liabilities. Otherwise one voucher.
- **Rates** for 2026 and 2027 with a status, a source and a closed validity. Only confirmed rates compute.

## Refusals

A payment date without confirmed rates; a missing TyEL percentage or tax card (a stated absence of a card means 60 %); an employee outside the contribution age limits; a YEL-insured owner, a part-owner, benefits in kind, distraint, and more than one payment that would need a running total the caller has not given. The program does not decide which supplements a contract or an agreement requires: the caller states them, and the output repeats them.

## Not included

Storing the tax card, the payslip or running totals; holiday pay; the earnings payment report and the employer's separate report; payments. No store migration.

## Acceptance criteria

- [ ] 20 hours at 25.00 with a 100 % supplement on all of them, paid 8.1.2027, card 12.5 % / 35 % / 25 000: gross 1 000.00, withholding 125.00, TyEL 73.00, unemployment insurance 7.40, net 794.60, employer's health insurance contribution 18.70. Without the supplement the net is 397.30.
- [ ] With 400.00 left under the ceiling the withholding is 260.00.
- [ ] The December accrual and the January voucher balance, pass `voucher validate` in a practice home, and leave the accrued liability at zero.
- [ ] Every refusal has a stable code and names what is missing. No partial figures are returned with a refusal.
- [ ] `run-payroll` cannot compute with a rate that is not confirmed.
- [ ] The guide (fi, en) says what the command does, what the user still does by hand and by when.
