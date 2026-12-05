# Result: cli-version-command

`aggountant version` shows which build is running, with no company home:

```sh
aggountant version
aggountant version --json
aggountant --version        # the same command
```

`--json` returns `schema_version`, `supported_schemas`, `version`, `commit`
(full 40-hex SHA or `null`), `dirty`, `build_provenance` (`kind`, `note`),
`software_version` (the raw `git describe` value that sealing records),
`store_schema_versions` (`fiscal`, `pii`) and the bundled skills
(`skill_count`, `skills: [{name, cli_version, schema_version}]`).

## Decisions

- **The commit comes from the existing stamp.** The brief named
  `AGGOUNTANT_GIT_COMMIT`, but that is a runtime environment variable read
  by `crates/process`, not something the build embeds. The build embeds
  `AGGOUNTANT_SOFTWARE_VERSION` (`git describe --always --dirty --long
  --abbrev=40`), so the SHA is parsed out of it and `dirty` reported
  beside it.
- **A leading `--version` is the `version` command** (canon §10: byte
  identical in text and JSON). Its first text line is still
  `aggountant X.Y.Z`, so a reader of the old clap line keeps working; the
  commit and schema lines follow. clap's `--version` remains for other
  positions.
- No store migration.

## Verification

`scripts/ci-local.sh` (fmt, clippy, deny, stable and MSRV 1.89 build and
test, user guide and practice month) passed. New tests:
`crates/cli/tests/version_cli.rs` and the parser tests in
`crates/cli/src/version.rs`.
