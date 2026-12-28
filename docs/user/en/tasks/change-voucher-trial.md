# Change a voucher in a trial home

This page is about a **trial home** only. In a trial home you can change,
split, merge, void and restore a voucher and attach later evidence to it. A
trial home is for trying the new voucher model, not for real bookkeeping: in a
normal home a mistake is still corrected with a new voucher
([Correct a wrong voucher](correct-voucher.md)).

In a trial home every change keeps the old vouchers and numbers. A change is
recorded as a new change, and it can be undone as a whole with another change.
Nothing can be sent to an authority from a trial home, a normal home cannot be
turned into a trial home, and a trial home cannot be turned into a normal one.

## Before you start

- You have a trial home created with `aggountant init --trial`. Plain `init`
  does not create a trial home.
- You know which voucher is wrong. If you do not know its number, the agent
  finds it by its date, amount or attachment.
- Ordinary monthly work runs in a trial home: posting, receipts, bank
  statement import, obligations, payroll computation, closing a month, VAT
  preview, the monthly report and the year-end dry run. What is not available
  yet refuses by name.

## How to do it

1. **Ask the agent.**

   > Voucher 3 has the wrong account, it should be 7690. Correct it in the
   > trial home.

2. **The agent looks at the voucher and its history.** `aggountant voucher
   show` shows the current postings and VAT treatment; `aggountant voucher
   history` and `aggountant voucher changes` show the Finnish local time to the
   second, who changed the voucher, why and what changed in the content:
   account, amount, VAT and date. The number names the voucher and its state is
   written in words (`live`, `retired`); the exact version, ID and hash are in
   `--json` output and are needed only when a change is bound to the exact
   version you saw.

3. **The agent makes a dry run.** `aggountant voucher change --dry-run` shows
   before and after, the effect on the VAT return and the month's result, and
   whether the voucher carries an open obligation or a matched receipt. The dry
   run writes nothing. If the change touches a debt, the agent asks whether the
   obligation stays in force or ends with the voucher, and explains the choice.
   If the entry falls in a VAT period already filed, the agent tells you that
   the return will need a replacement return.

4. **Check and approve.** Check that the before and after postings are right,
   that the amount is on the right account and that the change in the VAT
   return and the month's result is what you expected. Approve the dry run's
   `change_hash`. If the books changed after the preview, the apply refuses and
   names the current version.

5. **The agent applies the change.** The apply repeats the same check and
   records the change as a new changeset. Repeating the same request returns
   the first result and makes no new change. A wrong change can be undone as a
   whole with another change; undo never deletes the old change either. Numbers
   stay: an edited voucher keeps its number, and a voided or merged number
   stays in the number register with its explanation. The register shows only
   each number's present state and reason; a retirement that was undone is not
   shown as its state. `aggountant voucher verify` reports the live vouchers
   and the entries in the chain separately.

<details>
<summary>Commands the agent runs</summary>

```sh
aggountant --home ./trial init --trial
aggountant --home ./trial voucher show 3
aggountant --home ./trial voucher history 3
aggountant --home ./trial voucher numbers
aggountant --home ./trial voucher verify
aggountant --home ./trial voucher change --dry-run < change.json
aggountant --home ./trial voucher change --approved-change-hash <hash> < change.json
aggountant --home ./trial voucher changes
aggountant --home ./trial voucher changes 4
aggountant --home ./trial file-vat preview --period 2026-03
aggountant --home ./trial report statements --period 2026-03 --company "Esimerkki Oy"
aggountant --home ./trial export journal --period 2026-03
```

The change shape is in `aggountant voucher change --help`. An ordinary change
is a small JSON document: the action, the reason, the exact version and the new
content; a rarer split, merge, restore or evidence attachment is longer.
</details>

## Done when

- The change appears correctly in the monthly report, VAT preview, daybook and
  hledger export, and each live voucher appears once with its own number.
- `aggountant voucher verify` passes and reports the live vouchers and the
  entries in the chain separately, and `aggountant voucher history` shows who
  changed the voucher, when, why and what changed in the content.
- The number register explains why each retired number is in its present state.

## Limitations

- Changing vouchers is for trial homes only for now; in a normal home a
  correction is recorded as a new voucher. No filing is sent from a trial home
  and no v9-home conversion is available. See
  [What is ready and what is not](../reference/status.md).
- Merging joins only live parts of one document (for example split parts). An
  invoice and its credit note, or two separate receipts, are different
  documents and are not merged; correct or void each in its own document.

## See also

- [Correct a wrong voucher](correct-voucher.md)
- [Sealing and approval](../concepts/sealing-and-approval.md)
- [What is ready and what is not](../reference/status.md)
