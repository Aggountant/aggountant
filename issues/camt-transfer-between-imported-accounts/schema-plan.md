# Plan: one voucher can stand for several bank transactions

Status: proposal for the product owner. Not built. Building it is a one-way
fiscal-store migration, so it waits for a decision.

## The problem

The books record which voucher books each bank transaction (`bank_event`),
and a voucher may appear there only once (`voucher_number` is `UNIQUE` since
fiscal schema v9). Two real cases need more than one:

- **A transfer between two imported accounts.** A voucher Dr 1920 / Cr 1910
  books both the 500.00 leaving the current account and the 500.00 arriving
  on savings. Each statement has its own transaction, but only one can point
  at the voucher. Today the second statement's import cannot say "already
  booked by #7"; the narrow fix steers transfers through a clearing account
  and, for one booked directly, asks for a correction voucher.
- **A hand voucher that books several payments**, for example a month's
  card payments in one voucher. Only one payment can be bound to it; the
  others need correction vouchers before the import books them again.

The record also does not say *which posting* of a voucher a transaction
stands for, so the import cannot tell whether a voucher still has an unbound
bank leg. That is why the candidate search keeps already bound vouchers as
candidates. It also finds a transfer that another account's import booked
directly, but it can only stop on it: that voucher cannot be bound to a
second transaction.

## Proposed change

Record, for each bank transaction, the posting of the voucher it stands for.

```
bank_event                        -- as today, without UNIQUE on voucher_number
  event_key        TEXT PRIMARY KEY
  voucher_number   INTEGER NOT NULL
  source_fingerprint, projection_hash, recorded_at

bank_event_posting                -- new
  event_key        TEXT PRIMARY KEY REFERENCES bank_event(event_key)
  voucher_number   INTEGER NOT NULL
  posting_index    INTEGER NOT NULL   -- 0-based, in the sealed body's order
  UNIQUE(voucher_number, posting_index)
```

The constraint moves from "one transaction per voucher" to "one transaction
per posting". A binding must name a posting on the transaction's bank
account, with its amount and side, dated within the usual 7 days. A voucher
sealed by the import gets its bank leg's row when it is sealed.

Both tables stay outside the voucher hash, like `bank_event` today: no sealed
voucher changes.

## Migration, and why it is one-way

SQLite cannot drop a `UNIQUE` constraint in place, so v10 rebuilds
`bank_event` (create the new table, copy the rows, drop the old one, rename)
and creates `bank_event_posting` in the same transaction.

Existing rows get their posting without guessing. A voucher the import
sealed has a known bank-leg shape (`imported_bank_leg` in
`crates/ledger/src/bank_event.rs`). For a hand voucher bound to a
transaction, the bank account is not stored, so its row is filled by the
next import from the statement the transaction was seen in. This is the same
lazy backfill v9 used for event identity. Until then the voucher counts as
fully bound, as it does today.

It is one-way because once one voucher stands for two transactions, the v9
schema cannot hold that. A binary from an earlier release refuses the newer
store, and going back would mean deleting bindings. The voucher chain itself
is unaffected.

## What it enables

- **Transfers resolve without extra vouchers.** When the candidate search
  finds another account's import voucher, the second statement's leg can be
  bound to it ("booked by #7, posting 0") with `existing_vouchers`, as hand
  vouchers are today. A transfer booked directly before the second
  account was imported then needs no correction voucher.
- **One hand voucher, several payments**, when each payment has its own
  posting.
- **A sharper candidate search.** A voucher whose bank-account postings are
  all bound stops being a candidate, so fewer false stops.

The `CONTRA_IS_IMPORTED_BANK_ACCOUNT` refusal from the narrow fix can stay
as the guidance it is (the clearing route is still simpler for an agent), or
become a warning once binding is possible. This is open question 3.

## How this relates to ADR-12 (open items)

ADR-12 links an open item to *the sealed postings that settle it, each with
the amount it settles*. This plan links a bank transaction to *the sealed
posting that books it*. They are different relations: in a supplier payment,
the bank transaction is the Cr 1910 leg and the settlement is the Dr 2700
leg of the same voucher. Neither replaces the other.

What they share is how to name a posting: a voucher number and a position
in the sealed body. That address should be defined once and used by both.

- **This should not wait for ADR-12.** ADR-12's tables come with
  `expense-claim-approve-seal` and its order of kinds. The transfer problem
  is in the bank import today and does not depend on open items.
- **It should not be part of ADR-12's migration either.** That migration
  only adds empty tables. This one rebuilds a populated table, so its risk
  and its rollback story are different. Whichever lands first defines the
  posting address, and the other reuses it.
- **One overlap needs care.** "One payment covering several items" is solved
  in ADR-12 by an amount on the link. If the card-payments case also needs
  several transactions on *one* posting (a hand voucher that books a month's
  payments as a single 1910 line), this plan needs an amount on
  `bank_event_posting` too, and the two relations look alike. That is open
  question 2.

## Alternatives considered

- **Keep the clearing account as the only route (do nothing more).** It
  works and the narrow fix enforces it for new transfers. It still leaves the
  card-payments case and transfers booked before both accounts were imported
  needing correction vouchers. This is reasonable if those turn out to be
  rare in practice.
- **Drop `UNIQUE` without recording the posting.** That is smaller, but the
  import can then never tell that a voucher is used up, so every bound
  voucher stays a candidate forever and nothing guards against binding the
  same leg twice.
- **Store the bank account on `bank_event` instead of the posting index.**
  That names the account but not the leg when a voucher has two postings on
  the same account (card payments), so it does not fix the second case.
- **Put the event list inside the voucher.** Rejected: sealed vouchers never
  change, and a binding often comes after the seal.

## Open questions for the product owner

1. **Is it worth a one-way migration now?** It is worth it if transfers
   booked directly, or hand vouchers that cover several payments, actually
   occur in the books being migrated. Otherwise the clearing route is
   enough. *Recommendation:* wait for a real case; the narrow fix covers new
   transfers.
2. **Several transactions on one posting.** (a) No: each transaction needs
   its own posting, and a lump voucher is corrected as today. (b) Yes, with
   an amount on the binding, the same shape as ADR-12's settlement link.
   *Recommendation:* (a) first; (b) only together with ADR-12, so the two
   relations share one design.
3. **Direct transfer contra after the change.** (a) Keep refusing it and keep
   the clearing route. (b) Allow it, and bind the other statement's leg to
   the same voucher. *Recommendation:* (a). The clearing account nets to
   zero visibly, and an agent cannot get it wrong in a way the books hide.
