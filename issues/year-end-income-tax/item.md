---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
related: ['@bundled-chart-edition-activation']
preparation: ready
lane: year-end
lane_seq: 20
collision: [crates/process/src/close_year.rs]
closed: 2026-12-28
closed_by: agent
---

# Compute the income tax in the year close

## Description

The year close shows the result before taxes, but the income tax is worked out outside the program and given as a correction. The program should compute it from the books, show the computation, and propose the tax entry with the other year-end adjustments.

A limited company's taxable income is its result before taxes and appropriations, corrected by what tax law treats differently: non-deductible costs, half of entertainment, tax-free income, and confirmed losses of earlier years. The rate follows the tax year: 20 % for 2026 and 18 % from 2027.

## Expected

The dry run and the adjustments gate show the tax computation line by line, each line with its accounts or its input and the rule it follows. The proposed entry books the tax and, against prepayments already booked, the accrued liability or receivable on the accounts of the second chart edition. A person approves it with the other adjustments. What the program cannot know, it asks; it does not assume.

## Acceptance criteria

- [x] The computation uses account balances after the other year-end adjustments, in the dry run and in the real run alike, and is bound to the approval.
- [x] Rates and rules are data by tax year with source and status, like the payroll rates. A year without a confirmed rate is refused. The tax year is the calendar year in which the fiscal year ends, also for a fiscal year of another length and for two fiscal years ending in the same calendar year.
- [x] Which accounts are non-deductible, half-deductible or tax-free is data for the chart edition, not account numbers in code. An amount booked to a general account that may hold such costs is asked about by name, once.
- [x] Differences the books do not show are given as input with a reason: tax-free income, non-deductible items inside a general account, depreciation that differs in taxation, losses of earlier years with their year and amount. A change in ownership that may forfeit losses is asked, not decided.
- [x] A loss for the year gives no tax and shows the loss to carry forward.
- [x] Prepayments: the entry uses the balance booked as prepayments and shows the rest as liability or receivable. If a tax entry has been booked by hand, the program does not book a second one; it compares and reports the difference.
- [x] Rounding is one named rule, shown as an assumption, because the law does not state it.
- [x] A close on the first chart edition, or a preparer who chooses to, may still give the tax as a correction; the statements then say that the program did not compute it.
- [x] Years sealed earlier keep their bytes; a rerun after a rejected run does not book the tax twice.
- [x] Synthetic test vectors to the cent: a profitable service company with a prepayment, the next year with the lower rate, non-deductible costs with entertainment, a loss and its use the year after, and an 18-month first fiscal year.
- [x] Guide in both languages, help, error catalogue, the `close-year` skill and the changelog. They say what the program does not decide: group contribution, basket-sourced income, participation exemption, and the tax return itself.

## Resolution

### 2026-12-28T19:55:00Z · @agent

Implemented and verified; see result.md, review.md, review-opus.md and the assessments. First review GPT-6.3 Astra call 970c4bd13b0f4d08acec5b1fc1ac8d87 found four confirmed defects, fixed in ef4e5dab. Independent second review Claude Opus call bb30f5a3102d4a82b8c49bdc97022703 confirmed the statutory rates, loss periods and all five vectors to the cent and found six confirmed defects, fixed in df2d6fe2. Both receipts verified logged. scripts/ci-local.sh passed.
