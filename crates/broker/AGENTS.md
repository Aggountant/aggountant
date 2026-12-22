# crates/broker — rules the code does not show

Read `crates/AGENTS.md` first. The broker is the only route to an outside
system: adapters, the outbox, per-attempt provenance and the credential vault.
A filing to a tax authority has legal effect and cannot be taken back, so the
rules here lean towards stopping and asking rather than retrying.

## Every adapter

- The intent is written to the outbox before the network call, and every
  attempt keeps its own provenance, including the hash of the bytes sent.
- Do not pretend the remote side is idempotent. An adapter may rely on remote
  idempotency or a "duplicate" status only when the outside contract documents
  it; otherwise a timeout, connection loss or server error is `OutcomeUnknown`
  and is resolved by safe status queries or by a person. The outbox fences
  another send even if its Run is lost. Settle only attempts covered by the
  workflow's authority evidence; an explicit retry or a possible duplicate
  response is not evidence that an earlier send can safely be retried.
- Secrets never reach the process journal, a payload, provenance or git. They
  stay behind `CredentialHandle`, which deliberately does not implement
  `Serialize`.
- Consult advice never becomes a ledger input.

## Vero API VAT filing

The VAT channel is the direct Vero API (`GetVATPeriods/v1`,
`FileVATReturn/v2`, `GetFiledVATReturn/v2`) under the user organisation's own
software registration, software key and mTLS certificate. Acting for another
organisation adds a Suomi.fi authorisation token (`Vero-AuthorizationToken`);
the adapter passes one when configured, but nothing fetches it.

- **The approval binds the final API request**, not the internal numbered field
  map. The internal field 308 (net VAT) is not sent; the authority computes it.
- **Only HTTP 200 with a receipt is an accepted filing.** `UniqueIdentifier` and
  `AcceptedTimestamp` prove receipt, not final processing. A 400 is a final,
  correctable error shown to the user. A 2xx is never a rejection: any 2xx
  without both receipt fields is `OutcomeUnknown`, because the return may still
  have been accepted. The receipt type accepts unknown fields so that a field
  the Tax Administration adds cannot turn delivered filings into unreadable
  ones.
- **No automatic resend.** A 500, timeout or dropped connection is
  `OutcomeUnknown`. Recovery reads `GetVATPeriods` and `GetFiledVATReturn` and
  accepts the remote return as ours only when its values match the approved
  request unambiguously. `Missing` right after sending does not prove the
  return was lost, and a delay before OmaVero shows the return is not a reason
  to send again: the Run stays in `NeedsAttention` with the deadline and the
  manual options.
- **The value comparison is by amount, not by JSON shape.** GetFiledVATReturn/v2
  returns every amount of every group, zeros included, while the request
  carries only the reported fields, so a missing or null amount is zero and
  numbers and numeric strings compare as decimals. An amount the comparison
  cannot read (an unknown key holding a non-zero value, a group that is not an
  object) is a difference, never ignored: a false match would adopt someone
  else's return. The mock answers in the schema's shape so that end-to-end
  tests exercise this.
- **After an accepted return, every later filing for the period is a
  replacement return** with all values and a reason, and needs a new explicit
  approval. A blind second "first" filing would silently become an unintended
  replacement. The reason is one or more of `CLC`, `LGL`, `TXA`, `LAW`,
  comma-separated, and a replacement answers with its own `UniqueIdentifier`
  and `AcceptedTimestamp` (Vero API developer portal, SelfAssessedTaxes,
  FileVATReturn v2, read 2026-11-21).
- **GetFiledVATReturn shows only the latest return, and the last accepted one
  while a newer is being processed** (same portal, GetFiledVATReturn v2). So
  for a replacement the answer that means "not shown" is the unchanged return
  that was in force before it was sent, not `Missing`. A replacement is
  therefore started only against a `Processed` return, whose answer the Run
  keeps, and only when it changes at least one amount: otherwise a later match
  could not tell the replacement from the return it replaced.
- **A replacement has its own outbox key**, per the filing it replaces and the
  request it sends, so the first return's recorded outcome is never replayed
  as the replacement's. The key is not what prevents a second send: an open
  outcome blocks every dispatch for the period, and the Ledger refuses a
  replacement of a filing that has already been replaced.
- **Filing is not paying.** `ApproveFiling` never approves a payment; a payment
  is a separate approval, effect and receipt.
- **The manual fallback (OmaVero, Ilmoitin.fi) is never started silently or by
  browser automation**, and not before an uncertain API outcome has been
  resolved.
- The three portal verification endpoints are fixed constants used only by
  `vero-fi verify-portal`; `file-vat` cannot select them, and no command takes a
  URL, target or mode for them.

## Incomes Register corrections

A correction of an accepted report is a filing of its own, with the same
outbox, approval and reconcile-only rules as the report it corrects.

- **A correction never reuses a record reference.** `DeliveryId` must be unique
  per payer and record type, so a replacement or cancellation derives its own
  from the correction and its creation time; the report's first reference
  belongs to the first record only.
- **A cancellation is a different record, service and type**, not a wage record
  with another action code: `InvalidationRequestToIR` to `InvalidationService`,
  record type 105 for earnings payment reports (106 for employer's separate
  reports), with `Source` and `FaultyControl` mandatory. Its status query names
  the same type, and its accepted feedback item carries the cancelled version
  + 1, like a replacement.
- **What a replacement may not change is the caller's check, not the
  register's rejection to wait for.** The pay period, the payer and the income
  earner must repeat the previous version; the process refuses such a
  replacement before anything is sent and points to cancel-and-new. Process
  state holds no personal identity code, so the income earner is checked
  against the first send's outbox hash; for a report that was given in the
  e-service there is nothing to check against, and the preview says so.
- The rules come from the register's "Data delivery – Schemas" documents
  (earnings payment reports, cancellation data, processing feedback) and the
  vendored XSDs under `schemas/tulorekisteri/`; cite the section when a rule
  is added.
