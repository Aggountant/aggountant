# Result: the long-term portion of a balance in the year-end statements

The draft asks for the split only when the accounts cannot establish it. The agent records the owner's answer in the versioned `maturity` schedule of the close input (`current`, or `entered` for an entered previous year, with `row_id`, bounded EUR `long_term` and a dated `source`), and the draft shows the two parts on their own rows and stops asking. Explicit `0.00` records that the whole balance is current. The schedule does not override a split the chart classifies and does not change any statement figure.

- The schedule is validated against the projected statements after adjustments: row, side, maturity scope, positive balance, `0 <= long_term <= total`, source, duplicates, and entered-period rules. A changed balance that makes the split invalid, or a schedule that would override a classified split, is refused in preview/start (`STATEMENTS` / `statements-refused`) and before a run exists.
- Supplemental display rows live in `Statements.maturity`, so they are bound with the preview, run state, gate content, statements hash and archive. Statements without a schedule omit the field and keep byte-identical bytes. A changed schedule alone changes the statements hash and invalidates an approval.
- A sealed year's verified supplement is read for the next comparison. Missing archive copies are recovered from the sealing run state and checked against the sealed statements hash; malformed or unrecoverable evidence is refused. Only verified leaf rows are carried into the next comparison, and the BS-LD aggregate is recomputed.
- Interview `liabilities()` uses the supplemented total, so a scheduled long-term payable enters the loans question and its repayment schedule. The draft lets the owner confirm the derived due-date list with one `maturity` answer (`confirmed: true`), after which the check point disappears; a false confirmation is refused with guidance to correct the classification or give the missing split.

## Verified

- Process tests: `maturity_schedule_splits_an_unresolved_balance_and_binds_the_year` takes a synthetic home from the first draft (unresolved `BS-A-BII4` 8,000.00) through a 4,000/4,000 split showing both rows, explicit zero all-current, over-bound/duplicate/empty-source refusals, a projected adjustment reducing the balance below the split, changed-schedule hash invalidation, a one-answer maturity confirmation, sealing and archiving the supplement, and the next year reading the recovered supplement (and refusing a corrupted archive). `scheduled_long_term_payable_drives_the_loans_question` checks a scheduled 4,000.00 payable opens the loans question and accepts its >5-year repayment schedule.
- Domain tests: `maturity_schedule_splits_trade_receivables_and_payables_and_refuses_overrides` covers edition A trade receivables, generic payables with the derived BS-LD aggregate, leaf-only verification round-trip, classified-split override refusal, bounds, explicit zero and entered comparisons.
- `scripts/ci-local.sh` passed on stable and MSRV (fmt, clippy, cargo-deny, workspace tests and user-guide check including site build and practice month).
- Focused GPT-6.3 Astra review (call `966c68c61884425e94913e44f4c0252b`) found three issues; all were confirmed and fixed in `559fcef7`. Report and assessment are `review.md`, `assessment.md` and `assessment.json` beside this issue.

## What I saw with the built program

Using the built binary on a synthetic 2025 home (machine clock 29.12.2026, so 2025 was the closable year), with turnover 1,000,000.00, capital 10,000.00 and a loan receivable 8,000.00:

1. First draft with no schedule: one point `maturity-split:BS-A-BII4` says the balance is 8,000.00 and the program does not know its maturity.
2. Draft with `maturity` entry current `BS-A-BII4` long_term 4,000.00 and source "Synthetic loan agreement, due 2027": the split point disappears, the HTML and JSON show `BS-A-BII4:long_term` 4,000.00 and `BS-A-BII4:short_term` 4,000.00, the statement row stays 8,000.00, and the new `maturity` question shows the derived long/current list.
3. Wrong answer: `maturity` with `confirmed: false` was refused with `DOCUMENT_ANSWER` and the guidance to correct the classification or give the missing split. Confirming with `confirmed: true` was accepted and removed the check. One correction was also exercised: a wrong company name was recorded, then corrected with reason and a new revision retained the earlier answer.
4. Wrong schedule: dry run with long_term 9,000.00 returned `would_start: false` with `statements-refused: STATEMENTS: maturity schedule long-term portion 9000.00 for BS-A-BII4 is outside the balance 8000.00`.
5. After closing the four quarters, `close-year start` succeeded with the corrected schedule, the four approvals completed, and `archive/2025/tilinpaatos.json` held result 1,000,000.00, assets 1,010,000.00, BII4 8,000.00 and the current BII4 supplement row 4,000.00 with its source.

## Decisions for later review

- **The maturity schedule lives in the close input, not in interview answers.** Chosen: versioned `maturity` in `CloseYearInput`, bound in the statements hash and archive. Alternative: the interview answer file. A split is part of a statement figure, so a run must bind it; a changed balance or schedule then refuses or invalidates the approval, whereas an interview answer could outlive a changed figure.
- **The schedule is supplemental data in `Statements.maturity`.** Chosen: preserve the statement rows and figures, add optional display rows with `skip_serializing_if` none, so homes without a schedule stay byte-identical and old sealed statements remain readable. Alternative: a separate sidecar state field and gate wrapper. Keeping it in the statements value makes preview, run state, gate content, archive and the statements hash agree by construction.
- **Only unresolved rows can be scheduled.** Chosen: a row with no classified long-term portion and no chart long-term account, or an entered comparison row. Alternative: allow overriding classified splits. A classified split can be corrected in the books by reclassifying to a long-term account; allowing an override would bypass that and could disagree with the account the balance sits on. A generic row with no long-term account (for example edition A trade receivables or payables) is accepted; an account with a long-term counterpart is refused with the reclassification remedy.
- **Explicit `0.00` confirms all current.** Chosen: a schedule row with long_term 0.00 is valid evidence from the owner and removes the unresolved-split point. Alternative: require a separate boolean. One schedule shape with a bounded amount is simpler for the agent and still records its source.
- **Confirmation is one interview answer.** Chosen: `maturity` with `confirmed: true` closes the derived due-date check; false is refused. Alternative: a schedule entry per row to confirm the classified list. That would repeat every known split; one answer matches the draft's check.
- **A sealed previous year's split comes from its archived supplement, verified against its sealed hash.** Chosen: recover from the sealing run state if the archive copy is missing, and refuse malformed/unrecoverable evidence rather than showing the prior balance as all current. Alternative: allow the next year's schedule to re-declare the prior period. That would let a new year alter a sealed comparison's presentation without the prior seal's evidence.

## Follow-up: fit the question to the second chart edition's long-term accounts

The second edition's accounts `1711` (loan receivables), `2522` (advances
received) and `2523` (trade payables) now express those splits themselves, so
the draft no longer asks for a schedule that would repeat them. A wholly
short-term balance still appears in the draft's due-date list and notice with
the instruction to check the dates and reclassify before approval; when every
balance is current, that list and guidance sit in the rare-cases question. Rows
whose own chart edition has no long-term account, including first-edition rows
and rows such as `BS-LD11`, keep the draft question and the evidenced schedule.

- The new accounts feed the existing disclosures: `2522` and `2523` raise the
  `loans` question and the after-five-years note; `1711` counts in the
  management-loan disclosure and activity. A move between `1710` and `1711`, as
  a sealed voucher or pending correction, is a reclassification and no longer
  counts as a new advance and repayment. `8001` stays other financial income on
  `IS-10d`, not an expense.
- An older sealed year without a supplement can be answered with an
  `entered`-period schedule for a row its prior chart cannot express; the
  schedule is checked against the prior year's chart and refuses a split those
  accounts already express. The previous-year cell is classified with the prior
  year's chart edition, so an edition-A comparison keeps its question under
  edition B.
- The long prototype example's loan split moved from `1710` to `1711`
  (`4,000.00` current / `4,000.00` long now; `4,000.00` / `8,000.00` before) so
  the page keeps its amounts; both example inputs confirm their remaining
  unexpressible rows current with `0.00` schedule rows.

### What I compared with the prototype

Before the gate I opened the rendered long and short drafts beside
`issues/year-end-document/prototypes/round-1/index.html` in headless Chrome at
1440 px and 390 px. For the long draft I compared the draft banner, result lead
and summary sentences, the balance-sheet rows and amounts on both sides, and the
`Lainasaamiset` split (now `4 000,00` long and `4 000,00` current, against
`8 000,00` and `4 000,00` before), which matches the prototype's
Pitkäaikaiset/Lyhytaikaiset saamiset rows. For the short draft at 1440 px I
compared the eight open items, result lead, figures and condensed micro layout.
No overflow or broken table appeared at either width.

### Verified

- Process tests cover the three wholly short-term new-account balances and
  their list/notice guidance (both with a long-term item and all-current), the
  schedule refusal on rows whose accounts express the split, the first-edition
  question and schedule, an unsupplemented sealed year, an edition-A to
  edition-B comparison, `2522`/`2523` loans disclosure, and sealed and pending
  loan reclassifications. Domain tests cover the prototype examples and the
  maturity-check detail.
- `scripts/ci-local.sh` passed on stable and MSRV (fmt, clippy, cargo-deny,
  tests and the user-guide check including the site build and practice month).
- Focused GPT-6.3 Astra finder calls `7133103fe1ee421bbeedf3da4da43094`,
  `f91606897003436388f4a5f14eaa0d2d` and
  `e32860d7617b48b99deff5e7c1e4f0fa` found four issues, all confirmed and fixed
  in `9770a75f`, `7210ae1e` and `35fe384a`. Report and assessment are
  `review-maturity-questions.md` and `assessment-maturity-questions.{md,json}`
  beside this issue; model performance receipt
  `2027-01-02-llm-review-year-end-draft-maturity-questions`.

### Decisions for later review

- **A row needs a schedule when its own chart edition lacks a long-term
  account.** Alternative: treat rows without a long-term account as current
  unless they are `BS-A-BII4`. Chosen because the schedule is the only way to
  state an evidenced long-term part for any such row and the draft must not
  silently assume all current; the prototype examples use explicit `0.00`
  schedule rows so their pages keep the same amounts.
- **An entered-period schedule also answers an unresolved sealed comparison
  row.** Alternative: require reopening the sealed year or limiting schedules to
  `entered` comparisons. Chosen because sealed statements must not change and
  an older sealed year with no supplement would otherwise have no answer; the
  row is validated against the prior year's chart so an expressed split cannot
  be overridden.
- **Reclassification cancels within a voucher or correction.** Alternative:
  count gross debits and credits per loan account and require the preparer to
  isolate reclassifications. Chosen because the draft itself directs moving the
  balance between `1710` and `1711`, and a single voucher's internal move should
  not distort the management-loan gross figures.

## Which rows the draft asks about (conductor, 2 January 2027)

Trying the draft on an ordinary made-up company showed three questions nearly every company would get: which part of other receivables (the VAT receivable), accrued income and accrued expenses falls due within a year. Those are nearly always current, and the draft already asks the owner to confirm the whole due-date list once. The question is therefore limited again to loan receivables on a chart edition without a long-term account for them. The schedule still accepts a split for every row whose chart has no long-term account.
