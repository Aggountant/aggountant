# Review: year-close review fixes and chart edition additions

Finder: GPT-6.3 Astra (`gpt-6-astra`), call `54c6d36ac84f489cb57b57aafb7fe2d0`,
wrapper attempt `6c5c68a11c9a43ac834eb82a230c8a6d`, role finder, `--task review`.
No verifier was called: this focused routine review's two findings were both
confirmed locally and fixed before landing. The finder reviewed the attached
complete diff `f6cc8a20..a7a81eea`; no context request was needed. It was told
that builds and the full test suite had already been run by the caller and did
not run them.

Risk: production bookkeeping — chart edition data and hashes, statement row
mappings, year-end comparison checks and refusal rules can freeze wrong figures
or reject correct adopted statements. Scope inspected: the complete diff
`f6cc8a20..a7a81eea`, chart edition B and its PMA/KPA mappings, ledger
opening-activity helpers, close-year comparison and warning logic, tests, help,
guide, skill, error catalogue, changelog and issue records.

## F1 — First-day transactions were mistaken for opening balances

- **Severity:** must-fix. **Confidence:** high.
- **Location:** `crates/ledger/src/lib.rs` (`opening_vouchers_inside_year`),
  consumed by `crates/process/src/close_year.rs` (`resolve_entered_comparison`).
- **Claim:** selecting every balance-sheet-only voucher dated the fiscal year's
  first day includes ordinary same-day payments or investments beside the
  opening voucher, so correct adopted previous-year figures are refused (or
  changed figures could be accepted).
- **Evidence:** confirmed by reading the selector; the existing test had only
  the opening voucher on that day. Fixed in `e207a16f` so only the first
  voucher of the fiscal year, when dated the first day and balance-sheet only,
  is the opening position; later same-day transactions stay ordinary activity.
  Regression test: `entered_comparison_ignores_same_day_transactions_after_the_opening_voucher`.

## F2 — Magnitude check rejected supported signed financial disclosures

- **Severity:** should-fix. **Confidence:** high.
- **Location:** `crates/domain/src/statements/pma.rs` (`entered_statements`).
- **Claim:** the unconditional `abs(memo) > abs(parent)` refusal rejects a
  supported offsetting financial "of which" disclosure such as `IS-10d` 0.00
  with `IS-10d-group` 50.00.
- **Evidence:** confirmed against
  `b_memo_parent_stays_visible_when_its_balances_offset`, which requires exactly
  that projector output. Fixed in `e207a16f`: the parent row is still required
  for every "of which" row, while the magnitude bound applies to non-financial
  disclosures (for example asset lease rows). Regression test:
  `entered_comparison_accepts_an_offsetting_financial_memo_disclosure`.

## Dropped candidates

None. The finder returned two candidates and both were confirmed locally and
fixed. No style, praise or speculative hardening was reported.

## Coverage and residual risk

The host checked both findings against the cited code, added regression tests,
ran the focused domain and process suites, and ran the full local CI gate after
the fixes. The finder read the changed code and data read-only; it did not
recompute hashes or run builds. The host independently recomputed edition B's
canonical content digest and confirmed every pin and sidecar matches it. Not
reviewed: the accounting-policy choice of the new account numbers beyond the
stated pattern, and the two deferred review observations filed as issues
(`entered-comparison-maturity-split`, `sealed-comparison-unrecognised-hash`).
No unresolved review uncertainty remains.
