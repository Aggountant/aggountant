---
created: 2026-12-03
updated: 2026-12-03
type: improvement
reporter: akonan
status: open
priority: normal
lane: ci
lane_seq: '0'
---

# Hosted CI: faster runs without losing required checks

_Source: .github/workflows/ci.yml_

## Description

Hosted CI runs take 10–14 minutes wall-clock although each job computes for
0.5–4 minutes. Seen in an investigation of the runs of early December 2026:

- macOS jobs queue 5–10 minutes while Linux jobs start in seconds, likely the
  macOS concurrency limit when several PRs each want two macOS runners.
- The MSRV (1.89.0) jobs log "No cache found" and compile ~178 crates cold:
  `Swatinem/rust-cache` hashes every installed toolchain into its key,
  including the runner image's preinstalled stable, so the key flips with
  image rollouts.
- Cache storage is over the 10 GB limit: every PR saves seven caches no other
  PR can read, while `main`'s caches are stale because `cancel-in-progress`
  also cancels `main` runs.
- Dependabot opens one PR per dependency in a burst.

The ruleset "protect main" requires all seven job names as status checks, so
a job cannot simply be removed or skipped.

## Plan

1. Drop `test (macos-latest, 1.89.0)`; macOS stable keeps the platform
   coverage of the JCS golden fixtures, Linux 1.89.0 keeps the MSRV.
2. Add one aggregate `ci` job that `needs` every job, runs `if: always()` and
   fails unless each succeeded. The ruleset then requires only `ci`; the
   maintainer changes the ruleset when merging.
3. `save-if: github.ref == 'refs/heads/main'` on every `rust-cache` step; PR
   runs restore `main`'s caches. Cancel superseded runs only for pull
   requests; on `main` each commit gets its own concurrency group.
4. In the MSRV job, uninstall every toolchain except 1.89.0 before the cache
   step, so the cache key hashes 1.89.0 only.
5. `CARGO_PROFILE_DEV_DEBUG=line-tables-only` in the workflow env.
6. Dependabot `groups` so a weekly burst is one PR per ecosystem.

The workflow and `dependabot.yml` carry a `shipshape-ci:managed` header; the
hand edits are recorded in `OSS-RELEASE.md` so a regeneration can carry them.

### Simplicity

- Reuses the existing jobs and steps; adds one job (`ci`) and one step (the
  toolchain cleanup, MSRV only).
- The gate job replaces seven ruleset entries with one, so the job list is
  stated in one place (the workflow) instead of two.
- Deliberately left out: a custom cache action, sccache, a separate cache
  warm-up workflow, `Cargo.toml` profile changes, and path filtering (that is
  @ci-skip-unaffected, stacked on this).

## Acceptance

- The PR's own run: "Environment considered" for the 1.89.0 job lists only
  1.89.0; no PR job saves a cache; the `ci` job reports.
- `scripts/ci-local.sh` and the CLAUDE.md "Gates" paragraph still say what
  hosted CI runs.
