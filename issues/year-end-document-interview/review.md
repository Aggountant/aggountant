# Focused review: year-end interview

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
