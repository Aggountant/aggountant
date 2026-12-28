# Review: year-end integration and dry-run comparison (first review)

- **Finder:** GPT-6.3 Astra (`gpt-6-astra`), role `finder`, native call `f4484e12c4d5447594ffecabe6a8f53c`, wrapper attempt `f297eb405f344f0d9e76d4acfb1ecea1`.
- **Snapshot:** combined diff `6761ce7..81556b7` (the 32 replayed commits plus the integration and `year-end-dry-run-comparison` implementation), with the interaction checklist and conflict resolutions in the prompt.
- **Verifier at this stage:** none; routine finder with local evidence and tests. The independent Claude Opus review follows after these fixes as the mandatory check for sealed figures.
- **Coverage limitation:** the finder reported that it could not run git in its tool environment, so it inspected the current source and tests rather than independently executing the diff. The host verified every claim against the working tree.

## F1 — Opening retained earnings can be cancelled out of the first-year warning

- **Severity:** must-fix; confidence high.
- **Location:** `crates/process/src/close_year.rs` (`close_year_warnings_for`, the `CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT` check).
- **Claim / broken invariant:** A `first_fiscal_year` declaration must warn when the opening balances carried an earlier result or retained earnings, even if later transactions move that account.
- **Evidence:** the check summed opening postings together with every current-year voucher and dropped zero net balances. Opening retained earnings of €7,500 on `2250` followed by a €7,500 distribution debiting `2250` would therefore silence the warning.
- **Impact:** a wrong `first_fiscal_year` answer could seal with the statutory comparison column missing and no warning.
- **Fix (applied in `1782526`):** detect nonzero candidate postings in the opening balance or opening voucher chain by their first evidence, not by the closing net, and keep testing that a later distribution still leaves the warning naming `2250`.

## F2 — Offline payroll still selects the bootstrap chart after activation

- **Severity:** should-fix; confidence high.
- **Location:** `crates/ledger/src/lib.rs` (`Ledger::voucher_proposal_context`), caller `crates/cli/src/payroll.rs`.
- **Claim / broken invariant:** Dated proposal context and per-proposal validation must follow the chart selected for the payment date and for each proposal's posting date, not the home's bootstrap edition.
- **Evidence:** `voucher_proposal_context` always called `chart_base_version()`, so an A home that selected B for 2027 reported A for a 2027 payroll although sealing selected B; cross-year accrual and payment drafts also need their own posting-date chart checks.
- **Impact:** wrong chart reporting and an unchecked draft could fail later at sealing on a scheduled home.
- **Fix (applied in `1782526`):** resolve the context chart by the payment date while keeping the ordinary read-only SQLite preview connection, and validate each new proposal's accounts against the chart selected for its own posting date. Regression test covers an A-base/B-2027 home with the cross-year example.

## Dropped candidates

None; both candidates were confirmed locally and fixed. No style or speculative hardening was carried.

## Coverage and residual risk

Local checks covered the replayed interaction tests (subtotal/memo/zero-row sums, hand-kept assets on edition B with warnings, cross-edition depreciation replay preserving sealed comparison and archive bytes, old sealed statement bytes/hash), the dry-run tolerance tests, and the full workspace test suite before this review. The finder saw the current tree and the combined diff description; residual risk is the interaction surface of future chart editions or new asset account mappings outside the replayed edition B data.
