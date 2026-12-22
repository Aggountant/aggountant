## Decisions for later review

[Design awaiting approval](design.md), not an implementation. The main trade-off
is to support Finland–foreign pairs now but refuse comparisons between two
foreign workplaces. The proposal keeps place names, adds resolved identity to
dated fact JSON rather than changing SQLite tables, and blocks affected trips
when the relevant edition or boundary evidence is missing. Confirm these limits
and the initial 2026–2027 coverage before implementation.
