# Assessment: close warnings

| Review finding | Assessment | Evidence and result |
| --- | --- | --- |
| Provisional balance warning | Confirmed, fixed | CLI regression: a December invoice is paid once in January while the previous year is open. The movement on 2700 is negative and the opening note is present; no wrong-sign warning is emitted. |
| Long-term receivables excluded | Confirmed, fixed | The same CLI test that checks a twice-paid invoice now checks both trade receivables and 1250 at the month and year gates. An accumulated depreciation credit is not flagged. |
| Existing monthly approval compatibility | Confirmed, documented | A two-build check opened gates on the previous build. A warning-free gate still approved after upgrading; a gate with newly visible warnings refused stale approval, then approved after rejection and restart. |

The credit-note test checks that the close preview and gate agree, the warning
is visible in text and JSON, approval still succeeds, and the same VAT filing
refusal remains. The duplicate-payment test also approves both gates and checks
that the year warning is confined to the balance-specification gate.

Simplicity: the close reuses the filing's VAT-period selection and computation,
and the two gates use the same normal-positive balances and warning rule. The
1250 exception is explicit because the chart has no receivable subtype and its
presentation row is Investments. No chart schema, balance rewrite or second
statement presentation policy was added.
