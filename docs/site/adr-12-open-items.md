# ADR-12 — Open items: what is owed to or by the company is derived from sealed postings and settlement links

- **Status:** Proposed
- **Date:** 2026-11-28, rewritten 2026-12-01
- **Authors:** technical-decision worker for issue `open-items-model`
  (taskfleet run `01m8gcdm7et7akjt1egj1dcmdm`), from research kept outside
  this repository. Rewritten as the general model after the product owner's
  decision of 2026-12-01 by spinoff run `01m8spgqadj0nj4xva4bdv7c15`. Both
  reviews and their assessments are in `issues/open-items-model/`. Decider:
  Jari Mustonen.
- **Refines:** [ADR-11](adr-11-expense-claim), section 6: the claim's
  settlement link is the general one, and a scheduled payment is an outside
  fact as section 8 describes.

---

## Context

A production deployment makes its sales invoices and expense-claim payments
in the bank's own tools, so the books learn of them at the month close, from
the statement. A claim approved mid-month and scheduled for payment in the bank looked
unpaid at the close and was nearly paid a second time.

- **A statement shows only what has happened.** camt.053 and camt.054 carry
  only booked transactions; pending ones appear, if at all, in a
  bank-specific camt.052 report
  ([Finanssiala, Account Statement Guide 2020](https://www.finanssiala.fi/wp-content/uploads/2021/03/ISO-20022-Account-Statement-Guide-2020.pdf)).
- **A payment schedule is not a voucher.** KILA's general guidance excludes
  payment proposals and payment lists from vouchers, unless they carry
  required information found in no voucher, attachment or correspondence
  ([KILA 20.4.2021](https://kirjanpitolautakunta.fi/documents/8208007/11087193/final%202021-04-20%20KILA-menetelm%C3%A4ohje.pdf/9db9c781-f4e0-957e-508e-7500451bae46?t=1619681624950),
  5.7).
- **The law asks for no receivables ledger.** A sub-ledger is a system from
  which the general ledger receives totals
  ([KPL 2:2.3](https://www.finlex.fi/fi/lainsaadanto/1997/1336#chp_2__sec_2));
  one whose items reach the general ledger entry by entry is part of the
  general ledger (KILA 1.4.1).

`expense-claim-approve-seal` makes the one fiscal-store migration allowed
for claim links, so where the links live is settled before it runs.

### What the product owner decided on 2026-12-01

The open item is a general concept: any receivable or payable that arises
from a sealed posting and is settled by a link. Sales invoices, purchase
invoices, expense claims, taxes and advances are kinds of it, and the
expense claim is only the first to use it. The product keeps no receivables
ledger (no stored balance or state for an invoice), does not invoice, does
not collect and does not initiate payments.

## Decision

### 1. An open item

An **open item** is a receivable or a payable that sealed postings created
and later postings have not fully settled. It has three parts:

- **Origin:** one or more sealed postings on a receivable or payable account.
- **Identity:** what tells this item from the others on the same account.
- **Settlement:** links from the item to the sealed postings that pay it,
  offset it or write it off, each with the amount it settles.

The open amount is the origin postings less the linked settlements, computed
every time it is asked. Nothing stores a balance, a paid flag or a status,
because a stored one can drift from the vouchers. This is ADR-11's rule for
claims, made general.

| Kind | Arises from | Identified by | Settled by |
|---|---|---|---|
| Expense claim | the approved claim's payable postings | the claim | bank payment, offset, payment from another account |
| Sales invoice | the invoice voucher's receivable posting | invoice number, payment reference, due date, counterparty, source system | bank payment, credit note, credit loss |
| Purchase invoice | the invoice voucher's payable posting | supplier's invoice number and reference, due date, counterparty | bank payment, credit note |
| Tax | the payable posting of a declared tax | tax type and period | payment to the tax account, refund used |
| Advance | money paid or received ahead of what it settles: a travel advance, a customer's prepayment, an overpayment | counterparty and the item it relates to | offset against that item, return |

The link is the same for every kind: this sealed posting settles this amount
of this item. A kind adds only how its items get their identity and which
account they sit on. An offset voucher settles two items, such as a claim
against a travel advance. Every item is still its own voucher, so in KILA's
terms this is part of the general ledger, not a sub-ledger.

### 2. What stays out, and the rule's wording

aggountant does not make or send invoices, send reminders, collect debts or
initiate payments. Those belong to the systems where invoices are issued and
money leaves. It stores no state for an item, closes no item from a schedule
or an outside system's status, and mirrors no outside invoice list: each
would be a second truth that drifts from the vouchers. An open item never
blocks a close, because ADR-11 refused to hold the close hostage to someone
else's payment.

Proposed text for `crates/AGENTS.md`, replacing the current rule:

> **Vouchers, not ledgers of receivables.** Sales and purchases are recorded
> as vouchers. aggountant keeps no receivables or payables ledger of its own:
> what is open and what is paid is derived each time from sealed postings and
> the settlement links between them, and no balance, paid flag or status is
> stored for an invoice or any other item. Invoicing, reminders and debt
> collection, and initiating payments or payment batches are out of scope:
> they belong to the systems where invoices are issued and payments leave.

### 3. Identity and links live beside the vouchers

An item's identity, its origin postings, its settlements and dated facts
about it are append-only tables in the fiscal store, outside the voucher
hash, like the bank transaction's identity. They cannot live in the voucher:
a sealed voucher never changes, and a settlement exists only after the
payment is sealed. `natural_key` is not the identity: it is the idempotency
key, cannot be corrected, and one item can span several vouchers.

The tables are the same for every kind, and `expense-claim-approve-seal`
creates them empty in its one migration. Later kinds need no migration.

The settled amount is stored on the link, because one transfer can pay two
items and the split cannot be recovered afterwards. It is an allocation
decided once, not a balance. A wrong row is corrected by a new row that
supersedes or retracts it, with a reason. The tables change no reported
figure, so they are not hash-chained; a verify command checks them against
the postings they name.

Giving an already sealed voucher an identity, or linking an already sealed
payment, writes rows that point at it and seals nothing.

### 4. An invoice made in another system

An invoice made in the bank's invoicing tool is a voucher as it stands, when
it shows what the law requires (KILA 5.1). It becomes an open item when its
voucher is sealed with a receivable posting and an identity: the source
system, the invoice number, the payment reference, the due date and the
counterparty. The statement carries the reference; the invoicing tool and
the customer use the invoice number.

The company chooses when to book. Entries may be made monthly, as long as
authority reports can be made from up-to-date books and those responsible
for the company's bookkeeping can fulfil their duty of supervision
([KPL 2:4](https://www.finlex.fi/fi/lainsaadanto/1997/1336#chp_2__sec_4)).
So the invoice is booked at the latest in the close of the period its VAT
belongs to, and earlier when supervision needs it. Booked when sent, it is in the weekly view at once. Booked
at the close, it is watched in the invoicing tool until then (open questions
7 and 8).

If a payment is imported before its invoice is booked, the payment posting
has nothing to link to. The invoice gets its identity later and the existing
payment posting is linked then.

"Paid" comes from the bank transaction, never from the invoicing tool's
status. When the two lists differ, finding which is wrong is the monthly
reconciliation KILA recommends between an invoicing system and the books
(3.8).

### 5. A scheduled payment is a fact, for any payable

A scheduled payment is a dated fact on a payable item: the payment date, its
source, and optionally the amount and evidence. It records when it was
recorded, so "what was known at the close" can be answered later. It books
nothing, so recording, moving or cancelling it needs no open period. It
never settles the item. Only a sealed posting does.

- **Payment scheduled for *D*:** the item is not on the pay-now list, and the
  close says "scheduled", not "unpaid".
- **Scheduled payment not seen in the bank:** the imported statements cover
  *D* and the scheduled amount is still open. An earlier part payment or
  credit note does not count as the scheduled payment. The item asks for a decision (import the
  missing statement, cancel, reschedule, or record a payment made another
  way). It does not return to the pay-now list by itself, because if the
  money left another way, that return is the double payment this ADR
  prevents.

Staleness is measured against the coverage of imported statements, not the
calendar. A calendar measure would warn at every close whose next statement
is not yet in, and the warning would stop meaning anything.

An outside system's "payment sent" step is the same fact with that system as
its source.

### 6. A second settlement is refused where it would be booked

When a bank import or a settle command links a payment to an item, the open
amount is recomputed in the same write transaction. A settlement of an item
with nothing open, or above what is open, refuses the batch. The refusal
names the earlier settlement and the way forward: if the money really moved
twice, book it as an advance, a receivable from the payee or a payable to
the customer. The check belongs in the transaction because two writers could
otherwise both see the item open.

The likelier double payment is a first payment booked as an ordinary posting
on the item's account, without a link. The item then still looks unpaid.
Open question 4 covers the import, and the close's balance check (section 8)
catches the rest.

### 7. References propose, a person or agent approves

The bank import reads the structured creditor reference
(`camt-creditor-reference`). The import preview proposes which open items a
transaction settles: first by reference, then by amount, date and
counterparty name. A proposal settles nothing. The resolution that the
person or agent approves names the items and amounts.

Nothing is matched silently, even on an exact reference: a customer can
reuse an old reference or pay a different amount, a self-assessed tax
reference does not identify the period, and a wrong link shows the wrong
item as paid.

### 8. What the weekly view and the close show

**The weekly view** is one list derived from the books: each open item with
its kind, counterparty, open amount, due date and days overdue, any schedule
and its state, and the next command. It shows only what the books know, so
it is as current as the statements imported and the invoices booked.

**The period close** warns about open items by kind: payables unpaid,
scheduled or not seen in the bank, and receivables overdue. It also compares
each receivable or payable account that holds identified items with the
total open amount of those items, and names the postings no item or link
accounts for. All of these are warnings. At the year end the same list is
the breakdown of receivables and payables for the balance-sheet
specifications.

### 9. Companies without open items see nothing

The migration adds empty tables and changes no existing row. The bank import
and the closes ask one indexed existence query and skip the rest when there
are no items. Identity fields are optional, so a sales voucher without them
is sealed as before. Every question and warning comes from an item the
company created itself, and each slice proves it with a regression test on a
home without items.

### 10. Order of implementation, by kind

Each issue owns its columns, codes and command names.

1. **Expense claims.** Their migration creates the general tables, and the
   observed near-double payment was a claim. `expense-claim-approve-seal`
   (tables, item rows at approval, the rule's wording once accepted),
   `expense-claim-status`, `expense-claim-payment-matching` (settlement and
   the refusal), `expense-claim-payment-schedule` (the scheduled-payment
   fact, general in the store and first used by claims) and
   `open-item-link-correction`. The claim's correction, legacy-migration and
   external-import issues use the same rows. The close's balance check
   (`close-open-item-balance-check`) covers the claims account in this step,
   because until then nothing notices a claim payment sealed by hand without
   a link.
2. **Sales and purchase invoices**, with the list of open items:
   `invoice-open-items`.
3. **Reference matching** in the bank import: `open-item-reference-matching`.
4. **Taxes**, in `tax-account-rollforward`, so a declared tax is an item in
   this list and that issue adds what items cannot show: the authority's
   balance, interest and refunds used.
5. **The close's balance check** for the remaining accounts, as each kind
   arrives.

## What depends on bank data not yet verified

None of this has been checked against what banks and their AI connectors
actually provide. No table depends on it; how much is automatic does.

- Scheduled payments are assumed to come from the user or an agent reading
  the bank. If a bank reports them, the fact's source becomes that system.
- Reference matching helps as far as payments carry a structured reference.
  Incoming invoice payments usually do; how often a given bank's export
  preserves it is unverified.
- A weekly view needs statements imported weekly. That a partial month can
  be imported and the full month later is assumed from the bank's exports.

## Open questions for the product owner

1. **The rule's wording** (section 2). *Recommendation:* accept.
2. **Partial payments.** (a) Allowed for invoices, shown as "partly paid, X
   open", and refused for claims until the travel-advance slice, because a
   claim paid in two parts gets two Incomes Register payment dates and no
   source says how its lines split. The part paid is booked as an advance
   naming the claim, and the claim shows its open amount less that advance.
   The single date is then the later one, when the rest is paid, as ADR-11
   dates the offset of a travel advance; no source read confirms that the
   Tax Administration accepts this for a part paid after approval.
   (b) Allowed for every kind now. *Recommendation:* (a).
3. **Overpayment.** (a) An excess or second payment is booked as an advance
   naming the item, which shows "overpaid" until the advance is returned or
   offset. (b) It stays a balance on the account for the agent to explain at
   each close. *Recommendation:* (a).
4. **An unlinked posting in the import.** An ordinary posting reduces an
   account that holds open items, and an open item matches it. (a) The
   import stops until the resolution settles the item or says the
   transaction is not its payment. (b) The import only warns, and the close's
   balance check reports it. *Recommendation:* (a): it fires only in
   companies with open items, and before the next pay-now list.
5. **A stale schedule.** (a) It never returns an item to the pay-now list by
   itself (section 5). (b) The item returns once the date has passed.
   *Recommendation:* (a).
6. **Evidence for a schedule.** (a) The source is always recorded and
   evidence is optional. (b) Evidence is required. *Recommendation:* (a): a
   wrong schedule surfaces as soon as a statement covers its date.
7. **The primary weekly view of open sales invoices.** (a) The bank's
   invoicing tool, with aggountant reconciling at the close. (b) aggountant,
   which needs invoices booked when sent and statements imported weekly.
   (c) The company chooses; aggountant shows what the books know either way.
   *Recommendation:* (c). What the bank's connector exposes is unverified,
   so (a) must keep working.
8. **When a sales invoice is booked.** (a) The guidance says when sent.
   (b) The close is enough, and the guidance books invoices before the
   statement so payments find their items. (c) The skill asks the company's
   practice once and follows it. *Recommendation:* (b) by default, (a) for a
   company that chose aggountant as its weekly view.
9. **Currency and delivery date on the open item.** The tables made by
   `expense-claim-approve-seal` have no currency, delivery date or VAT
   breakdown. A foreign-currency invoice needs its currency amount to settle
   and to book the exchange difference; payment-basis VAT (`vat-cash-basis`)
   needs the delivery date for its 12-month limit and the VAT breakdown for a
   partial payment's share. (a) Columns in the first migration. (b) Values
   in the `identifiers` JSON, with no migration now or later. (c) Columns
   added later by a schema change that copies no data, which breaks this
   ADR's "later kinds need no migration". *Recommendation:* decide with this
   ADR, before `expense-claim-approve-seal` starts; (a) or (b).

## Consequences

- `expense-claim-approve-seal`'s migration creates four more empty tables.
  No later kind needs one.
- The pay-now list stops offering a scheduled item, and a settled item
  cannot be settled again.
- What is open is only as current as the statements imported and the
  invoices booked. A company that imports monthly sees a stale schedule only
  at the next close.

## Rejected alternatives

- **No product change, with the agent remembering schedules.** The reported
  case is that failing.
- **A receivables and payables ledger of its own**, or a mirror of an outside
  invoice list. Either is a second truth that drifts, and a ledger would ask
  questions on every sales voucher.
- **Claim-specific link tables now.** The next kind would need a migration
  that copies production claims into new tables.
