//! F7 employee master-data — the **PII-isolated** `EmployeeState` (must-spec #2,
//! `candidate.md §2/§3`).
//!
//! An employee record carries **personal data** (name, HETU, IBAN) that must never
//! land in git (git history is not erasable, so a GDPR erasure cannot be satisfied
//! there). It therefore lives only in the **erasable PII SQLite store**
//! (`masterdata/pii.sqlite`, the boundary the git-native reference masterdata docs
//! reserve and the home `.gitignore` already excludes) — never in the git-native
//! reference tree and never in the (committable) process run store. That store has an
//! at-rest-encryption seam; in the S4 slice the cipher is a plaintext placeholder
//! (see `store::sqlite_pii`), so the boundary is *isolation + gitignore* today, with
//! real encryption a later slice. The tax-card *parameters* are non-PII on their own
//! but are stored alongside the identity for coherence, so the whole record shares one
//! erasable boundary.

use serde::{Deserialize, Serialize};

use aggountant_domain::{workplace::NewFact, TaxCard};
use aggountant_model::Instant;

use crate::{Ledger, LedgerError};

/// One employee's master data (F7). Persisted only in the encrypted PII store.
///
/// **Year-to-date gross earnings are deliberately NOT a field here.** They were once
/// an embedded `ytd_gross: Money` scalar, but a scalar has no tax year (2027 payroll
/// added to 2026 earnings forever) and an `employee add` upsert rewrites the whole
/// record — silently resetting the accumulator. YTD is now **derived** from an
/// idempotent, year-scoped earnings ledger (`ytd_earnings`) that lives beside this
/// record in the same PII store but is never touched by an identity upsert. Read a
/// year's total via `Ledger::ytd_gross(employee_id, tax_year)`; advance it via
/// `Ledger::accumulate_ytd(employee_id, tax_year, natural_key, add)`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmployeeState {
    /// Stable identifier used as the run/effect key and the storage key. Do not
    /// put a HETU or IBAN here; an id is not masked.
    pub employee_id: String,
    /// Personal data — encrypted at rest, never in git.
    pub name: String,
    /// Finnish personal identity code (HETU) — PII. Validated on the Run's
    /// HETU-preflight, not here (a stored record may predate a rule change).
    pub hetu: String,
    /// Payment account (IBAN) — PII.
    pub iban: Option<String>,
    /// Tax-card parameters the payslip is computed from (non-PII percentage).
    pub tax_card: Option<TaxCard>,
    /// A declaration made in the form, absent from older records. Keep legacy
    /// complete records byte-shape compatible; old readers reject incomplete
    /// records (null IBAN or tax card) and unknown declaration fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payment: Option<PaymentDeclaration>,
}

impl std::fmt::Debug for EmployeeState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EmployeeState([REDACTED])")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentKind {
    #[serde(rename = "wage")]
    Wages,
    TravelOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissingReason {
    Later,
    NoWagesYet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentDeclaration {
    pub kind: PaymentKind,
    pub why_iban: Option<MissingReason>,
    pub why_tax_card: Option<MissingReason>,
}

impl Ledger {
    /// Save a form submission atomically with its first relationship and/or
    /// part-owner assertions. Later claimant changes use the dated register.
    pub fn save_employee_edit(
        &self,
        state: &EmployeeState,
        facts: &[NewFact],
        now: Instant,
    ) -> Result<(), LedgerError> {
        self.pii.save_employee_edit(state, facts, now)
    }
}
