# Use a newer chart from an open fiscal year

**Allow an additive edition even after December has closed, provided the fiscal year has not been sealed.** For example, activate B for 2026 after twelve monthly closes on A. The 2026 statements use B. A January 2027 adjustment attributed to 2026 can now use the new income-tax liability account. The twelve closes stand, the original vouchers still say A and 2025 still reports on A. Activation neither posts an adjustment nor grants permission to post in a closed period.

This works because the year selects a **presentation and new-posting chart**, not a replacement for a sealed voucher's chart. The operation must prove that B contains all of A with the same meaning. A year boundary alone does not make an incompatible change safe: even an empty new year inherits balances.

## One selection, one publication point

Keep ADR-8's authority in `masterdata/reference/`. Change `crates/ledger/src/store/git_masterdata.rs` and `store/mod.rs` as follows:

* Keep `chart-of-accounts.json` as the immutable bootstrap chart. Keep reading a single full version in `chart_version` as today's validated pair, with no boundaries. On first **explicit activation only**, atomically replace `chart_version` with a strict document of this shape (A and B stand for full `name@64-lowercase-hex` strings):

  ```json
  {"schema_version":2,"base":"A","changes":[
    {"year":2026,"start":"2026-01-01","version":"B"}
  ]}
  ```

  The base must still equal the recomputed bootstrap version. Every change must resolve to `chart-snapshots/<digest>.json` with matching full recomputed version and its validated metadata. Use `parse_chart`, `compute_chart_version` (sorted accounts, existing canonical encoding), and `snapshot_path`; no second hash scheme. Require a snapshot of the base before conversion. Reject unknown schema/fields, duplicate keys, conflicting metadata, missing files, bad hashes, unsupported editions or invalid chains. Never treat bad JSON as an absent schedule. A pre-schedule reader compares the entire file with A and fails on both open and upgrade instead of silently posting on A. Keep this fence even after undo (empty changes). Update the generated reference README and masterdata ownership rules with the implementation.
* `Ledger` validates each `(year,start)` against `FiscalCalendar::year` on open and against the proposed calendar before `define_fiscal_year` commits. Refuse a missing, skipped or moved boundary. Compare actual starts, not year arithmetic. Select the last change at or before the requested fiscal start, otherwise base. Append strictly later boundaries, one per year; no insertion of different versions, replacement or downgrade. One safe exception: `activate` may extend the **last** selection B earlier within its predecessor's range, even if B is in use (January already booked when closing December). Preview the old and new dates explicitly; run the same proof and checks for the newly covered interval, keep the later interval and pins unchanged, and extend rather than reset the rollback evidence. Never move a used boundary later. Require a reviewed forward successor, not a string or date comparison. No clock, per-month table or database migration.
* Add `Ledger::chart_for_year` and `chart_on(date)` returning **version and accounts together**. Use `list_accounts_at` for snapshots. Separate exact-version lookup from selection. Remove undated accounting calls rather than leaving a latest-version default. `chart list --at YYYY-MM-DD` uses posting-date selection (today the date is ignored); bare list retains legacy behavior for a single edition, otherwise require `--at`. Neither is evidence of which chart a specific old voucher used.

`home upgrade` and `init` must understand both formats before activation ships. Upgrade only installs missing material; never selects an edition or rewrites an approved role file to add a version. Report base and schedule separately, not a fictitious global active chart. Init remains no-clobber.

## How to ship B

1. Keep `crates/ledger/data/fi-general-2026.json` (A) byte-for-byte. Add `fi-general-2026-02.json` (B) with the same family id, a later ISO `chart_date` fixed at publication and the additions below. Record origin in `data/PROVENANCE.md`. Register both in `BUNDLED_CHARTS`, with A → B as the reviewed successor. Compute the full version with the production function; pin it in tests and role/row data. Don't hand-edit a digest or reuse one after changing content.
2. Add exact B entries to the bundled `crates/domain/data/{vat,settlement}-account-roles.json` registries. **Separate registry from installation.** Keep emitting the existing A-only home tables for A, including the retired-file upgrade comparison/target extension. Extract single-version tables for B into `reference/chart-roles/<digest>.json` containing `{schema_version:1,chart_version,vat,settlement,retained_earnings_account}`. Use the existing domain table parsers; require exactly the named version in each. Install snapshot before sidecar, create-only, synced, with identical existing content a no-op. Load sidecars only for selected history; combine with the home tables by full version, rejecting conflicts. This avoids overwriting custom tables and avoids requiring every company's tables to contain every bundled edition. Freeze B's entire sidecar. Retain the sanctioned retired VAT extension for legacy A only; document this scope in `ledger/AGENTS.md`. A future new reverse-charge scope for B requires a new edition and an explicit compatibility decision, not a sidecar overwrite. `init` may default to B **only in the last slice**: stage B as bootstrap and snapshot, B-only root VAT and settlement tables and B metadata, using the v2 selector with base B and empty changes to fence older binaries. Require identical copies and coalesce; never upgrade B's root independently. Upgrade must choose missing root tables by bootstrap version, not binary default; never substitute bundled roles for a company chart.
3. Freeze `crates/ledger/data/statement-account-roles.json` as A's legacy evidence. `statement_account_roles_hash()` in `ledger/src/lib.rs` hashes the **whole file** into prior-year openings. Appending B would change A's statement hashes. Resolve retained earnings and the evidence hash together by target version: old bytes for A; for B use the canonical `{schema_version,chart_version,retained_earnings_account}` projection of its sidecar, checked against the bundled edition definition. Require equity 2250 for both; 2251 stays refused, current result derived. Never hash a growing registry into an old close.
4. Extend `domain/data/pma-rows.json`'s `charts` and account lists, not its layout or `pma-1` semantics for A. Check membership in the selected chart before mapping. In `kpa-rows.json` the monthly/period paths still use prefixes and some exact ids: add 8020 to financial income, 8310/8360/8370 to financial expenses and 8910 to taxes for B. Scope these additions to B (e.g. select a B policy derived from the unchanged legacy one with its own version; dispatch it in `domain/src/statements.rs`). Do not change the result for a third-party chart sharing a number. Check coverage in both policies, not just the annual layout.

**Proof at build time and again at activation/open.** Compare the installed source and destination against the registered pair, including home-specific overrides. Require a strict superset of unique ids and exact equality of every old account record, including name and kind. Compare resolved roles ignoring only the version key: active, complete VAT coverage, tags, generation pairs/targets, rate guards, settlement set, retained-result role. Run existing snapshot/account/kind/disjointness validators for both. Require settlement evidence here even though a legacy home can open without it; point to upgrade for missing standard data. New accounts have no VAT or settlement roles. Compare per-old-id PMA and period mapping, refusal reasons, contra/opposite rules and maturity treatment; require unchanged row definitions, totals and sign rules. Require each addition to have one compatible destination per layout, no accidental prefix matches or reserved VAT legs. Validate every adjacent edge, so the proof holds over all earlier selections by transitivity. On open and verify also require each sealed pin to be the posting year's selection or a proven predecessor, and each used account to exist on its pin. This catches a selector restored behind actual usage. For a legacy home with unexplained pins outside that chain, refuse conversion and identify the voucher and version, not a guessed mapping. Keep legacy reads available.

## What the operator does

Proposed CLI (`crates/cli/src/{main,home}.rs`, new `chart.rs`; global `--home` and `--json` omitted):

```text
home upgrade --dry-run
home upgrade --apply
chart editions --year 2026
chart activate --from-year 2026 --version <B> --dry-run
chart activate --from-year 2026 --version <B> --apply --expect <plan-hash>
chart rollback --from-year 2026 --version <B> --dry-run
chart rollback --from-year 2026 --version <B> --apply --expect <plan-hash>
```

List installed/available versions, selection, boundaries and eligibility. For either mutation require exactly one mode, a valid calendar label and full version. Dry-run performs all checks without creating files, journals or databases. Return `schema_version:1,dry_run:true,would:[…]` with before/after, resolved dates, account diff, proof summary, affected voucher counts/period states, opening changes, downgrade warning and hash of canonical operation, old/new schedule and reviewed evidence (including fiscal heads and run state). Apply recomputes before publication, refuses stale approval, then returns `changed`, selected version and boundary. Exact already-achieved state is success without rewriting, even after a lost reply; for rollback recognize absence only when the requested edge is the next allowed edge and no later boundary exists. Never pop a different edge. Use standard JSON errors with stable code, offending id, reason and next action, nonzero exits, JSONL diagnostics on stderr, no prompts or force switch.

**Preflight in process + ledger.** Fold process journals using the same definitions as `open_close_year_run` in `process/src/close_year.rs`; block unfinished year closes, including gates, corrections, recovery and pending archive, if their statement or posting year could change. If uncertain block all unfinished year closes. Report run id and supported resume/rejection path; never discard a gate or force reseal. Also block active period closes (`Closing` or incomplete run), unresolved filing operations and unreadable state. Completed monthly closes and filed VAT periods are not blockers. The process entry point owns this check; keep the publication primitive behind that path. Ledger verifies the chain, checks the **whole affected suffix**, rejects any sealed fiscal year, and validates every existing pin, touched account and attribution against its immutable source and selected presentation. A zero balance is not evidence of no activity. Do not require all earlier open years already sealed to schedule a future year; keep normal opening gates when reporting.

**Publish.** No fiscal writes or two-file swap. After staging prerequisites via upgrade, write the complete next selector to a unique sibling, sync it, re-read and validate the proposed home, atomically rename over `chart_version`, sync the directory with errors propagated, reopen and check. Ignore orphan temps on read (keep them outside snapshot discovery). On uncertain completion report inspection/retry, never compensate blindly. Retry syncs and verifies even on a no-op. For upgrade, sync new directories and parents too; an interrupted install leaves the old selection usable and a retry fills only missing files. Require local atomic replacement; no delete-then-rename fallback. Follow the single-process contract: reopen after a change, don't reuse an earlier `Ledger` cache.

**Undo** only the last exact change before first durable use. Reject any voucher pinned to B (even on old ids), sealed year or active work as above. Also guard completed period evidence: record affected period transition heads at activation in the change as `period_heads` (sorted period id → sequence/hash, absent means genesis; omitted in the shape above for brevity). Refuse rollback if any changed, including close/reopen or filing; include the sorted filed-period record ids in the baseline and compare those too if not covered by transitions. A read-only preview is not use. Remove just that selection, not snapshots or role data; invalidate unsealed approvals by rechecking their version. Never advise a git checkout to undo a used edition.

## Follow the dates through the system

* `ledger/src/lib.rs` validation, VAT checks, warnings, seal and source-approval checks use the posting date, as do `process/src/capture_receipt.rs` and VAT expansion. Preserve committed natural-key replay on the original pin before comparing a fresh approval; changed requests still conflict. Reject stale, uncommitted approvals. `cli/src/bank_import.rs`, `import/src/lib.rs` and `ledger/src/bank_event.rs` must support one statement spanning A and B. Resolve each new entry by `accounting_date`, bind the ordered event-key/version pairs into the preparation hash, and use that index's selection for expansion, validation, warnings, `StoredProvenance` and `build` body. Keep booked entries and bindings on their original pins, old replay identities and one atomic batch. Resolve candidate account kinds across the covered editions. Resolve VAT and settlement per sealed pin, including corrections and mixed periods; change `process/src/vat_reconciliation.rs`'s single kind map to exact-pin lookup or a checked union rejecting conflicts. No recomputation of treatment from numbers.
* `fiscal_year_data` returns the presentation selection with the data. Use it throughout `ledger/src/reports.rs`, `close_package_hash_for_year`, `process/src/{close_period,close_year,lib}.rs` including warnings, asset checks, previews, gate hashes, breakdowns, archive and recomputation. Carry the selected period policy alongside the chart: pass it to `compute_statements`, `row_for`, `traced_rows` and report provenance instead of their independent `kpa_policy()` calls. Resolve journal export names in `ledger/src/journal_export.rs` from each original pin. Monthly YTD uses the year containing month-end. Render the selected version as projection provenance, keep original voucher pins in source evidence. Re-rendering a closed month **in the upgraded year** may change projection metadata, not its figures, original close artifact or filing. Earlier years' output and package hashes must not change. Resolve historical statement policy by its pinned version, not today's default.
* Adjustment posting year and attributed year can straddle the boundary. Before sealing a close adjustment check accounts against **both** charts, including corrections and recovery; also enforce at `attribute_adjustment`. A B posting on shared ids may contribute to A; a B-only account cannot be attributed to A. Redating for projection never changes the actual pin. Keep normal seal, period and authority guards.
* `boundary_cutover` here **derives** `ExternalCutover` from prior-day opening vouchers, not a mutable saved opening. Preserve its single source version, head, live period, identity mapping hash and all eligibility checks. For an affected open live year show the old and new target in preview and rederive with B only after proving the identity mapping for every source id. Keep `domain/src/statements.rs`'s exact target equality check. Never retag a stored opening or an approved package. Refuse a boundary that would split an opening-only source across versions (also check further opening entries); never infer a bridge from equal numbers alone. For normal prior closes retain source head and calendar predecessor and use the selected target's result role. No change to a sealed year's opening.

`@sie4-chart-import` supplies another reviewed snapshot producer, not another selector. It must supply non-PII source provenance, normalized chart, complete enriched role and row bindings keyed by version; validate before first live selection, never infer from account numbers or import postings here. A fresh no-history onboarding may explicitly establish a company base; later strictly additive company successors can use the same proof with reviewed local metadata instead of the bundled registry. This slice refuses unregistered pairs. A rename, removal, kind/role/row change or switch of families needs a separate reviewed mapping, reconciliation of opening amounts and retained result, mapping hash, effective live period and comparative presentation; no mid-year shortcut. `feature/voucher-model` need not land first: use this branch's verification snapshot, decoded body, stored column and attribution APIs. On integration port those reads and replay tests to the new storage, not the selector or sealed bytes.

## B's additions over A

Edition B adds 40 accounts over edition A. Numbers are local choices that follow
the chart's grouping; row suffixes correspond to the annex items, not statutory
account numbers. `L` adds the id to `long_term` (over one year at closing); other
receivables and debts below are short unless fixed investments. No new contra or
opposite mapping: reclassify wrong-side balances explicitly.

| Id | Name (fi) | Kind | PMA row | Term | Why it is needed |
|---|---|---|---|---|---|
| 1210 | Osuudet omistusyhteysyrityksissä | asset | BS-A-AIII3 | | Holdings in participating interests need their own investment row. |
| 1220 | Pysyvien vastaavien saamiset omistusyhteysyrityksiltä | asset | BS-A-AIII4 | | Non-current receivables from participating-interest companies. |
| 1240 | Pysyvien vastaavien saamiset saman konsernin yrityksiltä | asset | BS-A-AIII2 | | Non-current receivables from group companies. |
| 1701 | Pitkäaikaiset myyntisaamiset | asset | BS-A-BII1 | L | Trade receivables due after one year, split from 1700 by maturity. |
| 1711 | Pitkäaikaiset lainasaamiset | asset | BS-A-BII4 | L | Long-term loan receivables, split from the short-term `1710` by maturity. |
| 1720 | Lyhytaikaiset saamiset omistusyhteysyrityksiltä | asset | BS-A-BII3 | | Current receivables from participating-interest companies. |
| 1721 | Pitkäaikaiset saamiset omistusyhteysyrityksiltä (vaihtuvat vastaavat) | asset | BS-A-BII3 | L | Long-term portion of receivables from participating-interest companies. |
| 1722 | Lyhytaikaiset saamiset saman konsernin yrityksiltä | asset | BS-A-BII2 | | Current receivables from group companies. |
| 1723 | Pitkäaikaiset saamiset saman konsernin yrityksiltä (vaihtuvat vastaavat) | asset | BS-A-BII2 | L | Long-term portion of receivables from group companies. |
| 1751 | Tuloverosaaminen (jaksotus) | asset | BS-A-BII7 | | Closing tax accrual receivable (KPL 1336/1997 ch. 4 §6), not VAT or the current tax account 8900. |
| 2030 | Vararahasto | equity | BS-LAIV2 | | Older limited companies still carry a reserve fund. |
| 2510 | Pitkäaikaiset pääomalainat | liability | BS-LD-subordinated | L | Long-term subordinated debt (OYL 624/2006 ch. 12 §2; KPL ch. 5 §5c). |
| 2520 | Pitkäaikaiset velat omistusyhteysyrityksille | liability | BS-LD9 | L | Long-term debts to participating-interest companies. |
| 2521 | Pitkäaikaiset velat saman konsernin yrityksille | liability | BS-LD8 | L | Long-term debts to group companies. |
| 2522 | Pitkäaikaiset saadut ennakot | liability | BS-LD5 | L | Long-term advances received, split from the short-term `2620` by maturity. |
| 2523 | Pitkäaikaiset ostovelat | liability | BS-LD6 | L | Long-term trade payables, split from the short-term `2700` by maturity. |
| 2610 | Lyhytaikaiset pääomalainat | liability | BS-LD-subordinated | | Short-term subordinated debt, split from 2510 by maturity. |
| 2730 | Lyhytaikaiset velat omistusyhteysyrityksille | liability | BS-LD9 | | Current debts to participating-interest companies. |
| 2731 | Lyhytaikaiset velat saman konsernin yrityksille | liability | BS-LD8 | | Current debts to group companies. |
| 2741 | Osinkovelat | liability | BS-LD10 | | A declared, unpaid dividend to an unrelated holder, not a proposal or expense. |
| 2761 | Tuloverovelka (jaksotus) | liability | BS-LD11 | | Closing tax accrual liability (KPL ch. 4 §6), separate from VAT and 8900. |
| 4110 | Aineiden, tarvikkeiden ja tavaroiden varastojen muutos | expense | IS-5ab | | Change in stocks of materials and goods; refused 4100 names it. |
| 4200 | Valmiiden ja keskeneräisten tuotteiden varastojen muutos | income | IS-2 | | Change in stocks of finished and unfinished products; refused 4100 names it. |
| 4300 | Valmistus omaan käyttöön | income | IS-3 | | Production for own use. |
| 6110 | Arvonalentumiset pysyvien vastaavien hyödykkeistä | expense | IS-7b | | Impairment of non-current operating assets; refused 6100 names it. |
| 6120 | Vaihtuvien vastaavien poikkeukselliset arvonalentumiset | expense | IS-7c | | Exceptional impairment of current assets; refused 6100 names it. |
| 7791 | Vähennyskelvottomat sakot | expense | IS-8 | | Non-deductible fines are an operating cost. |
| 7792 | Veronkorotukset ja verotuksen seuraamusmaksut | expense | IS-8 | | Tax surcharges are an operating cost, kept separate for later tax adjustment. |
| 8001 | Muut rahoitustuotot | income | IS-10d | | Other financial income such as dividends on current-asset investments and exchange gains; refused 8010 names it. |
| 8020 | Tuotot osuuksista omistusyhteysyrityksissä | income | IS-10b | | Income from holdings in participating-interest companies. |
| 8030 | Tuotot osuuksista saman konsernin yrityksissä | income | IS-10a | | Income from holdings in group companies; refused 8010 names it. |
| 8040 | Tuotot muista pysyvien vastaavien sijoituksista | income | IS-10c | | Dividends and other income from non-current investments outside group and participating interests; refused 8010 names it. |
| 8041 | Tuotot muista pysyvien vastaavien sijoituksista saman konsernin yrityksiltä | income | IS-10c-group | | The group-company portion of IS-10c; counts in the parent and is shown as the "of which" disclosure. |
| 8050 | Muut korko- ja rahoitustuotot saman konsernin yrityksiltä | income | IS-10d-group | | The group-company portion of IS-10d interest income; counts in the parent and is disclosed. |
| 8310 | Verojen viivästyskorot | expense | IS-10g | | Late-payment interest on taxes is a financial expense. |
| 8320 | Korkokulut ja muut rahoituskulut saman konsernin yrityksille | expense | IS-10g-group | | The group-company portion of financial expenses; counts in the parent and is disclosed. |
| 8360 | Pysyvien vastaavien sijoitusten arvonalentumiset | expense | IS-10e | | Impairment of non-current investments belongs in financial items; refused 6100 names it. |
| 8370 | Vaihtuvien vastaavien rahoitusarvopaperien arvonalentumiset | expense | IS-10f | | Impairment of current financial securities belongs in financial items; refused 6100 names it. |
| 8840 | Konserniavustus | expense | IS-12c | | Group contribution given (debit) or received (credit balance) between group companies. |
| 8910 | Aikaisempien tilikausien tuloverot | expense | IS-13 | | Prior-year tax recognized through current income, not a rule to expense prior-period errors; 8900 stays current-year tax. |

The "other liabilities" row (`BS-LD10`, `Muut velat`) already has the long-term account `2560 Muut pitkäaikaiset velat` from edition A, so it gets no second long-term account. The earlier rules still hold: generic `4100`, `6100` and `8010` stay refused in
both editions; in edition B the refusal names the specific mapped accounts the
selected chart contains (`4110`/`4200`; `6110`/`6120`/`8360`/`8370`;
`8001`/`8020`/`8030`/`8040`/`8041`), while edition A has none of those accounts and its
message is unchanged. `1751`/`2761` are closing accruals, not VAT or generic tax
clearing accounts. Annex V D has no numbered capital-loan line: capital loans
use the existing separate detail under D for debt only, and equity-classified
instruments stay equity. Investment purpose, not maturity alone, separates
A.III from B.II. Fines and tax surcharges are operating costs; interest is
financial. The decree classifies presentation, not tax deductibility.

### Remaining PMA rows without an account

Every row of `crates/domain/data/pma-rows.json` that still has no account is
either derived by the program or left to a company-specific chart ("another
chart's case").

| Row | Reason |
|---|---|
| IS-5, IS-5a, IS-6, IS-6b, IS-7, IS-10, IS-12 | Program-derived parent subtotals of their child rows. |
| BS-A, BS-A-A, BS-A-AI, BS-A-AII, BS-A-AIII, BS-A-B, BS-A-BI, BS-A-BII, BS-A-BIII, BS-L, BS-LA, BS-LAIV, BS-LB, BS-LC, BS-LD | Program-derived subtotals or totals of their child rows. |
| IS-9, IS-11, IS-15 | Program-derived running subtotals and profit for the year. |
| BS-LAVI | Current-year result derived from the income accounts; 2251 stays refused. |
| BS-A-AII1-lease, BS-A-AII2-lease | Another chart's case: memo disclosure for capitalised real-estate lease rights; the general chart has no lease-right account. |
| BS-A-BI4 | Another chart's case: other inventories; a company needing one adds its own account. |
| BS-A-BII6 | Another chart's case: unpaid shares or participations. |
| BS-A-BIII1 | Another chart's case: a group holding held as a current security; the fixed holding uses 1200. |
| BS-LAIV3, BS-LAIV4 | Another chart's case: charter or rules reserves, and fair-value reserve; a company needing one adds its own account. |
| BS-LC2 | Another chart's case: tax provisions. |
| BS-LD1, BS-LD2, BS-LD4, BS-LD7 | Another chart's case: bonds, convertible bonds, loans from pension insurers and financing bills; a company needing one adds its own account. |

## Delivery and acceptance

1. **Freeze A and prepare B, no selection writer.** Golden old home with two sealed years, nonzero carry, external opening, monthly reports and VAT evidence survives upgrade unchanged. Assert full old versions, hashes and row output, every new id and both maturity splits, mixed long/short subtotals, both impairment signs and both renderings. Mutate each proof dimension and require refusal. Test custom and retired home tables and fresh staging.
2. **Route readers and writers before exposing activation.** Hand-built scheduled test home: short/extended fiscal years, skipped labels, calendar redefinition, backdated seal, bank boundary, stale approval and replay, mixed VAT, attribution both ways, prior-close and cutover reconstruction. Book and replay an overlapping New Year statement atomically, extend the B boundary into the still-open prior year after January use, and exercise 8020, 8310, 8360, 8370 and 8910 through report traces and journal export. Compare earlier-year bytes and reverify; no latest-chart fallback. Test broken selector, missing role and older binary open/upgrade refusal.
3. **Expose review, apply and undo together.** CLI integration: seal A year, upgrade twice, activate B next year and seal on new accounts. Repeat after all months closed on A, post an attributed tax adjustment and finish year close. Negative tests for later sealed year, pending runs, changed evidence, rollback after use and wrong target. Inject stops before/after each sync and rename, reopen with a fresh process, verify old or new selection only, retry to convergence. Ship user guide in both languages and skill examples with commands. Only then change fresh init default and run normal repository gates. Remove this plan when implemented; keep the invariants beside the code.
