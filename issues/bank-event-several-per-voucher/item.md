---
created: 2026-12-03
updated: 2026-12-22
type: feature
status: open
priority: normal
provenance: other
provenance_detail: design deliverable of camt-transfer-between-imported-accounts awaiting product-owner decision
source_ref: taskfleet:01m8yn0zqnz509rzzc0t39b7mq/follow-up:bank-event-several-per-voucher
originating_run: 01m8yn0zqnz509rzzc0t39b7mq
originating_run_kind: spinoff
preparation: pending
scheduling: excluded
scheduling_reason: Waits for the decision on how entries change before a lock, which also settles how a bank transaction is bound to vouchers
---

# Bind several bank transactions to one voucher (which posting each stands for)

## Description

## Problem

A voucher can be bound to one bank transaction only
(`bank_event.voucher_number` is `UNIQUE`, fiscal schema v9), and the binding
does not record which posting the transaction stands for. So an own-account
transfer booked directly between two imported accounts (Esimerkki Oy:
Dr 1920 / Cr 1910, 500.00) cannot be bound to the second statement's
transaction, and a hand voucher that books several card payments can be
bound to one of them only. Both today need correction vouchers.

The narrow fix in `camt-transfer-between-imported-accounts` refuses new
direct transfer contras and steers transfers through a clearing account.

## What a fix needs

A product-owner decision on the one-way migration designed in
`issues/camt-transfer-between-imported-accounts/schema-plan.md`
(`bank_event_posting`, one transaction per posting instead of per voucher,
then candidate search over other accounts' import vouchers), including its
relation to ADR-12's settlement links. The plan recommends waiting for a real
case.
