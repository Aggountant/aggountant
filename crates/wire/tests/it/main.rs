//! The integration tests of `aggountant-wire`, built as one test binary.
//!
//! Each module is a former `tests/<name>.rs` file. One binary links once
//! instead of once per file; the tests run as threads of one process, so a
//! module must not change process-wide state (environment, current
//! directory, panic hook) or rely on a fixed port or path.

mod buyer_vat_id;
mod vat_provenance;
mod voucher_body_v2;
