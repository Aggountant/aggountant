# Review: run list fields and --open

- Skill: `/llm-review`, rigor routine (read-only command; no fiscal write,
  no filing, no migration).
- Finder: `gpt-6-astra` (one call, `--task review`, diff 4f3fd22..8d5ce0b
  with `crates/process/src/{lib,journal,file_vat}.rs` attached).
- Verifier: not called. The finder returned no candidates and the surface
  is not high-risk: listing takes no lease and writes nothing.
- Model calls: 1.

## Findings

No findings.

## Host checks

- Status shares code with `run show`: both fold the journal with `fold`
  and take `Fold::status()`; `run list` uses `Fold::summary()`, which calls
  it. `run show`'s extra steps (`authority_outcomes`, `file_vat_payments`,
  `close_period_view`) touch only effect details and the gate content, not
  the status.
- Read-only: `list_entries` uses `open_journal` and `read_all`; neither
  creates files. The CLI test snapshots every file's bytes and mtime around
  `run list` and finds them unchanged.
- One pass: one journal read per Run, no second open.
- Additive JSON: `runs` stays the array of ids (filtered by `--open` like
  `entries`); the objects are a new `entries` key.
- Unreadable journals are listed with the code and message `run show`
  fails with for the same Run (tested for `JOURNAL_CORRUPT` and a Run
  directory without a journal, `RUN_NOT_FOUND`).

## Dropped candidates

None proposed.

## Coverage and residual risk

Read: the diff, the fold and status derivation, the journal reader, the
file-vat `not_filed` rule, the CLI `run show` path. Tested: an engine test
over every `RunStatus` variant (list and show agree, `--open` semantics),
a CLI test with rejected, completed, awaiting and corrupt Runs, an empty
home. Not covered: timing on a large home was not measured; the cost is one
journal read per Run, the same as the per-Run `run show` calls it replaces.
