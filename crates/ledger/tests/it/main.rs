//! The integration tests of `aggountant-ledger`, built as one test binary.
//!
//! Each module is a former `tests/<name>.rs` file. One binary links once
//! instead of once per file; the tests run as threads of one process, so a
//! module must not change process-wide state (environment, current
//! directory, panic hook) or rely on a fixed port or path.

mod adjustment_attribution;
mod bank_event;
mod close_package;
mod employee;
mod filing;
mod fiscal_year;
mod fiscal_year_definition;
mod masterdata;
mod masterdata_upgrade;
mod monthly_reports;
mod opening_balances;
mod period;
mod seal;
mod store_migration;
mod untagged_vat_warning;
mod vat_provenance;
mod vat_replacement;
mod verified_snapshot;
mod voucher_bank_facts;
mod voucher_journal;
mod voucher_numbering;
mod voucher_process_refs;
mod voucher_read;
