# Result: run list fields and --open

`aggountant run list` now gives every Run's state in one call:

```sh
aggountant run list            # table: RUN, WORKFLOW, PERIOD, STATUS, OPEN GATE
aggountant run list --open     # only Runs that have not ended
aggountant --json run list
```

Each `entries[]` object carries `run_id`, `workflow`, `workflow_version`,
`period`, `status` and `open_gate_id` (`null` when no gate is open). The
status is derived by the same code as `run show`. `--open` keeps `running`,
`awaiting_gate`, `needs_attention` and `waiting`, and leaves out
`completed`, `rejected` and `not_filed`. Listing is read-only and reads each
journal once.

## Decisions

- **`runs` keeps the bare ids; the objects are a new `entries` key.**
  Turning `runs` from strings into objects would change a field's type,
  which the AI-first CLI canon counts as breaking. With `entries` beside it
  the change is additive. `--open` filters both.
- **An unreadable Run is listed, not fatal.** A Run whose journal does not
  parse (or a Run directory without a journal) is listed with
  `error: {error_code, message}`, the same error `run show` gives, and no
  derived fields. It counts as open, since nothing shows it ended and it
  needs someone to look at it. Failing the whole list would have taken away
  even the ids the command returned before.
- **`waiting` counts as open.** The brief listed awaiting a gate, running
  and needing attention; a Run parked on a quota wait has not ended either,
  `run resume` drives it on.
- Guide: the upgrade page's check now uses `run list --open`, and the
  command reference mentions listing. No store migration.
