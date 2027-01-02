//! Voucher / Posting types and the **local** invariants they enforce
//! (`candidate.md §3/§4`): balance `Σ = 0`, `>= 2` postings, single currency.
//! These are constructor invariants that `serde` deserialize must not bypass,
//! so `VoucherDraft` and `VoucherBody` hand-write `Deserialize` to route
//! through the validating constructor.

use rust_decimal::Decimal;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::ModelError;
use crate::newtype::{AccountId, Date, Hash, Money, VatCode};
use crate::period::PeriodId;
use crate::vat_expansion::{validate_expansions, VatExpansion};

/// Current wire-format profile revision (`ADR-2 §Decision.2`).
pub const WIRE_VERSION: u32 = 1;
/// Schema version of the hashed voucher body.
pub const SCHEMA_VERSION_VOUCHER: u32 = 1;
/// Record-type tag bound into the hash preimage for domain separation
/// (`ADR-2 §Consequences`, "unambiguous framing").
pub const RECORD_TYPE_VOUCHER: &str = "voucher";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Debit,
    Credit,
}

/// One debit or credit line. Never stands alone — always part of a voucher.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Posting {
    pub account: AccountId,
    pub amount: Money,
    pub side: Side,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vat_code: Option<VatCode>,
}

impl Posting {
    /// Signed contribution to the balance: debit positive, credit negative.
    pub fn signed_amount(&self) -> Decimal {
        match self.side {
            Side::Debit => self.amount.amount(),
            Side::Credit => -self.amount.amount(),
        }
    }
}

/// A correction to a filed VAT return is posted after the period it corrects:
/// a voucher dated inside the period is that period's own voucher.
fn check_corrects_vat_period(period: &PeriodId, posting_date: Date) -> Result<(), ModelError> {
    if posting_date <= period.last_date() {
        return Err(ModelError::InvalidVoucherBody(format!(
            "corrects_vat_period {period} must be earlier than the period of posting_date \
             {posting_date}"
        )));
    }
    Ok(())
}

/// Shared local-invariant check over a set of postings.
pub(crate) fn check_postings(postings: &[Posting]) -> Result<(), ModelError> {
    if postings.len() < 2 {
        return Err(ModelError::InsufficientPostings(format!(
            "a voucher needs >= 2 postings, got {}",
            postings.len()
        )));
    }
    let currency = postings[0].amount.currency().clone();
    for (i, p) in postings.iter().enumerate() {
        if p.amount.currency() != &currency {
            return Err(ModelError::MixedCurrency(format!(
                "posting {i} currency {} != voucher currency {}",
                p.amount.currency(),
                currency
            )));
        }
        if p.amount.amount() <= Decimal::ZERO {
            return Err(ModelError::InvalidMoney(format!(
                "posting {i} amount must be > 0 (use the side for direction), got {}",
                p.amount.amount_str()
            )));
        }
    }
    let sum: Decimal = postings.iter().map(Posting::signed_amount).sum();
    if !sum.is_zero() {
        return Err(ModelError::UnbalancedVoucher(format!(
            "debits - credits must be 0, got {sum}"
        )));
    }
    Ok(())
}

/// Model-level wire invariant for a buyer VAT ID that the Domain has already
/// validated: the stored value is its normalized ASCII representation. Country
/// membership and EU-sale applicability remain Domain rules.
fn check_normalized_buyer_vat_id(buyer_vat_id: &str) -> Result<(), ModelError> {
    let canonical = buyer_vat_id.len() >= 4
        && buyer_vat_id.len() <= 14
        && buyer_vat_id.as_bytes()[..2]
            .iter()
            .all(u8::is_ascii_uppercase)
        && buyer_vat_id.as_bytes()[2..]
            .iter()
            .all(u8::is_ascii_alphanumeric)
        && !buyer_vat_id.bytes().any(|byte| byte.is_ascii_lowercase());
    if !canonical {
        return Err(ModelError::InvalidVoucherBody(
            "buyer_vat_id must be a normalized uppercase VAT ID".into(),
        ));
    }
    Ok(())
}

fn is_false(value: &bool) -> bool {
    !*value
}

// ----------------------------------------------------------------------------
// VoucherDraft — pre-seal, no number / hash. Enforces local invariants.
// ----------------------------------------------------------------------------

/// Invariant-bearing fields are **private**: a `VoucherDraft` can only be
/// obtained through `new` or the validating `Deserialize`, so `Σ=0`, `>=2`
/// postings and single-currency always hold. Accessors are read-only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoucherDraft {
    document_date: Date,
    posting_date: Date,
    description: String,
    postings: Vec<Posting>,
    attachment_ref: Option<Hash>,
    buyer_vat_id: Option<String>,
    /// Empty, one expansion (an ordinary expanded voucher), or the lines of one
    /// multi-line receipt. See [`expansions_to_wire`] for the stored form.
    vat_expansions: Vec<VatExpansion>,
    corrects_vat_period: Option<PeriodId>,
    opening_balance: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VoucherDraftWire {
    document_date: Date,
    posting_date: Date,
    description: String,
    postings: Vec<Posting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attachment_ref: Option<Hash>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    buyer_vat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vat_expansion: Option<VatExpansion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    vat_expansion_lines: Vec<VatExpansion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    corrects_vat_period: Option<PeriodId>,
    #[serde(default, skip_serializing_if = "is_false")]
    opening_balance: bool,
}

/// How a voucher's VAT expansions are stored. One expansion keeps the
/// `vat_expansion` member every voucher sealed before multi-line receipts used, so
/// its bytes are unchanged; the lines of a multi-line receipt are
/// `vat_expansion_lines`, at least two. Each form has one encoding, which keeps the
/// stored bytes canonical: both members, or a one-element line list, are refused.
fn expansions_to_wire(expansions: &[VatExpansion]) -> (Option<VatExpansion>, Vec<VatExpansion>) {
    match expansions {
        [single] => (Some(single.clone()), Vec::new()),
        lines => (None, lines.to_vec()),
    }
}

fn expansions_from_wire(
    single: Option<VatExpansion>,
    lines: Vec<VatExpansion>,
) -> Result<Vec<VatExpansion>, ModelError> {
    match (single, lines) {
        (None, lines) if lines.is_empty() => Ok(Vec::new()),
        (Some(single), lines) if lines.is_empty() => Ok(vec![single]),
        (None, lines) if lines.len() >= 2 => Ok(lines),
        (None, _) => Err(ModelError::InvalidVatExpansion(
            "vat_expansion_lines needs at least two lines; one is vat_expansion".into(),
        )),
        (Some(_), _) => Err(ModelError::InvalidVatExpansion(
            "a voucher carries vat_expansion or vat_expansion_lines, not both".into(),
        )),
    }
}

impl VoucherDraft {
    pub fn new(
        document_date: Date,
        posting_date: Date,
        description: String,
        postings: Vec<Posting>,
        attachment_ref: Option<Hash>,
    ) -> Result<Self, ModelError> {
        if description.trim().is_empty() {
            return Err(ModelError::EmptyDescription(
                "description must not be empty".into(),
            ));
        }
        check_postings(&postings)?;
        Ok(VoucherDraft {
            document_date,
            posting_date,
            description,
            postings,
            attachment_ref,
            buyer_vat_id: None,
            vat_expansions: Vec::new(),
            corrects_vat_period: None,
            opening_balance: false,
        })
    }

    pub fn document_date(&self) -> Date {
        self.document_date
    }
    pub fn posting_date(&self) -> Date {
        self.posting_date
    }
    pub fn description(&self) -> &str {
        &self.description
    }
    pub fn postings(&self) -> &[Posting] {
        &self.postings
    }
    pub fn attachment_ref(&self) -> Option<Hash> {
        self.attachment_ref
    }
    pub fn buyer_vat_id(&self) -> Option<&str> {
        self.buyer_vat_id.as_deref()
    }
    /// The VAT-A expansions: none, one, or one per line of a multi-line receipt.
    /// Every reader of VAT provenance goes through this list, so no line is missed.
    pub fn vat_expansions(&self) -> &[VatExpansion] {
        &self.vat_expansions
    }
    pub fn corrects_vat_period(&self) -> Option<&PeriodId> {
        self.corrects_vat_period.as_ref()
    }
    /// Whether this draft records opening balances brought from another system
    /// rather than an event of the fiscal year.
    pub fn is_opening_balance(&self) -> bool {
        self.opening_balance
    }
    /// Mark the voucher as an opening-balance entry.
    pub fn with_opening_balance(mut self, opening_balance: bool) -> Self {
        self.opening_balance = opening_balance;
        self
    }

    /// Mark the voucher as a correction to the VAT return of an earlier, already
    /// filed period: its VAT then belongs to that period's return and not to the
    /// return of the period it is posted in. Whether the named period is filed is
    /// the Ledger's check at the seal; here only the order is checked.
    pub fn with_corrects_vat_period(mut self, period: PeriodId) -> Result<Self, ModelError> {
        check_corrects_vat_period(&period, self.posting_date)?;
        if self.corrects_vat_period.is_some() {
            return Err(ModelError::InvalidVoucherBody(
                "corrects_vat_period is already set".into(),
            ));
        }
        self.corrects_vat_period = Some(period);
        Ok(self)
    }

    /// Attach a domain-validated, normalized buyer VAT ID while retaining `new`'s
    /// source-compatible signature for vouchers that do not carry one.
    pub fn with_buyer_vat_id(mut self, buyer_vat_id: String) -> Result<Self, ModelError> {
        check_normalized_buyer_vat_id(&buyer_vat_id)?;
        if self.buyer_vat_id.is_some() {
            return Err(ModelError::InvalidVoucherBody(
                "buyer VAT ID is already attached".into(),
            ));
        }
        self.buyer_vat_id = Some(buyer_vat_id);
        Ok(self)
    }

    /// Attach validated VAT-A expansion provenance while retaining `new`'s source-compatible signature.
    pub fn with_vat_expansion(self, vat_expansion: VatExpansion) -> Result<Self, ModelError> {
        self.with_expansions(vec![vat_expansion])
    }

    /// Attach the per-line expansions of one multi-line receipt (at least two).
    pub fn with_vat_expansion_lines(self, lines: Vec<VatExpansion>) -> Result<Self, ModelError> {
        if lines.len() < 2 {
            return Err(ModelError::InvalidVatExpansion(
                "a multi-line VAT expansion needs at least two lines".into(),
            ));
        }
        self.with_expansions(lines)
    }

    fn with_expansions(mut self, expansions: Vec<VatExpansion>) -> Result<Self, ModelError> {
        if !self.vat_expansions.is_empty() {
            return Err(ModelError::InvalidVatExpansion(
                "VAT expansion provenance is already attached".into(),
            ));
        }
        validate_expansions(&expansions, &self.postings)?;
        self.vat_expansions = expansions;
        Ok(self)
    }

    /// The currency shared by all postings (guaranteed non-empty & uniform by
    /// the constructor, so this cannot panic).
    pub fn currency(&self) -> &crate::newtype::Currency {
        self.postings[0].amount.currency()
    }
}

impl Serialize for VoucherDraft {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (vat_expansion, vat_expansion_lines) = expansions_to_wire(&self.vat_expansions);
        VoucherDraftWire {
            document_date: self.document_date,
            posting_date: self.posting_date,
            description: self.description.clone(),
            postings: self.postings.clone(),
            attachment_ref: self.attachment_ref,
            buyer_vat_id: self.buyer_vat_id.clone(),
            vat_expansion,
            vat_expansion_lines,
            corrects_vat_period: self.corrects_vat_period.clone(),
            opening_balance: self.opening_balance,
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for VoucherDraft {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let w = VoucherDraftWire::deserialize(d)?;
        VoucherDraft::new(
            w.document_date,
            w.posting_date,
            w.description,
            w.postings,
            w.attachment_ref,
        )
        .and_then(|draft| match w.buyer_vat_id {
            Some(buyer_vat_id) => draft.with_buyer_vat_id(buyer_vat_id),
            None => Ok(draft),
        })
        .and_then(|draft| {
            let expansions = expansions_from_wire(w.vat_expansion, w.vat_expansion_lines)?;
            if expansions.is_empty() {
                Ok(draft)
            } else {
                draft.with_expansions(expansions)
            }
        })
        .and_then(|draft| match w.corrects_vat_period {
            Some(period) => draft.with_corrects_vat_period(period),
            None => Ok(draft),
        })
        .map(|draft| draft.with_opening_balance(w.opening_balance))
        .map_err(D::Error::custom)
    }
}

// ----------------------------------------------------------------------------
// VoucherBody — the hashed fiscal record (canonicalized by the wire crate).
// prev_hash is chain glue (not a field); the hash is SHA256(prev_hash || wire).
// ----------------------------------------------------------------------------

/// Invariant-bearing fields are **private**: a `VoucherBody` is only reachable
/// through `from_draft` / `new` / the validating `Deserialize`, all of which
/// enforce the same checks. Accessors are read-only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoucherBody {
    wire_version: u32,
    schema_version: u32,
    number: u64,
    document_date: Date,
    posting_date: Date,
    description: String,
    postings: Vec<Posting>,
    attachment_ref: Option<Hash>,
    chart_version: String,
    buyer_vat_id: Option<String>,
    vat_expansions: Vec<VatExpansion>,
    corrects_vat_period: Option<PeriodId>,
    opening_balance: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VoucherBodyWire {
    wire_version: u32,
    schema_version: u32,
    record_type: String,
    number: u64,
    document_date: Date,
    posting_date: Date,
    description: String,
    postings: Vec<Posting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attachment_ref: Option<Hash>,
    chart_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    buyer_vat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vat_expansion: Option<VatExpansion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    vat_expansion_lines: Vec<VatExpansion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    corrects_vat_period: Option<PeriodId>,
    #[serde(default, skip_serializing_if = "is_false")]
    opening_balance: bool,
}

impl VoucherBody {
    /// The single validating constructor. Enforces: supported wire/schema
    /// versions, `number >= 1`, non-empty description and chart_version, and the
    /// posting invariants — so neither the write path nor the strict read path
    /// can mint a body the other would reject.
    #[allow(clippy::too_many_arguments)]
    fn new(
        wire_version: u32,
        schema_version: u32,
        number: u64,
        document_date: Date,
        posting_date: Date,
        description: String,
        postings: Vec<Posting>,
        attachment_ref: Option<Hash>,
        chart_version: String,
        buyer_vat_id: Option<String>,
        vat_expansions: Vec<VatExpansion>,
        corrects_vat_period: Option<PeriodId>,
        opening_balance: bool,
    ) -> Result<Self, ModelError> {
        if wire_version != WIRE_VERSION {
            return Err(ModelError::InvalidVoucherBody(format!(
                "unsupported wire_version {wire_version}"
            )));
        }
        if schema_version != SCHEMA_VERSION_VOUCHER {
            return Err(ModelError::InvalidVoucherBody(format!(
                "unsupported schema_version {schema_version}"
            )));
        }
        if number < 1 {
            return Err(ModelError::InvalidVoucherBody(
                "voucher number must be >= 1".into(),
            ));
        }
        if description.trim().is_empty() {
            return Err(ModelError::EmptyDescription(
                "description must not be empty".into(),
            ));
        }
        if chart_version.trim().is_empty() {
            return Err(ModelError::InvalidVoucherBody(
                "chart_version must not be empty".into(),
            ));
        }
        check_postings(&postings)?;
        if let Some(buyer_vat_id) = &buyer_vat_id {
            check_normalized_buyer_vat_id(buyer_vat_id)?;
        }
        validate_expansions(&vat_expansions, &postings)?;
        if let Some(period) = &corrects_vat_period {
            check_corrects_vat_period(period, posting_date)?;
        }
        Ok(VoucherBody {
            wire_version,
            schema_version,
            number,
            document_date,
            posting_date,
            description,
            postings,
            attachment_ref,
            chart_version,
            buyer_vat_id,
            vat_expansions,
            corrects_vat_period,
            opening_balance,
        })
    }

    /// Build a hashable body from a validated draft, an allocated number and
    /// the resolved chart version.
    pub fn from_draft(
        draft: &VoucherDraft,
        number: u64,
        chart_version: String,
    ) -> Result<Self, ModelError> {
        VoucherBody::new(
            WIRE_VERSION,
            SCHEMA_VERSION_VOUCHER,
            number,
            draft.document_date,
            draft.posting_date,
            draft.description.clone(),
            draft.postings.clone(),
            draft.attachment_ref,
            chart_version,
            draft.buyer_vat_id.clone(),
            draft.vat_expansions.clone(),
            draft.corrects_vat_period.clone(),
            draft.opening_balance,
        )
    }

    /// The draft this body was sealed from: every field except the number and
    /// chart version, which the seal added.
    pub fn draft(&self) -> VoucherDraft {
        VoucherDraft {
            document_date: self.document_date,
            posting_date: self.posting_date,
            description: self.description.clone(),
            postings: self.postings.clone(),
            attachment_ref: self.attachment_ref,
            buyer_vat_id: self.buyer_vat_id.clone(),
            vat_expansions: self.vat_expansions.clone(),
            corrects_vat_period: self.corrects_vat_period.clone(),
            opening_balance: self.opening_balance,
        }
    }

    pub fn wire_version(&self) -> u32 {
        self.wire_version
    }
    pub fn schema_version(&self) -> u32 {
        self.schema_version
    }
    pub fn number(&self) -> u64 {
        self.number
    }
    pub fn document_date(&self) -> Date {
        self.document_date
    }
    pub fn posting_date(&self) -> Date {
        self.posting_date
    }
    pub fn description(&self) -> &str {
        &self.description
    }
    pub fn postings(&self) -> &[Posting] {
        &self.postings
    }
    pub fn attachment_ref(&self) -> Option<Hash> {
        self.attachment_ref
    }
    pub fn chart_version(&self) -> &str {
        &self.chart_version
    }
    pub fn buyer_vat_id(&self) -> Option<&str> {
        self.buyer_vat_id.as_deref()
    }
    /// The VAT-A expansions: none, one, or one per line of a multi-line receipt.
    pub fn vat_expansions(&self) -> &[VatExpansion] {
        &self.vat_expansions
    }
    /// The filed VAT period this voucher corrects, when it is such a correction.
    pub fn corrects_vat_period(&self) -> Option<&PeriodId> {
        self.corrects_vat_period.as_ref()
    }
    /// Whether this sealed voucher records opening balances brought from another
    /// system rather than an event of the fiscal year.
    pub fn is_opening_balance(&self) -> bool {
        self.opening_balance
    }

    /// Whether the voucher's VAT belongs to the return of `period`: the period it
    /// is posted in, unless it was sealed as a correction to an earlier period's
    /// return, and then that period only. Every VAT derivation selects vouchers
    /// through this, so a correction is counted in exactly one return.
    pub fn in_vat_period(&self, period: &PeriodId) -> bool {
        match &self.corrects_vat_period {
            Some(corrected) => corrected == period,
            None => period.contains(self.posting_date),
        }
    }

    /// A period whose return the voucher's VAT belongs to
    /// ([`Self::in_vat_period`]), for deriving one voucher's own figures.
    pub fn own_vat_period(&self) -> PeriodId {
        self.corrects_vat_period
            .clone()
            .unwrap_or_else(|| PeriodId::containing(self.posting_date))
    }
}

impl Serialize for VoucherBody {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (vat_expansion, vat_expansion_lines) = expansions_to_wire(&self.vat_expansions);
        VoucherBodyWire {
            wire_version: self.wire_version,
            schema_version: self.schema_version,
            record_type: RECORD_TYPE_VOUCHER.to_string(),
            number: self.number,
            document_date: self.document_date,
            posting_date: self.posting_date,
            description: self.description.clone(),
            postings: self.postings.clone(),
            attachment_ref: self.attachment_ref,
            chart_version: self.chart_version.clone(),
            buyer_vat_id: self.buyer_vat_id.clone(),
            vat_expansion,
            vat_expansion_lines,
            corrects_vat_period: self.corrects_vat_period.clone(),
            opening_balance: self.opening_balance,
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for VoucherBody {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let w = VoucherBodyWire::deserialize(d)?;
        if w.record_type != RECORD_TYPE_VOUCHER {
            return Err(D::Error::custom(format!(
                "INVALID_RECORD_TYPE: expected {RECORD_TYPE_VOUCHER:?}, got {:?}",
                w.record_type
            )));
        }
        // All other invariants (wire/schema version, number >= 1, non-empty
        // description/chart_version, posting invariants) go through the single
        // validating constructor — the strict read path cannot accept a body the
        // write path would refuse to mint.
        VoucherBody::new(
            w.wire_version,
            w.schema_version,
            w.number,
            w.document_date,
            w.posting_date,
            w.description,
            w.postings,
            w.attachment_ref,
            w.chart_version,
            w.buyer_vat_id,
            expansions_from_wire(w.vat_expansion, w.vat_expansion_lines)
                .map_err(D::Error::custom)?,
            w.corrects_vat_period,
            w.opening_balance,
        )
        .map_err(D::Error::custom)
    }
}
