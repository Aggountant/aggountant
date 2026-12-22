# Result: check VAT status before dispatch

Initial approval and crash resume share the first-dispatch guard. After approval and local checks, it reads `GetVATPeriods` once; a replacement also reads `GetFiledVATReturn` once and compares the answer to the return in the preview. Neither read retries under the broker's retry policy. The existing request timeout is unchanged. No filing execution marker or outbox intent is written unless the checks pass. An already-attempted run still uses reconciliation or replays its stored receipt locally.

The scripted CLI regression copies a sealed company home with its approval gate open, files from the original, then has the same scripted authority report `Filed` to the copy. The copy sends nothing, records no attempt, and can reject the run without Vero credentials. Another CLI test supplies a timeout followed by a healthy response: the first approval stops after the timeout, and an explicit second call with the same run ID succeeds. A replacement whose authority return has a different submission date is refused. Process coverage includes approved-but-not-dispatched crash resume and an mTLS mock assertion that the first filing makes exactly the preview status read, one pre-dispatch status read, and one submit, in that order. No live authority calls were made.

`scripts/ci-local.sh` passed: formatting, clippy, cargo-deny, stable and Rust 1.89 workspace builds and tests, and the user-guide check. The focused review found no confirmed data-integrity defect; its CLI recovery guidance finding was addressed in both guide languages. See `review.md` and `assessment.md`.

## Back-up and restore guide handoff

The back-up and restore pages are unchanged here. Add these sentences after the warning about `file-vat status` reading only the restored records. Keep the existing instruction to check the newer home, receipts and the authority before approving.

**EN — `docs/user/en/tasks/back-up-and-restore.md`**

> Before its first send, direct VAT filing checks the Tax Administration again and refuses to send if the first return is already visible or the return to be replaced no longer matches the preview. A filing sent moments ago may not yet be visible in the Tax Administration's status service.

**FI — `docs/user/fi/tasks/back-up-and-restore.md`**

> Ennen ensimmäistä lähetystä ohjelma tarkistaa tilanteen vielä Verohallinnolta eikä lähetä, jos ensimmäinen ilmoitus jo näkyy tai korvattava ilmoitus ei enää vastaa esikatselua. Juuri lähetetty ilmoitus ei välttämättä vielä näy Verohallinnon tilapalvelussa.

## Employer and wage reports

Both have the same local stale-state gap: aggountant makes a submission request if the restored records contain no dispatch and its local checks pass. Neither path checks what the Incomes Register already has before dispatch. This is a code-path finding, not evidence that the register accepts a duplicate.

- **Employer's separate report:** `plan_employer_report` in `crates/process/src/file_employer_report.rs` derives the preview from local report and transcript records. `submit_employer_report` rebuilds it, checks the approved hash and the 24-hour timestamp window, and checks for a locally dispatched run before `broker.submit`. The preview alone does not leave an open durable gate, but a home restored to before the original submit can still pass those checks with a valid preview. `reconcile_employer_report` uses the signed status query only once the local month has an in-doubt run. `EmployerSeparateReport::delivery_id` in `crates/domain/src/payroll.rs` depends on the report and timestamp, so a fresh preview can already mean a different delivery reference for the same month.
- **Wage report:** `start_wage` in `crates/process/src/file_wage.rs` persists the preview gate. `approve_wage` rebinds the record and checks the local journal for prior execution, then calls `broker.submit` without a status query. A copy made while the gate is open lacks the later execution event and outbox row. `WageReport::delivery_id` in `crates/domain/src/wage_report.rs` is deterministic for the report identity, and `reconcile_wage` won't query that reference without a recorded execution. The existing `GetDeliveryDataStatus` operation in `crates/broker/src/tulorekisteri_xml.rs` keys the query by a delivery reference, not a search across equivalent manually filed reports. A repeat can therefore reach the register; the same reference does not establish that a manual report exists or that the register would accept a duplicate.

## Decisions for later review

- Leave a failed pre-dispatch check at `Planned`. The original approval stays in the journal: retrying does not duplicate it, and withdrawing it is local and terminal. A normal rejection after a filing attempt is still handled through the existing reconciliation path.
- Reuse the preview's period rule and the stored processed-return snapshot; do not infer replacement identity from amounts alone. A changed answer, including a changed submission date with equal amounts, needs a new review. Preserve existing preview retries, but disable retries for these pre-dispatch reads only.
- The check is not an authority-side reservation. A filing sent just before it can still be invisible; after restoration, cross-check the original delivery records and OmaVero rather than treating a missing status as proof that no filing arrived.
