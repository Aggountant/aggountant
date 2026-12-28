# Back up and restore your books

Git does not hold your voucher database, archived attachments or the full
record of filings sent to authorities. A backup is an ordinary copy of the
whole company home. aggountant has
[no general backup command](../reference/status.md#company-home-and-setup): the
only backup the program makes itself is the whole-home copy that
`aggountant home migrate --apply` takes and verifies before migrating the
database. Its path is printed in the output.

## Before you start

- Before copying or moving the home, wait for running aggountant commands to
  finish. Make sure the agent and any other programs leave the home alone
  until the copy or move is complete. Otherwise you can end up with files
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
     `integration/outbox/` records what aggountant tried to send and any
     answers it received.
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

   You can also use the backup taken by `aggountant home migrate --apply`: it
   covers the whole home, and the databases are copied with SQLite's backup
   API, so uncheckpointed WAL content is included. The command verifies the
   copy before migrating the database and reports its path. By default the
   copy is written next to the home; `--backup-dir` selects another directory
   outside the home.

2. **Keep secrets and separate source material out of the home copy.** Back
   up credential files, certificates and private keys separately and
   securely. The copy includes the filing profiles but not the credential
   files. The path to the Vero credential file is in the machine's own
   configuration file, which is not in the home. `aggountant config path`
   prints where it is. Do not bring raw email or raw service responses into
   the home just to back them up. Voucher attachments archived in the home
   do belong in the copy; back up any material you need that is kept outside
   it separately, such as filing receipts and the
   [old system's archive](../start/move-from-another-program.md).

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
   the separate credential files before resuming filing. On a new machine,
   [set up the Vero credential file again](set-up-vero-api.md).
3. **Ask the agent to check the voucher chain and the periods.** Compare
   the last voucher number and the period states with what you expect. If
   needed, record missing transactions again from the
   [receipts](record-receipts.md) and [bank statements](import-bank-statement.md).
   If the restored home is an older database format than the installed
   program, commands stop with `STORE_MIGRATION_REQUIRED`: run
   `aggountant home migrate --dry-run` and then `aggountant home migrate --apply`, which backs up the restored home and migrates it. To use the copy
   with an older program, install the version that wrote the home.
4. **Check filing outcomes before approving, resuming or starting any
   filing.** Ask the agent to list open runs. If the restored home records
   an interrupted send or a send with no known outcome,
   [check that attempt with the authority](../troubleshooting.md#the-outcome-of-a-filing-is-uncertain)
   rather than starting it again.

   If a filing might have been sent after the copy was taken, check the
   affected periods and reports against the newer home, receipts and the
   authority's service (such as OmaVero or Tulorekisteri). This applies even
   if the restored run still shows an approval request. Do not approve it
   just because the copy is still waiting for approval. `file-vat status`
   can report `not_filed` from an old copy without asking the authority.

   Before sending, direct VAT filing reads the period status again. It
   refuses to send a first return if one is already visible. For a replacement,
   the status and the return in force must still match the preview. This is
   not a guarantee against sending twice: processing
   takes time, and returns usually show in OmaVero about half a day later.
   How long the API status service itself can lag has not been tested.
   If the original may have filed, do not approve in the restored copy.
   Check OmaVero first and allow for the delay. Do not send as a test. If
   the return was received or the outcome is still uncertain, do not resend.

   Use the newest intact backup with the delivery records if you have one.
   If no copy has those records, aggountant cannot recreate them from the
   older copy. Keep filing paused for the affected reports until you have
   settled any uncertainty with the authority and brought the records up to
   date with your bookkeeper.

<details>
<summary>Commands the agent runs</summary>

```sh
aggountant config show
aggountant voucher verify
aggountant period show --period 2026-03
aggountant run list --open
aggountant file-vat status --period 2026-03
aggountant home migrate --dry-run
aggountant home migrate --apply
```
</details>

## Done when

`aggountant voucher verify` replies, for example:

```
chain ok — 42 live vouchers, 42 entries in the chain, head #42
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
