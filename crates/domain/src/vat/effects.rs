use super::*;

/// One signed account effect of a journal entry. Ordinary rows carry the posting
/// as sealed; reversal rows carry the exact opposite side and amount on the same
/// account, currency and dates as their target leg, in the target's leg order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedPostingEffect {
    pub entry_id: VoucherId,
    pub target_entry_id: Option<VoucherId>,
    pub posting_index: usize,
    pub account: AccountId,
    pub currency: Currency,
    pub posting_date: Date,
    pub document_date: Date,
    pub side: Side,
    pub amount: Money,
    /// Debit positive, credit negative; a reversal row is the negation of its
    /// target leg.
    pub signed_amount: rust_decimal::Decimal,
    pub vat_code: Option<VatCode>,
}

/// One VAT return field contribution. Keys include zero and non-taxable fields
/// the ordinary derivation returned; a reversal preserves the key set and
/// negates each amount after the original's rounding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedVatFieldEffect {
    pub field: VatReturnField,
    pub amount: Money,
}

/// One entry's signed VAT effect for one VAT period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedVatEffect {
    pub entry_id: VoucherId,
    pub target_entry_id: Option<VoucherId>,
    pub period: PeriodId,
    pub sales_vat: Money,
    pub purchase_vat: Money,
    pub fields: Vec<SignedVatFieldEffect>,
}

/// Complete signed effect stream of a set of journal entries: all ordinary and
/// reversal rows, with no changeset or current-state filter. A consumer that
/// adds these rows by account/currency/date or VAT field/period gets the live
/// net without knowing which changeset won.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedEffectStream {
    pub postings: Vec<SignedPostingEffect>,
    pub vat: Vec<SignedVatEffect>,
}

/// Input to the signed projection. A reversal names the ordinary target whose
/// validated fields it cancels; the ledger resolves the target from verified
/// content before calling here.
pub enum SignedEntryInput<'a> {
    Ordinary {
        id: &'a VoucherId,
        fields: &'a VoucherFields,
    },
    Reversal {
        id: &'a VoucherId,
        target_id: &'a VoucherId,
        target_fields: &'a VoucherFields,
    },
}

fn negate_money(money: &Money) -> Result<Money, DomainError> {
    // Checked negation keeps exact arithmetic and refuses overflow loudly.
    let neg = money
        .amount()
        .checked_mul(rust_decimal::Decimal::from(-1))
        .ok_or_else(|| {
            DomainError::VatCurrency("exact negation overflowed a VAT amount".into())
        })?;
    Ok(Money::new(neg, money.currency().clone()))
}

fn ordinary_postings(
    id: &VoucherId,
    target_entry_id: Option<VoucherId>,
    fields: &VoucherFields,
) -> Result<Vec<SignedPostingEffect>, DomainError> {
    let mut out = Vec::with_capacity(fields.postings().len());
    for (posting_index, posting) in fields.postings().iter().enumerate() {
        out.push(SignedPostingEffect {
            entry_id: id.clone(),
            target_entry_id: target_entry_id.clone(),
            posting_index,
            account: posting.account.clone(),
            currency: posting.amount.currency().clone(),
            posting_date: fields.posting_date(),
            document_date: fields.document_date(),
            side: posting.side,
            amount: posting.amount.clone(),
            signed_amount: posting.signed_amount(),
            vat_code: posting.vat_code.clone(),
        });
    }
    Ok(out)
}

fn reversed_postings(
    id: &VoucherId,
    target_id: &VoucherId,
    fields: &VoucherFields,
) -> Result<Vec<SignedPostingEffect>, DomainError> {
    let mut out = Vec::with_capacity(fields.postings().len());
    for (posting_index, posting) in fields.postings().iter().enumerate() {
        let signed = posting
            .signed_amount()
            .checked_mul(rust_decimal::Decimal::from(-1))
            .ok_or_else(|| {
                DomainError::VatCurrency("exact negation overflowed a posting amount".into())
            })?;
        out.push(SignedPostingEffect {
            entry_id: id.clone(),
            target_entry_id: Some(target_id.clone()),
            posting_index,
            account: posting.account.clone(),
            currency: posting.amount.currency().clone(),
            posting_date: fields.posting_date(),
            document_date: fields.document_date(),
            side: match posting.side {
                Side::Debit => Side::Credit,
                Side::Credit => Side::Debit,
            },
            amount: posting.amount.clone(),
            signed_amount: signed,
            vat_code: posting.vat_code.clone(),
        });
    }
    Ok(out)
}

fn vat_effect(
    id: &VoucherId,
    target_entry_id: Option<VoucherId>,
    fields: &VoucherFields,
    role_table: &VatAccountRoleTable,
    negate: bool,
) -> Result<SignedVatEffect, DomainError> {
    let period = fields.own_vat_period();
    let derived = derive_filing_figures_fields_with_role_table(
        &period,
        fields,
        id.as_str(),
        role_table,
    )?;
    let (sales_vat, purchase_vat) = if negate {
        (
            negate_money(&derived.sales_vat)?,
            negate_money(&derived.purchase_vat)?,
        )
    } else {
        (derived.sales_vat.clone(), derived.purchase_vat.clone())
    };
    let mut field_effects = Vec::new();
    for (field, amount) in derived.fields.iter() {
        let amount = if negate {
            negate_money(amount)?
        } else {
            amount.clone()
        };
        field_effects.push(SignedVatFieldEffect { field, amount });
    }
    Ok(SignedVatEffect {
        entry_id: id.clone(),
        target_entry_id,
        period,
        sales_vat,
        purchase_vat,
        fields: field_effects,
    })
}

/// Project a set of ordinary and reversal entry bodies into signed posting and
/// VAT effects. All arithmetic is exact; a missing historical role, invalid
/// target shape or overflow refuses the whole projection rather than returning
/// a partial sum.
pub fn derive_signed_effects(
    entries: &[SignedEntryInput<'_>],
    role_table: &VatAccountRoleTable,
) -> Result<SignedEffectStream, DomainError> {
    let mut postings = Vec::new();
    let mut vat = Vec::new();
    for entry in entries {
        match entry {
            SignedEntryInput::Ordinary { id, fields } => {
                postings.extend(ordinary_postings(id, None, fields)?);
                vat.push(vat_effect(id, None, fields, role_table, false)?);
            }
            SignedEntryInput::Reversal {
                id,
                target_id,
                target_fields,
            } => {
                postings.extend(reversed_postings(id, target_id, target_fields)?);
                vat.push(vat_effect(
                    id,
                    Some((*target_id).clone()),
                    target_fields,
                    role_table,
                    true,
                )?);
            }
        }
    }
    Ok(SignedEffectStream { postings, vat })
}


/// Signed effect projection using the bundled default VAT role table. Ledger
/// reads pass the company's active role table directly to [`derive_signed_effects`].
pub fn derive_signed_effects_default(
    entries: &[SignedEntryInput<'_>],
) -> Result<SignedEffectStream, DomainError> {
    derive_signed_effects(entries, vat_account_role_table())
}
