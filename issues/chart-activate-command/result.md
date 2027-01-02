# Result: chart-activate-command (slice 3)

Reviewed activation and rollback now exist for an open fiscal year, with the
new edition as the default of a fresh home in a separate last commit.

## What changed

- `crates/ledger/src/chart_change.rs` plans activation and rollback from the
  strict v2 selector, proves the proposed chain from installed snapshots and
  effective role tables, checks the whole affected suffix for sealed years and
  every existing voucher pin, touched account and attribution, refuses a legacy
  pin outside the proposed chain by voucher and version, and guards a genuine
  opening-only source year with the full cut-over predicate. Activation
  appends a reviewed successor or extends the last selection earlier within
  its predecessor's range; rollback removes only the last boundary before
  first use, rejects any voucher pinned to that edition, sealed affected year,
  active run/period/filing, or changed `period_heads`/`filed_periods`
  baseline. Extension preserves the old interval's baseline and adds only the
  newly covered interval. Publication writes a synced unique sibling, re-reads
  and validates the proposed home, atomically renames over `chart_version`,
  syncs the directory with errors propagated and reopens/verifies a fresh
  read-only view; no-op apply still syncs and verifies; a rename/sync/reopen
  failure reports inspection/retry without compensating blindly. No refusal
  suggests a git checkout or restoring files by hand.
- `crates/ledger/src/store/git_masterdata.rs` extends the strict v2 boundary
  shape with validated `period_heads` and `filed_periods`, validates proposed
  schedules without writing, keeps orphan `.chart_version.tmp.*` files outside
  snapshot discovery, and uses propagated directory syncs after upgrade and
  publication.
- `crates/ledger/src/{lib,error}.rs` and the store modules add structured
  `ChartChangeError` (stable code, offending id, reason, next action), a
  read-only `Ledger::open_read_only` that creates no directory/PII/artifact
  store, does not migrate, guards schema version and refuses a non-empty WAL
  rather than writing `-shm`, and an in-memory placeholder PII view for
  planning only.
- `crates/process/src/chart_change.rs` owns the journal/state preflight used
  by the CLI: it blocks affected unfinished close-year runs (gates, corrections,
  recovery, pending archive; unreadable state blocks all unfinished year
  closes), live period closes (`Closing` or unfinished close-period run),
  unresolved filing operations, unreadable journals and live/unknown other
  runs, while not blocking completed closes/filings or dead `NeedsAttention`
  runs with no path to completion (including duplicate close attempts and
  `SUPERSEDED_BY_ANOTHER_CLOSE`). It builds the canonical plan hash over
  ledger evidence and run state, recomputes everything on apply, refuses a
  stale approval, ignores stale hashes only for exact already-achieved state
  without rewriting, and reports structured details.
- CLI `chart editions --year`, `chart activate --from-year ... --version ...
  (--dry-run | --apply --expect ...)` and `chart rollback ...` expose the
  review/apply/undo surface with strict modes, full-version validation, plan
  hash, account diff, proof, affected voucher/period evidence, opening changes,
  downgrade warning, old/new schedule and reviewed fiscal/run evidence. Help,
  error catalogue, guide (Finnish and English), glossary, command reference,
  bundled initiation skill reference and `CHANGELOG.md` describe the behaviour.
- The separate last commit `2e9568c2` makes fresh `init` boot
  `fi-general-2026-02` (138 accounts) through a strict v2 selector with base B
  and empty changes and B-only root VAT/settlement tables, staging both
  snapshots and B's sidecar; existing A homes and `home upgrade` keep
  choosing root tables by the home's bootstrap version. Tests that exercise old
  A homes or the A -> B path use explicit legacy A fixtures; the fresh-init
  test pins the new B default and upgrade no-op.

## How verified

- Final tree `2e9568c2` (the fresh-init default commit `2e9568c2` is outside both reviews; this review checked it on the built binary): `scripts/ci-local.sh` passed through the shared build
  queue: fmt, clippy `-D warnings`, cargo-deny, stable and MSRV 1.89 builds and
  all tests, and the user-guide check including the site build and practice
  month.
- Focused suites added: ledger `chart_activate_command` (plan/apply/retry,
  wrong target, sealed year, stale publication, legacy pins, extension with
  preserved rollback baseline, period/filed evidence refusal, rollback never
  popping a different edge, opening-only source guard and narrower cut-over
  predicate, injected stops before/after temp write/file sync/validation/rename/
  directory sync/reopen with fresh-process reopen and retry convergence),
  process `chart_change` (upgrade-twice/activate/seal on new accounts;
  all-months-closed activation + attributed B-only adjustment + year close;
  pending close-year/active period/unreadable state/pending archive blockers;
  unaffected later year allowed; duplicate dead close and definite rejected VAT
  filing not blocking; exact-achieved eligibility; newer schema refused under
  read-only open) and CLI `chart_change_cli` (editions/eligibility, dry-run
  writes nothing even without optional PII/artifact stores, apply/retry,
  rollback, stale/wrong-target/after-use structured errors, help).
- Reviews: first focused `/llm-review` with GPT-6.3 Astra (`gpt-6-astra`),
  finder call `5bf8525bac4f401889329737fd4be82a` and continuation call
  `c77c670238c24a92a516892f368aa594` on the attached diff; assessment recorded
  confirmations F1-F3 and the continuation's two narrowing corrections.
  Independent second `/llm-review` with Claude Opus (`claude-opus-5-6`), call
  `a7107c44c9de4b9d9d948e55062f714f`, found dead-run preflight blocking and the
  read-only schema-version guard; both fixed with tests in `70258823`, together
  with the continuation corrections; the first review findings were fixed in
  `f7643d6e`. The separate fresh-init default commit `2e9568c2` is outside both
  reviews and behaved correctly on the built binary. Reports and assessments are in
  `review.md`, `review-opus.md`, `assessment*.md` and `assessment*.json`.
  Model performance receipt: `2026-12-28-llm-review-chart-activate-command`
  (verified logged for all three call ids). One wrapper invocation
  (`a5f41d2ee80b4e46910d8c1b409a8a1d`) failed with exit 2 from a usage error
  (executable name passed after `--`); corrected immediately, no provider
  failure and no review step remained incomplete.

## Not included

No SIE4 producer or company-chart mapping engine; no per-account selection
inside a fiscal year; no rewrite of old snapshots or role bytes; no live
authority call or real company home access; no change to sealed vouchers,
historical figures, archives or package hashes.

## Decisions for later review

- **Plan hash covers ledger evidence and run state, and already-achieved apply
  ignores the old hash.** Alternative: require the old hash even for a no-op
  retry. Rejected because a lost reply leaves the target already selected; the
  retry must succeed without rewriting, while a needed change still refuses any
  stale hash before publication.
- **Read-only planning uses an immutable SQLite read and refuses a non-empty
  WAL.** Alternative: open read-only in ordinary WAL mode or copy the database.
  Rejected because ordinary read-only can create `-shm` beside the home and
  copying would create a database during a dry run; a non-empty WAL gets a
  clear close-and-retry action and nothing changes.
- **Opening-only source protection uses the complete cut-over predicate.** A
  year is protected only when nothing exists further back and all its vouchers
  are last-day balance-sheet-only with no kept period. Alternative: per-year
  heuristic. Rejected because ordinary earlier-year activity makes the year a
  kept year, not a company cut-over; selecting the following year as target
  remains allowed through the identity-mapping proof.
- **Preflight blocks live work and unknown outcomes, not every non-terminal
  run.** Dead `NeedsAttention` runs (duplicate close attempt, definite rejected
  filing, superseded close-year) have no command that ends them and must not
  lock every future chart change. Alternative: `!status.is_terminal()`.
  Rejected after the independent review confirmed it blocks permanently after
  ordinary user mistakes; `period_closing` still covers actual active closes
  and unresolved-filing lookup still blocks unknown in-flight cases.
- **Rollback evidence is stored inside the strict v2 change objects as
  `period_heads` and `filed_periods`; absence means genesis/empty.** Alternative:
  a separate journal file or sidecar. Rejected because the selector is the one
  publication point and a second file would create a two-file update problem;
  extension preserves existing entries and adds only newly covered periods.
- **Rollback of an absent edge is accepted only as the next allowed edge with
  no later boundary.** Alternative: accept any absent requested edge. Rejected
  because it could hide a wrong target and encourage popping a different
  historical boundary.
- **Fresh-init default B is a separate last commit with a v2 base-B empty
  selector and B-only root tables.** Alternative: keep A default or emit a
  legacy single-version B file. Rejected because the plan assigns the new
  edition to fresh homes only after activation ships, the v2 empty selector
  keeps the pre-schedule reader fence, and `home upgrade` must keep choosing
  root roles by each home's bootstrap edition rather than the binary default.
- **Errors are reported as `CHART_CHANGE_BLOCKED`, `CHART_TARGET_NOT_ALLOWED`,
  `CHART_APPROVAL_STALE` and `CHART_PUBLISH_UNCERTAIN` with details fields.**
  Alternative: reuse generic `STORE_ERROR`/`MASTERDATA_CORRUPT`. Rejected
  because callers must distinguish blocked preconditions, wrong targets, stale
  approvals and uncertain publication; a missing-material `MASTERDATA_CORRUPT`
  is still mapped with a next action naming `home upgrade`.
