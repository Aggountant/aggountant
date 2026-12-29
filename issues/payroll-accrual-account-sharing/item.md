---
created: 2026-12-28
updated: 2026-12-29
type: task
reporter: akonan
status: open
priority: normal
preparation: pending
---

# Decide whether the wage accrual may share an account with the payment liabilities

_Source: review of PR #41, 2026-12-28_

## Description

A question to decide, not a defect. Commit `a0e4be1` (PR #41) removed the refusal "the accrual liability account must be separate from the payment liabilities" from the hourly-wage account check without saying so; `issues/hourly-wage-calculation/assessment.md:28` records only "allow legitimate liability sharing". Verified on `main` at `0e35d95`.

With the guard gone, an input whose `accrual` account is the same as `net_payable` (say both `2790`) is accepted. For the worked example (Esimerkki Oy, net 794.60, accrual 1 205.30) the cross-year payment proposal then debits 1 205.30 and credits 794.60 on the same account in one voucher. The net balances are right. What is lost is the separation the accrual was meant to give: the year-end liability and the net pay owed to the employee can no longer be read from different accounts, and the voucher shows two opposite lines on one account.

## Where

- `crates/domain/src/hourly_pay.rs:769-845` (`validate_accounts`): the remaining rules are kinds, no VAT role, `wages` different from `pension_expense`, and `net_payable` separate from the authority and insurer liabilities. Nothing constrains `accrual`.
- `crates/domain/src/hourly_pay.rs:884-901`: the postings on `a.accrual`.

## Impact

None on figures: balances and totals are correct either way. It is a question of what a chart may look like and how readable the voucher is.

## To decide

1. Is sharing the accrual account with `net_payable`, or with an authority or insurer liability, a legitimate chart choice here? A small company's chart may have one account for wage liabilities.
2. If yes: record the reason in `crates/domain/AGENTS.md`, and consider netting the two lines on the shared account into one.
3. If no: restore the refusal as `PAYROLL_ACCOUNT_INVALID`, with a test and a line in the guide.

## Acceptance criteria

- [ ] The decision and its reason are written on this issue.
- [ ] Either `crates/domain/AGENTS.md` records that sharing is allowed, or the refusal is back with a test.

## Comments

### 2026-12-29T06:14:15Z · @agent

Waiting for an accountant's view before it is decided or scheduled. The maintainers' proposal is to allow sharing.
