# Focused review: payslip document

Base `105269c`; the finder reviewed `4df825e`. The review was routine: the
finder proposed three candidates, each was checked against the code and a
regression test and fixed in `398fd8c`. No independent verifier was called;
nothing was left unresolved at a high-risk boundary after the local checks.
Neither reviewer ran builds or touched a company home.

| Role | Model | Call ID |
| --- | --- | --- |
| Finder | `gpt-6-astra` | `449d8b40169147b7beefdc9eec66f5b1` |

## F1 — Must fix: a grouped IBAN bypassed the private-identifier check

`crates/domain/src/payslip.rs`, `contains_private_identifier`. The check tested
contiguous tokens and let `FI21 1234 5600 0007 85` through, so a space-grouped
account number could reach the footer or calculation output. The fix scans an
IBAN run while allowing whitespace between its groups, including non-breaking
spaces, and checks every IBAN-shaped prefix. Regressions now refuse the grouped
value in `payslip.employer.contact` and in `employee_label` without echoing it.

## F2 — Must fix: income-date deserialization echoed a rejected value

`crates/domain/src/payslip.rs`, `EmployeeInput`. Deserializing employment dates
directly into `Date` forwarded the parser's error text, which included the
rejected value; a misplaced personal identity code could appear in stderr. The
fields now arrive as text and pass through the payslip's own field-named parse,
so `payslip.employee.employment_start` or `employment_end` is refused without
echoing the value, and a localized date is refused by the same name. Regressions
cover a personal identity code in both dates and `1.12.2026` in the start date.

## F3 — Should fix: a conflicting profile's contact could survive an explicit Business ID

`crates/domain/src/payslip.rs`, `resolve_details`, and
`crates/cli/src/payroll.rs`, `home_employer_facts`. When the profiles disagreed
and the caller resolved the conflict by giving one Business ID, the contact was
still picked from the first profile regardless of its ID. A payslip for one
employer could therefore direct questions to another employer's contact. Each
profile now carries its own Business ID and contact; an explicit Business ID
uses only the matching profile's contact, and a missing match requires an
explicit contact. The conflict regression now selects both the Tulorekisteri
and Vero profiles and checks that each payslip uses its own contact.

## Dropped candidates and coverage

No candidate was dropped. The finder read the full diff from `105269c` to
`4df825e` and its new renderer, CLI writer, tests, help, guide, error table,
skill and changelog; the host checked every candidate against the code and
reproduced each with the built binary before the fixes. The visual examples
were inspected separately in the browser at 390 and 1440 px and in print A4;
the finder did not receive screenshots and the review did not cover printer
specifics or Safari or Firefox. No issue was filed.
