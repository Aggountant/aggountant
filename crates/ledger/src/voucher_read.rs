//! Stable, read-only views over sealed vouchers.
//!
//! These types deliberately project the Ledger's private store rows. Store types and
//! SQL never cross the crate boundary, and provenance remains visibly separate from
//! the hash-bound canonical voucher body.

use serde::Serialize;

use aggountant_model::{Date, Hash, VoucherBody};

use crate::store::StoredVoucher;
use crate::LedgerError;

/// How a sealed voucher refers to an attachment blob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SealedAttachmentReference {
    /// The local content-addressed blob address recorded by the voucher.
    Hash(Hash),
    /// The reference form cannot be judged by this binary. The reason never
    /// carries the reference identifier, so diagnostics cannot leak it.
    Unjudged(&'static str),
}

/// One sealed voucher's attachment reference, when the voucher carries one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoucherAttachmentReference {
    pub voucher_number: u64,
    pub reference: SealedAttachmentReference,
}

/// Read one voucher's attachment reference through the strict current body
/// first, and fall back to the stored JSON only to distinguish a reference this
/// binary cannot judge from a missing file. A body the current binary cannot
/// decode is never reported as a missing attachment.
pub(crate) fn attachment_reference(stored: &StoredVoucher) -> Option<VoucherAttachmentReference> {
    let reference = match aggountant_wire::decode_voucher_body(&stored.canonical) {
        Ok(body) => body.attachment_ref().map(SealedAttachmentReference::Hash)?,
        Err(_) => raw_attachment_reference(&stored.canonical)?,
    };
    Some(VoucherAttachmentReference {
        voucher_number: stored.number,
        reference,
    })
}

fn raw_attachment_reference(bytes: &[u8]) -> Option<SealedAttachmentReference> {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Some(SealedAttachmentReference::Unjudged(
            "voucher body is unreadable",
        ));
    };
    let Some(object) = value.as_object() else {
        return Some(SealedAttachmentReference::Unjudged(
            "voucher body is not an object",
        ));
    };
    // `artifact_ref` is the older input alias; accept it if a stored body kept it.
    let Some(field) = object
        .get("attachment_ref")
        .or_else(|| object.get("artifact_ref"))
    else {
        return Some(SealedAttachmentReference::Unjudged(
            "voucher format is not recognized",
        ));
    };
    match field {
        serde_json::Value::Null => None,
        serde_json::Value::String(text) => Some(match Hash::parse_hex(text) {
            Ok(hash) => SealedAttachmentReference::Hash(hash),
            Err(_) => SealedAttachmentReference::Unjudged(
                "attachment reference is not a local content hash",
            ),
        }),
        serde_json::Value::Object(map) if map.contains_key("external") => Some(
            SealedAttachmentReference::Unjudged("external attachment reference"),
        ),
        _ => Some(SealedAttachmentReference::Unjudged(
            "unrecognized attachment reference form",
        )),
    }
}

/// Filters for the bounded sealed-voucher list surface.
#[derive(Debug, Clone)]
pub struct VoucherListQuery {
    pub attachment_ref: Option<Hash>,
    pub posting_from: Option<Date>,
    pub posting_to: Option<Date>,
    pub limit: usize,
}

/// Stored metadata accompanying a voucher but excluded from its fiscal hash preimage.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct VoucherProvenanceView {
    pub actor: String,
    pub natural_key: String,
    pub request_hash: String,
    pub source_fingerprint: Option<String>,
    pub policy_set: String,
    pub software_version: String,
    pub chart_version: String,
    pub sealed_at: String,
    pub sent_hash: Option<String>,
}

/// One exact sealed voucher, with its canonical body and separate stored provenance.
#[derive(Debug, Clone, Serialize)]
pub struct VoucherView {
    pub number: u64,
    pub voucher_hash: String,
    pub body: VoucherBody,
    pub provenance: VoucherProvenanceView,
}

/// Bounded list-row projection. A row is only a possible source match; it is not a
/// duplicate decision or a statement about economic-event identity.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct VoucherSummary {
    pub number: u64,
    pub voucher_hash: String,
    pub document_date: Date,
    pub posting_date: Date,
    pub attachment_ref: Option<Hash>,
    pub match_status: &'static str,
}

/// Deterministically ordered, bounded result from [`crate::Ledger::list_vouchers`].
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct VoucherListView {
    /// Number of rows returned in `vouchers` (at most the requested limit).
    /// `truncated` says whether at least one additional match exists.
    pub count: usize,
    pub truncated: bool,
    pub order: &'static str,
    pub vouchers: Vec<VoucherSummary>,
}

pub(crate) fn decode_view(stored: &StoredVoucher) -> Result<VoucherView, LedgerError> {
    let body = aggountant_wire::decode_voucher_body(&stored.canonical).map_err(|error| {
        LedgerError::VoucherReadCorrupt(format!(
            "voucher {} canonical body failed strict decoding: {error}",
            stored.number
        ))
    })?;
    let recomputed = aggountant_wire::chain_hash(&stored.prev_hash, &stored.canonical);
    if recomputed != stored.hash {
        return Err(LedgerError::VoucherReadCorrupt(format!(
            "voucher {} hash does not bind its stored prev_hash and canonical body",
            stored.number
        )));
    }
    if body.number() != stored.number {
        return Err(LedgerError::VoucherReadCorrupt(format!(
            "row number {} holds a canonical body numbered {}",
            stored.number,
            body.number()
        )));
    }
    if body.chart_version() != stored.chart_version {
        return Err(LedgerError::VoucherReadCorrupt(format!(
            "voucher {} chart_version column disagrees with its canonical body",
            stored.number
        )));
    }
    if stored.provenance.chart_version != stored.chart_version {
        return Err(LedgerError::VoucherReadCorrupt(format!(
            "voucher {} stored provenance chart_version disagrees with its row",
            stored.number
        )));
    }
    if stored.provenance.sealed_at != stored.sealed_at {
        return Err(LedgerError::VoucherReadCorrupt(format!(
            "voucher {} stored provenance sealed_at disagrees with its row",
            stored.number
        )));
    }

    Ok(VoucherView {
        number: stored.number,
        voucher_hash: stored.hash.to_hex(),
        body,
        provenance: VoucherProvenanceView {
            actor: stored.provenance.actor.clone(),
            natural_key: stored.provenance.natural_key.clone(),
            request_hash: stored.provenance.request_hash.clone(),
            source_fingerprint: stored.provenance.source_fingerprint.clone(),
            policy_set: stored.provenance.policy_set.clone(),
            software_version: stored.provenance.software_version.clone(),
            chart_version: stored.provenance.chart_version.clone(),
            sealed_at: stored.provenance.sealed_at.clone(),
            sent_hash: stored.provenance.sent_hash.clone(),
        },
    })
}

pub(crate) fn validate_query(query: &VoucherListQuery) -> Result<(), LedgerError> {
    if query.limit == 0 || query.limit > 100 {
        return Err(LedgerError::InvalidVoucherRead(format!(
            "limit must be in 1..=100, got {}",
            query.limit
        )));
    }
    match (query.posting_from, query.posting_to) {
        (Some(from), Some(to)) if from > to => Err(LedgerError::InvalidVoucherRead(format!(
            "posting date range is reversed: {from} is after {to}"
        ))),
        (Some(_), None) | (None, Some(_)) => Err(LedgerError::InvalidVoucherRead(
            "posting date filtering requires both posting_from and posting_to".into(),
        )),
        (None, None) if query.attachment_ref.is_none() => Err(LedgerError::InvalidVoucherRead(
            "voucher list requires attachment_ref or both posting date bounds".into(),
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_reference_forms_are_distinguished() {
        let hash = "ab".repeat(32);
        let parsed =
            raw_attachment_reference(format!(r#"{{"attachment_ref":"{hash}"}}"#).as_bytes())
                .unwrap();
        assert_eq!(
            parsed,
            SealedAttachmentReference::Hash(Hash::parse_hex(&hash).unwrap())
        );
        let alias =
            raw_attachment_reference(format!(r#"{{"artifact_ref":"{hash}"}}"#).as_bytes()).unwrap();
        assert_eq!(
            alias,
            SealedAttachmentReference::Hash(Hash::parse_hex(&hash).unwrap())
        );
        assert_eq!(
            raw_attachment_reference(br#"{"attachment_ref":null}"#),
            None
        );
        assert_eq!(
            raw_attachment_reference(
                br#"{"attachment_ref":{"external":"fictional paper archive"}}"#
            )
            .unwrap(),
            SealedAttachmentReference::Unjudged("external attachment reference")
        );
        assert_eq!(
            raw_attachment_reference(br#"{"attachment_ref":"fictional-archive-ref"}"#).unwrap(),
            SealedAttachmentReference::Unjudged("attachment reference is not a local content hash")
        );
        assert_eq!(
            raw_attachment_reference(br#"{"description":"older form without a reference field"}"#)
                .unwrap(),
            SealedAttachmentReference::Unjudged("voucher format is not recognized")
        );
    }
}
