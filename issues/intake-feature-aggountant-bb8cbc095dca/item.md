---
created: 2026-11-24
updated: 2026-12-03
type: feature
reporter: jari
status: wontfix
priority: normal
provenance: agent:wrap-up
source_ref: agent:wrap-up/reporter:jari/id:wrapup-20261124-per-home-credentials
closed: 2026-12-03
---

# Vero credential selection is user-wide; bind it to the company home

## Description

Vero credential selection is user-wide; bind it to the company home

The Vero/Incomes Register credential path comes from `AGGOUNTANT_VERO_CREDENTIALS_FILE` or the user-wide `~/.config/aggountant/config.json` (`vero_credentials_file`). One Linux account can hold two company homes (one with a production certificate, one without). Putting the first company's path in the user-wide config would make the second company's home see the first company's certificate; the profile's activation fingerprint attestation probably stops a filing, but the selection itself is wrong.

Workaround in use: a repository-local activation script exports the environment variable per home; no user-wide config exists.

Requested: the credential reference lives with the home (e.g. the vero-filing profile names a credential id resolved under a platform-local store), or the user config maps business id -> credential and status refuses a certificate whose business id/fingerprint does not match the home's profile, with a clear code.

Reported by jari via agent:wrap-up.

## Decisions

### 2026-12-03T19:02:39Z · @conductor

Product owner 2026-12-03: closed. Each home selects its certificate in its own activation script, no user-wide setting exists, and the Vero profile checks the certificate fingerprint recorded at activation. Reopen if a home gets a Vero profile without that fingerprint attestation or a user-wide setting comes into use.
