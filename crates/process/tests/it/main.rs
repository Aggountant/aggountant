//! The integration tests of `aggountant-process`, built as one test binary.
//!
//! Each module is a former `tests/<name>.rs` file. One binary links once
//! instead of once per file; the tests run as threads of one process, so a
//! module must not change process-wide state (environment, current
//! directory, panic hook) or rely on a fixed port or path.

mod capture_receipt;
mod close_period;
mod close_year;
mod company_knowledge;
mod employer_report_history;
mod file_employer_report;
mod file_vat;
mod file_vat_replacement;
mod file_vat_status;
mod file_wage;
mod file_wage_correction;
mod hunt_receipts;
mod journal_process_refs;
mod multi_line_receipt;
mod structured_receipt;
mod vat_reconciliation;
mod verified_snapshot;
