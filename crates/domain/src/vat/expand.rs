use super::*;
use aggountant_model::{
    GeneratedVatLeg, GeneratedVatRole, VatExpansion, VatExpansionDeductibility,
    VatExpansionDeductibilityProvenance as ModelDeductibilityProvenance, VatExpansionScope,
    VatExpansionTreatment, VAT_EXPANSION_VERSION,
};
use rust_decimal::prelude::ToPrimitive;
use sha2::{Digest, Sha256};

/// Deductible **domestic** input VAT (ostovähennys-ALV) — Pattern B, and the input
/// leg of a **non-EU** reverse charge. `1763 Arvonlisäverosaaminen`.
pub(super) const ACCT_INPUT_VAT_DOMESTIC: &str = "1763";
/// Deductible input VAT on an **EU reverse-charge service** acquisition (`1798`),
/// paired with output account `2992` by the legacy chartless expander. Chart-aware
/// paths take the pair from the active chart's metadata instead.
pub(super) const ACCT_INPUT_VAT_RC_EU_SERVICES: &str = "1798";
/// Deductible input VAT on an **EU reverse-charge goods** acquisition (`1797`),
/// paired with output account `2991` by the legacy chartless expander.
pub(super) const ACCT_INPUT_VAT_RC_EU_GOODS: &str = "1797";
/// Self-assessed **output** VAT on an EU reverse-charge *service* acquisition (`2992`).
pub(super) const ACCT_OUTPUT_VAT_RC_EU_SERVICES: &str = "2992";
/// Self-assessed **output** VAT on an EU reverse-charge *goods* acquisition (`2991`).
pub(super) const ACCT_OUTPUT_VAT_RC_EU_GOODS: &str = "2991";
/// Self-assessed **output** VAT on a **non-EU** reverse-charge acquisition (`2982`)
/// in the legacy chartless expander; its input leg is the domestic input account
/// `1763`.
pub(super) const ACCT_OUTPUT_VAT_RC_NON_EU: &str = "2982";

/// Which supported reverse-charge treatment a self-assessed acquisition uses.
/// The sealed treatment owns filing semantics; the exact active chart independently
/// selects the account pair that receives the generated legs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReverseChargeScope {
    /// EU service acquisition (AVL 9 §): input `1798`, output `2992`.
    EuServices,
    /// EU goods acquisition (AVL 2 a / 8 a §): input `1797`, output `2991`.
    EuGoods,
    /// A reverse-charge service bought from a business established outside the EU.
    /// Imported goods are a different, unsupported treatment and cannot select this
    /// explicit service scope.
    NonEuServices,
}

impl ReverseChargeScope {
    /// The scope as callers write it (`eu-goods`), for diagnostics.
    pub(super) fn label(self) -> &'static str {
        match self {
            ReverseChargeScope::EuServices => "eu-services",
            ReverseChargeScope::EuGoods => "eu-goods",
            ReverseChargeScope::NonEuServices => "non-eu-services",
        }
    }

    /// Legacy chartless expander target. Chart-aware production paths resolve the
    /// exact active chart instead.
    pub(super) fn input_account(self) -> &'static str {
        match self {
            ReverseChargeScope::EuServices => ACCT_INPUT_VAT_RC_EU_SERVICES,
            ReverseChargeScope::EuGoods => ACCT_INPUT_VAT_RC_EU_GOODS,
            ReverseChargeScope::NonEuServices => ACCT_INPUT_VAT_DOMESTIC,
        }
    }

    /// Legacy chartless expander target. Chart-aware production paths resolve the
    /// exact active chart instead.
    pub(super) fn output_account(self) -> &'static str {
        match self {
            ReverseChargeScope::EuServices => ACCT_OUTPUT_VAT_RC_EU_SERVICES,
            ReverseChargeScope::EuGoods => ACCT_OUTPUT_VAT_RC_EU_GOODS,
            ReverseChargeScope::NonEuServices => ACCT_OUTPUT_VAT_RC_NON_EU,
        }
    }
}

/// Audit provenance for a caller-declared AVL 117 § deductible fraction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "kebab-case", deny_unknown_fields)]
pub enum VatDeductibilityProvenance {
    DocumentedUseAllocation { reference: String },
}

/// An exact, typed AVL 117 § deductible fraction and its audit provenance.
///
/// Partial treatments accept only a proper positive fraction (`0 < numerator <
/// denominator`). Full deductibility uses the ordinary treatment variants. Zero
/// deductibility is a separate treatment case not modelled by this partial-share API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VatDeductibility {
    numerator: u64,
    denominator: u64,
    provenance: VatDeductibilityProvenance,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawVatDeductibility {
    numerator: u64,
    denominator: u64,
    provenance: VatDeductibilityProvenance,
}

impl VatDeductibility {
    pub fn new(
        numerator: u64,
        denominator: u64,
        provenance: VatDeductibilityProvenance,
    ) -> Result<Self, DomainError> {
        if numerator == 0 || denominator == 0 || numerator >= denominator {
            return Err(DomainError::VatCode(format!(
                "AVL 117 § partial deductibility must be an exact proper fraction, got {numerator}/{denominator}"
            )));
        }
        let VatDeductibilityProvenance::DocumentedUseAllocation { reference } = &provenance;
        if reference.trim().is_empty() || reference.trim() != reference {
            return Err(DomainError::VatCode(
                "AVL 117 § provenance reference must be non-empty and trimmed".into(),
            ));
        }
        let divisor = gcd(numerator, denominator);
        Ok(Self {
            numerator: numerator / divisor,
            denominator: denominator / divisor,
            provenance,
        })
    }

    pub fn numerator(&self) -> u64 {
        self.numerator
    }

    pub fn denominator(&self) -> u64 {
        self.denominator
    }

    pub fn provenance(&self) -> &VatDeductibilityProvenance {
        &self.provenance
    }

    /// Apply the exact rational to a full VAT amount already frozen to cents. Integer
    /// rational arithmetic preserves the fraction through the second rounding step.
    fn apply_to(&self, full_vat: Decimal) -> Result<Decimal, DomainError> {
        let full_cents = exact_nonnegative_cents(full_vat)?;
        let product = u128::from(full_cents)
            .checked_mul(u128::from(self.numerator))
            .ok_or_else(|| DomainError::VatCode("deductibility calculation overflow".into()))?;
        let denominator = u128::from(self.denominator);
        let quotient = product / denominator;
        let remainder = product % denominator;
        let rounded = if remainder * 2 >= denominator {
            quotient + 1
        } else {
            quotient
        };
        let cents = u64::try_from(rounded)
            .map_err(|_| DomainError::VatCode("deductible VAT exceeds supported range".into()))?;
        let mut amount = Decimal::from(cents) / Decimal::from(100);
        amount.rescale(2);
        Ok(amount)
    }
}

impl<'de> Deserialize<'de> for VatDeductibility {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = RawVatDeductibility::deserialize(deserializer)?;
        Self::new(raw.numerator, raw.denominator, raw.provenance).map_err(serde::de::Error::custom)
    }
}

fn exact_nonnegative_cents(value: Decimal) -> Result<u64, DomainError> {
    let scaled = value * Decimal::from(100);
    if scaled < Decimal::ZERO || scaled.fract() != Decimal::ZERO {
        return Err(DomainError::VatStructure(format!(
            "VAT amount {value} is not an exact non-negative cent amount"
        )));
    }
    scaled.to_u64().ok_or_else(|| {
        DomainError::VatStructure(format!(
            "VAT amount {value} exceeds the supported cent range"
        ))
    })
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// The VAT treatment that drives [`vat_expand`]: which of ADR-7's three patterns a
/// purchase is, and — for the ones that bear VAT — the `rate_class` whose dated
/// percentage the `document_date` selects. Partial variants carry the exact AVL 117 §
/// fraction and its provenance as typed data, never as a `-deductNN` rate-class code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
// `deny_unknown_fields`: a member of another variant (a `deductibility` on a full
// type, a `scope` on a domestic one) is refused, never silently dropped, so a
// mistyped variant cannot seal a different deduction than the caller meant. Serde
// does not apply it to a unit variant of an internally tagged enum, so `NoVat`
// refuses its members through `aggountant_model::de::deny_members`.
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum VatTreatment {
    /// Pattern C — no VAT. The amount is booked in full to the net account; no VAT leg.
    #[serde(deserialize_with = "aggountant_model::de::deny_members")]
    NoVat,
    /// Pattern B — a domestic purchase with deductible input VAT. The intake amount
    /// is **VAT-inclusive** (the gross cash paid): the VAT is split out to `1763`
    /// (`round(gross × rate / (100 + rate))`) and the net remainder to the net account.
    DomesticInput { rate_class: String },
    /// Pattern B with an AVL 117 § partially deductible input-VAT share.
    DomesticInputPartial {
        rate_class: String,
        deductibility: VatDeductibility,
    },
    /// Pattern A — a reverse-charge acquisition (self-assessed VAT, AVL 8 a–c / 9 §).
    /// The intake amount is the **net** (no VAT rides in the cash): the VAT is
    /// self-assessed both ways — output and deductible input VAT go to the exact
    /// active chart's selected targets — so it nets to zero in cash.
    ReverseCharge {
        rate_class: String,
        scope: ReverseChargeScope,
    },
    /// Pattern A with full self-assessed output VAT but only an AVL 117 § fraction
    /// deductible as input VAT.
    ReverseChargePartial {
        rate_class: String,
        scope: ReverseChargeScope,
        deductibility: VatDeductibility,
    },
}

/// The input to [`vat_expand`]: one intake purchase to expand into a sealed voucher's
/// worth of postings. Mirrors ADR-7 §1's `(gross, VatCode, net account, document_date,
/// PolicySet)`, with the contra (cash) account and the draft's descriptive fields
/// added because the output is a complete, balanced [`VoucherDraft`]. The pinned
/// `PolicySet` is the bundled dated rate table (the S1 policy stub), same as every
/// other figure in this module — no per-call policy handle is threaded (that follows
/// the `derive_vat_figures` convention).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VatExpandInput {
    /// The intake cash amount. For [`VatTreatment::DomesticInput`] this is the
    /// **gross** (VAT-inclusive) amount; for [`VatTreatment::ReverseCharge`] and
    /// [`VatTreatment::NoVat`] it is the **net** amount (no VAT rides in the cash).
    pub amount: Money,
    /// The expense/asset account the net leg posts to (ADR-7 §1's "net account").
    pub net_account: AccountId,
    /// The account the cash leg posts to (the bank / payable), squaring the entry.
    pub contra_account: AccountId,
    pub treatment: VatTreatment,
    /// Selects the rate (with the treatment's `rate_class`) and freezes the
    /// *historical* percentage into the sealed legs.
    pub document_date: Date,
    pub posting_date: Date,
    pub description: String,
    pub attachment_ref: Option<Hash>,
    /// The VAT the supplier's invoice states for this amount, when the caller has
    /// it. Only [`VatTreatment::DomesticInput`] takes one. It replaces the derived
    /// figure when it is within [`SOURCE_VAT_TOLERANCE`] of it and is refused
    /// (`VAT_SOURCE_OUTSIDE_ROUNDING`) otherwise.
    pub source_vat: Option<Money>,
}

/// How far an invoice's own VAT figure may differ from the figure derived from
/// the gross amount and rate and still be used: one cent per expanded amount.
///
/// Verohallinto's guidance *Laskutusvaatimukset arvonlisäverotuksessa*
/// (VH/3634/00.01.00/2023, chapter 5.1.10) says the tax amount is stated to two
/// decimals, rounded half up, and that the rounding is done on the invoice total;
/// it names no tolerance. The derived figure comes from the gross, `round(gross ×
/// r / (100 + r))`, while the invoice rounds from the net. When the net is `N` and
/// the invoice VAT `V = round(N × r / 100)` (so `V = N × r / 100 + e`, `|e| ≤
/// 0.005`), the gross-based figure is `round(N × r / 100 + e × r / (100 + r))`,
/// whose perturbation is below 0.002 at any Finnish rate: it is `V` or a cent
/// either side of it. One cent is therefore the smallest tolerance that accepts
/// every correctly rounded invoice. A larger difference is not rounding of this
/// amount: a supplier that rounds item by item states those items' VAT, and they
/// are entered as their own lines, each checked against this same cent. At a 0 %
/// rate nothing is rounded, and the tolerance is zero.
pub const SOURCE_VAT_TOLERANCE: &str = "0.01";

/// One line of a multi-line receipt: its own amount, net account and treatment,
/// and optionally the VAT the invoice states for it. The amount follows the same
/// rule as [`VatExpandInput::amount`] (gross for domestic input, net otherwise).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VatExpandLine {
    pub amount: Money,
    pub net_account: AccountId,
    pub treatment: VatTreatment,
    pub source_vat: Option<Money>,
}

/// A receipt with several lines sealed as one voucher with one attachment. Every
/// line is expanded exactly as a single receipt of its own would be, without its
/// contra leg; the voucher then carries one contra leg for the sum of the line
/// amounts, which is what was paid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VatExpandLinesInput {
    pub lines: Vec<VatExpandLine>,
    pub contra_account: AccountId,
    pub document_date: Date,
    pub posting_date: Date,
    pub description: String,
    pub attachment_ref: Option<Hash>,
}

impl VatExpandLinesInput {
    fn line_input(&self, line: &VatExpandLine) -> VatExpandInput {
        VatExpandInput {
            amount: line.amount.clone(),
            net_account: line.net_account.clone(),
            contra_account: self.contra_account.clone(),
            treatment: line.treatment.clone(),
            document_date: self.document_date,
            posting_date: self.posting_date,
            description: self.description.clone(),
            attachment_ref: self.attachment_ref,
            source_vat: line.source_vat.clone(),
        }
    }
}

/// The resolved software state one expansion line is computed under.
pub(super) struct LineResolution {
    pub(super) percent: Option<Decimal>,
    pub(super) policy_set: String,
    pub(super) vat_rates_hash: Hash,
}

/// One expanded posting.
pub(super) fn leg(
    account: AccountId,
    amount: Decimal,
    eur: &Currency,
    side: Side,
    vat_code: Option<VatCode>,
) -> Posting {
    Posting {
        account,
        amount: Money::new(amount, eur.clone()),
        side,
        vat_code,
    }
}

// Why the expanded legs carry **no** `vat_code` (they are all untagged): under
// VAT-A the authoritative VAT figure is the euro on the provenance-marked generated
// leg, while the sealed treatment owns its return category. The active chart only
// selects the destination accounts. Stamping the net leg with a
// `purchase-<rate_class>` code was
// considered and rejected: it does **not** distinguish the treatments (domestic vs.
// the three reverse-charge scopes all resolve the same rate class) and it silently
// disagrees with the legacy [`derive_vat_figures`] base×rate path — that path treats
// a tagged amount as the VAT *base*, but `gross → round(gross × r/(100+r))` and
// `net → round(net × r/100)` are **not** inverse after cent rounding (e.g. gross
// `0.12` at 25,5 % seals VAT `0.02` yet a net-base re-derivation yields `0.03`), and
// for a reverse charge it would see the input side only and drop the self-assessed
// output. Leaving the legs untagged keeps `derive_vat_figures` (which only sums
// tagged postings) cleanly blind to VAT-A vouchers rather than half-reading them;
// the authoritative filing sums only hash-bound generated VAT-leg markers (ADR-7 §3).
// The recompute cross-check (ADR-7 §2) re-runs `vat_expand` from the exact sealed
// treatment, source amount, accounts and `document_date`; it never infers treatment
// from an account pair or rounded cents.

/// Expand one intake purchase into the complete, balanced `VoucherDraft` ADR-7 (VAT-A)
/// seals — the net leg, the deductible input-VAT leg, and (for a reverse charge) the
/// self-assessed output-VAT leg — with the rate resolved from the treatment's
/// `rate_class` + `document_date`. Pure and deterministic: re-running it with the same
/// inputs yields byte-identical legs (the ADR-7 §2 recompute cross-check).
///
/// The draft is assembled through the one [`crate::build_draft`] builder, so the same
/// `Σ = 0` / `≥ 2`-posting / structural guards apply to an expanded voucher as to any
/// hand-entered one. A non-EUR, non-positive, or non-cent (scale > 2) amount, or a
/// `rate_class`/`document_date` with no dated rate edition, fails loudly rather than
/// sealing a wrong image — the intake amount is source money and is never silently
/// re-scaled.
pub fn vat_expand(input: &VatExpandInput) -> Result<VoucherDraft, DomainError> {
    let percent = resolved_treatment_percent(input)?;
    vat_expand_resolved(
        input,
        percent,
        crate::PolicySet::default().id,
        Hash::from_bytes(Sha256::digest(VAT_RATES_JSON.as_bytes()).into()),
    )
}

/// Expand against one exact active chart's VAT roles. Unlike [`vat_expand`], this
/// entry point has no account-number fallback: missing or inactive metadata and a
/// missing treatment target fail closed.
pub fn vat_expand_with_role_table(
    input: &VatExpandInput,
    chart_version: &str,
    role_table: &VatAccountRoleTable,
) -> Result<VoucherDraft, DomainError> {
    let roles = role_table.resolve(chart_version)?;
    let percent = resolved_treatment_percent(input)?;
    vat_expand_resolved_with_roles(
        input,
        percent,
        crate::PolicySet::default().id,
        Hash::from_bytes(Sha256::digest(VAT_RATES_JSON.as_bytes()).into()),
        Some(roles),
    )
}

/// Expand a multi-line receipt against one exact active chart's VAT roles. Each
/// line resolves its own rate from its treatment and the shared document date.
pub fn vat_expand_lines_with_role_table(
    input: &VatExpandLinesInput,
    chart_version: &str,
    role_table: &VatAccountRoleTable,
) -> Result<VoucherDraft, DomainError> {
    let roles = role_table.resolve(chart_version)?;
    let policy_set = crate::PolicySet::default().id;
    let vat_rates_hash = Hash::from_bytes(Sha256::digest(VAT_RATES_JSON.as_bytes()).into());
    let resolutions = input
        .lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            Ok(LineResolution {
                percent: resolved_treatment_percent(&input.line_input(line))
                    .map_err(|error| on_line(index, error))?,
                policy_set: policy_set.clone(),
                vat_rates_hash,
            })
        })
        .collect::<Result<Vec<_>, DomainError>>()?;
    vat_expand_lines_resolved(input, &resolutions, roles)
}

/// Name the line an error came from, keeping its code.
fn on_line(index: usize, error: DomainError) -> DomainError {
    let prefix = |message: String| format!("lines[{index}]: {message}");
    match error {
        DomainError::VatSourceOutsideRounding(m) => {
            DomainError::VatSourceOutsideRounding(prefix(m))
        }
        DomainError::VatTreatmentClassMismatch(m) => {
            DomainError::VatTreatmentClassMismatch(prefix(m))
        }
        DomainError::VatCurrency(m) => DomainError::VatCurrency(prefix(m)),
        DomainError::VatCode(m) => DomainError::VatCode(prefix(m)),
        DomainError::VatStructure(m) => DomainError::VatStructure(prefix(m)),
        other => other,
    }
}

/// Compose a multi-line receipt from per-line resolutions (current ones at the
/// seal, the sealed ones when a voucher is verified later).
pub(super) fn vat_expand_lines_resolved(
    input: &VatExpandLinesInput,
    resolutions: &[LineResolution],
    roles: &ChartVatRoles,
) -> Result<VoucherDraft, DomainError> {
    if input.lines.len() < 2 || resolutions.len() != input.lines.len() {
        return Err(DomainError::VatStructure(format!(
            "a multi-line receipt needs at least two lines with one resolution each, got {} \
             lines and {} resolutions",
            input.lines.len(),
            resolutions.len()
        )));
    }
    let eur = require_eur(&input.lines.iter().map(|l| &l.amount).collect::<Vec<_>>())?;
    let mut postings = Vec::new();
    let mut expansions = Vec::new();
    let mut total = Decimal::ZERO;
    for (index, (line, resolution)) in input.lines.iter().zip(resolutions).enumerate() {
        let line_input = input.line_input(line);
        let mut legs = expand_line_legs(&line_input, resolution.percent, Some(roles))
            .map_err(|error| on_line(index, error))?;
        // The line's own contra leg is replaced by the one voucher-level contra leg
        // below; later generated markers move down by one and then by the postings
        // of earlier lines.
        legs.postings.remove(legs.contra_index);
        let offset = postings.len();
        let generated = legs
            .generated_vat_legs
            .iter()
            .map(|leg| GeneratedVatLeg {
                posting_index: offset
                    + if leg.posting_index > legs.contra_index {
                        leg.posting_index - 1
                    } else {
                        leg.posting_index
                    },
                role: leg.role,
            })
            .collect();
        expansions.push(
            line_expansion(&line_input, resolution, generated, legs.recorded_source_vat)
                .map_err(|error| on_line(index, error))?,
        );
        postings.extend(legs.postings);
        total += line.amount.amount();
    }
    postings.push(leg(
        input.contra_account.clone(),
        eur_2dp(total),
        &eur,
        Side::Credit,
        None,
    ));
    crate::build_draft(crate::DraftInput {
        document_date: input.document_date,
        posting_date: input.posting_date,
        description: input.description.clone(),
        postings,
        attachment_ref: input.attachment_ref,
        buyer_vat_id: None,
        corrects_vat_period: None,
        opening_balance: false,
    })?
    .with_vat_expansion_lines(expansions)
    .map_err(Into::into)
}

/// Rate classes of the dated table that name a Finnish domestic supply. These are
/// the classes a VAT-bearing purchase treatment takes its rate from: for
/// `domestic-input` the VAT the Finnish seller charged, for `reverse-charge` the
/// Finnish VAT the buyer self-assesses on the acquisition. Whether an acquisition
/// is EU goods, EU services or non-EU services is its `scope`, never its class. A
/// domestic class whose rate is 0 % on some date (passenger transport in
/// January–April 2023) stays admissible: the class still names the supply, and the
/// 0 % is that day's law, so the decision is by class and never by percentage.
pub const PURCHASE_RATE_CLASSES: [&str; 5] = [
    "domestic-standard",
    "domestic-reduced-1",
    "domestic-reduced-2",
    "domestic-passenger-transport",
    "domestic-electricity",
];

/// Rate classes of the dated table that name a zero-rated **sale**: `zero-rated`
/// (0 % turnover such as exports) and `eu-goods` / `eu-services` (the
/// intra-Community supply, AVL 72 b §). They exist so a sales code resolves to
/// 0 %. A purchase treatment admits only one of them in one place, see
/// [`EXEMPT_EU_GOODS_ACQUISITION`]: on `domestic-input` they would seal an EU
/// acquisition as a domestic purchase without VAT, and on any other reverse charge
/// they would report the base with zero self-assessed tax. Every class of the
/// bundled table is in exactly one of these two lists (pinned by a unit test), so a
/// new class needs this decision before it is used.
pub(super) const ZERO_RATED_SALE_RATE_CLASSES: [&str; 3] =
    ["zero-rated", "eu-goods", "eu-services"];

/// The one booking of an intra-Community acquisition of goods that is exempt in
/// Finland (for example goods whose supply AVL 94 § exempts, or goods placed in a
/// VAT warehouse). Verohallinto's guidance *Arvonlisäverotus EU-tavarakaupassa*
/// (chapters 6.6 and 12) says its value is reported only in "Tavaraostot muista
/// EU-maista" (field 313), with no tax and no deduction. The full reverse charge
/// with scope `eu-goods` already files the source amount in field 313; at the 0 %
/// of `zero-rated` it generates no VAT legs, so field 305 is reported as zero and
/// the deductible tax (307) does not move. The Domain cannot tell this booking from
/// a taxable acquisition mistyped as `zero-rated` because the invoice shows 0 %, so
/// the guide and INPUT help reserve it for a confirmed exemption. A
/// partial deduction of zero tax is meaningless and stays refused, and an exempt
/// EU or non-EU service is not reported at all, so it is `no-vat`.
pub(super) const EXEMPT_EU_GOODS_ACQUISITION: &str =
    r#"{"type":"reverse-charge","rate_class":"zero-rated","scope":"eu-goods"}"#;

/// Refuse a treatment whose rate class belongs to another treatment, naming the
/// treatment that fits. A class the table does not know is left to
/// [`resolve_vat_rate`], which refuses it with `VAT_CODE`.
fn check_treatment_rate_class(treatment: &VatTreatment) -> Result<(), DomainError> {
    let (type_name, rate_class, scope) = match treatment {
        VatTreatment::NoVat => return Ok(()),
        VatTreatment::DomesticInput { rate_class } => ("domestic-input", rate_class, None),
        VatTreatment::DomesticInputPartial { rate_class, .. } => {
            ("domestic-input-partial", rate_class, None)
        }
        VatTreatment::ReverseCharge {
            rate_class,
            scope: ReverseChargeScope::EuGoods,
        } if rate_class == "zero-rated" => return Ok(()),
        VatTreatment::ReverseCharge { rate_class, scope } => {
            ("reverse-charge", rate_class, Some(*scope))
        }
        VatTreatment::ReverseChargePartial {
            rate_class, scope, ..
        } => ("reverse-charge-partial", rate_class, Some(*scope)),
    };
    if !ZERO_RATED_SALE_RATE_CLASSES.contains(&rate_class.as_str()) {
        return Ok(());
    }
    let partial = matches!(
        treatment,
        VatTreatment::DomesticInputPartial { .. } | VatTreatment::ReverseChargePartial { .. }
    );
    let (reverse_type, keep_deductibility) = if partial {
        (
            "reverse-charge-partial",
            " plus the same deductibility member",
        )
    } else {
        ("reverse-charge", "")
    };
    let domestic_classes = PURCHASE_RATE_CLASSES.join(", ");
    let exempt_goods = format!(
        "an intra-Community acquisition of goods that is exempt in Finland is reported \
         in the VAT return's EU goods purchases with no tax: use {EXEMPT_EU_GOODS_ACQUISITION}"
    );
    let fits = match (scope, rate_class.as_str()) {
        (None, eu @ ("eu-goods" | "eu-services")) => format!(
            "an EU {} purchase is a reverse charge, not a domestic purchase: use \
             {{\"type\":\"{reverse_type}\",\"rate_class\":\"domestic-standard\",\"scope\":\"{eu}\"}}\
             {keep_deductibility} with the domestic class whose Finnish rate applies ({domestic_classes}); \
             source.amount is then the net{}",
            if eu == "eu-goods" { "goods" } else { "services" },
            if eu == "eu-goods" {
                format!("; {exempt_goods}")
            } else {
                String::new()
            }
        ),
        (None, _) => format!(
            "a purchase that carries no Finnish VAT, including a service bought from another \
             EU state whose supply the Finnish VAT Act exempts, is {{\"type\":\"no-vat\"}}; \
             {exempt_goods}; a purchase from abroad on which the buyer self-assesses VAT is \
             {reverse_type} with the domestic class whose Finnish rate applies ({domestic_classes})"
        ),
        (Some(scope), "eu-goods" | "eu-services") => format!(
            "rate_class is the Finnish rate the buyer self-assesses and scope already says \
             the acquisition is {}: use \
             {{\"type\":\"{reverse_type}\",\"rate_class\":\"domestic-standard\",\"scope\":\"{}\"}}\
             {keep_deductibility} with the domestic class whose Finnish rate applies ({domestic_classes}){}",
            scope.label(),
            scope.label(),
            if scope == ReverseChargeScope::EuGoods {
                format!("; {exempt_goods}")
            } else {
                String::new()
            }
        ),
        // Only the partial type reaches here with scope eu-goods and class zero-rated:
        // an exempt acquisition has no tax, so there is nothing to deduct partially.
        (Some(ReverseChargeScope::EuGoods), _) => format!(
            "an exempt acquisition carries no tax to deduct, so it takes no deductibility; \
             {exempt_goods}; a taxable acquisition self-assesses the Finnish rate of the goods, \
             one of {domestic_classes}"
        ),
        // An exempt service bought from another EU state is outside the reverse charge
        // and outside the return's EU services box, so `no-vat` is its booking.
        (Some(ReverseChargeScope::EuServices), _) => format!(
            "a reverse charge self-assesses the Finnish rate of the service, one of \
             {domestic_classes}, also when the seller's invoice shows no VAT because the \
             buyer owes it; only a service whose supply the Finnish VAT Act exempts, such as \
             an insurance or financial service, carries no Finnish VAT and is not reported in \
             the VAT return's EU services purchases: use {{\"type\":\"no-vat\"}} with no \
             other member"
        ),
        // A non-EU service that is exempt in Finland is outside the reverse charge and
        // reported nowhere in the return.
        (Some(ReverseChargeScope::NonEuServices), _) => format!(
            "a reverse charge self-assesses the Finnish rate of the service, one of \
             {domestic_classes}; a service whose supply the Finnish VAT Act exempts carries \
             no Finnish VAT and is not reported in the VAT return: use \
             {{\"type\":\"no-vat\"}} with no other member"
        ),
    };
    Err(DomainError::VatTreatmentClassMismatch(format!(
        "rate_class {rate_class:?} names a zero-rated sale and does not belong to \
         treatment {type_name}; {fits}"
    )))
}

fn resolved_treatment_percent(input: &VatExpandInput) -> Result<Option<Decimal>, DomainError> {
    check_treatment_rate_class(&input.treatment)?;
    match &input.treatment {
        VatTreatment::NoVat => Ok(None),
        VatTreatment::ReverseCharge {
            rate_class,
            scope: ReverseChargeScope::NonEuServices,
        }
        | VatTreatment::ReverseChargePartial {
            rate_class,
            scope: ReverseChargeScope::NonEuServices,
            ..
        } => {
            // Filing can place non-EU service tax only in the three generic domestic
            // rate slots. Refuse any other class before a draft can be sealed.
            vat_rate_class_field(rate_class)?;
            Ok(Some(resolve_vat_rate(rate_class, input.document_date)?))
        }
        VatTreatment::DomesticInput { rate_class }
        | VatTreatment::DomesticInputPartial { rate_class, .. }
        | VatTreatment::ReverseCharge { rate_class, .. }
        | VatTreatment::ReverseChargePartial { rate_class, .. } => {
            Ok(Some(resolve_vat_rate(rate_class, input.document_date)?))
        }
    }
}

/// Re-run the expansion arithmetic from hash-bound resolved provenance. Historical
/// verification must not re-resolve an ambient rate table and thereby reinterpret an
/// intact sealed voucher after policy masterdata changes. For the same reason it does
/// not re-apply the treatment/rate-class admissibility check: a voucher sealed before
/// that check existed still verifies, reads and files exactly as it was sealed.
pub(super) fn vat_expand_resolved(
    input: &VatExpandInput,
    resolved_percent: Option<Decimal>,
    policy_set: String,
    vat_rates_hash: Hash,
) -> Result<VoucherDraft, DomainError> {
    vat_expand_resolved_with_roles(input, resolved_percent, policy_set, vat_rates_hash, None)
}

pub(super) fn vat_expand_resolved_with_roles(
    input: &VatExpandInput,
    resolved_percent: Option<Decimal>,
    policy_set: String,
    vat_rates_hash: Hash,
    roles: Option<&ChartVatRoles>,
) -> Result<VoucherDraft, DomainError> {
    let legs = expand_line_legs(input, resolved_percent, roles)?;
    let expansion = line_expansion(
        input,
        &LineResolution {
            percent: resolved_percent,
            policy_set,
            vat_rates_hash,
        },
        legs.generated_vat_legs,
        legs.recorded_source_vat,
    )?;
    crate::build_draft(crate::DraftInput {
        document_date: input.document_date,
        posting_date: input.posting_date,
        description: input.description.clone(),
        postings: legs.postings,
        attachment_ref: input.attachment_ref,
        buyer_vat_id: None,
        corrects_vat_period: None,
        opening_balance: false,
    })?
    .with_vat_expansion(expansion)
    .map_err(Into::into)
}

/// The postings of one expanded amount, before they become a voucher.
struct LineLegs {
    postings: Vec<Posting>,
    generated_vat_legs: Vec<GeneratedVatLeg>,
    /// Where the contra leg is, so a multi-line receipt can replace it.
    contra_index: usize,
    /// The invoice's VAT when it was used and differs from the derived figure.
    recorded_source_vat: Option<Money>,
}

fn line_expansion(
    input: &VatExpandInput,
    resolution: &LineResolution,
    generated_vat_legs: Vec<GeneratedVatLeg>,
    recorded_source_vat: Option<Money>,
) -> Result<VatExpansion, DomainError> {
    let expansion = VatExpansion::new(
        VAT_EXPANSION_VERSION,
        provenance_treatment(&input.treatment)?,
        input.amount.clone(),
        input.net_account.clone(),
        input.contra_account.clone(),
        resolution.percent.map(|percent| percent.to_string()),
        resolution.policy_set.clone(),
        resolution.vat_rates_hash,
        generated_vat_legs,
    )?;
    Ok(match recorded_source_vat {
        Some(source_vat) => expansion.with_source_vat(source_vat)?,
        None => expansion,
    })
}

fn expand_line_legs(
    input: &VatExpandInput,
    resolved_percent: Option<Decimal>,
    roles: Option<&ChartVatRoles>,
) -> Result<LineLegs, DomainError> {
    let eur = require_eur(&[&input.amount])?;
    if input.amount.amount() <= Decimal::ZERO {
        return Err(DomainError::VatCurrency(format!(
            "vat_expand amount must be > 0, got {}",
            input.amount.amount_str()
        )));
    }
    // Reject sub-cent source money rather than silently rescaling it (`eur_2dp`
    // would alter the amount, breaking reconciliation with the bank statement /
    // attachment). A EUR amount is exact cents by construction.
    if input.amount.amount() != round_eur(input.amount.amount()) {
        return Err(DomainError::VatCurrency(format!(
            "vat_expand amount must be an exact EUR-cent amount, got {}",
            input.amount.amount_str()
        )));
    }
    // The invoice states VAT only when the seller charged it: a reverse-charge
    // invoice has none (the buyer computes it), and no path supplies one for a
    // partial share or a purchase without VAT.
    let source_vat = match (&input.source_vat, &input.treatment) {
        (None, _) => None,
        (Some(vat), VatTreatment::DomesticInput { .. }) => {
            require_eur(&[vat])?;
            Some(vat.amount())
        }
        (Some(_), _) => {
            return Err(DomainError::VatStructure(
                "an invoice VAT figure applies only to a domestic-input treatment; a \
                 reverse-charge invoice states no VAT and a no-vat purchase has none"
                    .into(),
            ))
        }
    };
    // The net and contra accounts must not themselves be VAT-role accounts: a VAT
    // account used as the expense/cash leg would collide with the expanded VAT legs —
    // the account-sum projection would over-count it as VAT, and the recompute verifier
    // would mis-reconstruct the treatment from an ambiguous pair. Refuse it before the
    // seal freezes the ambiguity (ADR-7: the VAT accounts carry VAT movements only).
    for (label, account) in [
        ("net", &input.net_account),
        ("contra", &input.contra_account),
    ] {
        let is_vat_account = roles
            .map(|chart| chart.role_of(account.as_str()).is_some())
            .unwrap_or_else(|| is_default_chart_vat_account(account.as_str()));
        if is_vat_account {
            return Err(DomainError::VatStructure(format!(
                "vat_expand {label} account {account} is a VAT-role account — VAT-role accounts carry VAT legs only, not the net/contra of the entry"
            )));
        }
    }

    let amount = eur_2dp(input.amount.amount());
    let mut postings = Vec::new();
    let mut generated_vat_legs = Vec::new();
    let mut recorded_source_vat = None;

    let contra_index = match &input.treatment {
        VatTreatment::NoVat => {
            // Pattern C: the whole amount is the net expense; no VAT account moves.
            postings.push(leg(
                input.net_account.clone(),
                amount,
                &eur,
                Side::Debit,
                None,
            ));
            postings.push(leg(
                input.contra_account.clone(),
                amount,
                &eur,
                Side::Credit,
                None,
            ));
            1
        }
        VatTreatment::DomesticInput { .. } => {
            let percent = resolved_percent.expect("VAT-bearing treatment has a resolved rate");
            let full_vat = invoice_vat(amount, percent, source_vat)?;
            if full_vat != domestic_derived_vat(amount, percent) {
                recorded_source_vat = Some(Money::new(full_vat, eur.clone()));
            }
            expand_domestic_input(
                &mut postings,
                &mut generated_vat_legs,
                input,
                &eur,
                amount,
                full_vat,
                None,
                domestic_input_account(roles)?,
            )?
        }
        VatTreatment::DomesticInputPartial { deductibility, .. } => {
            let percent = resolved_percent.expect("VAT-bearing treatment has a resolved rate");
            expand_domestic_input(
                &mut postings,
                &mut generated_vat_legs,
                input,
                &eur,
                amount,
                domestic_derived_vat(amount, percent),
                Some(deductibility),
                domestic_input_account(roles)?,
            )?
        }
        VatTreatment::ReverseCharge { scope, .. } => expand_reverse_charge(
            &mut postings,
            &mut generated_vat_legs,
            input,
            &eur,
            amount,
            resolved_percent.expect("VAT-bearing treatment has a resolved rate"),
            None,
            reverse_charge_accounts(roles, *scope)?,
        )?,
        VatTreatment::ReverseChargePartial {
            scope,
            deductibility,
            ..
        } => expand_reverse_charge(
            &mut postings,
            &mut generated_vat_legs,
            input,
            &eur,
            amount,
            resolved_percent.expect("VAT-bearing treatment has a resolved rate"),
            Some(deductibility),
            reverse_charge_accounts(roles, *scope)?,
        )?,
    };
    Ok(LineLegs {
        postings,
        generated_vat_legs,
        contra_index,
        recorded_source_vat,
    })
}

/// The domestic input VAT derived from a gross amount: `round(gross × r / (100 + r))`.
fn domestic_derived_vat(gross: Decimal, percent: Decimal) -> Decimal {
    round_eur(gross * percent / (Decimal::from(100) + percent))
}

/// The full VAT of a domestic purchase: the invoice's own figure when it is given
/// and within [`SOURCE_VAT_TOLERANCE`] of the derived one, else the derived one.
fn invoice_vat(
    gross: Decimal,
    percent: Decimal,
    source_vat: Option<Decimal>,
) -> Result<Decimal, DomainError> {
    let derived = domestic_derived_vat(gross, percent);
    let Some(stated) = source_vat else {
        return Ok(derived);
    };
    if stated < Decimal::ZERO || stated != round_eur(stated) || stated >= gross {
        return Err(DomainError::VatSourceOutsideRounding(format!(
            "invoice VAT {} must be an exact non-negative cent amount below the gross {}",
            eur_2dp(stated),
            gross
        )));
    }
    // At 0 % nothing is rounded, so the only figure an invoice can state is zero.
    let tolerance: Decimal = if percent.is_zero() {
        Decimal::ZERO
    } else {
        SOURCE_VAT_TOLERANCE
            .parse()
            .expect("tolerance is a decimal")
    };
    let difference = eur_2dp(stated - derived);
    if difference.abs() > tolerance {
        return Err(DomainError::VatSourceOutsideRounding(format!(
            "invoice VAT {} differs from the VAT derived from the gross {} at {} % ({}) by {}; \
             permitted rounding is {} per line. Check the amounts read from the invoice; when \
             the invoice states VAT for several items or rates, enter each as its own line \
             with its own VAT",
            eur_2dp(stated),
            gross,
            percent,
            derived,
            difference,
            eur_2dp(tolerance)
        )));
    }
    Ok(eur_2dp(stated))
}

fn domestic_input_account(roles: Option<&ChartVatRoles>) -> Result<&str, DomainError> {
    match roles {
        Some(chart) => chart.domestic_input_target().ok_or_else(|| {
            DomainError::VatStructure(format!(
                "chart_version {:?} has no unambiguous domestic input-VAT role target",
                chart.chart_version()
            ))
        }),
        None => Ok(ACCT_INPUT_VAT_DOMESTIC),
    }
}

struct ReverseChargeAccounts<'a> {
    input: &'a str,
    output: &'a str,
}

fn reverse_charge_accounts(
    roles: Option<&ChartVatRoles>,
    scope: ReverseChargeScope,
) -> Result<ReverseChargeAccounts<'_>, DomainError> {
    let (input, output) = match roles {
        Some(chart) => chart.reverse_charge_target(scope).ok_or_else(|| {
            DomainError::VatStructure(format!(
                "chart_version {:?} has no reverse-charge role target for scope {}; \
                 the home's masterdata/reference/vat-account-roles.json names no input and \
                 output VAT account for it. On the default chart `aggountant home upgrade \
                 --dry-run` shows whether an upgrade adds it; a company's own role file \
                 needs the target added in its own chart import",
                chart.chart_version(),
                scope.label()
            ))
        })?,
        None => (scope.input_account(), scope.output_account()),
    };
    Ok(ReverseChargeAccounts { input, output })
}

#[allow(clippy::too_many_arguments)]
fn expand_domestic_input(
    postings: &mut Vec<Posting>,
    generated_vat_legs: &mut Vec<GeneratedVatLeg>,
    input: &VatExpandInput,
    eur: &Currency,
    gross: Decimal,
    full_vat: Decimal,
    deductibility: Option<&VatDeductibility>,
    input_account: &str,
) -> Result<usize, DomainError> {
    // AVL 117 § requires two distinct rounding steps: first freeze the full invoice
    // VAT, then round the deductible share of that concrete VAT euro amount.
    let deductible_vat = match deductibility {
        Some(share) => share.apply_to(full_vat)?,
        None => full_vat,
    };
    let non_deductible = eur_2dp(full_vat - deductible_vat);
    let invoice_net = eur_2dp(gross - full_vat);
    // The non-deductible remainder belongs in cost. Keeping it on the same net
    // account gives expense + deductible VAT == gross exactly.
    let booked_cost = eur_2dp(invoice_net + non_deductible);
    postings.push(leg(
        input.net_account.clone(),
        booked_cost,
        eur,
        Side::Debit,
        None,
    ));
    if deductible_vat > Decimal::ZERO {
        let posting_index = postings.len();
        postings.push(leg(
            AccountId::new(input_account)?,
            deductible_vat,
            eur,
            Side::Debit,
            None,
        ));
        generated_vat_legs.push(GeneratedVatLeg {
            posting_index,
            role: GeneratedVatRole::Input,
        });
    }
    postings.push(leg(
        input.contra_account.clone(),
        gross,
        eur,
        Side::Credit,
        None,
    ));
    Ok(postings.len() - 1)
}

#[allow(clippy::too_many_arguments)]
fn expand_reverse_charge(
    postings: &mut Vec<Posting>,
    generated_vat_legs: &mut Vec<GeneratedVatLeg>,
    input: &VatExpandInput,
    eur: &Currency,
    source_net: Decimal,
    pct: Decimal,
    deductibility: Option<&VatDeductibility>,
    accounts: ReverseChargeAccounts<'_>,
) -> Result<usize, DomainError> {
    let full_vat = round_eur(source_net * pct / Decimal::from(100));
    let deductible_vat = match deductibility {
        Some(share) => share.apply_to(full_vat)?,
        None => full_vat,
    };
    let non_deductible = eur_2dp(full_vat - deductible_vat);
    postings.push(leg(
        input.net_account.clone(),
        eur_2dp(source_net + non_deductible),
        eur,
        Side::Debit,
        None,
    ));
    let contra_index = postings.len();
    postings.push(leg(
        input.contra_account.clone(),
        source_net,
        eur,
        Side::Credit,
        None,
    ));
    if deductible_vat > Decimal::ZERO {
        let posting_index = postings.len();
        postings.push(leg(
            AccountId::new(accounts.input)?,
            deductible_vat,
            eur,
            Side::Debit,
            None,
        ));
        generated_vat_legs.push(GeneratedVatLeg {
            posting_index,
            role: GeneratedVatRole::Input,
        });
    }
    if full_vat > Decimal::ZERO {
        let posting_index = postings.len();
        postings.push(leg(
            AccountId::new(accounts.output)?,
            full_vat,
            eur,
            Side::Credit,
            None,
        ));
        generated_vat_legs.push(GeneratedVatLeg {
            posting_index,
            role: GeneratedVatRole::Output,
        });
    }
    Ok(contra_index)
}

fn provenance_treatment(treatment: &VatTreatment) -> Result<VatExpansionTreatment, DomainError> {
    Ok(match treatment {
        VatTreatment::NoVat => VatExpansionTreatment::NoVat,
        VatTreatment::DomesticInput { rate_class } => VatExpansionTreatment::DomesticInput {
            rate_class: rate_class.clone(),
        },
        VatTreatment::DomesticInputPartial {
            rate_class,
            deductibility,
        } => VatExpansionTreatment::DomesticInputPartial {
            rate_class: rate_class.clone(),
            deductibility: provenance_deductibility(deductibility)?,
        },
        VatTreatment::ReverseCharge { rate_class, scope } => VatExpansionTreatment::ReverseCharge {
            rate_class: rate_class.clone(),
            scope: provenance_scope(*scope),
        },
        VatTreatment::ReverseChargePartial {
            rate_class,
            scope,
            deductibility,
        } => VatExpansionTreatment::ReverseChargePartial {
            rate_class: rate_class.clone(),
            scope: provenance_scope(*scope),
            deductibility: provenance_deductibility(deductibility)?,
        },
    })
}
fn provenance_scope(scope: ReverseChargeScope) -> VatExpansionScope {
    match scope {
        ReverseChargeScope::EuServices => VatExpansionScope::EuServices,
        ReverseChargeScope::EuGoods => VatExpansionScope::EuGoods,
        ReverseChargeScope::NonEuServices => VatExpansionScope::NonEuServices,
    }
}
fn provenance_deductibility(
    value: &VatDeductibility,
) -> Result<VatExpansionDeductibility, DomainError> {
    let VatDeductibilityProvenance::DocumentedUseAllocation { reference } = value.provenance();
    Ok(VatExpansionDeductibility::new(
        value.numerator(),
        value.denominator(),
        ModelDeductibilityProvenance::DocumentedUseAllocation {
            reference: reference.clone(),
        },
    )?)
}

// ---------------------------------------------------------------------------
// ADR-7 (VAT-A) §3 — the account-sum ALV filing projection
// ---------------------------------------------------------------------------
//
// [`vat_expand`] seals the VAT legs as **untagged** postings on the VAT accounts, so
// the legacy [`derive_vat_figures`] — which reads `base × rate` off `vat_code`-tagged
// postings only — is blind to them and reports 0,00 for a reverse-charge or
// domestic-input-VAT period. ADR-7 §3 closes that: the filing is a **projection that
// sums the real euros sitting on the VAT accounts**, keyed by each account's role,
// rather than a re-derivation from a code + rate. The authoritative figure is the
// euro physically on the sealed account (ADR-7 §Consequences), and this is where the
// filing reads it.
//
// The role metadata is chart-bound and read from **reviewable masterdata**, not a
// hard-coded match arm (F25, `vat-account-role-chart-metadata`): `data/vat-account-
// roles.json` maps, per chart, each VAT account to its role. Resolution is keyed by
// the voucher's `chart_version`, so a chart the masterdata does not recognise is
// **refused loudly** (Guard A) rather than silently run through the default table and
// filed 0,00 — the worst business outcome for a filing. The default chart's role tags
// mirror the constants [`vat_expand`] posts to (a load-time / unit-test invariant), so
// expansion and the account-sum projection still agree by construction.
//
// **Chart-adoption boundary (do not pre-empt).** The full company-chart fix — how a
// company's own per-year chart (and its own VAT account numbers) enters masterdata —
// is the open `chart-adoption` ADR (SIE4 import vs init regeneration, undecided). This
// slice ships the role-tag *mechanism* + the loud-failure guards for the pinned
// default chart `fi-general-2026`; it does **not** add the reverse-charge accounts to
// the chart-of-accounts file, and its role table is keyed by chart *name* so a company
// chart is refused (Guard A) until `chart-adoption` lands its roles.
