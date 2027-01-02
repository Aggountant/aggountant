# Plan: activate and undo a chart edition for a fiscal year (slice 3)

## Authority and shape

`masterdata/reference/chart_version` is the one selection authority. A legacy
single full version stays a readable bootstrap-only selection. Activation and
rollback always publish the strict v2 document:

```json
{"schema_version":2,"base":"A","changes":[
  {"year":2026,"start":"2026-01-01","version":"B",
   "period_heads":{"2026-03":{"seq":2,"hash":"…"}},
   "filed_periods":["2026-03"]}
]}
```

`period_heads` is a sorted map of affected period id to its transition head at
activation; an absent period means genesis (`seq: 0`, zero hash).
`filed_periods` is the sorted list of affected period ids whose VAT return was
filed at activation. Undo writes the same v2 shape with `changes: []`, so the
pre-schedule reader's whole-file fence survives every undo.

Activation only appends the reviewed successor of the current last version at a
strictly later fiscal year, or extends the **last** selection earlier within its
predecessor's range. Rollback only removes the last boundary, and only before
first durable use. A retry of an exact activation boundary, or of an already
removed edge that is still the next allowed edge with no later boundary, is a
successful no-op after syncing and verifying; it never rewrites the selector.
No command rewrites snapshots or role sidecars, and no refusal suggests a git
checkout to undo a used edition.

## Preconditions and where each is checked

| Precondition | Checked in | Refusal / effect |
|---|---|---|
| Exactly one mode (`--dry-run` or `--apply`); `--apply` requires `--expect`, `--dry-run` forbids it | CLI argument group + command | standard JSON user error; nothing read or written |
| Full `name@64-lowercase-hex` version; registered bundled edition | Ledger plan + masterdata chain | `CHART_TARGET_NOT_ALLOWED`; offending version |
| `--from-year` is an existing fiscal-year label in the home's calendar | Ledger plan (`FiscalCalendar::year`) | `FISCAL_YEAR_UNDEFINED`; offending year |
| Target snapshots/sidecars/roles installed and valid | Masterdata proposed-schedule validation (`validate_proposed_schedule`) | `MASTERDATA_CORRUPT` naming `home upgrade`; nothing written |
| Every selected adjacent edge proven from installed snapshots and the home's actual role tables, including overrides | Masterdata `verify_selected_edges` on the proposed schedule | `MASTERDATA_CORRUPT`; nothing written |
| Proposed boundaries match actual fiscal starts, are strictly later one per year, use reviewed forward successors; append or last-boundary extension only; never insert/replace/downgrade/move later | Ledger plan + masterdata chain | `CHART_TARGET_NOT_ALLOWED`; offending boundary/version |
| Whole affected suffix has no Sealed fiscal year | Ledger plan on one fiscal snapshot | `CHART_CHANGE_BLOCKED` reason `sealed-fiscal-year`; offending year |
| Every voucher pin is the posting year's proposed selection or a proven predecessor; every used account exists on its immutable pin; every attribution's posting account exists with the same kind in its target year's proposed presentation | Ledger plan over all vouchers and attributions, independent of amounts | `CHART_CHANGE_BLOCKED` reason `voucher-pin-not-in-chain` / `account-not-on-pin` / `attribution-account-changed`; offending voucher/account, or `MASTERDATA_CORRUPT` for a corrupt ledger body |
| No unfinished close-year run whose statement or posting year can change under the proposed suffix (gates, corrections, recovery, pending archive); unreadable close-year state blocks all unfinished close-year runs | Process preflight, folding journals with `run list`'s definitions and reading close-year state as `open_close_year_run` does | `CHART_CHANGE_BLOCKED` reason `close-year-pending` / `close-year-state-unreadable`; offending run id and resume/reject command |
| No active period close (`Closing` period or open `close-period` run) | Process preflight + Ledger period states | `CHART_CHANGE_BLOCKED` reason `period-closing` / `close-period-pending`; offending period/run id |
| No unresolved filing or other unfinished run; an unreadable journal blocks everything | Process preflight over all runs and their folded status/open gate | `CHART_CHANGE_BLOCKED` reason `run-pending` / `filing-unresolved` / `run-state-unreadable`; offending run id and supported resume/reconcile/answer command |
| Rollback only removes the last boundary, never a different edge | Ledger plan | `CHART_TARGET_NOT_ALLOWED`; offending boundary |
| Rollback finds no voucher pinned to the removed version anywhere (even on old account ids) | Ledger plan over all sealed voucher bodies | `CHART_CHANGE_BLOCKED` reason `voucher-pinned-to-edition`; offending voucher number |
| Rollback's recorded `period_heads` and `filed_periods` still equal current affected period evidence (close, reopen, filing) | Ledger plan compared with the last boundary baseline (absent = genesis/empty) | `CHART_CHANGE_BLOCKED` reason `period-evidence-changed` / `filed-periods-changed`; offending period id |
| Rollback proposed selection still validates every pin, account and attribution | Same ledger validation as activation on the proposed schedule | `CHART_CHANGE_BLOCKED`; offending voucher/account |
| Approval hash matches the freshly recomputed plan and evidence | Process apply after recomputing preflight + ledger plan | `CHART_APPROVAL_STALE`; nothing written |
| Exact already-achieved state | Ledger plan before requiring a change | success `changed: false`, with `fsync` + reopen verify on apply, no rewrite |

Completed monthly closes and filed VAT periods are not blockers for activation.
Older open years before `--from-year` need not be sealed to schedule a later
year; opening gates still apply when reporting. A legacy home with unexplained
vouchers pinned outside the proposed chain is refused by voucher number and
version; legacy reads remain available.

## Dry run and approval

Dry run opens the home read-only in effect: it creates no selector temp, no
journal, no process directory, no database, and no upgrade file. It runs the
masterdata proof, ledger checks and process preflight and returns
`schema_version: 1`, `dry_run: true`, `would: [...]`, before/after, resolved
fiscal dates, account diff, proof summary, affected voucher counts and period
states, opening changes, downgrade warning, plan hash, old/new schedule and
evidence including fiscal heads and run state. It does not record usage.

Apply recomputes the complete plan and evidence from a fresh ledger and fresh
journal fold. It refuses a mismatched `--expect` before touching the filesystem.
The canonical operation hash covers action, year, version, old/new schedule,
resolved dates, account diff, proof, affected vouchers, period states, opening
changes, downgrade wording, fiscal heads, period heads and the run-state list.

## Publication protocol and injected stops

No fiscal write and no two-file swap occur. After the proposed selector and
home validate, publication writes the complete document to a unique sibling
`.chart_version.<pid>.<counter>.tmp` in `masterdata/reference/`:

1. **Before temp write**: a stop leaves the old selector, no temp; retry starts
   from scratch.
2. **After temp write / before file sync**: crash leaves either no temp or an
   orphan temp; `open` ignores dotfiles in `reference/` (and snapshots live only
   under `chart-snapshots/`), so the old selector remains the only selection.
   Retry uses a new temp and publishes or recognizes the edge.
3. **After file sync / before temp re-read and validation**: orphan synced temp
   only; old selector unchanged; retry converges.
4. **After temp validation / before atomic rename**: same as 3; old selector
   unchanged.
5. **After `rename(temp, chart_version)` / before directory sync**: either old
   or complete new document is visible (rename is atomic); retry sees the old
   home and republishes, or sees the new selector and treats it as exact
   already-achieved, syncs, verifies and returns success.
6. **After directory sync / before reopen**: new selector is durable; a fresh
   process verifies the new selection. Retry takes the no-op path, which
   re-syncs the selector file and directory and reopens/verifies.
7. **After reopen/verify**: success; retry is the same no-op path.

Any error before rename removes the temp best-effort and names a safe retry with
the old selection intact. A rename, directory-sync or post-rename reopen error
is reported as uncertain completion with inspection/retry next action; it is
never compensated by writing the old selector back. Apply on a no-op still syncs
the selector file and directory and reopens/verifies so a lost reply converges.

`home upgrade` uses the same strict directory sync and propagated errors for
created files and their parent directories; an interrupted install leaves the
old selection usable and a retry adds only missing files. No delete-then-rename
fallback exists.

## Preflight details and decisions

- Close-year runs are considered affected when their statement year or the year
  of their adjustment posting date is at or after `--from-year`; unreadable
  state blocks all unfinished close-year runs. A completed close-year run with a
  missing archive or an `archive not written` note counts as pending archive and
  is checked by the same years.
- Every non-terminal run of another workflow is reported as an unfinished
  operation; a `file-vat` run whose filed outcome may be unresolved reports the
  reconcile/status command instead. Completed monthly closes, completed filed
  VAT runs and terminal rejected/not-filed runs are not blockers.
- Ledger-side period transitions are evidence for undo and for active
  `Closing` states; activation does not reject completed period closes.
- A period belongs to the affected suffix when the fiscal year containing its
  last date is at or after `--from-year`. `period_heads` records only existing
  transition heads; absence means genesis.
- Extending the last selection earlier preserves the old interval's baseline
  entries and adds the newly covered interval's current heads/filed periods, so
  extension can never erase rollback evidence.
- Opening changes are reported per affected year that has a previous fiscal
  year: the selected presentation version before and after (and therefore the
  opening role evidence target); additive editions leave amounts unchanged.
- `opening_role_policy_hash` and frozen snapshot/role bytes are never rewritten.

## Steps

1. Extend the strict v2 selector shape with validated `period_heads` and
   `filed_periods`, proposed-schedule validation, strict sync and atomic
   publication in `crates/ledger`.
2. Add ledger chart-change planning (`chart_change.rs`): target rules, suffix
   validation, rollback evidence and usage refusal, account/proof/evidence
   report.
3. Add process chart-change preflight, plan hash and apply/recompute entry
   points; keep the ledger publication primitive behind the process path.
4. Add `chart editions`, `chart activate` and `chart rollback` CLI commands,
   errors, `--help`, tests and crash-stop tests.
5. Update guide (fi/en), skill examples, error catalogue, CHANGELOG and scoped
   AGENTS files.
6. In a separate last commit, change fresh `init` to bootstrap B with a v2
   base-B empty selector and B-only root tables, coalescing identical staged
   copies; update tests for the new fresh default.
