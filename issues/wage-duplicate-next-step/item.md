---
created: 2026-12-29
updated: 2026-12-29
type: bug
status: open
priority: normal
lane: wage-reporting
preparation: ready
---

# A wage report already on file can leave the user circling in reconcile

_Source: review of PR #49, 2026-12-29_

From the review of PR #49. None of these can send twice; each leaves the user without a clear way forward.

- When send and status both answer status 4 with `RDV0031` on one item and another error on a second, the run is `outcome_unknown` with `next_command: file-wage reconcile`, and every reconcile answers "status not definitive". `complete-manual` works but is not named, unlike on the employer report path.
- The creation time is matched exactly. If the register drops fractions of a second, every timeout ends in the manual path. This has not been seen against the real interface.
- `WAGE_DELIVERY_UNVERIFIED` is missing from `error-codes.md`, and the `tulorekisteri` skill names only the employer report's outcome `report_already_on_file`.
- The wage view shows `effects[0].status: "rejected"` beside `outcome.state: "outcome_unknown"`; an agent that reads `status` alone sees a rejection.

## Acceptance criteria

- [ ] The mixed answer names the e-service check and `file-wage complete-manual` as the next step, and a test covers it.
- [ ] The guide or skill recommends whole seconds in `--timestamp`, with the reason.
- [ ] `error-codes.md` (en and fi) has `WAGE_DELIVERY_UNVERIFIED`, and the skill names the wage outcome.
- [ ] The wage view does not call an uncertain delivery rejected.
