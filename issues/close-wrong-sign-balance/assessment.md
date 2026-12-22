# Assessment: close findings

| Review finding | Assessment | Evidence and result |
| --- | --- | --- |
| Provisional balances | Confirmed, fixed | CLI regression: a December invoice is paid once in January while the previous year is open. The movement on 2700 is negative and the opening note is present; no wrong-sign finding is shown and approval succeeds. |
| Long-term receivables excluded | Confirmed, fixed | The tests for a twice-paid invoice also check trade receivables and 1250 at the month and year gates. An accumulated depreciation credit is not flagged. |
| Existing monthly approval compatibility | Confirmed | Regressions cover historical lock-only and pre-finding snapshots. A golden content hash from an earlier build pins successful approval of a finding-free gate. Upgrade checks with builds before the findings and with the advisory version confirm that clean gates still approve; affected gates show the findings and refuse approval, but can be rejected. |

The credit-note test checks that preview and gate agree, the finding is
visible in text and JSON, repeated approval attempts are refused, and VAT
filing still reports the computation failure. Wrong-sign tests verify both
refusals and successful approval on new runs after reclassification. An
existing year-end gate opened by the advisory build shows the same balance
specifications and hash after upgrading, but refuses approval.

Simplicity: the close reuses the filing's VAT-period selection and computation,
and the two gates use the same normal-positive balances and finding rule. The
1250 exception is explicit because the chart has no receivable subtype and its
presentation row is Investments. No chart schema, balance rewrite or second
statement presentation policy was added. The old `warnings` field was only
on this unreleased branch, so the views use `blocking_findings` without an
alias. A finding-free month still serializes to the same snapshot bytes.
