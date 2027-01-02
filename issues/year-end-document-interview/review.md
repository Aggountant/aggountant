# Focused review: year-end interview

The first round is below, the second after it.

Finder: GPT-6.3 Astra (`gpt-6-astra`), native call `5566abf02e694910b13406c7c1a837d0`. The first spelling of the selector was rejected before a call was created; the configured alias returned a complete review. Snapshot: `bd65a920`, code, tests, guide, and skill against the issue and plan. The main risk was a false indication that a financial disclosure had been settled when its evidence changed. No second finder was needed to settle the three concrete claims; the checks below execute each trigger locally.

## F1 — Fully repaid management loans could leave an earlier negative answer active (must fix)

Location: `crates/domain/src/year_document/interview.rs`, `InterviewContext::dependencies`; `crates/process/src/close_year/document.rs`, `Projection`.

Confirmed. Two equal and opposite projected loan corrections leave both the statement rows and equity activity unchanged. The old commitments dependency did not record gross loan receivable activity. The regression adds a 5,000-euro loan and repayment, observes that the commitments question reopens and checks that giving the same negative answer again conflicts with the gross movements. The new dependency and write binding include the two gross sides and the movement fingerprint; the answer has to reconcile management and other loans on both sides, not just their net balance.

## F2 — A subsequent-event answer could outlive its coverage date (should fix)

Location: `crates/domain/src/year_document/interview.rs`, `InterviewContext::notes` and `dependencies`.

Confirmed. Validating `through <= today` alone let a prior-day check close today's question. The test advances the injected clock with books and answers unchanged. The question reopens, the earlier evidence remains, and a resubmitted old coverage date is refused. No date is backfilled and this is not an approval.

## F3 — A published capital-loss bridge could omit additions included in the total (should fix)

Location: `crates/domain/src/year_document/interview.rs`, `Answer::CapitalLoss`.

Confirmed. The total included any reported prudent excess value, depreciation difference and reserves; the text listed only book equity and capital loans. In the long example a further 1,000-euro evidenced addition moves −21,427.39 to −20,427.39. The regression checks that both the additional component and the new total appear. A single list of labelled additions now supplies the arithmetic and the text; the evidence and respondent remain private.

## Coverage and simplicity

The fixes read gross activity from the same ledger data interface as the statement projection, and retain its dependencies in the existing versioned answer store. They do not add a ledger write path, a replacement document approval or a second note renderer. The finder did not certify statutory completeness, catalogue coverage or the HTML layout. No candidates were dropped and no separate follow-up issues were filed for these three findings.

## Second round

Finder: GPT-6.3 Astra (`gpt-6-astra`), native call `1facb94271c848ab95f6337695c142a2`, one call. Snapshot: `cec4f3e6`, the whole difference to the source branch in code, tests, guide and skill. The main risk was a wrong figure in the derived equity table and an answer that stays in force after its basis changed. The three behavioural claims were settled with tests and the wording claims against the decree's text, so no second reviewer was needed.

### F1 — An entered comparison from before the first defined year stopped the draft (must fix)

Location: `crates/process/src/close_year/document.rs`, `Projection::new`.

Confirmed. The previous fiscal year was looked up in the ledger even when an entered comparison is older than the books' first defined year. A July–June company with an entered 2025–26 comparison: with the lookup restored the new test fails with `FiscalYearUndefined`, and with the fix it passes.

### F2 — A fund that opened and closed at zero was missing from the equity table (should fix)

Location: `crates/domain/src/year_document/equity.rs`, `InterviewContext::equity_note`.

Confirmed. The table followed the balance sheet's rows, which leave out a component that is zero in both years. 10,000.00 paid in and returned in the same year now gives 0.00, 10,000.00, −10,000.00 and 0.00 in the test.

### F3 — A disclosed event after the year end left an earlier dividend proposal in force (must fix)

Location: `crates/domain/src/year_document/interview.rs`, `InterviewContext::dependencies`.

Confirmed. The proposal's dependencies had no fact from the question about events after the year end. The test records a dividend and then an event, and the proposal is asked again. The daily confirmation that nothing happened does not reopen it.

### F4 — The question about unusual terms left out group and associated companies (must fix)

Location: `crates/domain/src/year_document/questions.rs`, `case_text`.

Confirmed. PMA 3:10 counts controlled and associated companies as related parties; the text named only owners and management. Checked against the decree's text (3:10, fourth and fifth subsections). "None of these" could have been false for a company with a subsidiary.

### F5 — Negative equity noticed after the year end had no prompt (should fix)

Location: `crates/domain/src/year_document/questions.rs`, `InterviewContext::card`.

Confirmed. The capital-loss question follows the closing balance sheet, so a later loss could not open it. Confirmed as a missing prompt, not as a wrong figure or note. The question about events after the year end now names equity falling below zero, and the event is disclosed there. A separate flag and calculation were left out: the books hold no figures for that date, and the notice is the board's own act.

### F6 — The question about own shares did not ask for the nominal value (should fix)

Location: `crates/domain/src/year_document/questions.rs`, `InterviewContext::card`.

Confirmed. PMA 3:12 requires the nominal value or the accounting equivalent. Checked against the decree's text (3:12, items 2 and 4). The question now asks for it and says what to do when the shares have none.

### Coverage and simplicity

No candidates were dropped and no separate issues were filed. The reviewer read the code and tests but ran nothing, and did not judge the page's layout. The equity table reads the fiscal-year data the statements already use; the size class, the audit duty and the methods in the notes each have one rule in the code. Deliberately left out: reconciliations for rare disclosures, a separate register of earlier capital losses and an import of company facts.
