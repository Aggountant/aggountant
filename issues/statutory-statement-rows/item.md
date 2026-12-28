---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
lane: year-end
lane_seq: 7
collision: [crates/domain/src/statements.rs]
preparation: ready
closed: 2026-12-28
closed_by: agent
---

# Income statement and balance sheet follow the statutory layout

## Problem

The income statement and balance sheet do not follow the layouts of the Government Decree on the information presented in the financial statements of a small undertaking and micro-undertaking (1753/2015, PMA), annexes I and V:

- extraordinary income and expenses have rows that the layout no longer has, and appropriations are on them;
- mandatory subtotals are missing, and the profit for the year is only a field, not a row;
- equity is one row instead of its statutory items;
- a row is chosen by account kind, never by the side of the balance. A VAT receivable on a VAT liability account, or an overdrawn bank account, silently becomes a negative row, and the run seals it;
- empty rows are shown.

Example (Esimerkki Oy): share capital 2 500.00; services bought for 10 000.00 + VAT 2 550.00 from the bank; sales 2 000.00 + VAT 510.00 paid to the bank; VAT accounts cleared. Today: receivables 0.00, cash -7 540.00, current liabilities -2 040.00, total assets -7 540.00. Correct: receivables 2 040.00, the overdraft 7 540.00 as a current liability, total assets 2 040.00.

## Expected

- One set of row codes for the full layout with its subtotals. The abridged micro presentation is the same rows with sub-items left out, not a second table.
- An account whose balance is on the opposite side is presented on the matching row of the other side. Where no such row exists, the statements are refused and the account is named.
- Income taxes and other direct taxes, appropriations and financial items have their own rows. Profit for the year is a row and is computed from the income statement accounts.
- The layout maps the existing bundled chart. The missing accounts (income tax receivable and payable, dividend payable, subordinated loan, associated companies, non-deductible fines and tax penalties, non-deductible interest on taxes, impairment of investments, and income taxes of earlier years) belong in a new bundled chart edition. Include it here only if the new-home default can change without wider changes to the existing reporting and masterdata paths.
- The row layout is versioned. A year sealed with the earlier layout still verifies and shows the statements it was sealed with.

## Acceptance Criteria

- [x] The example above gives the correct balance sheet.
- [x] Every row and subtotal is checked against expected figures taken from the decree's layout, not from the code, for a service company, a company with equipment, and one with wages.
- [x] Every account of the chart maps to a row or is explicitly refused; an unmapped account is refused.
- [x] A home on the earlier chart edition opens, gets the new layout for its open year, and its sealed year still verifies.
- [x] The guide (fi, en) and the `close-year` skill describe the new rows.

Activating a different chart in an existing home is tracked separately in
`@bundled-chart-edition-activation`: it changes the chart for future postings,
whereas the statement layout can change for an open year without changing its chart.
