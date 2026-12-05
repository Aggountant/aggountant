use super::*;

/// A monetary field on Finland's VAT return (for tax periods from 2025 on).
///
/// A field has three identities, each with one owner here:
///
/// - [`code`](Self::code): the Tax Administration's data-element code from the
///   VSRALVKV data-file specification (*Description of the data file*,
///   A86/200/2016, version 1.10 of 27 February 2026, section 7). This is the
///   only number aggountant presents as the field's number: in the offline
///   preview, in error messages and in the user guide.
/// - [`label_fi`](Self::label_fi) / [`label_en`](Self::label_en): the field's
///   name as the Tax Administration's return instructions and OmaVero show it.
/// - the stored key: the number earlier builds used for the field, kept as the
///   key of the stored form ([`VatReturnFields::to_stored_value`]) so that run
///   state they wrote keeps its meaning. For 310–317 it is *not* the field's
///   code (stored `310` is code 311, sales of goods to other EU countries), so
///   it never leaves storage.
///
/// The direct Vero API files by element name (the broker's projection), not by
/// any of these numbers.
///
/// The variants are declared in the order of the return form, which is the
/// order a [`VatReturnFields`] iterates and is shown in. The domestic-rate
/// slots (301–303) are rate classes, not percentages: the slot stays when the
/// rate changes, and only the label names the rates. The pre-2025 VAT-relief
/// fields (codes 315–317) are outside this edition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum VatReturnField {
    /// Tax on domestic sales, standard-rate slot (code 301).
    DomesticSalesTaxStandard,
    /// Tax on domestic sales, first reduced-rate slot (code 302).
    DomesticSalesTaxReduced1,
    /// Tax on domestic sales, second reduced-rate slot (code 303).
    DomesticSalesTaxReduced2,
    /// Tax on intra-Community acquisitions of goods (code 305).
    EuGoodsPurchaseTax,
    /// Tax on intra-Community purchases of services (code 306).
    EuServicesPurchaseTax,
    /// Tax on imports of goods from outside the EU (code 304).
    NonEuGoodsImportTax,
    /// Tax on purchases of construction services and scrap metal under
    /// domestic reverse charge (code 318).
    ConstructionScrapPurchaseTax,
    /// Deductible tax for the period (code 307).
    DeductibleTax,
    /// Tax payable (positive) or refundable (negative) (code 308).
    TaxPayable,
    /// Zero-rated turnover other than the EU supplies reported in their own
    /// fields, including exports outside the EU (code 309).
    ZeroRatedTurnover,
    /// Intra-Community supplies of goods (code 311).
    EuGoodsSales,
    /// Intra-Community supplies of services (code 312).
    EuServicesSales,
    /// Intra-Community acquisitions of goods, taxable amount (code 313).
    EuGoodsPurchases,
    /// Intra-Community purchases of services, taxable amount (code 314).
    EuServicesPurchases,
    /// Imports of goods from outside the EU, taxable amount (code 310).
    NonEuGoodsImports,
    /// Sales of construction services and scrap metal under domestic reverse
    /// charge (code 319).
    ConstructionScrapSales,
    /// Purchases of construction services and scrap metal under domestic
    /// reverse charge, taxable amount (code 320).
    ConstructionScrapPurchases,
}

impl VatReturnField {
    /// Every field, in the order of the return form.
    pub const ALL: &'static [Self] = &[
        Self::DomesticSalesTaxStandard,
        Self::DomesticSalesTaxReduced1,
        Self::DomesticSalesTaxReduced2,
        Self::EuGoodsPurchaseTax,
        Self::EuServicesPurchaseTax,
        Self::NonEuGoodsImportTax,
        Self::ConstructionScrapPurchaseTax,
        Self::DeductibleTax,
        Self::TaxPayable,
        Self::ZeroRatedTurnover,
        Self::EuGoodsSales,
        Self::EuServicesSales,
        Self::EuGoodsPurchases,
        Self::EuServicesPurchases,
        Self::NonEuGoodsImports,
        Self::ConstructionScrapSales,
        Self::ConstructionScrapPurchases,
    ];

    /// The Tax Administration's VSRALVKV data-element code of the field.
    pub const fn code(self) -> u16 {
        match self {
            Self::DomesticSalesTaxStandard => 301,
            Self::DomesticSalesTaxReduced1 => 302,
            Self::DomesticSalesTaxReduced2 => 303,
            Self::NonEuGoodsImportTax => 304,
            Self::EuGoodsPurchaseTax => 305,
            Self::EuServicesPurchaseTax => 306,
            Self::DeductibleTax => 307,
            Self::TaxPayable => 308,
            Self::ZeroRatedTurnover => 309,
            Self::NonEuGoodsImports => 310,
            Self::EuGoodsSales => 311,
            Self::EuServicesSales => 312,
            Self::EuGoodsPurchases => 313,
            Self::EuServicesPurchases => 314,
            Self::ConstructionScrapPurchaseTax => 318,
            Self::ConstructionScrapSales => 319,
            Self::ConstructionScrapPurchases => 320,
        }
    }

    /// The Finnish label on the OmaVero form. For domestic sales, combine the
    /// shared heading and the individual rate label so the row stands alone.
    /// Keep the previous reduced rate visible when transcribing older returns.
    pub const fn label_fi(self) -> &'static str {
        match self {
            Self::DomesticSalesTaxStandard => {
                "Vero kotimaan myynneistä verokannoittain: 25,5 %:n vero"
            }
            Self::DomesticSalesTaxReduced1 => {
                "Vero kotimaan myynneistä verokannoittain: 13,5 %:n vero (14 % ennen vuotta 2026)"
            }
            Self::DomesticSalesTaxReduced2 => {
                "Vero kotimaan myynneistä verokannoittain: 10 %:n vero"
            }
            Self::EuGoodsPurchaseTax => "Vero tavaraostoista muista EU-maista",
            Self::EuServicesPurchaseTax => "Vero palveluostoista muista EU-maista",
            Self::NonEuGoodsImportTax => "Vero tavaroiden maahantuonneista EU:n ulkopuolelta",
            Self::ConstructionScrapPurchaseTax => {
                "Vero rakentamispalvelun ja metalliromun ostoista"
            }
            Self::DeductibleTax => "Verokauden vähennettävä vero",
            Self::TaxPayable => "Maksettava vero tai palautukseen oikeuttava vero",
            Self::ZeroRatedTurnover => "0-verokannan alainen liikevaihto",
            Self::EuGoodsSales => "Tavaroiden myynnit muihin EU-maihin",
            Self::EuServicesSales => "Palveluiden myynnit muihin EU-maihin",
            Self::EuGoodsPurchases => "Tavaraostot muista EU-maista",
            Self::EuServicesPurchases => "Palveluostot muista EU-maista",
            Self::NonEuGoodsImports => "Tavaroiden maahantuonnit EU:n ulkopuolelta",
            Self::ConstructionScrapSales => {
                "Rakentamispalvelun ja metalliromun myynnit (käännetty verovelvollisuus)"
            }
            Self::ConstructionScrapPurchases => "Rakentamispalvelun ja metalliromun ostot",
        }
    }

    /// The English label on the MyTax form, with the same domestic-sales
    /// heading and historical-rate convention as in Finnish.
    pub const fn label_en(self) -> &'static str {
        match self {
            Self::DomesticSalesTaxStandard => "VAT on domestic sales by tax rate: 25,5% VAT",
            Self::DomesticSalesTaxReduced1 => {
                "VAT on domestic sales by tax rate: 13,5% VAT (14% before 2026)"
            }
            Self::DomesticSalesTaxReduced2 => "VAT on domestic sales by tax rate: 10% VAT",
            Self::EuGoodsPurchaseTax => "VAT on goods purchased from other EU Member States",
            Self::EuServicesPurchaseTax => "VAT on services purchased from other EU Member States",
            Self::NonEuGoodsImportTax => "VAT on import of goods from outside the EU",
            Self::ConstructionScrapPurchaseTax => {
                "VAT on purchases of construction services and scrap metal"
            }
            Self::DeductibleTax => "VAT deductible for tax period",
            Self::TaxPayable => "Tax payable or tax that qualifies for refund",
            Self::ZeroRatedTurnover => "Turnover taxable at zero VAT rate",
            Self::EuGoodsSales => "Sales of goods to other EU member states",
            Self::EuServicesSales => "Sales of services to other EU member states",
            Self::EuGoodsPurchases => "Purchases of goods from other EU member states",
            Self::EuServicesPurchases => "Purchases of services from other EU member states",
            Self::NonEuGoodsImports => "Imports of goods from outside the EU",
            Self::ConstructionScrapSales => {
                "Sales of construction services and scrap metal (reverse charge)"
            }
            Self::ConstructionScrapPurchases => {
                "Purchases of construction services and scrap metal"
            }
        }
    }

    /// The key of the field in the stored form. These are the numbers earlier
    /// builds wrote, and they must stay exactly as they are: changing one
    /// would move a stored amount to another field. Never shown to anyone.
    const fn stored_key(self) -> &'static str {
        match self {
            Self::DomesticSalesTaxStandard => "301",
            Self::DomesticSalesTaxReduced1 => "302",
            Self::DomesticSalesTaxReduced2 => "303",
            Self::EuGoodsPurchaseTax => "305",
            Self::EuServicesPurchaseTax => "306",
            Self::DeductibleTax => "307",
            Self::TaxPayable => "308",
            Self::ZeroRatedTurnover => "309",
            Self::EuGoodsSales => "310",
            Self::EuServicesSales => "311",
            Self::EuGoodsPurchases => "312",
            Self::EuServicesPurchases => "313",
            Self::NonEuGoodsImports => "314",
            Self::NonEuGoodsImportTax => "315",
            Self::ConstructionScrapSales => "316",
            Self::ConstructionScrapPurchases => "317",
            Self::ConstructionScrapPurchaseTax => "318",
        }
    }

    fn from_stored_key(key: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|field| field.stored_key() == key)
    }
}

/// Map the closed generic Finnish VAT rate classes to the stable domestic-tax slots.
/// The slot follows the rate class, not an account number or the historical percentage
/// (the standard slot remained 301 when 24% changed to 25.5%).
pub(super) fn vat_rate_class_field(rate_class: &str) -> Result<VatReturnField, DomainError> {
    match rate_class {
        "domestic-standard" => Ok(VatReturnField::DomesticSalesTaxStandard),
        "domestic-reduced-1" => Ok(VatReturnField::DomesticSalesTaxReduced1),
        "domestic-reduced-2" => Ok(VatReturnField::DomesticSalesTaxReduced2),
        other => Err(DomainError::VatStructure(format!(
            "VAT rate class {other:?} has no Finnish return rate slot (expected domestic-standard, domestic-reduced-1, or domestic-reduced-2)"
        ))),
    }
}

/// The turnover field a zero-rated sale's value is reported in, by rate class;
/// `None` for every class that is not a zero-rated sale. This is the one owner
/// of the `rate_class → 309/311/312` rule, as [`vat_rate_class_field`] is of
/// `301/302/303`.
///
/// Field definitions, from the Tax Administration's *Näin ilmoitat
/// arvonlisäveron* / *Instructions for completing the VAT return*
/// (<https://www.vero.fi/yritykset-ja-yhteisot/verot-ja-maksut/arvonlisaverotus/ilmoitus-ja-maksuohjeet/>,
/// <https://www.vero.fi/en/businesses-and-corporations/taxes-and-charges/vat/when-to-file-and-pay/instructions-for-completing-the-vat-return/>):
///
/// - *0-verokannan alainen liikevaihto* (Vero API `ZeroVATRateTurnover`, code
///   309): all zero-rated sales of goods and services, such as exports
///   outside the EU. The EU supplies below have their own fields, and exempt
///   sales whose purchases are not deductible (health and social care) are not
///   reported at all. `zero-rated` is the class of these sales.
/// - *Tavaroiden myynnit muihin EU-maihin* (`SalesOfGoodsToEUMemberStates`,
///   code 311): intra-Community supplies of goods to VAT-registered buyers in
///   other member states, the goods being transported there. `eu-goods`.
/// - *Palvelujen myynnit muihin EU-maihin* (`SalesOfServicesToEUMemberStates`,
///   code 312): services taxed in the buyer's member state under the general
///   rule; a service exempt in the buyer's country, or one under a special
///   place-of-supply rule, belongs to 309 instead. `eu-services`.
///
/// All three report the value of the sale without VAT. The guidance says
/// nothing separate on credit notes; a credit note reduces the value sold, so
/// it reduces the same field, as it reduces 301–303.
///
/// The codes are the VSRALVKV codes of [`VatReturnField::code`]; the Vero API
/// files by element name (the broker's projection).
pub(super) fn zero_rated_sales_field(rate_class: &str) -> Option<VatReturnField> {
    match rate_class {
        "zero-rated" => Some(VatReturnField::ZeroRatedTurnover),
        "eu-goods" => Some(VatReturnField::EuGoodsSales),
        "eu-services" => Some(VatReturnField::EuServicesSales),
        _ => None,
    }
}

/// Why a field could not be added; `field` is the field's VSRALVKV code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VatReturnFieldsError {
    #[error("VAT return field {field} must be EUR, got {currency}")]
    NonEur { field: u16, currency: String },
    #[error("VAT return field {field} was populated more than once")]
    Duplicate { field: u16 },
}

/// Sparse VAT-return fields. Missing means "not derived", which is distinct
/// from a reported zero. A map avoids baking the form into another flat struct
/// and lets later derivation slices populate EU and reverse-charge fields
/// independently without changing this API.
///
/// It has deliberately no `Serialize`: it is written in one of two forms, and
/// the writer names which. [`rows`](Self::rows) is what a person or a tool
/// transcribes into OmaVero or an Ilmoitin.fi file;
/// [`to_stored_value`](Self::to_stored_value) is the stable form run state
/// keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VatReturnFields(std::collections::BTreeMap<VatReturnField, Money>);

/// One field of the return as it is shown: the VSRALVKV `code` (as a string),
/// the OmaVero labels and the amount.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VatReturnFieldRow {
    pub code: String,
    pub label_fi: &'static str,
    pub label_en: &'static str,
    pub amount: Money,
}

impl VatReturnFields {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one independently derived field. Duplicate contributions fail loudly
    /// instead of allowing one derivation slice to overwrite another.
    pub fn try_insert(
        &mut self,
        field: VatReturnField,
        amount: Money,
    ) -> Result<(), VatReturnFieldsError> {
        if amount.currency().as_str() != "EUR" {
            return Err(VatReturnFieldsError::NonEur {
                field: field.code(),
                currency: amount.currency().as_str().to_owned(),
            });
        }
        if self.0.contains_key(&field) {
            return Err(VatReturnFieldsError::Duplicate {
                field: field.code(),
            });
        }
        self.0.insert(field, amount);
        Ok(())
    }

    pub fn get(&self, field: VatReturnField) -> Option<&Money> {
        self.0.get(&field)
    }

    pub fn iter(&self) -> impl Iterator<Item = (VatReturnField, &Money)> {
        self.0.iter().map(|(field, amount)| (*field, amount))
    }

    fn set_computed(&mut self, field: VatReturnField, amount: Money) {
        self.0.insert(field, amount);
    }

    pub(super) fn add_computed(
        &mut self,
        field: VatReturnField,
        amount: Money,
    ) -> Result<(), VatReturnFieldsError> {
        if amount.currency().as_str() != "EUR" {
            return Err(VatReturnFieldsError::NonEur {
                field: field.code(),
                currency: amount.currency().as_str().to_owned(),
            });
        }
        match self.0.get_mut(&field) {
            Some(current) => {
                *current = Money::new(
                    eur_2dp(current.amount() + amount.amount()),
                    current.currency().clone(),
                );
            }
            None => {
                self.0.insert(
                    field,
                    Money::new(eur_2dp(amount.amount()), amount.currency().clone()),
                );
            }
        }
        Ok(())
    }

    /// The fields as they are shown, in the order of the return form.
    pub fn rows(&self) -> Vec<VatReturnFieldRow> {
        self.iter()
            .map(|(field, amount)| VatReturnFieldRow {
                code: field.code().to_string(),
                label_fi: field.label_fi(),
                label_en: field.label_en(),
                amount: amount.clone(),
            })
            .collect()
    }

    /// Serialize as [`rows`](Self::rows), for a `#[serde(serialize_with)]`
    /// output field.
    pub fn serialize_rows<S: serde::Serializer>(
        fields: &Self,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        fields.rows().serialize(serializer)
    }

    /// The stored form, as earlier builds wrote it into run state: an object
    /// keyed by each field's stored key (not its code) with the amount as
    /// [`Money`]. It stays byte-compatible so that a run prepared by an earlier
    /// build is compared with the same meaning.
    pub fn to_stored_value(&self) -> serde_json::Value {
        serde_json::Value::Object(
            self.iter()
                .map(|(field, amount)| {
                    let amount = serde_json::to_value(amount).expect("Money serializes");
                    (field.stored_key().to_owned(), amount)
                })
                .collect(),
        )
    }

    /// Read the stored form back. An unknown key, a repeated field or an
    /// amount that is not EUR is refused, never skipped.
    pub fn from_stored_value(value: &serde_json::Value) -> Result<Self, String> {
        let members = value
            .as_object()
            .ok_or_else(|| "stored VAT return fields are not an object".to_owned())?;
        let mut fields = Self::new();
        for (key, amount) in members {
            let field = VatReturnField::from_stored_key(key)
                .ok_or_else(|| format!("unknown stored VAT return field key {key:?}"))?;
            let amount: Money = serde_json::from_value(amount.clone())
                .map_err(|error| format!("stored VAT return field {key:?}: {error}"))?;
            fields
                .try_insert(field, amount)
                .map_err(|error| error.to_string())?;
        }
        Ok(fields)
    }

    pub(super) fn merge_from(
        &mut self,
        other: &VatReturnFields,
    ) -> Result<(), VatReturnFieldsError> {
        for (field, amount) in other.iter() {
            self.add_computed(field, amount.clone())?;
        }
        Ok(())
    }
}

/// Aggregated period VAT figures the agent extracts from the sealed ledger, the
/// input to [`compute_vat_filing`]. Both amounts are non-negative totals; the
/// *net* position is derived, never guessed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VatFilingInput {
    pub period: PeriodId,
    /// Output VAT collected on sales (myynnin ALV).
    pub sales_vat: Money,
    /// Deductible input VAT on purchases (vähennettävä ALV).
    pub purchase_vat: Money,
}

/// The computed VAT filing for a period (the `CorePayload::Filing` figures). The
/// `net_vat` is signed: **positive = payable to Vero**, negative = refund/credit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VatFiling {
    pub period: PeriodId,
    pub sales_vat: Money,
    pub purchase_vat: Money,
    /// Number-keyed return fields derived by this filing stage. The legacy
    /// two-bucket input can authoritatively populate only 307 and 308; later
    /// category derivation fills the remaining field slots without changing the
    /// return shape.
    pub fields: VatReturnFields,
    /// `sales_vat - purchase_vat`. Positive = payable, negative = refund.
    pub net_vat: Money,
}

/// A snapshot of the tax account (verotili / OmaVero) at a point in time,
/// produced by the `vero-verotili` pull adapter (F12). `balance` is signed:
/// **positive = credit already on the account** (reduces the bank payment),
/// negative = an existing debt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaxAccountSnapshot {
    pub balance: Money,
    /// Free-form `as_of` marker echoed from the authority (e.g. an RFC3339 time).
    pub as_of: String,
}

/// The reconciliation of a filing against the tax-account snapshot: how much must
/// actually leave the bank (`bank_payment_required`) once any credit already
/// sitting on the tax account is applied. This is the figure the payment order's
/// amount must equal (the net-invariant, `PAYMENT_EXCEEDS_RECONCILED_AMOUNT`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reconciliation {
    pub period: PeriodId,
    pub net_vat: Money,
    pub account_balance: Money,
    /// `max(0, net_vat - max(0, account_credit))` — never negative (a refund or a
    /// fully-covered filing requires **no** bank payment).
    pub bank_payment_required: Money,
}

/// Force a decimal to exactly 2 fractional digits (the EUR minor unit), so
/// `amount_str()` is always canonical — `"0.00"`, never `"0"`. `rescale` sets the
/// scale exactly (unlike `round_dp`, which leaves an already-integer zero at scale 0).
pub(super) fn eur_2dp(mut d: Decimal) -> Decimal {
    d.rescale(2);
    d
}

/// Require the currency to match `EUR` for the S3 slice (a single-currency VAT
/// filing), and return the shared currency. Mixed/foreign currency is rejected
/// loudly rather than silently coerced.
pub(super) fn require_eur(amounts: &[&Money]) -> Result<Currency, DomainError> {
    let eur = Currency::new("EUR").expect("EUR is a valid currency code");
    for m in amounts {
        if m.currency() != &eur {
            return Err(DomainError::VatCurrency(format!(
                "VAT filing is EUR-only in this slice, got {}",
                m.currency()
            )));
        }
    }
    Ok(eur)
}

/// Compute a period's VAT filing from its aggregated figures. Deterministic and
/// total over valid input: `net_vat = sales_vat - purchase_vat`.
pub fn compute_vat_filing(input: &VatFilingInput) -> Result<VatFiling, DomainError> {
    compute_vat_filing_with_fields(input, VatReturnFields::new())
}

/// Build a filing from ledger-derived figures while preserving category fields that
/// were read from sealed VAT-A treatment provenance.
pub fn compute_derived_vat_filing(figures: &DerivedVatFigures) -> Result<VatFiling, DomainError> {
    compute_vat_filing_with_fields(
        &VatFilingInput {
            period: figures.period.clone(),
            sales_vat: figures.sales_vat.clone(),
            purchase_vat: figures.purchase_vat.clone(),
        },
        figures.fields.clone(),
    )
}

fn compute_vat_filing_with_fields(
    input: &VatFilingInput,
    mut fields: VatReturnFields,
) -> Result<VatFiling, DomainError> {
    let eur = require_eur(&[&input.sales_vat, &input.purchase_vat])?;
    if input.sales_vat.amount() < Decimal::ZERO || input.purchase_vat.amount() < Decimal::ZERO {
        return Err(DomainError::VatCurrency(
            "sales_vat and purchase_vat must be non-negative totals".into(),
        ));
    }
    // Rescale to the EUR minor unit (2 dp) so `amount_str()` is always canonical
    // ("0.00", not "0") — the payment amount and its `sent_hash` depend on it.
    let net = eur_2dp(input.sales_vat.amount() - input.purchase_vat.amount());
    let net_vat = Money::new(net, eur);
    fields.set_computed(VatReturnField::DeductibleTax, input.purchase_vat.clone());
    fields.set_computed(VatReturnField::TaxPayable, net_vat.clone());
    Ok(VatFiling {
        period: input.period.clone(),
        sales_vat: input.sales_vat.clone(),
        purchase_vat: input.purchase_vat.clone(),
        fields,
        net_vat,
    })
}

/// Reconcile a filing against the tax-account snapshot, yielding the bank payment
/// actually required. A credit already on the account offsets the payable; a
/// refund (or a fully-covered payable) requires no bank payment (`0.00`).
pub fn reconcile_verotili(
    filing: &VatFiling,
    snapshot: &TaxAccountSnapshot,
) -> Result<Reconciliation, DomainError> {
    let eur = require_eur(&[&filing.net_vat, &snapshot.balance])?;
    let net = filing.net_vat.amount();
    let credit = snapshot.balance.amount().max(Decimal::ZERO);
    let required = eur_2dp((net - credit).max(Decimal::ZERO));
    Ok(Reconciliation {
        period: filing.period.clone(),
        net_vat: filing.net_vat.clone(),
        account_balance: snapshot.balance.clone(),
        bank_payment_required: Money::new(required, eur),
    })
}

#[cfg(test)]
mod return_field_tests {
    use super::*;

    fn eur(amount: &str) -> Money {
        Money::parse(amount, Currency::new("EUR").unwrap()).unwrap()
    }

    /// Every field's VSRALVKV code, checked against the specification's list
    /// of data content (A86/200/2016 v1.10, section 7), and its stored key,
    /// which must never change.
    #[test]
    fn every_field_has_its_vsralvkv_code_and_its_old_stored_key() {
        use VatReturnField::*;
        let table = [
            (DomesticSalesTaxStandard, 301, "301"),
            (DomesticSalesTaxReduced1, 302, "302"),
            (DomesticSalesTaxReduced2, 303, "303"),
            (EuGoodsPurchaseTax, 305, "305"),
            (EuServicesPurchaseTax, 306, "306"),
            (NonEuGoodsImportTax, 304, "315"),
            (ConstructionScrapPurchaseTax, 318, "318"),
            (DeductibleTax, 307, "307"),
            (TaxPayable, 308, "308"),
            (ZeroRatedTurnover, 309, "309"),
            (EuGoodsSales, 311, "310"),
            (EuServicesSales, 312, "311"),
            (EuGoodsPurchases, 313, "312"),
            (EuServicesPurchases, 314, "313"),
            (NonEuGoodsImports, 310, "314"),
            (ConstructionScrapSales, 319, "316"),
            (ConstructionScrapPurchases, 320, "317"),
        ];
        let fields: Vec<_> = table.iter().map(|(field, _, _)| *field).collect();
        assert_eq!(fields, VatReturnField::ALL, "ALL is the form order");
        for (field, code, stored) in table {
            assert_eq!(field.code(), code, "{field:?}");
            assert_eq!(field.stored_key(), stored, "{field:?}");
            assert_eq!(VatReturnField::from_stored_key(stored), Some(field));
        }
    }

    /// A run state written by an earlier build keeps its meaning: stored key
    /// 310 is still the EU goods sales, 314 the imports from outside the EU,
    /// and so on, whatever code each field now shows.
    #[test]
    fn stored_form_written_by_earlier_builds_reads_back_with_the_same_meaning() {
        let stored = serde_json::json!({
            "301": {"amount": "255.00", "currency": "EUR"},
            "307": {"amount": "102.00", "currency": "EUR"},
            "308": {"amount": "153.00", "currency": "EUR"},
            "309": {"amount": "40.00", "currency": "EUR"},
            "310": {"amount": "1000.00", "currency": "EUR"},
            "311": {"amount": "200.00", "currency": "EUR"},
            "312": {"amount": "300.00", "currency": "EUR"},
            "313": {"amount": "400.00", "currency": "EUR"},
            "314": {"amount": "500.00", "currency": "EUR"},
            "315": {"amount": "127.50", "currency": "EUR"},
            "316": {"amount": "600.00", "currency": "EUR"},
            "317": {"amount": "700.00", "currency": "EUR"},
            "318": {"amount": "178.50", "currency": "EUR"}
        });
        let fields = VatReturnFields::from_stored_value(&stored).unwrap();
        let amount = |field| fields.get(field).unwrap().amount_str();
        use VatReturnField::*;
        assert_eq!(amount(EuGoodsSales), "1000.00");
        assert_eq!(amount(EuServicesSales), "200.00");
        assert_eq!(amount(EuGoodsPurchases), "300.00");
        assert_eq!(amount(EuServicesPurchases), "400.00");
        assert_eq!(amount(NonEuGoodsImports), "500.00");
        assert_eq!(amount(NonEuGoodsImportTax), "127.50");
        assert_eq!(amount(ConstructionScrapSales), "600.00");
        assert_eq!(amount(ConstructionScrapPurchases), "700.00");
        assert_eq!(amount(ConstructionScrapPurchaseTax), "178.50");
        assert_eq!(amount(DeductibleTax), "102.00");
        // Written again, the stored form is the same bytes.
        assert_eq!(fields.to_stored_value(), stored);
        assert_eq!(
            serde_json::to_string(&fields.to_stored_value()).unwrap(),
            serde_json::to_string(&stored).unwrap()
        );
    }

    #[test]
    fn stored_form_refuses_what_it_cannot_read() {
        for bad in [
            serde_json::json!({"304": {"amount": "1.00", "currency": "EUR"}}),
            serde_json::json!({"319": {"amount": "1.00", "currency": "EUR"}}),
            serde_json::json!({"301": {"amount": "1.00", "currency": "SEK"}}),
            serde_json::json!({"301": "1.00"}),
            serde_json::json!([]),
        ] {
            assert!(VatReturnFields::from_stored_value(&bad).is_err(), "{bad}");
        }
    }

    /// The shown form is for transcription: VSRALVKV codes and the OmaVero
    /// labels, in form order.
    #[test]
    fn serialized_fields_carry_codes_and_labels_in_form_order() {
        let mut fields = VatReturnFields::new();
        fields
            .try_insert(VatReturnField::NonEuGoodsImports, eur("500.00"))
            .unwrap();
        fields
            .try_insert(VatReturnField::EuGoodsSales, eur("1000.00"))
            .unwrap();
        fields
            .try_insert(VatReturnField::DomesticSalesTaxStandard, eur("255.00"))
            .unwrap();
        assert_eq!(
            serde_json::to_value(fields.rows()).unwrap(),
            serde_json::json!([
                {
                    "code": "301",
                    "label_fi": "Vero kotimaan myynneistä verokannoittain: 25,5 %:n vero",
                    "label_en": "VAT on domestic sales by tax rate: 25,5% VAT",
                    "amount": {"amount": "255.00", "currency": "EUR"}
                },
                {
                    "code": "311",
                    "label_fi": "Tavaroiden myynnit muihin EU-maihin",
                    "label_en": "Sales of goods to other EU member states",
                    "amount": {"amount": "1000.00", "currency": "EUR"}
                },
                {
                    "code": "310",
                    "label_fi": "Tavaroiden maahantuonnit EU:n ulkopuolelta",
                    "label_en": "Imports of goods from outside the EU",
                    "amount": {"amount": "500.00", "currency": "EUR"}
                }
            ])
        );
    }

    // Transcribed from the Finnish and English December 2026 form. The three
    // domestic rows include their group heading; 302 also keeps the old rate hint.
    #[test]
    fn every_display_label_matches_the_omavero_form() {
        let expected = [
            (
                301,
                "Vero kotimaan myynneistä verokannoittain: 25,5 %:n vero",
                "VAT on domestic sales by tax rate: 25,5% VAT",
            ),
            (
                302,
                "Vero kotimaan myynneistä verokannoittain: 13,5 %:n vero (14 % ennen vuotta 2026)",
                "VAT on domestic sales by tax rate: 13,5% VAT (14% before 2026)",
            ),
            (
                303,
                "Vero kotimaan myynneistä verokannoittain: 10 %:n vero",
                "VAT on domestic sales by tax rate: 10% VAT",
            ),
            (
                305,
                "Vero tavaraostoista muista EU-maista",
                "VAT on goods purchased from other EU Member States",
            ),
            (
                306,
                "Vero palveluostoista muista EU-maista",
                "VAT on services purchased from other EU Member States",
            ),
            (
                304,
                "Vero tavaroiden maahantuonneista EU:n ulkopuolelta",
                "VAT on import of goods from outside the EU",
            ),
            (
                318,
                "Vero rakentamispalvelun ja metalliromun ostoista",
                "VAT on purchases of construction services and scrap metal",
            ),
            (
                307,
                "Verokauden vähennettävä vero",
                "VAT deductible for tax period",
            ),
            (
                308,
                "Maksettava vero tai palautukseen oikeuttava vero",
                "Tax payable or tax that qualifies for refund",
            ),
            (
                309,
                "0-verokannan alainen liikevaihto",
                "Turnover taxable at zero VAT rate",
            ),
            (
                311,
                "Tavaroiden myynnit muihin EU-maihin",
                "Sales of goods to other EU member states",
            ),
            (
                312,
                "Palveluiden myynnit muihin EU-maihin",
                "Sales of services to other EU member states",
            ),
            (
                313,
                "Tavaraostot muista EU-maista",
                "Purchases of goods from other EU member states",
            ),
            (
                314,
                "Palveluostot muista EU-maista",
                "Purchases of services from other EU member states",
            ),
            (
                310,
                "Tavaroiden maahantuonnit EU:n ulkopuolelta",
                "Imports of goods from outside the EU",
            ),
            (
                319,
                "Rakentamispalvelun ja metalliromun myynnit (käännetty verovelvollisuus)",
                "Sales of construction services and scrap metal (reverse charge)",
            ),
            (
                320,
                "Rakentamispalvelun ja metalliromun ostot",
                "Purchases of construction services and scrap metal",
            ),
        ];
        let actual: Vec<_> = VatReturnField::ALL
            .iter()
            .map(|&field| (field.code(), field.label_fi(), field.label_en()))
            .collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn every_field_round_trips_through_the_stored_form() {
        for &field in VatReturnField::ALL {
            let mut fields = VatReturnFields::new();
            fields.try_insert(field, eur("1.00")).unwrap();
            let stored = fields.to_stored_value();
            assert!(stored.get(field.stored_key()).is_some());
            assert_eq!(VatReturnFields::from_stored_value(&stored).unwrap(), fields);
        }
    }

    #[test]
    fn independently_derived_fields_cannot_overwrite_each_other() {
        let mut fields = VatReturnFields::new();
        fields
            .try_insert(VatReturnField::EuGoodsSales, eur("300.00"))
            .unwrap();
        let err = fields
            .try_insert(VatReturnField::EuGoodsSales, eur("400.00"))
            .unwrap_err();
        assert_eq!(err, VatReturnFieldsError::Duplicate { field: 311 });
    }

    #[test]
    fn legacy_filing_populates_only_authoritative_return_fields() {
        let filing = compute_vat_filing(&VatFilingInput {
            period: q1(),
            sales_vat: eur("100.00"),
            purchase_vat: eur("25.00"),
        })
        .unwrap();
        assert_eq!(
            filing
                .fields
                .get(VatReturnField::DeductibleTax)
                .unwrap()
                .amount_str(),
            "25.00"
        );
        assert_eq!(
            filing
                .fields
                .get(VatReturnField::TaxPayable)
                .unwrap()
                .amount_str(),
            "75.00"
        );
        assert!(filing
            .fields
            .get(VatReturnField::DomesticSalesTaxStandard)
            .is_none());
    }
}

// ---------------------------------------------------------------------------
// F4 — VAT-code resolution + in-Run derivation from the sealed ledger
// ---------------------------------------------------------------------------
//
// `compute_vat_filing` above trusts the caller's aggregated figures; the
// accounting-integrity follow-up (issue `vat-figures-from-sealed-ledger`) is to
// **derive** those aggregates from the sealed vouchers so the `file-vat` Run can
// cross-check its CLI input against what the ledger actually holds.
//
// The model (`candidate.md §3`): a `VatCode` is **semantic** (`sales-domestic-
// standard`, `purchase-domestic-standard`), never a baked-in percentage. The
// *direction* is the code's first segment (`sales-`/`purchase-`); the *rate* is
// resolved from the remaining `rate_class` + the voucher's `document_date` against
// a dated table (the same reviewable-data pattern as the chart / payroll rates —
// the general rate changed 24 % → 25,5 % on 2024-09-01, so an embedded rate would
// silently misfile historical vouchers). A VAT-bearing posting's `amount` is the
// VAT **base**; the euro VAT is `round(base × rate)` (half away from zero, per line).
