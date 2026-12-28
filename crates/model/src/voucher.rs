//! Voucher / Posting types and the **local** invariants they enforce
//! (`candidate.md §3/§4`): balance `Σ = 0`, `>= 2` postings, single currency.
//! These are constructor invariants that `serde` deserialize must not bypass,
//! so the draft and both body schemas hand-write `Deserialize` to route through
//! the validating constructor.

use std::fmt;
use std::str::FromStr;

use rust_decimal::Decimal;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};

use crate::error::ModelError;
use crate::newtype::{AccountId, Date, Hash, Money, VatCode};
use crate::period::PeriodId;
use crate::vat_expansion::{validate_expansions, VatExpansion};

/// Current wire-format profile revision (`ADR-2 §Decision.2`).
pub const WIRE_VERSION: u32 = 1;
/// Schema version of the legacy hashed voucher body.
pub const SCHEMA_VERSION_VOUCHER: u32 = 1;
/// Schema version of the identity-bearing numberless voucher body.
pub const SCHEMA_VERSION_VOUCHER_V2: u32 = 2;
/// Record-type tag bound into the hash preimage for domain separation
/// (`ADR-2 §Consequences`, "unambiguous framing").
pub const RECORD_TYPE_VOUCHER: &str = "voucher";
/// Record-type tag of the identity-bearing numberless voucher body.
pub const RECORD_TYPE_VOUCHER_V2: &str = "voucher-v2";
/// Schema version of the tagged reversal body.
pub const SCHEMA_VERSION_VOUCHER_REVERSAL: u32 = 3;
/// Record-type tag of the tagged reversal body.
pub const RECORD_TYPE_VOUCHER_REVERSAL: &str = "voucher-reversal";
/// ASCII domain separation prefix hashed with the OS entropy of a new document ID.
pub const DOCUMENT_ID_DOMAIN: &[u8] = b"document-id/v1:";
/// Random bytes hashed into one generated document ID.
pub const DOCUMENT_ID_ENTROPY_BYTES: usize = 16;
/// Fresh draws attempted when a document ID collides before the generator fails closed.
pub const DOCUMENT_ID_GENERATION_ATTEMPTS: usize = 8;
/// ASCII domain separation prefix hashed with the OS entropy of a new voucher ID.
pub const VOUCHER_ID_DOMAIN: &[u8] = b"voucher-id/v1:";
/// Random bytes hashed into one generated voucher ID.
pub const VOUCHER_ID_ENTROPY_BYTES: usize = 16;
/// Minimum prefix length after `v-` accepted for a discovery lookup.
pub const MIN_VOUCHER_ID_PREFIX_DIGITS: usize = 8;
/// Fresh draws attempted when an ID collides before the generator fails closed.
pub const VOUCHER_ID_GENERATION_ATTEMPTS: usize = 8;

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

// ----------------------------------------------------------------------------
// VoucherId, discovery prefixes and version snapshots
// ----------------------------------------------------------------------------

/// The permanent identity of a voucher: `v-<32 lowercase hex>` generated from
/// OS entropy, or `legacy-<decimal>` for a migrated voucher whose permanent
/// number came from the old store. The two forms are disjoint by prefix, and
/// neither encodes mutable content.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VoucherId(String);

impl VoucherId {
    /// Parse a complete ID; writes require a full ID, never a prefix.
    pub fn parse(text: &str) -> Result<Self, ModelError> {
        if let Some(hex_digits) = text.strip_prefix("v-") {
            if hex_digits.len() == 32
                && hex_digits
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Ok(VoucherId(text.to_owned()));
            }
            return Err(ModelError::InvalidVoucherId(format!(
                "generated voucher ID must be v- followed by 32 lowercase hex digits, got {text:?}"
            )));
        }
        if let Some(decimal) = text.strip_prefix("legacy-") {
            if decimal.is_empty()
                || decimal.starts_with('0')
                || !decimal.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(ModelError::InvalidVoucherId(format!(
                    "legacy voucher ID must be legacy- followed by a positive decimal number, got {text:?}"
                )));
            }
            let number: u64 = decimal.parse().map_err(|_| {
                ModelError::InvalidVoucherId(format!("legacy voucher ID is out of range: {text:?}"))
            })?;
            if number == 0 {
                return Err(ModelError::InvalidVoucherId(format!(
                    "legacy voucher ID must be positive, got {text:?}"
                )));
            }
            return Ok(VoucherId(text.to_owned()));
        }
        Err(ModelError::InvalidVoucherId(format!(
            "expected v-<32 lowercase hex digits> or legacy-<decimal>, got {text:?}"
        )))
    }

    /// Hash 16 entropy bytes with `SHA256(ASCII("voucher-id/v1:") || bytes)`
    /// and encode the first 128 bits as `v-` plus 32 lowercase hex digits.
    pub fn from_entropy(entropy: [u8; VOUCHER_ID_ENTROPY_BYTES]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(VOUCHER_ID_DOMAIN);
        hasher.update(entropy);
        let digest = hasher.finalize();
        VoucherId(format!(
            "v-{}",
            hex::encode(&digest[..VOUCHER_ID_ENTROPY_BYTES])
        ))
    }

    /// The disjoint ID of a migrated voucher carrying its legacy number.
    pub fn legacy(number: u64) -> Result<Self, ModelError> {
        if number == 0 {
            return Err(ModelError::InvalidVoucherId(
                "legacy voucher ID must be positive".into(),
            ));
        }
        Ok(VoucherId(format!("legacy-{number}")))
    }

    /// Generate one new ID from the operating system's random source.
    pub fn generate() -> Result<Self, ModelError> {
        Self::generate_with(&mut OsEntropy)
    }

    /// Generate one new ID from an injected entropy source.
    pub fn generate_with(entropy: &mut impl VoucherIdEntropy) -> Result<Self, ModelError> {
        let mut bytes = [0u8; VOUCHER_ID_ENTROPY_BYTES];
        entropy.fill(&mut bytes)?;
        Ok(Self::from_entropy(bytes))
    }

    /// Generate an ID whose full value is not taken by any reservation or
    /// registry entry, retrying a fresh draw on collision and failing closed
    /// when the attempts are exhausted.
    pub fn generate_unused(taken: impl FnMut(&VoucherId) -> bool) -> Result<Self, ModelError> {
        Self::generate_unused_with(&mut OsEntropy, taken)
    }

    /// [`Self::generate_unused`] from an injected entropy source.
    pub fn generate_unused_with(
        entropy: &mut impl VoucherIdEntropy,
        mut taken: impl FnMut(&VoucherId) -> bool,
    ) -> Result<Self, ModelError> {
        for _ in 0..VOUCHER_ID_GENERATION_ATTEMPTS {
            let id = Self::generate_with(entropy)?;
            if !taken(&id) {
                return Ok(id);
            }
        }
        Err(ModelError::VoucherIdCollision(format!(
            "no unused voucher ID after {VOUCHER_ID_GENERATION_ATTEMPTS} fresh draws"
        )))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_legacy(&self) -> bool {
        self.0.starts_with("legacy-")
    }

    pub fn is_generated(&self) -> bool {
        self.0.starts_with("v-")
    }

    /// The legacy number an ID represents, if it is a legacy ID.
    pub fn legacy_number(&self) -> Option<u64> {
        self.0.strip_prefix("legacy-")?.parse().ok()
    }
}

impl fmt::Display for VoucherId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for VoucherId {
    type Err = ModelError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        VoucherId::parse(s)
    }
}

impl Serialize for VoucherId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for VoucherId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        VoucherId::parse(&String::deserialize(d)?).map_err(D::Error::custom)
    }
}

/// A source of the 16 random bytes hashed into a generated voucher ID.
/// Production uses [`OsEntropy`]; tests inject a deterministic source.
pub trait VoucherIdEntropy {
    fn fill(&mut self, bytes: &mut [u8; VOUCHER_ID_ENTROPY_BYTES]) -> Result<(), ModelError>;
}

/// The operating system's cryptographically secure random source.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsEntropy;

impl VoucherIdEntropy for OsEntropy {
    fn fill(&mut self, bytes: &mut [u8; VOUCHER_ID_ENTROPY_BYTES]) -> Result<(), ModelError> {
        getrandom::fill(bytes).map_err(|e| ModelError::VoucherIdEntropy(e.to_string()))
    }
}

/// A discovery prefix of a generated voucher ID: `v-` followed by 8 to 32
/// lowercase hex digits. It is only for looking up a unique ID in a read
/// listing (including void history), never for a write reference.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VoucherIdPrefix(String);

impl VoucherIdPrefix {
    pub fn parse(text: &str) -> Result<Self, ModelError> {
        let Some(hex_digits) = text.strip_prefix("v-") else {
            return Err(ModelError::InvalidVoucherIdPrefix(format!(
                "a voucher ID prefix starts with v-, got {text:?}"
            )));
        };
        if hex_digits.len() < MIN_VOUCHER_ID_PREFIX_DIGITS {
            return Err(ModelError::InvalidVoucherIdPrefix(format!(
                "a voucher ID prefix needs at least {MIN_VOUCHER_ID_PREFIX_DIGITS} hex digits after v-, got {text:?}"
            )));
        }
        if hex_digits.len() > 32 {
            return Err(ModelError::InvalidVoucherIdPrefix(format!(
                "a voucher ID prefix has at most 32 hex digits after v-, got {text:?}"
            )));
        }
        if !hex_digits
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(ModelError::InvalidVoucherIdPrefix(format!(
                "a voucher ID prefix accepts lowercase hex digits only, got {text:?}"
            )));
        }
        Ok(VoucherIdPrefix(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn hex_digits(&self) -> &str {
        &self.0[2..]
    }

    pub fn matches(&self, id: &VoucherId) -> bool {
        id.as_str()
            .strip_prefix("v-")
            .is_some_and(|hex_digits| hex_digits.starts_with(self.hex_digits()))
    }

    /// Find the one ID in the searched history starting with this prefix.
    /// Callers pass the full history, including void tombstones.
    pub fn resolve<'a, I>(&self, ids: I) -> Result<VoucherId, ModelError>
    where
        I: IntoIterator<Item = &'a VoucherId>,
    {
        let mut found: Option<&VoucherId> = None;
        for id in ids {
            if self.matches(id) {
                if found.is_some_and(|previous| previous != id) {
                    return Err(ModelError::AmbiguousVoucherIdPrefix(format!(
                        "prefix {} matches more than one voucher ID; give more digits",
                        self.0
                    )));
                }
                found = Some(id);
            }
        }
        found.cloned().ok_or_else(|| {
            ModelError::VoucherIdNotFound(format!("no voucher ID starts with {}", self.0))
        })
    }
}

impl fmt::Display for VoucherIdPrefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for VoucherIdPrefix {
    type Err = ModelError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        VoucherIdPrefix::parse(s)
    }
}

/// The exact version of one voucher content a decision was made against:
/// identity, registry version and content hash.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VoucherSnapshot {
    id: VoucherId,
    version: u64,
    content_hash: Hash,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VoucherSnapshotWire {
    id: VoucherId,
    version: u64,
    content_hash: Hash,
}

impl VoucherSnapshot {
    pub fn new(id: VoucherId, version: u64, content_hash: Hash) -> Result<Self, ModelError> {
        if version == 0 {
            return Err(ModelError::InvalidVoucherSnapshot(
                "voucher version must be >= 1".into(),
            ));
        }
        Ok(VoucherSnapshot {
            id,
            version,
            content_hash,
        })
    }

    pub fn id(&self) -> &VoucherId {
        &self.id
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn content_hash(&self) -> Hash {
        self.content_hash
    }
}

impl Serialize for VoucherSnapshot {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        VoucherSnapshotWire {
            id: self.id.clone(),
            version: self.version,
            content_hash: self.content_hash,
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for VoucherSnapshot {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let w = VoucherSnapshotWire::deserialize(d)?;
        VoucherSnapshot::new(w.id, w.version, w.content_hash).map_err(D::Error::custom)
    }
}

// ----------------------------------------------------------------------------
// SlotId and DocumentId
// ----------------------------------------------------------------------------

/// A logical voucher slot, named by its first ordinary entry ID and never
/// reassigned. It is a distinct type from [`VoucherId`] so slot lookup and
/// historical entry lookup cannot be confused even where their text coincides.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlotId(VoucherId);

impl SlotId {
    pub fn parse(text: &str) -> Result<Self, ModelError> {
        Ok(SlotId(VoucherId::parse(text)?))
    }

    pub fn from_voucher_id(id: VoucherId) -> Self {
        SlotId(id)
    }

    pub fn as_voucher_id(&self) -> &VoucherId {
        &self.0
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for SlotId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for SlotId {
    type Err = ModelError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        SlotId::parse(s)
    }
}

impl Serialize for SlotId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}

impl<'de> Deserialize<'de> for SlotId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(SlotId(VoucherId::deserialize(d)?))
    }
}

/// A permanent document identity in the disjoint `d-<32 lowercase hex>` namespace,
/// generated from OS entropy and collision checked on first persistence.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocumentId(String);

impl DocumentId {
    pub fn parse(text: &str) -> Result<Self, ModelError> {
        let Some(hex_digits) = text.strip_prefix("d-") else {
            return Err(ModelError::InvalidDocumentId(format!(
                "expected d-<32 lowercase hex digits>, got {text:?}"
            )));
        };
        if hex_digits.len() == 32
            && hex_digits
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            Ok(DocumentId(text.to_owned()))
        } else {
            Err(ModelError::InvalidDocumentId(format!(
                "document ID must be d- followed by 32 lowercase hex digits, got {text:?}"
            )))
        }
    }

    pub fn from_entropy(entropy: [u8; DOCUMENT_ID_ENTROPY_BYTES]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(DOCUMENT_ID_DOMAIN);
        hasher.update(entropy);
        let digest = hasher.finalize();
        DocumentId(format!(
            "d-{}",
            hex::encode(&digest[..DOCUMENT_ID_ENTROPY_BYTES])
        ))
    }

    pub fn generate() -> Result<Self, ModelError> {
        let mut entropy = OsEntropy;
        let mut bytes = [0u8; DOCUMENT_ID_ENTROPY_BYTES];
        entropy.fill(&mut bytes)?;
        Ok(Self::from_entropy(bytes))
    }

    pub fn generate_unused(taken: impl FnMut(&DocumentId) -> bool) -> Result<Self, ModelError> {
        let mut taken = taken;
        for _ in 0..DOCUMENT_ID_GENERATION_ATTEMPTS {
            let id = Self::generate()?;
            if !taken(&id) {
                return Ok(id);
            }
        }
        Err(ModelError::VoucherIdCollision(format!(
            "no unused document ID after {DOCUMENT_ID_GENERATION_ATTEMPTS} fresh draws"
        )))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DocumentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for DocumentId {
    type Err = ModelError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        DocumentId::parse(s)
    }
}

impl Serialize for DocumentId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for DocumentId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        DocumentId::parse(&String::deserialize(d)?).map_err(D::Error::custom)
    }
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
    /// The exact other voucher version this voucher corrects, when it is a
    /// structured correction. Separate from `corrects_vat_period`.
    corrects: Option<VoucherSnapshot>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    corrects: Option<VoucherSnapshot>,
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
            corrects: None,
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
    /// The exact other voucher version this voucher corrects, when linked as a
    /// structured correction rather than a VAT-period correction.
    pub fn corrects(&self) -> Option<&VoucherSnapshot> {
        self.corrects.as_ref()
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

    /// Bind this voucher to the exact version of the voucher it corrects.
    /// Whether that target is live is the Ledger's check under lock; here only
    /// the snapshot is carried, once.
    pub fn with_corrects(mut self, corrects: VoucherSnapshot) -> Result<Self, ModelError> {
        if self.corrects.is_some() {
            return Err(ModelError::InvalidVoucherBody(
                "corrects is already set".into(),
            ));
        }
        self.corrects = Some(corrects);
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
            corrects: self.corrects.clone(),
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
        .and_then(|draft| match w.corrects {
            Some(corrects) => draft.with_corrects(corrects),
            None => Ok(draft),
        })
        .map_err(D::Error::custom)
    }
}

// ----------------------------------------------------------------------------
// VoucherFields — the validated accounting fields shared by both body schemas
// ----------------------------------------------------------------------------

/// The validated accounting fields of a voucher, shared by the legacy numbered
/// body and the identity-bearing numberless body. Domain calculations consume
/// these fields rather than reconstructing a legacy serialization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoucherFields {
    document_date: Date,
    posting_date: Date,
    description: String,
    postings: Vec<Posting>,
    attachment_ref: Option<Hash>,
    chart_version: String,
    buyer_vat_id: Option<String>,
    vat_expansions: Vec<VatExpansion>,
    corrects_vat_period: Option<PeriodId>,
    corrects: Option<VoucherSnapshot>,
}

impl VoucherFields {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        document_date: Date,
        posting_date: Date,
        description: String,
        postings: Vec<Posting>,
        attachment_ref: Option<Hash>,
        chart_version: String,
        buyer_vat_id: Option<String>,
        vat_expansions: Vec<VatExpansion>,
        corrects_vat_period: Option<PeriodId>,
        corrects: Option<VoucherSnapshot>,
    ) -> Result<Self, ModelError> {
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
        Ok(VoucherFields {
            document_date,
            posting_date,
            description,
            postings,
            attachment_ref,
            chart_version,
            buyer_vat_id,
            vat_expansions,
            corrects_vat_period,
            corrects,
        })
    }

    /// Validate a draft with its resolved chart version.
    pub fn from_draft(draft: &VoucherDraft, chart_version: String) -> Result<Self, ModelError> {
        VoucherFields::new(
            draft.document_date,
            draft.posting_date,
            draft.description.clone(),
            draft.postings.clone(),
            draft.attachment_ref,
            chart_version,
            draft.buyer_vat_id.clone(),
            draft.vat_expansions.clone(),
            draft.corrects_vat_period.clone(),
            draft.corrects.clone(),
        )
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
    /// The exact other voucher version this voucher corrects, when linked as a
    /// structured correction.
    pub fn corrects(&self) -> Option<&VoucherSnapshot> {
        self.corrects.as_ref()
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

    fn to_draft(&self) -> VoucherDraft {
        VoucherDraft {
            document_date: self.document_date,
            posting_date: self.posting_date,
            description: self.description.clone(),
            postings: self.postings.clone(),
            attachment_ref: self.attachment_ref,
            buyer_vat_id: self.buyer_vat_id.clone(),
            vat_expansions: self.vat_expansions.clone(),
            corrects_vat_period: self.corrects_vat_period.clone(),
            corrects: self.corrects.clone(),
        }
    }
}

// ----------------------------------------------------------------------------
// VoucherBody — the legacy hashed fiscal record (canonicalized by wire crate).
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
    fields: VoucherFields,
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
        let fields = VoucherFields::new(
            document_date,
            posting_date,
            description,
            postings,
            attachment_ref,
            chart_version,
            buyer_vat_id,
            vat_expansions,
            corrects_vat_period,
            None,
        )?;
        Ok(VoucherBody {
            wire_version,
            schema_version,
            number,
            fields,
        })
    }

    /// Build a hashable body from a validated draft, an allocated number and
    /// the resolved chart version.
    pub fn from_draft(
        draft: &VoucherDraft,
        number: u64,
        chart_version: String,
    ) -> Result<Self, ModelError> {
        if draft.corrects().is_some() {
            return Err(ModelError::InvalidVoucherBody(
                "the legacy numbered body cannot carry a structured correction target".into(),
            ));
        }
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
        )
    }

    /// The draft this body was sealed from: every field except the number and
    /// chart version, which the seal added.
    pub fn draft(&self) -> VoucherDraft {
        self.fields.to_draft()
    }

    /// The validated accounting fields shared with the numberless body.
    pub fn fields(&self) -> &VoucherFields {
        &self.fields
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
        self.fields.document_date()
    }
    pub fn posting_date(&self) -> Date {
        self.fields.posting_date()
    }
    pub fn description(&self) -> &str {
        self.fields.description()
    }
    pub fn postings(&self) -> &[Posting] {
        self.fields.postings()
    }
    pub fn attachment_ref(&self) -> Option<Hash> {
        self.fields.attachment_ref()
    }
    pub fn chart_version(&self) -> &str {
        self.fields.chart_version()
    }
    pub fn buyer_vat_id(&self) -> Option<&str> {
        self.fields.buyer_vat_id()
    }
    /// The VAT-A expansions: none, one, or one per line of a multi-line receipt.
    pub fn vat_expansions(&self) -> &[VatExpansion] {
        self.fields.vat_expansions()
    }
    /// The filed VAT period this voucher corrects, when it is such a correction.
    pub fn corrects_vat_period(&self) -> Option<&PeriodId> {
        self.fields.corrects_vat_period()
    }
    /// Structured correction targets are carried only by the numberless body.
    pub fn corrects(&self) -> Option<&VoucherSnapshot> {
        self.fields.corrects()
    }

    /// Whether the voucher's VAT belongs to the return of `period`: the period it
    /// is posted in, unless it was sealed as a correction to an earlier period's
    /// return, and then that period only. Every VAT derivation selects vouchers
    /// through this, so a correction is counted in exactly one return.
    pub fn in_vat_period(&self, period: &PeriodId) -> bool {
        self.fields.in_vat_period(period)
    }

    /// A period whose return the voucher's VAT belongs to
    /// ([`Self::in_vat_period`]), for deriving one voucher's own figures.
    pub fn own_vat_period(&self) -> PeriodId {
        self.fields.own_vat_period()
    }
}

impl Serialize for VoucherBody {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (vat_expansion, vat_expansion_lines) = expansions_to_wire(&self.fields.vat_expansions);
        VoucherBodyWire {
            wire_version: self.wire_version,
            schema_version: self.schema_version,
            record_type: RECORD_TYPE_VOUCHER.to_string(),
            number: self.number,
            document_date: self.fields.document_date,
            posting_date: self.fields.posting_date,
            description: self.fields.description.clone(),
            postings: self.fields.postings.clone(),
            attachment_ref: self.fields.attachment_ref,
            chart_version: self.fields.chart_version.clone(),
            buyer_vat_id: self.fields.buyer_vat_id.clone(),
            vat_expansion,
            vat_expansion_lines,
            corrects_vat_period: self.fields.corrects_vat_period.clone(),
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
        )
        .map_err(D::Error::custom)
    }
}

// ----------------------------------------------------------------------------
// VoucherBodyV2 — the identity-bearing, numberless hashed record.
// ----------------------------------------------------------------------------

/// Invariant-bearing fields are **private**: a `VoucherBodyV2` is only reachable
/// through `from_draft` / `new` / the validating `Deserialize`, all of which
/// enforce the same checks. Its wire form carries the full voucher ID and has no
/// number member at all — not zero, null or a fabricated legacy body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoucherBodyV2 {
    wire_version: u32,
    schema_version: u32,
    id: VoucherId,
    fields: VoucherFields,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VoucherBodyV2Wire {
    wire_version: u32,
    schema_version: u32,
    record_type: String,
    id: VoucherId,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    corrects: Option<VoucherSnapshot>,
}

impl VoucherBodyV2 {
    #[allow(clippy::too_many_arguments)]
    fn new(
        wire_version: u32,
        schema_version: u32,
        id: VoucherId,
        document_date: Date,
        posting_date: Date,
        description: String,
        postings: Vec<Posting>,
        attachment_ref: Option<Hash>,
        chart_version: String,
        buyer_vat_id: Option<String>,
        vat_expansions: Vec<VatExpansion>,
        corrects_vat_period: Option<PeriodId>,
        corrects: Option<VoucherSnapshot>,
    ) -> Result<Self, ModelError> {
        if wire_version != WIRE_VERSION {
            return Err(ModelError::InvalidVoucherBody(format!(
                "unsupported wire_version {wire_version}"
            )));
        }
        if schema_version != SCHEMA_VERSION_VOUCHER_V2 {
            return Err(ModelError::InvalidVoucherBody(format!(
                "unsupported schema_version {schema_version}"
            )));
        }
        let fields = VoucherFields::new(
            document_date,
            posting_date,
            description,
            postings,
            attachment_ref,
            chart_version,
            buyer_vat_id,
            vat_expansions,
            corrects_vat_period,
            corrects,
        )?;
        if fields.corrects().is_some_and(|target| target.id() == &id) {
            return Err(ModelError::InvalidVoucherBody(
                "a voucher cannot correct itself".into(),
            ));
        }
        Ok(VoucherBodyV2 {
            wire_version,
            schema_version,
            id,
            fields,
        })
    }

    /// Build the numberless hashable body for a draft under its permanent ID
    /// and resolved chart version.
    pub fn from_draft(
        draft: &VoucherDraft,
        id: VoucherId,
        chart_version: String,
    ) -> Result<Self, ModelError> {
        VoucherBodyV2::new(
            WIRE_VERSION,
            SCHEMA_VERSION_VOUCHER_V2,
            id,
            draft.document_date,
            draft.posting_date,
            draft.description.clone(),
            draft.postings.clone(),
            draft.attachment_ref,
            chart_version,
            draft.buyer_vat_id.clone(),
            draft.vat_expansions.clone(),
            draft.corrects_vat_period.clone(),
            draft.corrects.clone(),
        )
    }

    /// The draft this body was sealed from: every field except the ID and chart
    /// version, which persistence resolved.
    pub fn draft(&self) -> VoucherDraft {
        self.fields.to_draft()
    }

    /// The validated accounting fields shared with the legacy body.
    pub fn fields(&self) -> &VoucherFields {
        &self.fields
    }

    pub fn wire_version(&self) -> u32 {
        self.wire_version
    }
    pub fn schema_version(&self) -> u32 {
        self.schema_version
    }
    pub fn id(&self) -> &VoucherId {
        &self.id
    }
    pub fn document_date(&self) -> Date {
        self.fields.document_date()
    }
    pub fn posting_date(&self) -> Date {
        self.fields.posting_date()
    }
    pub fn description(&self) -> &str {
        self.fields.description()
    }
    pub fn postings(&self) -> &[Posting] {
        self.fields.postings()
    }
    pub fn attachment_ref(&self) -> Option<Hash> {
        self.fields.attachment_ref()
    }
    pub fn chart_version(&self) -> &str {
        self.fields.chart_version()
    }
    pub fn buyer_vat_id(&self) -> Option<&str> {
        self.fields.buyer_vat_id()
    }
    pub fn vat_expansions(&self) -> &[VatExpansion] {
        self.fields.vat_expansions()
    }
    pub fn corrects_vat_period(&self) -> Option<&PeriodId> {
        self.fields.corrects_vat_period()
    }
    pub fn corrects(&self) -> Option<&VoucherSnapshot> {
        self.fields.corrects()
    }
    pub fn in_vat_period(&self, period: &PeriodId) -> bool {
        self.fields.in_vat_period(period)
    }
    pub fn own_vat_period(&self) -> PeriodId {
        self.fields.own_vat_period()
    }
}

impl Serialize for VoucherBodyV2 {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (vat_expansion, vat_expansion_lines) = expansions_to_wire(&self.fields.vat_expansions);
        VoucherBodyV2Wire {
            wire_version: self.wire_version,
            schema_version: self.schema_version,
            record_type: RECORD_TYPE_VOUCHER_V2.to_string(),
            id: self.id.clone(),
            document_date: self.fields.document_date,
            posting_date: self.fields.posting_date,
            description: self.fields.description.clone(),
            postings: self.fields.postings.clone(),
            attachment_ref: self.fields.attachment_ref,
            chart_version: self.fields.chart_version.clone(),
            buyer_vat_id: self.fields.buyer_vat_id.clone(),
            vat_expansion,
            vat_expansion_lines,
            corrects_vat_period: self.fields.corrects_vat_period.clone(),
            corrects: self.fields.corrects.clone(),
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for VoucherBodyV2 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let w = VoucherBodyV2Wire::deserialize(d)?;
        if w.record_type != RECORD_TYPE_VOUCHER_V2 {
            return Err(D::Error::custom(format!(
                "INVALID_RECORD_TYPE: expected {RECORD_TYPE_VOUCHER_V2:?}, got {:?}",
                w.record_type
            )));
        }
        VoucherBodyV2::new(
            w.wire_version,
            w.schema_version,
            w.id,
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
            w.corrects,
        )
        .map_err(D::Error::custom)
    }
}

// ----------------------------------------------------------------------------
// VoucherReversal — the tagged reversal body
// ----------------------------------------------------------------------------

/// A reversal entry is immutable and carries no caller-supplied amounts, dates,
/// VAT expansion, number or correction link: only its own ID, the exact target
/// snapshot it cancels and the target's content sequence. Only the writer
/// constructs one; the strict read path rebuilds and byte-compares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoucherReversal {
    wire_version: u32,
    schema_version: u32,
    id: VoucherId,
    target: VoucherSnapshot,
    target_seq: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VoucherReversalWire {
    wire_version: u32,
    schema_version: u32,
    record_type: String,
    id: VoucherId,
    target: VoucherSnapshot,
    target_seq: u64,
}

impl VoucherReversal {
    pub fn new(
        wire_version: u32,
        schema_version: u32,
        id: VoucherId,
        target: VoucherSnapshot,
        target_seq: u64,
    ) -> Result<Self, ModelError> {
        if wire_version != WIRE_VERSION {
            return Err(ModelError::InvalidVoucherBody(format!(
                "unsupported wire_version {wire_version}"
            )));
        }
        if schema_version != SCHEMA_VERSION_VOUCHER_REVERSAL {
            return Err(ModelError::InvalidVoucherBody(format!(
                "unsupported schema_version {schema_version}"
            )));
        }
        if target_seq < 1 {
            return Err(ModelError::InvalidVoucherBody(
                "reversal target_seq must be >= 1".into(),
            ));
        }
        if target.id() == &id {
            return Err(ModelError::InvalidVoucherBody(
                "a reversal cannot target itself".into(),
            ));
        }
        Ok(VoucherReversal {
            wire_version,
            schema_version,
            id,
            target,
            target_seq,
        })
    }

    pub fn from_target(
        id: VoucherId,
        target: VoucherSnapshot,
        target_seq: u64,
    ) -> Result<Self, ModelError> {
        Self::new(
            WIRE_VERSION,
            SCHEMA_VERSION_VOUCHER_REVERSAL,
            id,
            target,
            target_seq,
        )
    }

    pub fn wire_version(&self) -> u32 {
        self.wire_version
    }
    pub fn schema_version(&self) -> u32 {
        self.schema_version
    }
    pub fn id(&self) -> &VoucherId {
        &self.id
    }
    pub fn target(&self) -> &VoucherSnapshot {
        &self.target
    }
    pub fn target_seq(&self) -> u64 {
        self.target_seq
    }
}

impl Serialize for VoucherReversal {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        VoucherReversalWire {
            wire_version: self.wire_version,
            schema_version: self.schema_version,
            record_type: RECORD_TYPE_VOUCHER_REVERSAL.to_string(),
            id: self.id.clone(),
            target: self.target.clone(),
            target_seq: self.target_seq,
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for VoucherReversal {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let w = VoucherReversalWire::deserialize(d)?;
        if w.record_type != RECORD_TYPE_VOUCHER_REVERSAL {
            return Err(D::Error::custom(format!(
                "INVALID_RECORD_TYPE: expected {RECORD_TYPE_VOUCHER_REVERSAL:?}, got {:?}",
                w.record_type
            )));
        }
        VoucherReversal::new(
            w.wire_version,
            w.schema_version,
            w.id,
            w.target,
            w.target_seq,
        )
        .map_err(D::Error::custom)
    }
}

/// A stored journal entry body: an ordinary numberless body or a tagged reversal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoucherEntryBody {
    Ordinary(VoucherBodyV2),
    Reversal(VoucherReversal),
}

impl VoucherEntryBody {
    pub fn id(&self) -> &VoucherId {
        match self {
            VoucherEntryBody::Ordinary(body) => body.id(),
            VoucherEntryBody::Reversal(body) => body.id(),
        }
    }
}
