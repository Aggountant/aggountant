# Plan — parallel reads and the non-mutating inspection

## Reproduced

Two `voucher verify --json` processes started together on an initialised
ordinary or trial home fail about half the time with
`STORE_INSPECTION_FAILED: SQLite files changed during inspection`. The CLI's
pre-open schema check (`check_initialized_store` → `inspect_fiscal_schema`)
compares the stamps of the database, `-wal` and `-journal` before and after a
private-copy inspection. A reader opening a WAL-mode store creates and removes
`-wal`/`-shm`, so another reader sees the side-file stamps move; a reader
closing after a writer changes the main database by checkpointing.

## The rule

In SQLite, side files are transient shared state managed under SQLite's locks:
readers may create or remove an empty WAL/SHM, and a writer appends to the WAL
while committed transactions grow it. Only a checkpoint, rollback recovery or a
rollback-mode write changes the main database file. Therefore a copy of the
main database file taken while that file's stamp is unchanged, together with
whatever valid WAL prefix was observed, is a consistent SQLite snapshot; a torn
trailing WAL frame is ignored by SQLite's own validation. The inspection checks
the main database stamp, and for a WAL that existed when copying, that the
copied bytes are still a prefix of the current WAL: append-only growth is
benign, while a reset or overwrite of the WAL generation is refused rather than
mixing two generations with one main database. A rollback journal keeps its
stamp check, because it is not append-only.

`doctor` shares this corrected inspection: it keeps the strict refusal when the
main database really changed during inspection, and no longer calls a busy
reader a broken store. When the main file did change during the CLI pre-open
check (a concurrent writer checkpointing), the schema and trial-marker guards
read the schema through a live read-only connection instead of being skipped;
an idle old store is still refused before any live connection touches the home.

## Verification

A CLI integration test spawns several real processes at once, many rounds, on
both an ordinary and a trial home: an all-reader mix and a reader-plus-writer
mix. It fails on the current build and passes after the change. The existing
byte-unchanged old-store refusal and schema-mismatch tests pin the refusal
guarantee.
