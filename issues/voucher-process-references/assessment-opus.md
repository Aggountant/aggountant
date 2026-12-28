# Assessment — voucher-process-references (R5) independent review

- **Source review:** `issues/voucher-process-references/review-opus.md`
- **Head assessed:** `f3731f2`; findings fixed in `a47043a`.
- **Generated:** 2026-12-28T17:50:00Z

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| V1 | The verifier judged past year definitions by today's active quarters | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| V2 | A repeated capture run with an obligation could never succeed | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| V3 | The verifier trusted the seal's own list of required periods | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| V4 | A missing payroll dependency passed verification | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| V5 | Hunting a matched transaction again erased its match record | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| V6 | Gate-off homes got a changed intake format | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |

FIX: 6   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- V1: Confirmed in year-definition replay; it now uses the header-bound period states. Test `two_non_calendar_definitions_then_a_calendar_quarter_close_still_verify`.
- V2: Confirmed in natural-key reuse; adoption records missing dependencies and pending effect atomically via `process.adopt`, and refusal names the recorded run. Tested by the reuse adoption and repeated hunt cases.
- V3: Confirmed in year-transition replay and writer; both derive the year coverage from calendar and periods, and replay requires exact equality and sealed membership.
- V4: Confirmed in create replay; expected `hourly-pay:` payroll dependencies are compared exactly.
- V5: Confirmed in `Intake::upsert`/`mark_discarded`; matched records stay matched. Test `rehunting_a_matched_receipt_and_discarding_keeps_the_match_record`.
- V6: Confirmed in serialization; `matched_voucher` is skipped when absent. Test `gate_off_intake_json_keeps_its_old_shape`.
