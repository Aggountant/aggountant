---
created: 2026-12-28
updated: 2026-12-28
type: improvement
status: done
priority: high
related: ['@bundled-chart-edition-activation']
preparation: ready
lane: chart-edition
lane_seq: 90
collision: [crates/ledger/data]
closed: 2026-12-28
closed_by: agent
---

# Second chart edition: accounts for the statement rows that still have none

## Description

Chart edition B is not published yet, and a published edition is never changed. Several statement rows of PMA 1753/2015 still have no account in it, and three accounts are refused because their row cannot be known: `4100` (stock change), `6100` (impairment) and `8010` (dividends). A company with stock, an impairment, dividends from an ordinary investment or a subsidiary has no account that closes the year, only a correction to a neighbouring one.

## Acceptance criteria

- [x] Edition B gets accounts for at least: the change in stocks of materials and goods; the change in stocks of finished and unfinished products; production for own use; impairment of non-current operating assets and exceptional impairment of current assets; dividends and other income from non-current investments outside group and participating interests; and, for a company with a subsidiary, income, receivables, debts and the group contribution between group companies.
- [x] Every remaining PMA row without an account is listed in the plan with the reason: another chart's case, or a row the program derives.
- [x] The refused accounts stay refused, and the refusal names the new account to use.
- [x] Numbers follow the grouping of the chart, do not collide with a prefix rule, and do not change any row, VAT or settlement role of an old account. The proof that B contains A unchanged still passes.
- [x] The accounts added are listed in one table in the plan (number, Finnish name, kind, row, term), so that the maintainers can read them at once before the merge.
- [x] The guide's workaround for these cases is replaced by the account to use.
