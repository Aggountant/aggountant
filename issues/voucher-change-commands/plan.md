# Plan — voucher change commands on a trial home (R7)

This slice exposes the editable-voucher journal to a person and their agent on a
home explicitly created as a **trial**. It adds no conversion of an existing
home and changes nothing on a home without the trial marker. The commands share
one shape: reads take a voucher by its number (or ID when history is needed),
writes take the exact snapshot the user looked at, every write is first shown as
a dry run, and the apply repeats the same check under the writer lock.

## The transcript the trial is judged by

The practice script `docs/user/practice/run-trial-practice-month.sh` builds a
throwaway trial home for Esimerkki Oy and runs the cases below against the
built binary. The transcript below is the one the three readers should see:
commands, dry-run output and messages. A voucher is spoken of by its number;
IDs and hashes appear only where a decision needs them.

### 1. A trial home

```sh
aggountant --home "$TRIAL" init --trial
```

```
initialized /…/trial as a trial home (editable voucher journal; not for real books) — chart_version fi-general-2026@…, 98 accounts
trial home: this change is recorded only in the trial voucher journal.
```

The marker is written into the home (`trial.json`). `aggountant --home "$TRIAL"
init` without `--trial` is unchanged and refuses an existing home. A home
created normally cannot be opened as a trial, and a trial home cannot be
converted. Every write into a trial home carries `"trial": true` in `--json`
and a last line `trial home: …` in text output.

### 2. A realistic month

The script records the practice material: the Pilvipalvelu Oy invoice
(124.00 €, VAT 25.20 €), the bank statement (two booked rows: the invoice
payment 124.00 € and the share subscription 2 500.00 €), and the
Toimistotarvike Oy receipt (31.00 €). It uses the existing commands:

```sh
aggountant --home "$TRIAL" artifact attach --file lasku-pilvipalvelu-2026-03.txt
aggountant --home "$TRIAL" capture-receipt record --dry-run < invoice.json
aggountant --home "$TRIAL" capture-receipt record --approved-preparation-hash "$H" < invoice.json
aggountant --home "$TRIAL" import camt parse --file tiliote-2026-03.xml
aggountant --home "$TRIAL" import camt seal --dry-run < assignments.json
aggountant --home "$TRIAL" import camt seal --approved-preparation-hash "$B" < assignments.json
```

The invoice is first booked to the wrong account on purpose (7700 instead of
7690), so that the first case has something to correct:

```
sealed receipt voucher #1 (replayed=false)
parsed "FI2112345600000785" — 2 transactions
sealed 2 new vouchers from FI2112345600000785, 0 transactions already in the books (attachment …)
```

The second receipt (31.00 €) is first booked without VAT, and is the wrong-VAT
case. The month also has a payroll summary voucher #4 for two people, and a
second copy of the invoice (#3) captured under another source key, to be voided
as a duplicate.

### 3. Reading the books

```sh
aggountant --home "$TRIAL" voucher show 1
```

```
voucher #1 — live, version 1
2026-03-11  Pilvipalvelu Oy, palvelinvuokra maaliskuu 2026
  7700 Toimistokulut                        debit   98.80 EUR
  1763 Arvonlisäverosaaminen                debit   25.20 EUR
  2700 Ostovelat                            credit 124.00 EUR
```

`voucher show --json` also returns the exact snapshot (`id`, `version`,
`content_hash`) and document history; the human view speaks of the number.
`voucher show` also accepts an ID or an unambiguous `v-` prefix when the old
entry or a reversal must be inspected.

```sh
aggountant --home "$TRIAL" voucher numbers
```

```
number  state    voucher
1       live     #1
2       live     #2
3       live     #3
4       live     #4
```

After a void or a replacement the retired number stays in the register with
when, why, by whom and what replaced it; numbers are never re-used.

### 4. Wrong account: change content (edit)

```sh
aggountant --home "$TRIAL" voucher change --dry-run < edit-account.json
```

`edit-account.json` is short: the action, the reason, the snapshot read from
`voucher show --json`, and the corrected draft.

```
dry run: edit voucher #1 — nothing written
change_hash 4c1f0e9a…
before:
  #1 live v1 (2026-03-11) Pilvipalvelu Oy, palvelinvuokra maaliskuu 2026
    7700 Toimistokulut                        debit   98.80 EUR
    1763 Arvonlisäverosaaminen                debit   25.20 EUR
    2700 Ostovelat                            credit 124.00 EUR
after:
  #1 live v1 (2026-03-11) Pilvipalvelu Oy, palvelinvuokra maaliskuu 2026
    7690 Atk-laite- ja ohjelmistokulut        debit   98.80 EUR
    1763 Arvonlisäverosaaminen                debit   25.20 EUR
    2700 Ostovelat                            credit 124.00 EUR
VAT return 2026-03: unchanged (sales 0.00, purchase 50.40, net -50.40)
result of month 2026-03: unchanged (-3228.60)
dependencies: none
apply with: aggountant --home "$TRIAL" voucher change --approved-change-hash 4c1f0e9a… < edit-account.json
```

```sh
aggountant --home "$TRIAL" voucher change --approved-change-hash 4c1f0e9a… < edit-account.json
```

```
applied edit in changeset 1: retired #1 v2, created #1 live v1
change_hash 4c1f0e9a… (replayed=false)
trial home: this change is recorded only in the trial voucher journal.
```

Repeating the exact apply returns the first result:
`already applied edit in changeset 1 (replayed=true)`. A change prepared from
an old view names what is current instead:

```
STALE_BASE_VERSION: voucher … is no longer the current live snapshot: the slot is at #1 <current id> version 1 content hash <current hash>; run `voucher show 1 --json` for the current snapshot before preparing the change
```

### 5. Wrong VAT: change VAT treatment (edit)

The same command changes #2 from no VAT to a domestic purchase with 25.5% VAT:

```
dry run: edit voucher #2 — nothing written
change_hash 9a72…
before:
  #2 live v1 (2026-03-22) Toimistotarvike Oy, tulostinpaperi ja kirjekuoret
    7700 Toimistokulut                        debit   31.00 EUR
    2740 Muut lyhytaikaiset velat             credit  31.00 EUR
after:
  #2 live v1 (2026-03-22) Toimistotarvike Oy, tulostinpaperi ja kirjekuoret
    7700 Toimistokulut                        debit   24.70 EUR
    1763 Arvonlisäverosaaminen                debit    6.30 EUR
    2740 Muut lyhytaikaiset velat             credit  31.00 EUR
VAT return 2026-03: purchase 50.40 -> 56.70, net -50.40 -> -56.70
  field 307 50.40 -> 56.70
  field 308 -50.40 -> -56.70
result of month 2026-03: -3228.60 -> -3222.30
dependencies: none
apply with: aggountant --home "$TRIAL" voucher change --approved-change-hash 9a72… < edit-vat.json
```

### 6. Duplicate invoice: void

Voucher #3 is the second capture of the same invoice. Its document is its own;
voiding it takes the exact snapshot and a reason.

```
dry run: void voucher #3 — nothing written
change_hash 5d30…
before:
  #3 live v1 (2026-03-11) Pilvipalvelu Oy, palvelinvuokra maaliskuu 2026
    7690 Atk-laite- ja ohjelmistokulut        debit   98.80 EUR
    1763 Arvonlisäverosaaminen                debit   25.20 EUR
    2700 Ostovelat                            credit 124.00 EUR
after:
  (none; #3 retired)
VAT return 2026-03: purchase 56.70 -> 31.50, net -56.70 -> -31.50
  field 307 56.70 -> 31.50
  field 308 -56.70 -> -31.50
result of month 2026-03: -3222.30 -> -3123.50
dependencies: none
apply with: aggountant --home "$TRIAL" voucher change --approved-change-hash 5d30… < void-3.json
```

If an open obligation or a matched receipt protects the voucher, the dry run
does not hide it:

```
dry run: void voucher #3 — needs a statement before it can change (nothing written)
dependencies:
  obligation: obligation obl-… (receipt …, period 2026-03)
  add "obligation": {"action":"settle","reason":"…"} to state that the debt ends with the voucher
apply: not ready — nothing was written
```

With that statement in the JSON the same dry run shows the before/after and
the effect, and the apply releases the obligation in the same changeset. A
change to the amount or counterparty of a voucher with an open obligation asks
the same way (`follow` or `settle` with a reason); a split or merge names the
part that carries a matched receipt or obligation.

### 7. Payroll summary split by person, and two vouchers merged

Voucher #4 is the two-person payroll summary. Splitting it into the two people
names which part keeps number 4 (the first); the second part gets the next
number.

```
dry run: split voucher #4 — nothing written
change_hash 7e41…
before:
  #4 live v1 (2026-03-31) Palkkasumma maaliskuu 2026
    5100 Toimihenkilöpalkat                  debit  3000.00 EUR
    2790 Palkkavelat                          credit 3000.00 EUR
after:
  #4 live v1 (2026-03-31) Palkka: Maija Meikäläinen
    5100 Toimihenkilöpalkat                  debit  1800.00 EUR
    2790 Palkkavelat                          credit 1800.00 EUR
  #7 live v1 (2026-03-31) Palkka: Pekka Malli
    5100 Toimihenkilöpalkat                  debit  1200.00 EUR
    2790 Palkkavelat                          credit 1200.00 EUR
VAT return 2026-03: unchanged (sales 0.00, purchase 31.50, net -31.50)
result of month 2026-03: unchanged (-3123.50)
dependencies: none
apply with: aggountant --home "$TRIAL" voucher change --approved-change-hash 7e41… < split-payroll.json
```

Merging the two parts back names #4 as the survivor; #7's number stays in the
register as absorbed history.

```
dry run: merge voucher #4 live v1, #7 live v1 — nothing written
change_hash 1b90…
before:
  #4 live v1 (2026-03-31) Palkka: Maija Meikäläinen
    5100 Toimihenkilöpalkat                  debit  1800.00 EUR
    2790 Palkkavelat                          credit 1800.00 EUR
  #7 live v1 (2026-03-31) Palkka: Pekka Malli
    5100 Toimihenkilöpalkat                  debit  1200.00 EUR
    2790 Palkkavelat                          credit 1200.00 EUR
after:
  #4 live v1 (2026-03-31) Palkkasumma maaliskuu 2026
    5100 Toimihenkilöpalkat                  debit  3000.00 EUR
    2790 Palkkavelat                          credit 3000.00 EUR
VAT return 2026-03: unchanged (sales 0.00, purchase 31.50, net -31.50)
result of month 2026-03: unchanged (-3123.50)
dependencies: none
apply with: aggountant --home "$TRIAL" voucher change --approved-change-hash 1b90… < merge-payroll.json
```

### 8. Reading history, changes and the number register

```sh
aggountant --home "$TRIAL" voucher history 2
```

```
voucher #2 history
changeset 2  2026-…  agent agent  "wrong VAT treatment"
  retire #2 live v1 -> void v2
  create #2 live v1 (replacement in the same slot)
```

Every history step names who (actor and principal), when, why, and the exact
before and after entry state. `voucher changes` lists changesets and `voucher
changes <seq>` shows one with its operations; `voucher numbers` lists every
number and explains each retired number.

### 9. Undo of each change

```sh
aggountant --home "$TRIAL" voucher change --dry-run < undo-merge.json
```

where `undo-merge.json` names the changeset (`{"action":"undo","changeset":10,
"reason":"merge was not wanted"}`). The dry run shows the current #4 and the
two restored people; apply creates a fresh changeset that reverses #4 and
recreates #4 and #7 with their original slots and numbers. Nested undo then
undoes the split, then the void, then the VAT edit, then the account edit — each
one a new changeset, never a deleted one. The script then makes the intended
corrections again under fresh request ids, closes the month, and an edit of the
closed month is refused:

```
PERIOD_SEALED: period 2026-03 is Sealed; corrections go to the next open period
```

### 10. The month still reads correctly

After every change the script checks the four outputs on the trial home: the
daybook (`voucher list` / `export journal`), the monthly report
(`report statements`), the VAT preview (`file-vat preview`) and the hledger
export (`export journal`). Each shows every live voucher exactly once, with
its own number; retired numbers appear only in the number register. If a change
does not move the month's result or VAT figures, the dry run says "unchanged";
otherwise it shows the before and after figures.

At the end of the script the month's result is -3123.50 EUR, assets and
equity/liabilities 2407.50 EUR, and the VAT preview shows field 307 31.50 and
field 308 -31.50.

A command that is not available on the trial model is refused by name and
says what is available instead; in particular nothing that could send to an
authority runs from a trial home:

```
TRIAL_UNSUPPORTED: file-vat start is not available in a trial home: nothing is sent to an authority from a trial home. Use `file-vat preview` to see the figures.
```

## Commands added

* `aggountant init --trial` creates a trial home with the editable-voucher
  journal and writes `trial.json`; plain `init` is unchanged.
* `aggountant voucher change [--dry-run | --approved-change-hash H]` reads one
  small JSON document (`action`: `edit`, `split`, `merge`, `void`, `undo`,
  `rebook`, `evidence`; target snapshot(s); `reason`; optional dependency
  statements). Dry run validates under the writer lock without writing and
  reports before/after, VAT and month-result effect and open dependencies;
  apply repeats the check and refuses if the snapshot moved.
* `aggountant voucher history <number-or-id>`, `aggountant voucher changes
  [SEQ]`, `aggountant voucher numbers`, and the trial form of `aggountant
  voucher show <number-or-id>` read the journal: current/historical entries,
  changesets and number register.

## Design notes

* The trial marker is `trial.json` at the home root (`{"schema_version":1,
  "trial":"editable-vouchers"}`). Only `init --trial` writes it. Opening a home
  checks the marker and the fiscal schema together: a trial marker needs the
  journal schema, and a journal schema needs the marker; neither converts the
  other. The gate stays closed for every normal home.
* Every CLI path that opens a trial home uses the journal gate (ledger,
  process engine, reports, export, VAT preview, bank import). Legacy callers of
  `Ledger::seal` are routed through the journal writer when the handle is a
  journal handle, so posting and receipt capture work unchanged on the trial.
* One writer path remains: everything that changes vouchers goes through
  `ledger`'s journal writer with its savepoint, rejection log, sidecar lock and
  checkpoint protocol. Dry run and apply share the same change-building code;
  dry run runs it inside a rolled-back savepoint, records no rejection and
  publishes no checkpoint.
* The dry-run impact is computed from the current live entries and the
  preview's output entries: VAT per affected period with `derive_filing_figures`
  and `compute_derived_vat_filing`, and the month result with
  `compute_statements`. Reports and export keep using the verified mapped
  snapshot; the CLI opens it through the trial-aware opener.
* Authority commands and year-end writes that are not part of the trial are
  refused by name (`TRIAL_UNSUPPORTED`); `file-vat preview` and `close-year
  start --dry-run` run.
