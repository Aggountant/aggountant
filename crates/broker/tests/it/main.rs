//! The integration tests of `aggountant-broker`, built as one test binary.
//!
//! Each module is a former `tests/<name>.rs` file. One binary links once
//! instead of once per file; the tests run as threads of one process, so a
//! module must not change process-wide state (environment, current
//! directory, panic hook) or rely on a fixed port or path.

mod adapter_kind;
mod consult_pull;
mod crash_recovery;
mod edge;
mod payer_summary_schema;
mod vero_portal_verification;
mod vero_readiness;
mod vero_vat_api;
