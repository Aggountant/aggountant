---
created: 2026-12-08
updated: 2026-12-08
type: chore
status: done
priority: normal
closed: 2026-12-08
---

# Update serde_json past RUSTSEC-2026-0649, -0650 and -0659

## Description

cargo-deny's advisories check fails on main: serde_json 1.0.154 is affected by RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659, fixed in 1.0.157. Every pull request that runs the rust jobs fails until the lockfile is updated.
