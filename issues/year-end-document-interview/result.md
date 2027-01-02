# Result: the interview in the owner's words, equity and depreciation from the books

`close-year document show` asks the owner numbered questions and shows the notes that follow from the books and the answers. `document update` records one dated answer with its evidence. The second round replaced the question catalogue, derived the changes in equity and the registered depreciation from the books, and added the missing tests. Storage, the binding of an answer to the figures it rests on, the size limits and the refusals are those of the first round.

## What changed for the owner

- The short example has seven questions and one closing point (when and where to sign). It had eight questions and three other points. The long example has fourteen questions, one more when the exceptional item is named, and four other points.
- The heading is the question, and a question asks one thing or things answered in one breath. "Kirjanpidosta" appears only when it says something about this company. The reason is one sentence followed by the section of law. The introduction says once that the examples are invented.
- What rarely happens is one question with a plain list, answerable "ei mikään näistä". A named case opens its own question or is refused by name. A case whose question the books already raise is left off the list.
- Accounting policies are not asked about in the abstract. The program states the methods it used and asks whether something was done differently, and only when there is depreciation, stock or a named unusual method.
- The program works out the size class and the need for an auditor from the figures and headcounts, so the question about scope is gone.

## Derived from the books

- **Changes in equity** (PMA 1:1): opening balance, increases, decreases and closing balance for each component, with the previous year beside them when that year is sealed in these books. Pending corrections and accruals are included. Each movement other than the year's result is a line with its date and amount in one question, and the table appears when every movement has a reason. If the postings do not lead from the previous balance sheet to this one, the draft says so instead of showing a table.
- **Depreciation** (PMA 3:1): methods and rates of the classes the close computed. Depreciation the user booked is the income statement row less the computed lines; its amount is shown and its method asked.

## Catalogue coverage in the settled scope

"Checked" means compared with a figure in the books or with another answer. "Wording" means that the preparer's text is recorded with its source, as the scope decision says.

| Rule | How it is covered |
|---|---|
| Size class (PMA 1:2, KPL 1:4 a–b) | Derived from two periods' assets, turnover and headcounts. Refused: above small, periods starting before 2025, and a period of another length when the class depends on scaling the turnover. |
| Company | `company`: Business ID checked; only a private limited company is supported. |
| PMA 1:1 equity | Derived table; `equity_movements` asks the reason of each movement. The kind of reason is checked against the component and direction. |
| PMA 1:1 proposal, OYL 13:2 and 13:5 | `proposal`: the limit is derived from free equity; restrictions, even division by shares and solvency are checked. Development costs and other reserves are refused. |
| PMA 3:1 | Derived methods; `accounting` for the user's own depreciation and for deviations. Checked: an answer that denies depreciation the books show. |
| PMA 3:2 | `special_cases` → `exceptional`: wording. The largest single other expense is shown as a lead. |
| PMA 3:3 | `after_period`: wording; must cover today, and asks again on a later day. |
| PMA 3:4 | `revaluation`, asked when the reserve has a balance or a movement: wording. |
| PMA 3:5 | Refused by name, also when the books hold a fair-value reserve. |
| PMA 3:6 | `loans`: the instalments must add up to the long-term liabilities; the part due after five years is computed. |
| PMA 3:7 | `commitments` and `collateral`: payments summed, collateral limited to the obligation it covers; arrangements and pensions wording. |
| PMA 3:8 | `special_cases` → `group`: wording; consolidated statements refused. |
| PMA 3:9 | `management`: loans checked against the receivables' opening balance, gross changes and closing balance; guarantees and pensions wording. |
| PMA 3:10 | `interested_parties`, asked when named or when there is a capital loan: wording. |
| PMA 3:11 | `staff`. |
| PMA 3:12 | `special_cases` → `own_shares`: wording. |
| PMA 3:13 and 1:3 | `going_concern` when equity is negative or doubt is named; `other_information` for a small company. Another basis than going concern is refused. |
| OYL 20:23 | `capital_loss` when book equity is negative: the calculation is derived, and a notice date is required when it stays negative. The program files nothing. |
| Auditing Act 2:2 | `people`: refused without an auditor when two periods, the articles or a holding company require one. A first year uses its own figures. |
| KPL 3:6–7 | The four-month deadline; date and signatures stay open for a later slice. |

## How it was verified

- Process tests cover a first fiscal year, an 18-month period whose class the program will not decide, the audit exemption of a new company, and one accepted and one contradicting answer for each question. Expected figures come from the prototype or are calculated by hand beside the assertion.
- The built CLI took both examples from the first draft to the last question, with a refused negative headcount and a corrected headcount. The clock was fixed to 22 March 2027 for those processes only, so that the invented events after the year end could be recorded.
- Rendered before and after the answers at 390 and 1440 px and on A4 and compared with prototype direction 3. Fixed after looking: heavy labels, headings that were not questions, dates broken in the equity table on a phone, a summary that repeated the whole proposal, an introduction about examples when no question was left, and "no changes" beside two different amounts of retained earnings. The final pages are in `attachments/`.

- `scripts/ci-local.sh` passed on the final code: fmt, clippy, cargo-deny, the user guide with the practice month, and build plus test on stable and 1.89. It ran once before the review and once after the fixes.
- One review with GPT-6.3 Astra gave six findings. All held and were fixed; one with a smaller change than proposed. See `review.md` and `assessment.md`. Review receipt `2026-12-29-llm-review-year-end-interview-second-round`.
- The text of the decree and the Auditing Act was read from Finlex's open data. The Accounting Act and the Companies Act could not be fetched there; their section numbers come from the plan and the prototype and were not checked again.
- Not tried: real company books, a screen reader, and a phone other than a 390 px browser window. Questions that neither example raises, such as own shares, a revaluation or group facts, are covered by tests but were not looked at on a rendered page.

## Not included

- Dividing a receivable or liability by due date (@year-end-maturity-input). Such points stay in the draft by name.
- Approval, signing copy and filing.

## Decisions for later review

- **The size class is not asked.** Alternative: keep the question. The figures decide it, and an owner cannot check the answer. A micro company that wants the small-company rules says so in `company` (`prefer_small_rules`).
- **The micro layout is used as soon as the figures establish it.** Alternative: wait for an answer. The draft then shows from the start what would be signed.
- **The auditor's new-company exemption is not claimed by the user.** Auditing Act 2:2 exempts a company without two periods unless its conditions are obviously not met, so the first year's own figures decide.
- **"Everything is due within a year" is a rare case, not a separate check,** when no account shows a long-term item. Naming it is refused until the maturity input exists. When there are long-term items the check stays.
- **An event after the year end is asked again each day.** Alternative: accept an older date. The law reaches to the signing, and the question is one line to confirm.
- **Equity movements are explained one by one.** Alternative: one free text. A list with dates lets the program check the direction and notice a movement nobody explained.
- **Simplicity.** Dropped from the plan: importing company facts from an old profile, historical note columns, a separate register of earlier capital losses, and reconciliations for rare disclosures. The table reads the ledger's existing fiscal-year data, the note renderer gained one optional table, and the rule for which assets a class depreciates is now stated once for the notes and the draft.
