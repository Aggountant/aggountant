---
schema_version: 2
status: approved
maturity: mvp
ecosystems: [rust]
targets:
  - {ecosystem: rust, package: aggountant, registry: gh-releases, adapter: cargo-dist}
distributions:
  - adapter: cargo-dist
    installers: [shell]
versioning: zerover
changelog: {mode: curated, source: issuectl-trailers}
release: {model: gated, layout: single}
conventional_commits: false
contribution_provenance: dco
provenance_level: none
dependency_bot: dependabot
health_badges: [ci, license]
license: MIT
docs_site: none
---

> **Approved 2026-11-10.** The decisions below are Jari Mustonen's, made for the
> publication under `aggountant/aggountant`. Refresh with `/shipshape-init`; a change to a dial is the
> maintainer's call.

## Rationale
- **maturity: mvp** — `shipshape facts` reports CI, one SemVer tag (`v0.1.0`), two recent committers and `inferred_maturity: mvp`. The CLI keeps the live books of a few real companies, but it has one maintainer and no outside users yet, so it stays below production.
- **ecosystems: [rust]** — a Rust workspace rooted at `Cargo.toml`; the shipped product is the `aggountant` binary from `crates/cli`, with the skills in `skills/` bundled into it.
- **targets: gh-releases via cargo-dist only** — prebuilt binaries are attached to GitHub Releases of `aggountant/aggountant` by the tag-triggered `release.yml` that cargo-dist generates. No crates.io publication for now: every member crate keeps `publish = false`, which also keeps the normalizer from expanding a crates.io target. Users do not need crates.io, because the shell installer and `cargo install --git` cover installation. Publishing the binary would also mean publishing all eight internal crates, whose interfaces still change with every release, and a crates.io version cannot be deleted, only yanked.
- **distributions: cargo-dist, shell installer** — the maintained default platforms (`aarch64-apple-darwin`, `aarch64-unknown-linux-musl`, `x86_64-unknown-linux-musl`) are used by omitting `platforms`. No Homebrew tap: none has been decided, and adding one later means a `homebrew` target, a `homebrew_tap` slug and an existing tap repository.
- **versioning: zerover** — 0.x versions by decision; breaking changes bump the minor version.
- **changelog: curated + issuectl-trailers** — single maintainer, `issues/` exists and commits carry `Refs-Issue` trailers, so release notes are written by hand from issue and commit context.
- **release.model: gated, layout: single** — a human cuts every release; all crates inherit one workspace version from `[workspace.package]`.
- **contribution_provenance: dco** — outside contributions sign off under the Developer Certificate of Origin (`git commit -s`); no CLA.
- **provenance_level: none** — cargo-dist's `github-attestations` adds build attestations to the release assets, but no SLSA level is claimed in the contract at mvp.
- **dependency_bot: dependabot** — the mvp default; the hosted CI that reviews its pull requests runs only in `aggountant/aggountant`.
- **health_badges: [ci, license]** — no registry target, so no registry badge.
- **license: MIT** — `[workspace.package]` declares `license = "MIT"`; copyright holder Jari Mustonen.
- **docs_site: none** — the user guide is Markdown under `docs/user/`, built into an Astro Starlight site at https://aggountant.dev by `site/` and `.github/workflows/pages.yml`. Shipshape's `docs_site` enum has no Starlight value, so the contract says `none`.

## Release notes
- **Hosted CI and releases run only in `aggountant/aggountant`.** Jobs carry `if: github.repository == 'aggountant/aggountant'`, so a fork or a private mirror spends no Actions minutes; local gates run through `scripts/ci-local.sh`.
- **A pushed tag publishes binaries.** cargo-dist's `release.yml` builds and attaches the three platform archives and the shell installer as soon as a `v*` tag reaches the public repository. A published GitHub Release can be deleted, but downloaded binaries cannot be recalled, so cut only from a green `main`.
- **No crates.io until a library is stable.** The condition for publishing is a crate whose interface is meant for use outside aggountant and is stable enough to version on its own, such as an authority-interface client split out of the workspace. Then remove `publish = false` from that crate, add an explicit crates.io target here, and review crates.io permanence before the first upload.

## Hosted CI
`.github/workflows/ci.yml` and `.github/dependabot.yml` were edited by hand (issue `@ci-faster-runs`) because `shipshape` was not available. The contract has no dial for these choices, so a `/shipshape-ci` regeneration must carry them over from here, or the runs slow down again and pull requests stop being mergeable:
- **One required check, `ci`.** An aggregate job `needs` every other job except `test-macos`, runs with `if: always()`, and fails unless each succeeded. The ruleset "protect main" requires only this context; a regenerated workflow without it leaves the required check unreported and blocks every merge.
- **Test matrix: Linux stable and Linux 1.89.0 (MSRV); macOS stable in a job of its own, `test-macos`.** macOS with the MSRV is excluded: it added no coverage the other cells lack and waited longest for a runner.
- **`test-macos` runs on every pull request but does not block the merge** (issue `@ci-macos-not-required`). GitHub sometimes gives no macOS runner for hours, and the job ends as cancelled without a step. A failure with steps is real and is fixed before the merge.
- **Caches are saved only from `main`** (`save-if: ${{ github.ref == 'refs/heads/main' }}` on every `Swatinem/rust-cache` step); pull requests restore them.
- **Concurrency cancels superseded pull-request runs only.** On `main` the group is the commit SHA, so no `main` run is cancelled.
- **The MSRV job uninstalls every other toolchain before `rust-cache`,** which hashes all installed toolchains into its key; the runner image's preinstalled stable otherwise changes the key.
- **`CARGO_PROFILE_DEV_DEBUG: line-tables-only`** in the workflow env; `Cargo.toml` profiles stay as they are.
- **Pull requests skip jobs whose inputs they do not change** (issue `@ci-skip-unaffected`). A `changes` job classifies the changed paths and the jobs read its outputs in a job-level `if`; the `ci` job accepts a skip only when `changes` asked for it. Workflow-level `paths:` must not replace it: a run that never starts reports no `ci` check and blocks the merge. Pushes to `main` run everything.
- **Dependabot groups** all updates of an ecosystem into one weekly pull request.
