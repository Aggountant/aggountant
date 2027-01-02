# Focused review: maturity questions for the second chart edition

Finder: GPT-6.3 Astra (`gpt-6-astra`), three focused finder calls over the final
diff `c743d2ff..35fe384a`: `7133103fe1ee421bbeedf3da4da43094` (first diff),
`f91606897003436388f4a5f14eaa0d2d` (after the first two fixes) and
`e32860d7617b48b99deff5e7c1e4f0fa` (final code; it also requested the baseline
diff, which was not returned, and its candidate was checked locally against the
working tree and the baseline predicate). No independent verifier was called:
each candidate was settled locally by reading the code and adding a focused
regression. The reviewed risk was a maturity split becoming a wrong or missing
figure, a user losing the due-date check, or a new long-term account escaping a
required disclosure. Every finding was confirmed and fixed before landing.

## F1 — Must-fix: all-current companies lose the due-date list

Location: `crates/process/tests/it/close_year.rs:9562-9569` and the draft
interview path.

Confirmed. When every balance is current, the adapter removes `maturity-check`
and suppresses the maturity question. The rare-cases question only asked about
a balance due after a year and neither listed the balances nor gave the
reclassification instruction, and the HTML does not render `maturity_notice`. A
company with only short-term loan receivables, payables and advances therefore
got no named due-date list or correction guidance in the draft. Fixed by keeping
the maturity-check detail in the special-cases card when everything is current,
with an all-current regression that removes the artificial long-term loan.

## F2 — Must-fix: newly unresolved sealed comparisons cannot be answered

Location: `crates/domain/src/statements/maturity.rs` (`build_maturity_supplement`).

Confirmed. The predicate now asks for every maturity row whose chart edition
lacks a long-term account, including a previous-period cell, but an
entered-period schedule was refused unless the comparison was `Entered`. A
sealed prior year without a supplement could not be answered. Fixed by
accepting an entered-period row for a sealed or reclassified comparison whose
prior chart has no long-term account for that row, while refusing a split the
prior chart's accounts express; sealed statements stay unchanged. Regression:
`sealed_prior_year_without_supplement_accepts_an_entered_schedule`.

## F3 — Must-fix: prior chart edition was not used for the comparison

Location: `crates/domain/src/year_document.rs` (`build_rows`) and
`crates/process/src/close_year.rs`.

Confirmed. The closing year's chart version decided whether both the current
and previous cells needed a schedule. An edition-A sealed comparison with a
balance on `1710` was therefore shown as wholly current under edition B without
asking for its unknown split. Fixed by passing the prior year's chart version
into the draft and classifying previous cells with it. Regression:
`chart_upgrade_keeps_the_first_edition_maturity_question_for_the_comparison`.

## F4 — Must-fix: maturity reclassification counted as new loan and repayment

Location: `crates/process/src/close_year/document.rs` (`Projection::rebuild_analysis`).

Confirmed. The loan-receivable predicate includes both `1710` and `1711`, and
activity summed every debit and credit independently, including pending
corrections. Moving 4,000.00 from `1710` to `1711` became 12,000 advanced and
4,000 repaid, rejecting the truthful management-loan answer and inviting a
false disclosure. Fixed by cancelling internal loan-account transfers within one
voucher or correction before counting advances and repayments. Regression:
`loan_reclassification_does_not_count_as_advances_or_repayments` covers both a
sealed voucher and a pending correction.

## Coverage

The finder read code, tests and docs statically and ran nothing. The fixes were
verified by domain and process regressions for the new accounts, first edition,
sealed comparison and reclassification, by opening the rendered long and short
drafts beside the prototype at desktop and phone width, and by
`scripts/ci-local.sh` on stable and MSRV.
