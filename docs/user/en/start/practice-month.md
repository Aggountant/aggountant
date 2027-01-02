# Practise your first month

You record the fictional company Esimerkki Oy's March 2026 from start to
finish: you record a purchase invoice, import the bank statement, record a
receipt, look at the month's report, close the month and look at the VAT
return figures. Along the way you see what the agent does on its own, what it
asks you and what you approve. The exercise takes about half an hour.

You practise in a separate practice home that has nothing to do with your
company's real books. A sealed voucher cannot be changed and a closed month
cannot be reopened, so your real books are the wrong place to try them for the
first time. You can delete the whole practice home when you are done.

## Before you start

- [Install aggountant and its skills](install.md).
- Start an agent, for example Claude Code, in a terminal.
- Copy the practice material from [`docs/user/practice/`](../../practice/README.md)
  into a folder of your own, for example `~/aggountant-practice-material/`. You
  can also ask the agent to fetch it from GitHub. The material has three files,
  all in Finnish, as real Finnish material would be:
  - `tiliote-2026-03.xml`: Esimerkki Oy's bank statement for March
  - `lasku-pilvipalvelu-2026-03.txt`: an invoice from Pilvipalvelu Oy for
    server rental
  - `kuitti-toimistotarvike-2026-03.txt`: a receipt for office supplies.

  The invoice and the receipt are text files so that you can read them
  directly. Real receipts are usually PDF files or images, and the agent
  handles them the same way.

The requests to the agent below are examples, and you can say the same thing
in your own words. The agent's replies vary from one run to the next, but
aggountant's own output is the same as on this page.

## 1. Set up a practice home

Tell the agent:

> Set up a practice home in ~/aggountant-practice. This is for practice only:
> use --home ~/aggountant-practice in every command and do not run the company
> setup.

The agent runs `aggountant --home ~/aggountant-practice init`, and aggountant
replies:

```
initialized /…/aggountant-practice — chart_version fi-general-2026@…, 138 accounts
```

The practice home now has the default chart of accounts with 138 accounts and
an empty voucher store. The account names are in Finnish, as in every Finnish
chart of accounts.

`--home` is in every command because it overrides everything else. Even if
you have already set your real books as the default home, the exercise cannot
touch them by accident. If in doubt, ask the agent to run
`aggountant config show`. It tells you which home the program uses and where
that came from.

## 2. Record a purchase invoice

On 11 March, Pilvipalvelu Oy invoiced the server rental for March, €124.00,
and the company paid the invoice from its account on 14 March. So the same
purchase shows on both the invoice and the bank statement, and each is
recorded once: the invoice records the expense and the VAT, the statement row
the payment. Tell the agent:

> Record the invoice lasku-pilvipalvelu-2026-03.txt from the practice
> material. It was paid from the company's account.

The agent archives the invoice and shows aggountant's preview:

| Account | Debit | Credit |
|---|---|---|
| 7690 Atk-laite- ja ohjelmistokulut (IT hardware and software) | €98.80 | |
| 1763 Arvonlisäverosaaminen (VAT receivable) | €25.20 | |
| 2700 Ostovelat (trade payables) | | €124.00 |

The preview does not store anything. The counter-account is trade payables,
not the bank account, because the payment is recorded from the statement in
the next step. The program built the VAT line itself from its VAT rate table
by the invoice date. Check that the amount and date match the invoice and
that the account and VAT treatment are right. When you approve, the agent
seals the voucher exactly like this:

```
sealed receipt voucher #1 (replayed=false)
```

The approval is bound to what you were shown. If the invoice details, the
proposal or the chart of accounts change between the preview and the sealing,
the program refuses and the agent shows a new preview.
[Sealing and approval](../concepts/sealing-and-approval.md) explains why.

Ask the agent to record the same invoice again. The program returns the same
voucher number 1 (`replayed=true`) and does not create a new one, so the same
invoice cannot end up in the books twice by accident.

## 3. Import the bank statement

Tell the agent:

> Import the bank statement tiliote-2026-03.xml from the practice material and
> propose the entries.

The agent reads the statement. Reading does not record anything yet:

```
parsed "FI2112345600000785" — 2 transactions
```

The statement has three rows, but aggountant takes only two of them. The
third, a €50.00 card reservation on 31 March, has not yet been confirmed by
the bank, and the program takes it only once it has gone through. The program
also shows the agent the statement's period (1–31 March), the opening balance
€0.00 and the closing balance €2,376.00, and that the two transactions it read
take the opening balance to the closing balance.

The agent recognises the row on 14 March as the payment of the invoice you
just recorded. It cannot know everything about the second row, so it asks,
for example:

> On 20 March, €2,500.00 came in from Maija Meikäläinen with the message
> "Osakepääoma" (share capital). Is this the share capital payment?

Answer:

> Yes, I paid the share capital when the company was founded.

Then the agent shows its proposal for the whole statement, row by row:

| Date | Counterparty | Amount | Entry | VAT |
|---|---|---|---|---|
| 14 Mar | Pilvipalvelu Oy | −€124.00 | 2700 Ostovelat (trade payables; payment of voucher 1) | no VAT |
| 20 Mar | Maija Meikäläinen | +€2,500.00 | 2000 Osake- tai osuuspääoma (share capital) | no VAT |

Before you approve, check that the accounts are right and that no purchase
ends up recorded twice. The agent proposes the invoice's payment row against
trade payables without VAT, because the expense and the VAT are already on
voucher 1. If the row were recorded as an expense, the server rental would be
in the books twice. When everything is in order, say:

> I approve, record it.

The list you approved is the program's preview. The agent first ran the
import without recording anything, and the program checked the accounts and
amounts and gave the preview an identifier. With that identifier the agent
seals the whole statement at once, and the program replies:

```
sealed 2 new vouchers from "FI2112345600000785", 0 transactions already in the books (attachment "…")
```

The books now have three vouchers. The program archived the original
statement file and attached it to both of the statement's vouchers, and the
invoice is attached to voucher 1. The payment cleared the invoice's payable,
so the trade payables balance is back to zero.

Now try importing the same statement again:

> Import the same statement once more with the same entries.

The program recognises the transactions it has already sealed and does not
record them a second time. It replies `sealed 0 new vouchers` and says that
two transactions are already in the books. There are still three vouchers,
which you can also see from the chain check (`aggountant voucher verify`).

## 4. Record a receipt

On 22 March, Maija bought printer paper and envelopes for €31.00 and paid with
her own card, so the purchase is not on the company's bank statement. Tell
the agent:

> Record the receipt kuitti-toimistotarvike-2026-03.txt.

The agent archives the receipt, notices that the purchase is not on the bank
statement, and asks how it was paid. Tell it:

> I paid with my own card.

The agent proposes recording the purchase as a debt from the company to you
and shows aggountant's preview:

| Account | Debit | Credit |
|---|---|---|
| 7700 Toimistokulut (office expenses) | €24.70 | |
| 1763 Arvonlisäverosaaminen (VAT receivable) | €6.30 | |
| 2740 Muut lyhytaikaiset velat (other short-term liabilities) | | €31.00 |

When you approve, the agent seals the voucher:

```
sealed receipt voucher #4 (replayed=false)
```

The debt to you stays in the books until the company pays it back. The
repayment then shows on the bank statement, and the agent records it against
2740 the same way it recorded the invoice's payment against trade payables.

## 5. See how the month went

Tell the agent:

> Make a monthly report for March in HTML.

The agent runs `report statements`, and you get a file to open in a browser.
The report itself is in Finnish. It shows:

- the month's result −€123.50 (server rental €98.80 and office expenses
  €24.70)
- Pankkitili (bank account) €2,376.00
- Ostovelat (trade payables) zero
- balance sheet totals €2,407.50 on both sides.

Compare the bank account balance with the closing balance on the statement.
Both are €2,376.00, so every transaction on the statement has been recorded.
This is the most important check before closing a month. The zero in trade
payables tells you that the statement's payment cleared the invoice and the
server rental is not in the books twice. Had the payment row been recorded as
an expense, the bank balance would still match, but €124.00 would be left in
trade payables.

At the top of the report it says "Kattavuus: varmistamaton" (completeness:
unverified), because aggountant cannot know whether all the material has been
recorded. You judge that with the agent against the sources, as you just did.

## 6. Close the month

Tell the agent:

> Close March.

The agent first checks that every transaction on the statement is recorded,
the invoice and the receipt are attached, the bank balance matches and there
are no open obligations. Then it starts the close:

```
run "cp-…" — "awaiting_gate" ["2026-03"]
gate ApproveClose (bound true)
period 2026-03 (2026-03-01..2026-03-31): … voucher(s) #1..#…
```

The month is now in the state `closing`. Nothing more can be recorded in it,
and the close waits for your approval. The agent shows what the approval
locks: the vouchers, the month's result and the account balances at the end
of March. It also tells you that the month is locked permanently and that
corrections found later are recorded in the next month. Say:

> I approve the close.

```
run "cp-…" — "completed" ["2026-03"]
```

March is closed (`sealed`). Now try recording something in it:

> Record the same office supplies receipt again under a new identifier, so I
> can see what happens.

The preview succeeds, but the sealing does not:

```
PERIOD_SEALED: period 2026-03 is Sealed; corrections go to the next open period
```

Aggountant blocks entries in a closed period even if the VAT return has not
yet been filed. If you find an error in a closed period, the agent records
the correction in the next open period. If you notice something missing
before you approve the close, reject the close and
[the month returns to open](../concepts/periods.md#period-states).

## 7. Look at the VAT return figures

Tell the agent:

> Show the figures for March's VAT return.

The agent runs `file-vat preview`. The preview only reads the closed month's
books and does not contact anything:

| Field | Amount |
|---|---|
| 307 Verokauden vähennettävä vero (VAT deductible for tax period) | €31.50 |
| 308 Maksettava vero tai palautukseen oikeuttava vero (tax payable or tax that qualifies for refund) | −€31.50 |
| To pay | €0.00 |

The deductible tax of €31.50 is the server rental's €25.20 plus the
receipt's €6.30. There were no sales, so there is nothing to pay.

In the exercise you send nothing. In your real books you enter these fields
in OmaVero, or let the agent send the return directly if
[direct filing](../tasks/set-up-vero-api.md) is set up.

## What you learned

- The agent does on its own whatever the material is enough for, and asks you
  only what it cannot know, such as where €2,500 came from or how a receipt
  was paid.
- Nothing is stored before you approve it, and you always approve what you
  were shown.
- A sealed voucher and a closed month are permanent. A mistake is corrected by
  a new voucher in the next period.
- When a purchase shows both on an invoice and on the bank statement, the
  invoice records the expense against trade payables and the statement row
  records the payment against the same payable.
- Comparing the bank account balance with the statement tells you whether the
  month has been recorded in full, and the trade payables balance whether a
  purchase has been recorded twice.
- VAT is calculated from the closed month's entries, and the rate is chosen
  from the date of the invoice or receipt.

## Next

The practice home is just the directory `~/aggountant-practice`, and you can
delete it when you no longer need it. Start your real books on
[Set up your company's books](set-up-company.md).
