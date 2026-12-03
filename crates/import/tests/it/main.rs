//! The integration tests of `aggountant-import`, built as one test binary.
//!
//! Each module is a former `tests/<name>.rs` file. One binary links once
//! instead of once per file; the tests run as threads of one process, so a
//! module must not change process-wide state (environment, current
//! directory, panic hook) or rely on a fixed port or path.

mod creditor_reference;
mod parse;
mod rich_fields;
