---
created: 2026-12-28
updated: 2026-12-29
type: bug
reporter: akonan
status: open
priority: normal
preparation: pending
---

# Payroll voucher blockers hide an already sealed payment and name no way forward

_Source: review of PR #41, 2026-12-28_

## Description

`payroll compute` checks the accrual before the payment and returns on the first blocker, so two states that need the bookkeeper's attention are described as something milder. Verified on `main` at `0e35d95`. Example: Esimerkki Oy (1234567-1), pay reference `2026-12-esimerkki`, earned in December 2026 and paid in January 2027, net 794.60 and accrual 1 205.30.

**A payment sealed without its accrual is not mentioned once the accrual period is sealed.** The payment voucher was sealed alone, then 2026-12 was sealed:

```
$ aggountant payroll compute --json < wage.json | jq .calculation.voucher_blocker
{"code":"PERIOD_SEALED","natural_key":"hourly-pay:2026-12-esimerkki:accrual",
 "message":"No voucher proposals for hourly-pay:2026-12-esimerkki:accrual dated 2026-12-31: The accrual is not in the books and cannot be sealed there. Do not book the payment as a clearing of that accrual; ask the bookkeeper how to record the expense."}
```

The payment that clears that accrual is already in the books, which the message advises against as if it had not happened. With the periods open the same state is named ("Its required accrual … is not sealed").

**`PAYROLL_ACCRUAL_ALREADY_SEALED` says "before recording payment" when the payment is sealed too.** After a payment date moved back into the accrual's year, the message ends "Reconcile the accrual with the bookkeeper before recording payment." whether or not the payment voucher exists.

**No way forward is documented after `PAYROLL_ACCRUAL_ALREADY_SEALED`.** The check looks up the natural key `hourly-pay:<pay_reference>:accrual`, and a sealed voucher keeps its key after it is reversed, so the same `pay_reference` stays blocked for good. The guide and the skill say "reconcile" and "review those entries" but not that a recalculation after the reversal needs a new `pay_reference`.

## Where

- `crates/cli/src/payroll.rs:44-53`: the same-year check and its message; the payment key is not looked at.
- `crates/cli/src/payroll.rs:55-100`: the loop returns on the accrual's `PERIOD_SEALED` or `PERIOD_CLOSING` before it reaches the payment key.
- `crates/ledger/src/lib.rs:430-435` (`sealed_number`): by natural key, reversals not considered.
- `docs/user/en/tasks/compute-hourly-pay.md:52-59`, `docs/user/en/reference/error-codes.md:116`, the Finnish pages, and `skills/tuntipalkka/SKILL.md:28-34`.
- Tests: `crates/cli/tests/it/run_payroll_cli.rs:231-240` has no row with the payment sealed alone, and the `PAYROLL_ACCRUAL_ALREADY_SEALED` test (line 313) has none with the payment sealed.

## Impact

Message and documentation only; no figure is computed wrongly and no voucher is proposed in any of these states. The cost is that a payment already sealed against an accrual that was never booked is not pointed out, so the expense can stay unrecorded until someone notices the balance on the accrual account.

## Suggested fix

Look up the payment key before returning either blocker and name the sealed payment voucher in the message. Decide what the way forward after a reversed accrual is (a new `pay_reference`, or a check that sees the reversal) and write it into the guide, both `error-codes.md` pages and the skill.

## Acceptance criteria

- [ ] With the accrual period sealed and the payment sealed alone, the blocker names the payment voucher and says the expense is unrecorded.
- [ ] `PAYROLL_ACCRUAL_ALREADY_SEALED` does not say "before recording payment" when the payment voucher is sealed.
- [ ] The guide (en and fi), `error-codes.md` (en and fi) and `skills/tuntipalkka` say how to recalculate after the accrual has been reversed.
- [ ] Tests cover both blocker paths with the payment already sealed.

## Comments

### 2026-12-29T06:14:15Z · @agent

Waiting for an accountant's view on two points before it is scheduled: how to record an expense whose period was closed without the accrual, and whether a recalculation after a reversed accrual takes a new pay reference.
