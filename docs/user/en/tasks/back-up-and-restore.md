# Back up and restore your books

Git does not hold your voucher database, archived attachments or the full
record of filings sent to authorities. A backup is an ordinary copy of the
whole company home. aggountant has
[no backup command](../reference/status.md#company-home-and-setup).

## Before you start

- Make sure no aggountant command or other program writes to the home during
  the copy. Wait for running commands to finish and ask the agent not to
  start any until the copy is complete. Otherwise you can end up with files
  from different points in the same operation.
- Keep the copy somewhere other than where the home is, for example on an
  external disk or in encrypted cloud storage that only you can access.

## Make a backup

Take a copy at least after every month close, after every filing attempt
(even if there was no answer), when an uncertain outcome has been resolved,
and [before every upgrade](upgrade.md).

1. **Copy the whole home directory into a new folder**, including hidden
   files and files excluded from git. A git clone or a copy of just the
   voucher database is not enough. Check that the copy includes the
   following if they exist in the home:

   - `fiscal.sqlite`, `masterdata/pii.sqlite` and
     `integration/outbox/outbox.db`. For each database, also copy any
     `-wal` and `-shm` files and other SQLite sidecar files next to it.
     `integration/outbox/` records what was sent and what answer came back,
     if any.
   - `artifacts/` (archived receipts, invoices and bank statements),
     `intake/` (proposed matches and expense claim drafts), and `archive/`
     (closed-year archive).
   - All of `process/` (run journals, run state and obligations) and the
     rest of `integration/` (such as the last transaction fetched). The
     delivery history is not a substitute for the run records.
   - The chart of accounts, company knowledge and instructions, and
     settings, including `masterdata/reference/`, `knowledge/`,
     `masterdata/tax-payments.json`, `vero-filing.json` and `.aggountant/`
     with the Tulorekisteri (Incomes Register) profile. Include uncommitted
     changes and `.git/` if the home is a git repository.

2. **Keep secrets and separate source material out of the home copy.** Back
   up credential files, certificates and private keys separately and
   securely. The copy includes the filing profiles but not the credential
   files they point to. Do not bring raw email or raw service responses into
   the home just to back them up. Voucher attachments archived in the home
   do belong in the copy; back up any material you need that is kept outside
   it separately, such as the [old system's archive](../start/move-from-another-program.md).

3. **Keep the copies** for the Accounting Act's
   [retention period](../start/move-from-another-program.md#what-to-collect):
   at least 10 years for the financial statements and the books, and at
   least six years for the vouchers. The copy contains personal data, so keep
   it for your own use only.

## Restore a backup

1. **Pause filing and set the current home aside.** Even if damaged, keep
   it: it may have newer delivery records or receipts from an authority.
2. **Copy the backup into an empty destination.** Do not mix databases and
   run files from different copies. If the path has changed, check with the
   agent that commands use the restored home. Also check the references to
   the separate credential files before resuming filing.
3. **Ask the agent to check the voucher chain and the periods.** Compare
   the last voucher number and the period states with what you expect. If
   needed, record missing transactions again from the
   [receipts](record-receipts.md) and [bank statements](import-bank-statement.md).
4. **Check filing outcomes before sending anything.** If the restored home
   has a pending send, resolve that attempt rather than starting a new filing
   for it (see the instructions for [VAT](file-vat-direct.md#if-something-goes-wrong)
   and the [Incomes Register](report-travel-allowances.md#make-a-report)).
   If any filings might have been sent after the copy was taken,
   check the affected periods and reports against the newer home, receipts
   and the authority's service (such as OmaVero or Tulorekisteri).
   `not_filed` in an old copy can mean only that the send was not recorded
   there. Do not submit to check, or assume a filing did not arrive just
   because it is not visible yet. If it was received or the outcome is still
   uncertain, do not resend. Use the newest intact backup that contains the
   delivery records if you have one. Otherwise, settle any uncertainty with
   the authority and work with your bookkeeper to bring the records up to
   date before resuming filing.

<details>
<summary>Commands the agent runs</summary>

```sh
aggountant config show
aggountant voucher verify
aggountant period show --period 2026-03
```
</details>

## Done when

`aggountant voucher verify` replies, for example:

```
chain ok — 42 vouchers, head #42
```

A valid voucher chain does not tell you what reached an authority. Resume
filing only after you have resolved earlier sends and the restored home
reflects them.

## If something goes wrong

- If [the chain check fails](../troubleshooting.md#the-chain-check-fails)
  even after restoring, try an older copy. Check for filings from the time
  of that copy onward.

## See also

- [The company home: what is stored where](../concepts/company-home.md)
- [Upgrade aggountant](upgrade.md)
