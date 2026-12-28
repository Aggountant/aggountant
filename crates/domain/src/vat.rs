//! Deterministic VAT-filing law (F4, scenario B2). Pure, I/O-free domain
//! functions used by the filing Run. The implementation is split by VAT concern
//! so follow-up work can proceed without a single hot source file.

use std::sync::OnceLock;

use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};

use aggountant_model::{
    AccountId, AccountKind, Currency, Date, GeneratedVatRole, Hash, Money, PeriodId, Posting, Side,
    VatCode, VatExpansion, VatExpansionDeductibility, VatExpansionDeductibilityProvenance,
    VatExpansionScope, VatExpansionTreatment, VoucherBody, VoucherDraft, VoucherFields,
    VoucherId,
};

use crate::DomainError;

/// Internal read view over every voucher body shape that VAT law projects.
pub(crate) trait VatVoucher {
    fn voucher_label(&self) -> String;
    fn in_vat_period(&self, period: &PeriodId) -> bool;
    fn document_date(&self) -> Date;
    fn posting_date(&self) -> Date;
    fn description(&self) -> &str;
    fn attachment_ref(&self) -> Option<Hash>;
    fn chart_version(&self) -> &str;
    fn postings(&self) -> &[Posting];
    fn vat_expansions(&self) -> &[VatExpansion];
}

impl VatVoucher for VoucherBody {
    fn voucher_label(&self) -> String {
        self.number().to_string()
    }
    fn in_vat_period(&self, period: &PeriodId) -> bool {
        VoucherBody::in_vat_period(self, period)
    }
    fn document_date(&self) -> Date {
        self.fields().document_date()
    }
    fn posting_date(&self) -> Date {
        self.fields().posting_date()
    }
    fn description(&self) -> &str {
        self.fields().description()
    }
    fn attachment_ref(&self) -> Option<Hash> {
        self.fields().attachment_ref()
    }
    fn chart_version(&self) -> &str {
        self.fields().chart_version()
    }
    fn postings(&self) -> &[Posting] {
        self.fields().postings()
    }
    fn vat_expansions(&self) -> &[VatExpansion] {
        self.fields().vat_expansions()
    }
}

/// Wrapper giving VAT law a body over the shared validated fields.
pub(crate) struct FieldsVoucher<'a>(pub(crate) &'a VoucherFields, pub(crate) &'a str);

impl VatVoucher for FieldsVoucher<'_> {
    fn voucher_label(&self) -> String {
        self.1.to_string()
    }
    fn in_vat_period(&self, period: &PeriodId) -> bool {
        self.0.in_vat_period(period)
    }
    fn document_date(&self) -> Date {
        self.0.document_date()
    }
    fn posting_date(&self) -> Date {
        self.0.posting_date()
    }
    fn description(&self) -> &str {
        self.0.description()
    }
    fn attachment_ref(&self) -> Option<Hash> {
        self.0.attachment_ref()
    }
    fn chart_version(&self) -> &str {
        self.0.chart_version()
    }
    fn postings(&self) -> &[Posting] {
        self.0.postings()
    }
    fn vat_expansions(&self) -> &[VatExpansion] {
        self.0.vat_expansions()
    }
}

mod code;
mod derive;
mod effects;
mod expand;
mod filing;
mod guards;
mod reconcile;
mod roles;

pub use code::*;
pub use derive::*;
pub use effects::*;
pub use expand::*;
pub use filing::*;
pub use guards::*;
pub use reconcile::*;
pub use roles::*;

#[cfg(test)]
mod tests_derive;
#[cfg(test)]
mod tests_expand;
#[cfg(test)]
mod tests_filing;
#[cfg(test)]
mod tests_guards;
#[cfg(test)]
mod tests_lines;
#[cfg(test)]
mod tests_margin;
#[cfg(test)]
mod tests_reconcile;
#[cfg(test)]
mod tests_roles;

#[cfg(test)]
use tests_derive::{
    date, eu_sale_postings, reverse_charge_postings, vat_voucher, vat_voucher_sided,
};
#[cfg(test)]
use tests_expand::{
    domestic_half_deductible, domestic_standard, expand_body, expand_input, reverse_charge,
    reverse_charge_half_deductible,
};
#[cfg(test)]
use tests_filing::{eur_money, q1};
