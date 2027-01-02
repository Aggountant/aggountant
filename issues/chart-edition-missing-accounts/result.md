# Result: second chart edition missing accounts

Edition B (`fi-general-2026-02`) now has 133 accounts: the earlier 19 plus 16
for the statement rows that still lacked one. Its unpublished content hash is
`fi-general-2026@673801e2c4012574b776aa9bf5c67f621c93e63b4f2958b0a83b5069c7ed607c`;
edition A (`fi-general-2026.json`), its frozen `pma-rows-a.json` evidence and all
existing A homes, reports and statement hashes are unchanged.

## What changed

- Added 16 accounts, all mapped to their PMA row and B-only KPA row:
  `4110`/`4200` (stock changes of materials/goods and of finished/unfinished
  products), `4300` (production for own use), `6110`/`6120` (impairment of
  non-current operating assets and exceptional current-asset impairment),
  `8030`/`8040`/`8041` (group and other non-current investment income and its
  group portion), `8050`/`8320` (group interest income and expenses),
  `8840` (group contribution), and `1240`/`1722`/`1723`/`2521`/`2731` (group
  receivables and debts with their long/short split). The plan's one table
  lists all 35 accounts B adds over A with number, Finnish name, kind, PMA row,
  term and why it is needed, and lists every remaining PMA row without an
  account as program-derived or another chart's case.
- `1723` and `2521` are in `long_term`. No row, VAT role, settlement role,
  retained-result role, contra/opposite rule or maturity term of an old account
  changed.
- Generic `4100`, `6100` and `8010` stay refused in both editions. In edition B
  the refusal names the mapped accounts the selected chart contains
  (`4110`/`4200`; `6110`/`6120`/`8360`/`8370`; `8020`/`8030`/`8040`/`8041`);
  edition A has none of those accounts and its message is byte-for-byte
  unchanged. The alternatives live in `pma-rows.json`'s
  `refusal_alternatives`, and the proof checks that each alternative is a
  mapped destination account.
- A group "of which" account adds its amount to its parent row and keeps the
  parent visible, so the disclosure is never omitted from the result or shown
  without its parent. Edition A's maturity notice text is preserved verbatim;
  charts with the new long-term accounts name them. The fixed-asset warning and
  guidance now say that non-current receivables on `12xx` are outside the
  depreciation register as well.
- Updated B's content-addressed snapshot, role sidecar, registries,
  `PROVENANCE.md`, `CHANGELOG.md`, the user guide (fi/en year-end pages and
  account counts), `close-year` skill, input help, and all version/count test
  pins. The plan table was updated and the golden close-package hash refreshed
  for B's changed version.

## How verified

- `scripts/ci-local.sh` passed on the final tree through the shared build queue:
  fmt, clippy `-D warnings`, cargo-deny, stable and MSRV 1.89 builds and all
  tests, and the user-guide check including the site build and practice month.
- Domain tests cover all 35 added accounts' rows/maturity, refusal messages and
  A's frozen message, stock-change, impairment and group-contribution signs in
  both directions, memo parent inclusion (including offsetting balances),
  full and abridged renderings, KPA B coverage, and proof mutation refusals
  including bad refusal alternatives.
- The built-binary test
  `close_year_cli::a_synthetic_year_using_every_new_chart_edition_account_closes_on_the_built_binary`
  seals vouchers using all 16 new accounts through `voucher seal`, closes the
  four quarters and the 2025 year through the binary, checks the projected
  income statement, balance sheet, maturity notice and outside-register
  warning naming `1240`, then verifies the archive and chain.
- Review: one focused `/llm-review` with GPT-6.3 Astra (`gpt-6-astra`) on
  commit `5e60abf` against `f86ba3f`, call
  `e5e4b4ce77e84a2ea18480db4a8a0376`, found F1 (maturity notice wording changed
  edition A statement bytes) and F2 (nonzero group memo could show without its
  zero-valued parent). Both were confirmed locally, fixed in `08d0314` with
  regression tests, and are recorded in `review.md` and `assessment.md`.
  Model performance receipt:
  `2026-12-28-llm-review-chart-edition-missing-accounts`.

## Decisions for later review

- **Refusal guidance is per-chart data, not an edited refusal reason.** Added
  `refusal_alternatives` to `pma-rows.json` and filter alternatives by the
  selected chart's accounts. Alternative: rewrite the `refused` sentences to
  name new accounts. Rejected because the proof requires old refusal reasons
  unchanged, `pma-rows-a.json` is frozen evidence, and edition A must not
  mention accounts it does not have.
- **Memo "of which" accounts count in their parent and keep it visible.** The
  projection adds a memo account's amount to its parent and marks the parent
  visible without making it a subtotal. Alternative: let `fold` add every memo
  to its parent. Rejected because entered comparisons give the parent row and
  its memo portion separately, and adding both would double count; leaving
  memo-only accounts out of the parent would omit them from the result.
- **Maturity notice text is preserved for edition A and expanded for B.** The
  old sentence is kept for charts without the new long-term accounts; B names
  `1701`, `1721`, `1723` and `1240`. Alternative: use the new text for all
  charts. Rejected because it changes edition A statement bytes and hashes
  (review F1).
- **One expense account (`8840`) holds both directions of a group
  contribution.** A credit balance is a negative expense on IS-12c, which
  increases the result; a separate income account is impossible on that PMA row
  because its nature is expense and would also add an unrequested account.
  Alternative: two accounts for given and received. Rejected as unnecessary
  while the row presents one net item.
- **New non-current group receivables (`1240`) stay on `12xx` and therefore
  trigger the outside-register warning.** Alternative: exclude `1240` from the
  `12xx` warning or map it outside A.III. Rejected because its PMA row is A III
  and the warning's purpose is to make non-register fixed-asset balances
  visible; existing associate receivables behave the same way.
- **Remaining PMA rows stay without accounts.** Each is either a program-derived
  subtotal/result or a company-specific item (`Muu vaihto-omaisuus`,
  `Maksamattomat osakkeet/osuudet`, current group securities, reserve/fair-value
  reserves, tax provisions, bonds/convertible bonds/pension loans/financing
  bills, lease-right memo rows). The plan lists each reason; no account was
  added that no row or named need asks for.

## Not included

No tax engine and no silent reclassification of old postings to the new
accounts; a preparer corrects misposted balances with ordinary correction
vouchers. No authority service or real company home was touched.
