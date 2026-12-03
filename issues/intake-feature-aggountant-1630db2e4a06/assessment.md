# Assessment of the run list review

The review produced no findings, so there is nothing to triage.

FIX: 0   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

No follow-up issue was filed.

## Simplicity

- Reused: the journal `fold` and `Fold::status()` that `run show` uses;
  the existing `list()` for the directory scan; `ProcessError::error_code()`
  and its message for unreadable Runs.
- Repetition removed or avoided: no second status derivation; the open
  test is one `RunStatus::is_terminal()` used by `RunListEntry::is_open()`.
- Repetition left: `runs` restates the ids in `entries`, kept so existing
  readers of `runs` (strings) keep working.
- Left out: a `--status <s>` filter (the issue offered it as an
  alternative to `--open`), sorting other than by id, and the authority
  outcome details `run show` adds per effect.
