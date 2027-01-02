# Focused review: evidenced maturity splits

Finder: GPT-6.3 Astra (`gpt-6-astra`), native call `966c68c61884425e94913e44f4c0252b`. Snapshot: `98c1c5d2`, diff `a1a2eef8..98c1c5d2` in code, tests, guide, help and skill. The risk was a supplemental split changing a figure, losing prior evidence, or hiding a required debt disclosure. All three findings were confirmed locally and fixed in `559fcef7`; no second reviewer was needed.

## F1 — Must-fix: the following year refused a verified liability supplement

Location: `crates/domain/src/statements/maturity.rs`, `verify_maturity_supplement` and `build_maturity_supplement`.

Confirmed. The builder derived a `BS-LD` parent row, verification carried that subtotal forward as an entered row, and the next builder refused it as a subtotal. Fixed by verifying the archived parent against its classified and scheduled children, carrying only leaf rows into the next comparison, and recomputing the parent there. Regression extends the payable fixture through verification and the next build.

## F2 — Must-fix: the loans question ignored scheduled long-term debt

Location: `crates/domain/src/year_document/interview.rs`, `InterviewContext::liabilities`.

Confirmed. The interview read only `Statements.balance["BS-LD"].presentation`, which the supplement leaves unchanged. A scheduled payable therefore never opened the loans question and a repayment schedule covering it was rejected. Fixed by preferring the supplemental `BS-LD` long-term amount and deriving the current part from the unchanged parent total, with the classified presentation as fallback. Regression: `scheduled_long_term_payable_drives_the_loans_question`.

## F3 — Must-fix: missing archive silently erased prior maturity evidence

Location: `crates/process/src/close_year.rs`, `prior_maturity_rows`.

Confirmed. A missing archive or statements key returned no prior rows even when the sealing run still held the verified statements. Fixed by reading a present archive strictly, recovering missing archive copies from the sealing run state, verifying both against the sealed statements hash, and refusing malformed or unrecoverable evidence unless a no-schedule ledger projection matches the sealed hash. Regression removes the archive before the next year's draft and then corrupts it to check the refusal.

## Coverage

The finder read code and tests statically and ran nothing. The fixes were verified by domain and process regressions, the built-CLI year-end walk in `result.md`, and `scripts/ci-local.sh` on stable and MSRV (fmt, clippy, cargo-deny, tests and user guide).
