---
created: 2026-12-28
updated: 2026-12-28
type: improvement
status: done
priority: high
related: ['@vat-negative-period-filing']
preparation: ready
lane: vat-calculation
lane_seq: 1
collision: [crates/process/src/close_period.rs]
closed: 2026-12-28
closed_by: agent
---

# Month close reports an uncomputable VAT return and a balance on the wrong side

## Description

The month close says nothing when the period's VAT return cannot be computed (credit notes exceed sales, so the sales VAT is negative), or when a receivable or payable account ends the month on the opposite side of its normal balance (a purchase invoice paid twice). The user meets the first one only when filing and may never notice the second.

An earlier version refused to close in both cases (pull request 30). That stopped correctly kept books with no way through: a month with only a credit note could never close, and neither could a month in which a supplier was paid before the invoice's date. The rule for the program is: a certain error stops, a state that can be correct is reported, and every stop has a way forward. Both of these can be correct.

## Expected

The preview and the gate of the month close name the finding and what to check. Neither prevents the close.

## Acceptance criteria

- [x] A period whose VAT return cannot be computed gives a notice in the preview and at the gate, with the reason and the reference to `vat-negative-period-filing`. The gate text no longer says that the return is made from these figures in that case.
- [x] Only a refusal of the VAT computation becomes a notice. A store or masterdata failure keeps its own error.
- [x] A VAT notice about a month's return says it cannot be computed as such, and that if VAT is filed for a longer period (a quarter or a year) these figures count only as part of it. In aggountant the closed period is the filing period; no filing-frequency setting is added.
- [x] A receivable or payable account with the opposite sign gives a notice that names the account and the amount. Which accounts count comes from the chart and the statement layout, not from account numbers in code.
- [x] If the opening balances are unavailable, the output says that the sign check was not made.
- [x] `ready` and `next_command` of the preview are unchanged by a notice, and a client can tell notices from blockers in `--json`.
- [x] Tests: a month with only a credit note; an invoice paid twice; a supplier prepaid in one month and invoiced in the next. The last closes in both months.
- [x] Guide in both languages, the month-close skill and the changelog describe the notices.
