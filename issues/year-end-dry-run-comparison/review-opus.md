# Review: year-end integration and dry-run comparison (independent second review)

- **Reviewer:** Claude Opus (`claude-opus-5-6`), role `verifier`, native call `8fdd8577acd74070946e39fadf1e7c51`, wrapper attempt `7d17e29b441a4087bf825c959993ace4`.
- **Snapshot:** combined diff `6761ce7..1782526` after the first review's fixes (the 32 replayed commits, integration, dry-run comparison implementation, and the first-review fixes `1782526`).
- **Independence:** fresh thread and independent model; routine finder plus local evidence preceded it. This is the mandatory independent check for sealed figures.
- **Coverage:** full diff and source inspection; the reviewer ran no builds or tests. The host verified every finding against the working tree.

## F3 — `entered` comparison is always refused when the opening voucher is dated inside the closing year

- **Severity:** must-fix; confidence high.
- **Location:** `crates/process/src/close_year.rs` (`resolve_entered_comparison` / `resolve_comparison`, previously the `Entered` branch), called from the dry run and start.
- **Claim / broken invariant:** A company whose previous year was kept elsewhere can give that year's adopted rows, including a mid-year change whose opening voucher is dated inside the closing year (or a non-calendar first year whose opening voucher is dated its first day). `first_fiscal_year` is only truthful when there was no prior year.
- **Evidence:** `expected_opening` was always built from `opening_balance` and no vouchers, while ledger activity inside the closing year produces `opening_balance = None`; every real entered balance sheet was compared to zeros and refused, while `first_fiscal_year` wrongly succeeded and the new warning recommended the refused `entered` input.
- **Impact:** mid-year movers had no truthful way to close; they could seal the false statement that there is no previous year.
- **Fix (applied in `184199f`):** when the ledger has no earlier-year activity (`!ledger.has_prior_activity(year)` and no opening balance), the entered comparison skips only the opening cross-check; its row sums, balance and result row checks still run and the skipped cross-check is recorded in `ComparisonFigures.message`, which is bound to approval. Tests cover the accepted mid-year entered comparison with the recorded message, a wrong result row still refused, and the normal opening cross-check tests remain.

## F4 — A sealed previous year that the PMA layout cannot classify blocks every later close

- **Severity:** must-fix; confidence high.
- **Location:** `crates/process/src/close_year.rs` (`resolve_comparison`, `missing_comparison_blocker`).
- **Claim / broken invariant:** A year sealed under the earlier KPA layout with an account the current PMA layout refuses (for example `8010`, `4100`, `6100`, `8600`) prevented closing the next year: the PMA projection failed before any fallback, and supplying `comparison` was refused because the previous year was sealed.
- **Evidence:** v0.3.0 sealed years under KPA could hold those accounts; the previous year's sealed vouchers cannot be changed or corrected, and neither start nor dry run got past the projection error.
- **Impact:** a company with such a sealed year had no way to close the following year and the dry run showed neither blockers nor draft statements.
- **Fix (applied in `184199f`):** if the sealed previous year's current-layout projection fails with a statements refusal, an `entered` comparison for that year is accepted and checked through the normal entered-row/opening validation; without it, the error names the account and asks for `entered` rows, and the dry run reports `comparison-required` and still shows its other blockers, warnings and draft statements without comparison. Test covers a sealed 2025 with `8010` under KPA: dry-run blocker and start refusal naming the account, then accepted entered rows and sealed archive.

## F5 — The first-year warning can show the wrong opening amount

- **Severity:** should-fix; confidence high.
- **Location:** `crates/process/src/close_year.rs` (`close_year_warnings_for`).
- **Claim / broken invariant:** The warning must state what the opening balances carry on the named account.
- **Evidence:** after the first review's fix, only the first nonzero posting per account was kept; an opening voucher with split credits 4,500.00 and 3,000.00 on `2250` reported 4,500.00 instead of 7,500.00.
- **Impact:** a misleading warning amount; no sealed figure changed.
- **Fix (applied in `184199f`):** use the aggregated `OpeningBalance` amount when one exists, otherwise sum candidate postings within the first voucher touching each account; the mid-year warning test now splits `2250` into 4,500.00 and 3,000.00 and asserts 7,500.00 is named, with no 4,500.00.

## Checked, no defect found

The reviewer also checked and found no defect in: subtotal/memo/zero-row summation in both columns (no PMA row has both own accounts and additive children, expense signs noted), old sealed statement bytes, edition B fixed-asset accounts named by the outside-register warning, depreciation replay against original posting-date request hashes, original-pin validation and separate strict/preview SQLite opens, and the start/compute/approval/seal guards against missing comparisons.

## Remaining risk

The workflow version remains `close-year/v3`; an upgrade while a run is open could accept an older run lacking a comparison, but any open gate can be rejected and restarted, and this needs both an open crash/gate and an upgrade so it was not counted as a finding.

## Dropped candidates

None; all three reported findings were confirmed locally and fixed in `184199f`.
