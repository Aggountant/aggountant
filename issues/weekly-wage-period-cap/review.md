# Focused review: weekly wage period cap

Reviewed implementation `85989b2` against its parent `961b261`. The task brief
calls for one focused review on the payroll figure boundary. One finder was
called with GPT-6.3 Astra (`gpt-6-astra`) through the review-quality wrapper;
no verifier was called because local checks settled both candidates.

| Role | Model | Call ID | Coverage |
| --- | --- | --- | --- |
| Finder | `gpt-6-astra` | `9079ad32681b4b03adabaecf0f5007b8` | Inspected the HEAD files and the issue; could not retrieve the base-to-HEAD diff with read-only tools |

The finder asked for `git diff 961b261 85989b2` as a context request. The host
checked both candidates against that diff, the source and focused tests. Model
performance was recorded as receipt
`2026-12-28-llm-review-weekly-wage-period-cap` for the one call.

## F1 — Must fix: whole-week ceiling rejects fully earned boundary weeks

Location: `crates/domain/src/hourly_pay.rs:493` at the reviewed snapshot.

Claim: `ceil((end - start) / 7)` assumes seven calendar days between completed
workweeks, while the input contract allows all agreed hours of a week inside
the period without all seven days. A worker with agreed shifts on December
3–4 and December 7–8 in `2026-12-03..2026-12-08` can complete two weeks, but
the whole-week budget was `ceil(5 / 7) = 1` and refused `weeks: "2"`.

Local confirmation: the reviewed `week_caps` returned `(1, 2)` for that
period, so the second week was refused. The fix uses the existing
schedule-independent week-slot ceiling for whole weeks too, keeping the
explicit one-day refusal for whole weeks while allowing one partial week on a
single day. The regression now covers the December 3–8 two-week case and the
one-day whole-week refusal. Applied in `fb354fe`.

## F2 — Should fix: prose defines whole and split weeks by worked hours

Locations: `docs/user/en/tasks/compute-hourly-pay.md`,
`docs/user/fi/tasks/compute-hourly-pay.md`, `crates/cli/src/input_help.rs`
and `skills/tuntipalkka/SKILL.md` at the reviewed snapshot.

Claim: the guide, help and skill distinguished paid absence from actually
worked hours for `hours`, but then defined a whole week and the month
allocation of a split week using hours "worked". An agent following that
literally would treat a paid sick week as partial and pass `hours` equal to
`agreed_hours`, which the command refuses, and could allocate absence hours to
the wrong month.

Local confirmation: read the four artifacts and the partial-week validation in
`crates/domain/src/hourly_pay.rs`. All four now say hours payable, including
paid absence, for whole weeks and split weeks, and assign absence hours to the
month containing the absence dates. Applied in `fb354fe`.

## Dropped candidates

None. The finder raised no style, praise or speculative candidates.

## Coverage and residual risk

The host read the full diff for both commits, `crates/domain/src/hourly_pay.rs`,
the bilingual guide pages, the English and Finnish help text, the bundled skill
and the new domain and CLI tests. Focused tests passed before and after the
fixes, and the full local CI gate passed on stable and Rust 1.89.0 with the
bilingual guide check and practice month. The review did not recheck the
unchanged rate editions, voucher construction, natural keys, live authorities
or real company homes, none of which this slice changes.
