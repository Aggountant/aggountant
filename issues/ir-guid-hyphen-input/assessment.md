# Assessment of the ir-guid-hyphen-input review

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Legacy evidence in another case escaped duplicate detection | CONFIRMED | RARE | NEUTRAL | MINOR | HIGH | FIX (confirmed data-integrity; cheap) — applied |

FIX: 1   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1: needs an e-service correction recorded by an earlier build with a
  reference typed in upper case, a later correction, and the first evidence
  given again without a version. Rare, but the result would be silently wrong
  evidence (superseded correction shown as current), which is never filtered
  out. Fixed with a scan of the held filings using the same case-insensitive
  comparison as everywhere else; tested with A written exactly as the earlier
  build wrote it. No follow-up issue.

The verifier's observation (upper-case held references are sent verbatim) is
not a defect of this slice: those bytes are unchanged, as the issue requires
for earlier evidence.

## Simplicity

- Reused: `ir_reference` stays the one check for recorded and received
  references; the new `parse_ir_reference` beside it is the one input parser,
  and `EmployerReportReceipt::given_in_e_service` is the one place the
  correction and employer-report entry points normalise a receipt (the travel
  report's `complete_wage_manual` takes two strings and calls the parser
  directly). `same_ir_reference` is the one comparison rule.
- Repetition removed: the three copies of "32 hex, optional delivery, version
  not zero" validation became one function; the action → filing-kind mapping
  became one `From` impl used twice.
- Left out on purpose: a store migration (stored references keep their case;
  comparisons tolerate it), a newtype for references across the crates
  (would touch every stored struct and serialisation for no behaviour gain
  here), normalising in clap (the process layer is where all three commands
  meet and where the existing error codes live), braces/URN GUID forms (the
  e-service does not show them).
