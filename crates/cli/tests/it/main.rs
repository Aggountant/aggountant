//! The integration tests of `aggountant`, built as one test binary.
//!
//! Each module is a former `tests/<name>.rs` file. One binary links once
//! instead of once per file; the tests run as threads of one process, so a
//! module must not change process-wide state (environment, current
//! directory, panic hook) or rely on a fixed port or path.

mod capture_draft_context;
mod capture_existing_source;
mod capture_hunt_cli;
mod capture_source_link;
mod capture_structured_cli;
mod claim_draft_cli;
mod claimant_cli;
mod close_period_cli;
mod close_year_cli;
mod common;
mod company_knowledge_cli;
mod config_cli;
mod doctor_cli;
mod employer_report_history_cli;
mod exit_codes;
mod explain_cli;
mod file_vat_cli;
mod file_vat_status_cli;
mod file_wage_cli;
mod fiscal_year_cli;
mod home_required_cli;
mod home_upgrade_cli;
mod import_camt;
mod journal_export;
mod light_path;
mod monthly_reports;
mod parallel_reads;
mod run_list_cli;
mod run_payroll_cli;
mod skill_cli;
mod stdin_input_help;
mod store_migration_cli;
mod trial_voucher_commands;
mod tulorekisteri_cli;
mod vat_reconciliation_cli;
mod vero_fi_cli;
mod version_cli;
mod voucher_input_help;
mod voucher_read;
mod voucher_vat_codes_cli;
