# Assessment of the cli-version-command review

The review produced no findings, so there is nothing to triage.

FIX: 0   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

No follow-up issue was filed.

## Simplicity

- Reused: the build's existing `SOFTWARE_VERSION` stamp (the same value
  sealing records as provenance) instead of a second build-time variable;
  the migration lists for the store schema versions, through one
  `latest_version` that `migrations::apply` now uses too; the bundled
  `SKILLS` table for the skill entries.
- Repetition left: `cli_version` per skill repeats `CARGO_PKG_VERSION`, as
  `skill list` already does; the canon's skill entry shape asks for it.
  `skill_count` restates `skills.len()` because the issue asks for the count.
- Left out: a shared `version` crate, a `--help --json` surface, and
  routing `--version` in non-leading positions through the subcommand.
