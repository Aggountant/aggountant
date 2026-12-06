---
created: 2026-11-24
updated: 2026-12-06
type: feature
reporter: jari
status: done
priority: normal
provenance: agent:wrap-up
source_ref: agent:wrap-up/reporter:jari/id:wrapup-20261124-run-list-fields
lane: cli-canon
lane_seq: 5
collision: [crates/cli/src/main.rs]
closed: 2026-12-03
closed_by: agent
commits:
- hash: 8d5ce0b
  summary: 'run list: workflow, period, derived status and open gate; --open'
- hash: 38601d21efdfb0fac497acadf3dc2ed9bea2ffe2
  summary: 'fix(run): check for the journal before taking the lease'
- hash: f8dd15af443b3fd7042d54b159fe0f021e75d992
  summary: 'issues: close intake-feature-aggountant-1630db2e4a06'
- hash: e04eb458ff66e9d0470d01453c73ba6871ba820d
  summary: 'issues: run list fields result, review and assessment'
- hash: 7d549e1cccd6fddc4b526715ee064806b30ff1b3
  summary: 'run list: workflow, period, derived status and open gate; --open'
---

# run list --json: include workflow, period and status; filter to open ru…

## Description

run list --json: include workflow, period and status; filter to open runs

`aggountant run list --json` returns only run ids. Finding which runs are open (awaiting_gate, running, needs_attention) takes one `run show` per run; in a real home that was about 20 calls to find two VAT runs awaiting payment and four stale runs from older builds (24.11.2026).

Requested: each entry carries workflow, period, derived status and open gate id; `--open` (or `--status`) filters. Status stays derived from effect states as `run show` does.

Reported by jari via agent:wrap-up.

## Decisions

### 2026-12-03T19:02:23Z · @conductor

Product owner 2026-12-03: accepted (fix). run list entries carry workflow, period, derived status and open gate; --open filter.

## Resolution

### 2026-12-03T19:35:37Z · @agent

Done: run list entries carry workflow, period, derived status and open gate; --open filter. See result.md.
