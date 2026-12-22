---
created: 2026-12-03
updated: 2026-12-22
type: bug
status: open
priority: normal
provenance: ai-review
source_ref: ci-local:2026-12-03:tulorekisteri-mtls-timeout
lane: wage-reporting
lane_seq: 100
collision: [crates/broker/src/tulorekisteri.rs]
preparation: ready
---

# Flaky broker test: Tulorekisteri rejected case can hit the 100 ms timeout under load

## Description

## Problem

`aggountant-broker` unit test
`tulorekisteri::tests::mtls_rejected_duplicate_fault_timeout_and_5xx_are_honest`
failed once in a full `scripts/ci-local.sh` run on a loaded machine (several
cargo builds running in parallel):

    assertion failed: matches!(outcome,RemoteOutcome::Rejected{..})
    crates/broker/src/tulorekisteri.rs:1216

The test builds the broker with a 100 ms request timeout and loops over five
mock responses. The first case (a rejected feedback with zero mock delay)
expects `Rejected`; if the mock round trip takes longer than 100 ms under
load, the broker times out and honestly reports `Unknown`, so the assertion
fails. The same test passed on rerun and in five isolated runs.

## Expected

The test separates the timeout case from the others: a generous timeout for
the cases that must get an answer, and a short timeout only for the case that
must time out (its mock delay already exceeds it). No change to broker
behaviour.
