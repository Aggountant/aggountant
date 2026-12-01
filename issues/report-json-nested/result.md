# Result

`report statements --json` without `--output` (or with `--output -`) now puts
a native-json report into the summary as a nested object in `report`; the
escaped string in `content` is gone for that case. HTML to stdout keeps its
exact text in `content`. Text-mode stdout is still the exact document bytes
(byte-identical to the file form), and `--output FILE` writes the same bytes
and returns the same summary as before.

`report statements` is the only `report` subcommand, so nothing else needed
the change.

## Shape

- `crates/cli/src/reports.rs`: `run` takes the global `--json` flag. Text mode
  still needs the exact pretty-printed bytes (re-serialising a `Value` would
  reorder keys, since the workspace's serde_json has no `preserve_order`), so
  the flag picks `report` (object) only for `--json` + native-json + stdout.
- `crates/cli/src/main.rs`: passes `cli.json`.
- The field name `report` instead of an object in `content` was chosen so one
  field never changes type with `--format`.

## Tests

`crates/cli/tests/monthly_reports.rs`: the whole `--json` stdout envelope is
pinned against the file form's report (golden); HTML `--json` keeps `content`
equal to text-mode stdout and has no `report`; the `--output` summary has
neither `content` nor `report`; text mode and `--output -` stay
byte-identical to the file.

## Review

Focused self-review: the change is output shaping only (no bookkeeping,
filing or store change; no migration). `scripts/ci-local.sh` passed.

## Simplicity

Reuses the existing summary object and serialisation; no new abstraction.
The document is serialised twice in the `--json` native case (bytes for the
`bytes` count, `Value` for the object), which keeps one code path for the
byte count.
