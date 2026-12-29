---
created: 2026-12-28
updated: 2026-12-29
type: bug
reporter: akonan
status: wontfix
priority: normal
closed: 2026-12-29
closed_by: agent
---

# run-payroll approve-run defaults --answer to approve, which always fails

_Source: review of PR #41, 2026-12-28_

## Description

`run-payroll approve-run` exists only to reject a legacy batch that waits at its gate; approval is disabled. The flag still defaults to the answer that cannot work. Verified on `main` at `0e35d95`.

```
$ aggountant run-payroll approve-run --run-id rp-0000-synthetic --json
```

runs as `--answer approve` and is refused: the CLI passes no broker, so an approval ends in the dispatch-disabled error (or in `PAYROLL_RATES` before that). The command's own help says "Reject a legacy batch awaiting approval with `--answer reject`."

## Where

- `crates/cli/src/main.rs:660-667`: `#[arg(long, default_value = "approve")] answer`.
- `crates/cli/src/main.rs:2204-2207`: `answer_run_payroll(run_id, answer, None)`.
- `crates/process/src/run_payroll.rs:479-482`: `approve` requires a broker.

## Impact

Message only; nothing is posted, paid or filed. A user who omits the flag gets a refusal about an approval they did not ask for instead of being told to pass `--answer reject`.

## Suggested fix

Make `--answer` required (a missing flag is then a usage error naming the flag), or accept only `reject`. Do not default to `reject`: a default that ends a run is worse than a usage error.

## Acceptance criteria

- [ ] `run-payroll approve-run` without `--answer` is a usage error that names `--answer reject`.
- [ ] The help text and the guide's legacy-run section match.
- [ ] A test covers the missing flag.

## Resolution

### 2026-12-29T06:14:15Z · @agent

No known home has a legacy run-payroll batch, and the command only rejects them. Reopen if someone has a legacy batch to reject and is misled by the default.
