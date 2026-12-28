---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: untriaged
priority: high
provenance: other
provenance_detail: Observed while integrating the cash wage reporting prerequisite
source_ref: taskfleet:01may1dmpbncqwn7mayctz60gv/employee-pii-at-rest
originating_run: 01may1dmpbncqwn7mayctz60gv
originating_run_kind: spinoff
---

# Encrypt the employee PII store before enabling cash wage filing

## Description

## Problem

`SqlitePiiStore` constructs `IdentityCipher`, whose `seal` and `open`
return the input bytes unchanged. The employee row contains serialized
identity details, including the Finnish personal identity code, in a
plaintext SQLite blob. Keeping the database out of Git does not encrypt it.
The private employee-entry form does not change this storage behavior.

Cash wage reporting requires the employee identity code to come only from an
encrypted store. The previous help fix, `@employee-store-plaintext-help`,
corrected the description, not the underlying storage.

## Expected

- Store employee identity details using authenticated encryption with keys
  kept separately from the company database and its ordinary backups.
- Define how existing plaintext databases are recognized, migrated and
  verified, including old SQLite sidecar files and copies. Do not silently
  fall back to plaintext on missing keys or failed decryption.
- Give the earnings-report path an explicit way to require an encrypted
  identity lookup. Verify persistence, reopening, migration and refusal on
  unavailable keys with synthetic examples only.
