# Result: second chart edition reserve fund account

Edition B (`fi-general-2026-02`) now has 134 accounts. It adds equity account
`2030 Vararahasto`, mapped to PMA row `BS-LAIV2` and covered by the monthly KPA
row `BS-OMA-PAAOMA` through the existing `20` prefix. Its unpublished content
hash is
`fi-general-2026@212addbd06cac86fc0f7600cd8d43de8317fa14aaf806e8a0544c6520e7e302e`;
edition A (`fi-general-2026.json`), its frozen `pma-rows-a.json` evidence and
all existing A homes, reports and statement hashes are unchanged.

## What changed

- Added `2030 Vararahasto` (`kind: equity`) to `fi-general-2026-02.json`
  between `2020 Arvonkorotusrahasto` and `2050 Sijoitettu vapaan oman pääoman
  rahasto`, and mapped it to `BS-LAIV2` in `pma-rows.json`. The frozen
  `pma-rows-a.json` still has `BS-LAIV2` without accounts.
- Updated B's content digest everywhere it is pinned: PMA and KPA chart lists,
  VAT and settlement role registries, the frozen role sidecar (renamed to the
  new digest), `PROVENANCE.md`, `git_masterdata.rs`, and every test constant
  and account-count assertion. The golden close-package hash was refreshed
  because fresh `init` now boots the changed B edition.
- Added domain coverage that the new row shows a balance on its own row, stays
  hidden at zero, and can be used in an entered comparison; added the new
  account to the checked PMA/KPA mapping tests and the monthly equity-row
  assertion.
- Updated `issues/bundled-chart-edition-activation/plan.md` (the additions table
  and remaining-rows list), `CHANGELOG.md`, the user guide account counts in
  Finnish and English (set-up company and practice month), and the current B
  facts in `issues/chart-edition-data/result.md` and
  `issues/chart-activate-command/result.md`.

## How verified

- Full `scripts/ci-local.sh` passed through the shared build queue on the final
  tree before review: fmt, clippy `-D warnings`, cargo-deny, stable and MSRV
  1.89 builds and all tests, and the user-guide check including the site build
  and practice month.
- Focused domain tests cover the A-to-B proof with 134 B accounts, the new
  `BS-LAIV2` mapping, monthly `BS-OMA-PAAOMA` coverage, own-row rendering, zero
  suppression, and an entered comparison using `BS-LAIV2`. Focused ledger tests
  cover the updated digest pins, old A-home upgrade byte preservation, B's
  frozen sidecar, activation/rollback and the refreshed close-package golden.
- Review: one focused `/llm-review` with GPT-6.3 Astra (`gpt-6-astra`) on
  commit `24db6a9` against `07eda2b`, call
  `a01d4171a42c47a1829bcfdc9d59e4b5`. The finder returned no findings. The host
  independently recomputed the B digest and ran the focused and full local
  gates. Report and assessment are in `review.md` and `assessment.md`.
  Model performance receipt:
  `2026-12-28-llm-review-chart-edition-reserve-fund`.

## Decisions for later review

- **The account number is `2030`.** Alternative: `2040`, also between the
  neighbouring reserve accounts. Chosen because `2030` is the conventional
  Finnish `Vararahasto` number and sits directly between `2020` and `2050`;
  the other gaps remain available for the other reserve rows in the plan.
- **The monthly mapping uses the existing `20` prefix.** Alternative: add an
  explicit `2030` entry to B's KPA chart policy. Rejected because every `20xx`
  equity account already maps to `BS-OMA-PAAOMA` under the legacy policy and
  the proof checks the new account's unique compatible row; an explicit
  duplicate prefix entry would add no meaning.
- **The earlier slice's result stays historical.**
  `issues/chart-edition-missing-accounts/result.md` records that slice's
  133-account state; current B facts are updated in `PROVENANCE.md`,
  `issues/chart-edition-data/result.md`, the plan, guide and changelog.
  Alternative: rewrite that result to the new count and digest. Rejected
  because a slice result records what that slice did.

## Not included

No change to edition A, its frozen evidence or its sealed statement bytes, and
no reclassification of old postings to `2030`. No authority service or real
company home was touched.
