# Result: year-close review fixes and chart edition additions

Edition B now has 138 accounts (40 additions over A), with content hash
`fi-general-2026@a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06`.
The year-close comparison checks and period rows are settled, the two deferred
review points are filed as issues, and the records are corrected.

## What changed

- Added edition B income account `8001 Muut rahoitustuotot` on PMA row `IS-10d`
  (number next to `8000`, free in both editions), included it in the `8010`
  refusal hint, and mapped it to B's period row `IS-RAHOITUS-TUOTOT`.
- Added the scope-change long-term accounts `1711 Pitkäaikaiset lainasaamiset`
  on `BS-A-BII4`, `2522 Pitkäaikaiset saadut ennakot` on `BS-LD5` and
  `2523 Pitkäaikaiset ostovelat` on `BS-LD6`, all in the `long_term` list and
  therefore in the maturity notice's long-term list. The "other liabilities"
  row (`BS-LD10 Muut velat`, cited as D11 in the request) already has A's
  `2560 Muut pitkäaikaiset velat`; no second long-term account was added.
- Updated the edition B snapshot, frozen role sidecar (renamed to the new
  digest), registries, PMA and KPA chart lists, plan account list, PROVENANCE,
  guide account counts (finish/en), CHANGELOG and every version/account-count
  pin. Edition A (`fi-general-2026.json`), its frozen PMA evidence and its
  statement bytes are unchanged.
- Refused a false `first_fiscal_year` when earlier fiscal-year vouchers are more
  than the company's own opening balance at the start, naming the earlier
  voucher date/year; an opening-only voucher dated the previous fiscal year's
  last day still passes and warns with `CLOSE_YEAR_FIRST_YEAR_PRIOR_ACTIVITY`.
  The existing retained-earnings warning stays.
- Entered previous-year figures are compared with the opening position also
  when the opening voucher is dated inside the closing year. Only the first
  voucher of the fiscal year, dated the first day and balance-sheet only, is
  taken as that opening; later same-day transactions are ordinary activity.
- Added an "of which" parent check in entered comparisons: the parent row must
  be present, and a non-financial memo row cannot exceed its parent. Signed
  financial-net rows keep their supported offsetting presentation (for example
  `IS-10d` 0.00 with `IS-10d-group` 50.00).
- Added B-only period rows `IS-2`, `IS-3` and `IS-12c` so 4200, 4300 and 8840
  show where the year's statements put them instead of under other operating
  income or extraordinary expenses; A's period policy and statements stay
  unchanged.
- Corrected commit references in `issues/chart-activate-command/` to the branch
  commits `f7643d6e`, `70258823` and `2e9568c2` (noting that the fresh-init
  commit is outside both reviews and was checked on the built binary), and
  closed `bundled-chart-edition-activation` as done after removing its plan as
  the plan itself asked.
- Filed the two deferred review points as `entered-comparison-maturity-split`
  and `sealed-comparison-unrecognised-hash`.
- Added tests proving wrong-sign month-close notices on edition B, the B
  ordinary path (a dividend on current-asset shares on `8001`, current assets
  `1800`, year closed with entered previous-year rows, statements show it on
  `IS-10d`), each new long-term account posted alone with its row, side, split
  and notice entry, and each review fix.

## How verified

- Full `scripts/ci-local.sh` passed through the shared build queue twice: before
  the review fixes and again on the final code after them. That includes stable
  and MSRV 1.89 fmt/clippy/build/test, cargo-deny, and the user-guide check
  including the site build and practice month (`bash scripts/check-user-guide.sh`).
- Focused tests: domain lib (415 tests), process `close_year::` (104), process
  `close_period::` (28), ledger `chart_*` and close-package golden. The B
  content digest was recomputed independently from the canonical chart document
  and matches every pin and sidecar.
- Review: one focused `/llm-review` with GPT-6.3 Astra (`gpt-6-astra`), finder
  call `54c6d36ac84f489cb57b57aafb7fe2d0`, wrapper attempt
  `6c5c68a11c9a43ac834eb82a230c8a6d`, on diff `f6cc8a20..a7a81eea`. It found two
  confirmed defects (first-day transactions mistaken for opening balances;
  signed financial memo magnitude rejected), both fixed in `e207a16f` with
  regression tests. Report and assessment are in `review.md`, `assessment.md`
  and `assessment.json`. Model-performance receipt:
  `2027-01-02-llm-review-year-close-review-fixes` (verified logged for the call).

## Decisions for later review

- **New account numbers and names.** `8001 Muut rahoitustuotot` (IS-10d);
  `1711 Pitkäaikaiset lainasaamiset` (B.II.4, following the `1700/1701`,
  `1720/1721` +1 pattern); `2522 Pitkäaikaiset saadut ennakot` (D5) and
  `2523 Pitkäaikaiset ostovelat` (D6), next free numbers in the `25xx`
  long-term debt block that already holds `2500`, `2510`, `2520`, `2521`,
  `2560`. Alternative: `2621`/`2701` beside the short-term accounts; rejected
  because `26xx`/`27xx` are the short-term period rows and would need a second
  prefix exception. The other liabilities row already has `2560 Muut
  pitkäaikaiset velat`, so no second account was added.
- **B period rows are additive rows, not prefix remaps.** `4200`, `4300` and
  `8840` move from the legacy period rows to new B rows `IS-2`, `IS-3` and
  `IS-12c` via a KPA `add_rows` extension; the legacy rows and A policy stay
  byte-identical. Alternative: edit the legacy rows; rejected because A and
  third-party charts must not change.
- **Inside-year opening voucher is the first voucher of the fiscal year.** It
  must be dated the first day and balance-sheet only; later same-day vouchers
  are not folded into the previous-year opening. Alternative: include every
  first-day balance-sheet-only voucher (the first version); rejected after
  review because an ordinary same-day payment or investment corrupted the
  opening and rejected correct comparisons.
- **False first-fiscal-year declarations are refused as `STATEMENTS`.** Only
  earlier activity beyond a documented opening-only cut-over is proof enough to
  refuse; an opening-only earlier voucher warns with
  `CLOSE_YEAR_FIRST_YEAR_PRIOR_ACTIVITY`, and opening retained earnings keep
  the existing `CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT` warning. Alternative:
  refuse every earlier-year voucher; rejected because the previous day's
  opening voucher is a documented way to start.
- **The of-which magnitude bound skips signed financial net rows.** Parent
  presence is required for every "of which" row; the magnitude bound applies to
  non-financial rows such as asset lease disclosures, while `IS-10*` group
  rows can legitimately exceed a zero or smaller net parent through offsetting
  components. Alternative: apply absolute magnitude to all memo rows; rejected
  after review because it rejected the projector's own supported offsetting
  output.
- **The two deferred review points stay separate issues.** The long-term/
  short-term split input for entered rows and the unrecognised sealed-hash
  comparison need wider input/semantics changes than these review fixes, so
  they are `entered-comparison-maturity-split` and
  `sealed-comparison-unrecognised-hash`.

## Not included

The two deferred issues above; no long-term accounts beyond the scope change
(specifically no second other-liabilities account because `2560` already
exists); no change to edition A, its sealed statements/archives or role bytes;
no authority service call and no real company home.
