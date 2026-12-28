//! # aggountant-wire (F3)
//!
//! Canonical wire format for the fiscal hash chain. Implements the aggountant
//! JCS profile from **ADR-2**: RFC 8785 canonicalization rules (lexicographic
//! object-key ordering by UTF-16 code unit, minimal string escaping, no
//! whitespace) applied to a strict profile in which every domain-meaningful
//! scalar is already a **string** (enforced by the Model layer). JSON numbers
//! appear only for a small enumerated set of non-negative integers (versions,
//! voucher number).
//!
//! We **own the encoder** (`ADR-2 §Decision.3`): the critical hashing path has
//! no runtime dependency on an external JCS crate. Decimals reach the wire only
//! through `aggountant-model`'s canonical string codecs; `rust_decimal` never
//! appears here as a JSON number.
//!
//! The chain hash is `SHA256(prev_hash_bytes || canonical_wire)` (`ADR-1
//! §Decision`, the normative allocation sketch). `prev_hash` is chain glue, not
//! a field of the hashed body.

#![forbid(unsafe_code)]

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;

use aggountant_model::{
    Hash, VoucherBody, VoucherBodyV2, VoucherEntryBody, VoucherId, VoucherReversal,
};

#[derive(Debug, Error)]
pub enum WireError {
    #[error("WIRE_SERIALIZE: {0}")]
    Serialize(String),
    #[error("WIRE_FLOAT_FORBIDDEN: a float reached the canonical wire path ({0})")]
    FloatForbidden(String),
    #[error("NON_CANONICAL_WIRE: {0}")]
    NonCanonical(String),
    #[error("WIRE_DECODE: {0}")]
    Decode(String),
    #[error("VOUCHER_ID_MISMATCH: {0}")]
    VoucherIdMismatch(String),
}

/// Canonicalize any `Serialize` value to JCS bytes (`ADR-2`).
///
/// Because the aggountant profile keeps all decimals as strings, the only numbers
/// that can appear are integers; a float is a profile violation and is rejected
/// loudly rather than silently canonicalized via ECMAScript number rules.
pub fn canonical_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, WireError> {
    let json = serde_json::to_value(value).map_err(|e| WireError::Serialize(e.to_string()))?;
    let mut out = String::new();
    write_canonical(&json, &mut out)?;
    Ok(out.into_bytes())
}

fn write_canonical(value: &Value, out: &mut String) -> Result<(), WireError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                out.push_str(&u.to_string());
            } else if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else {
                // A non-integer JSON number means an f64 leaked into a hashed
                // struct. ADR-2 §Consequences names this the key hazard.
                return Err(WireError::FloatForbidden(n.to_string()));
            }
        }
        Value::String(s) => escape_json_string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out)?;
            }
            out.push(']');
        }
        Value::Object(map) => {
            // Sort member names lexicographically by UTF-16 code units (RFC 8785).
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| utf16_cmp(a, b));
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                escape_json_string(key, out);
                out.push(':');
                write_canonical(&map[*key], out)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

/// Compare two strings by their UTF-16 code-unit sequences (RFC 8785 §3.2.3).
fn utf16_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// JSON string production per RFC 8785 §3.2.2.2 (minimal escaping; UTF-8 output;
/// forward slash is *not* escaped).
fn escape_json_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{0009}' => out.push_str("\\t"),
            '\u{000A}' => out.push_str("\\n"),
            '\u{000C}' => out.push_str("\\f"),
            '\u{000D}' => out.push_str("\\r"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The chain hash over a canonical body: `SHA256(prev_hash || canonical_wire)`.
pub fn chain_hash(prev_hash: &Hash, canonical_wire: &[u8]) -> Hash {
    let mut hasher = Sha256::new();
    hasher.update(prev_hash.as_bytes());
    hasher.update(canonical_wire);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Hash::from_bytes(out)
}

/// Canonicalize a voucher body and compute its chain hash in one step.
pub fn seal_voucher(prev_hash: &Hash, body: &VoucherBody) -> Result<(Vec<u8>, Hash), WireError> {
    let canonical = canonical_bytes(body)?;
    let hash = chain_hash(prev_hash, &canonical);
    Ok((canonical, hash))
}

/// Canonicalize the identity-bearing numberless body and compute its chain hash.
pub fn seal_voucher_body_v2(
    prev_hash: &Hash,
    body: &VoucherBodyV2,
) -> Result<(Vec<u8>, Hash), WireError> {
    let canonical = canonical_bytes(body)?;
    let hash = chain_hash(prev_hash, &canonical);
    Ok((canonical, hash))
}

/// Strict fiscal read path (`ADR-2 §Decision.4`): parse stored bytes into a
/// validated `VoucherBody` (rejecting duplicate keys, unknown fields, trailing
/// bytes, non-canonical scalar aliases), then re-encode with the frozen encoder
/// and require **byte-equality** with the stored bytes, else `NON_CANONICAL_WIRE`.
///
/// Structural strictness comes from two independent layers. (1) The body's wire
/// struct derives `Deserialize` with `deny_unknown_fields`; serde's derived impl
/// rejects duplicate fields ("duplicate field `x`") and `serde_json::from_slice`
/// rejects trailing content and non-integer numbers for integer fields. (2) The
/// byte-equality re-encode is the ultimate backstop: any input that decodes but
/// is not the frozen canonical form (extra whitespace, reordered keys, scalar
/// aliases) fails here as `NON_CANONICAL_WIRE`, independent of serde's leniency.
pub fn decode_voucher_body(stored: &[u8]) -> Result<VoucherBody, WireError> {
    let body: VoucherBody =
        serde_json::from_slice(stored).map_err(|e| WireError::Decode(e.to_string()))?;
    let reencoded = canonical_bytes(&body)?;
    if reencoded != stored {
        return Err(WireError::NonCanonical(format!(
            "stored bytes are not canonical for wire_version {}",
            body.wire_version()
        )));
    }
    Ok(body)
}

/// Verify a voucher's stored bytes against `prev_hash` and the expected chain
/// hash: strict-decode, re-encode byte-equal, then recompute the chain hash.
pub fn verify_voucher(
    stored: &[u8],
    prev_hash: &Hash,
    expected_hash: &Hash,
) -> Result<VoucherBody, WireError> {
    let body = decode_voucher_body(stored)?;
    let recomputed = chain_hash(prev_hash, stored);
    if &recomputed != expected_hash {
        return Err(WireError::NonCanonical(format!(
            "HASH_CHAIN_BROKEN at voucher {}: recomputed {} != stored {}",
            body.number(),
            recomputed,
            expected_hash
        )));
    }
    Ok(body)
}

/// Strict read path for the identity-bearing numberless body. It decodes the
/// distinct wire discriminator, refuses unknown fields, validates the shared
/// accounting fields and requires the body's full ID to equal its owner's ID.
/// Re-encoding must then reproduce the stored bytes byte-for-byte.
pub fn decode_voucher_body_v2(
    stored: &[u8],
    owner_id: &VoucherId,
) -> Result<VoucherBodyV2, WireError> {
    let body: VoucherBodyV2 =
        serde_json::from_slice(stored).map_err(|e| WireError::Decode(e.to_string()))?;
    if body.id() != owner_id {
        return Err(WireError::VoucherIdMismatch(format!(
            "body id {} does not match owner {owner_id}",
            body.id()
        )));
    }
    let reencoded = canonical_bytes(&body)?;
    if reencoded != stored {
        return Err(WireError::NonCanonical(format!(
            "stored bytes are not canonical for voucher schema {}",
            body.schema_version()
        )));
    }
    Ok(body)
}

/// Canonicalize a reversal body and compute its chain hash.
pub fn seal_voucher_reversal(
    prev_hash: &Hash,
    body: &VoucherReversal,
) -> Result<(Vec<u8>, Hash), WireError> {
    let canonical = canonical_bytes(body)?;
    let hash = chain_hash(prev_hash, &canonical);
    Ok((canonical, hash))
}

/// Strict read path for a tagged reversal body. Owner ID equality and byte
/// equality with the frozen encoder are required.
pub fn decode_voucher_reversal(
    stored: &[u8],
    owner_id: &VoucherId,
) -> Result<VoucherReversal, WireError> {
    let body: VoucherReversal =
        serde_json::from_slice(stored).map_err(|e| WireError::Decode(e.to_string()))?;
    if body.id() != owner_id {
        return Err(WireError::VoucherIdMismatch(format!(
            "reversal id {} does not match owner {owner_id}",
            body.id()
        )));
    }
    let reencoded = canonical_bytes(&body)?;
    if reencoded != stored {
        return Err(WireError::NonCanonical(format!(
            "stored bytes are not canonical for reversal schema {}",
            body.schema_version()
        )));
    }
    Ok(body)
}

/// Decode any stored journal entry body by its tagged record type, strictly and
/// byte-canonically, and require the body's own ID to equal its owner.
pub fn decode_voucher_entry(
    stored: &[u8],
    owner_id: &VoucherId,
) -> Result<VoucherEntryBody, WireError> {
    let raw: serde_json::Value =
        serde_json::from_slice(stored).map_err(|e| WireError::Decode(e.to_string()))?;
    let record_type = raw
        .get("record_type")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| WireError::Decode("body has no string record_type".into()))?;
    match record_type {
        aggountant_model::RECORD_TYPE_VOUCHER_V2 => {
            decode_voucher_body_v2(stored, owner_id).map(VoucherEntryBody::Ordinary)
        }
        aggountant_model::RECORD_TYPE_VOUCHER_REVERSAL => {
            decode_voucher_reversal(stored, owner_id).map(VoucherEntryBody::Reversal)
        }
        other => Err(WireError::Decode(format!(
            "unknown or non-journal record_type {other:?}"
        ))),
    }
}

/// Verify any journal entry body's stored bytes against its owner ID, prev hash
/// and expected chain hash.
pub fn verify_voucher_entry(
    stored: &[u8],
    owner_id: &VoucherId,
    prev_hash: &Hash,
    expected_hash: &Hash,
) -> Result<VoucherEntryBody, WireError> {
    let body = decode_voucher_entry(stored, owner_id)?;
    let recomputed = chain_hash(prev_hash, stored);
    if &recomputed != expected_hash {
        return Err(WireError::NonCanonical(format!(
            "HASH_CHAIN_BROKEN at voucher {}: recomputed {} != stored {}",
            body.id(),
            recomputed,
            expected_hash
        )));
    }
    Ok(body)
}

/// Verify a numberless body's stored bytes against its owner ID, `prev_hash`
/// and the expected chain hash.
pub fn verify_voucher_body_v2(
    stored: &[u8],
    owner_id: &VoucherId,
    prev_hash: &Hash,
    expected_hash: &Hash,
) -> Result<VoucherBodyV2, WireError> {
    let body = decode_voucher_body_v2(stored, owner_id)?;
    let recomputed = chain_hash(prev_hash, stored);
    if &recomputed != expected_hash {
        return Err(WireError::NonCanonical(format!(
            "HASH_CHAIN_BROKEN at voucher {}: recomputed {} != stored {}",
            body.id(),
            recomputed,
            expected_hash
        )));
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn object_keys_are_sorted_and_whitespace_stripped() {
        let v = json!({"b": 1, "a": 2, "c": {"z": 1, "y": 2}});
        let bytes = canonical_bytes(&v).unwrap();
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            r#"{"a":2,"b":1,"c":{"y":2,"z":1}}"#
        );
    }

    #[test]
    fn strings_are_jcs_escaped() {
        let mut out = String::new();
        escape_json_string("a\"b\\c\n\t/ä", &mut out);
        // forward slash NOT escaped; non-ASCII passes through as UTF-8.
        assert_eq!(out, "\"a\\\"b\\\\c\\n\\t/ä\"");
    }

    #[test]
    fn control_char_uses_lowercase_u_escape() {
        let mut out = String::new();
        escape_json_string("\u{0001}", &mut out);
        assert_eq!(out, "\"\\u0001\"");
    }

    #[test]
    fn floats_are_rejected() {
        let v = json!({"x": 1.5});
        assert!(matches!(
            canonical_bytes(&v),
            Err(WireError::FloatForbidden(_))
        ));
    }

    #[test]
    fn utf16_key_ordering() {
        // RFC 8785 sorts by UTF-16 code units. Verify the comparator is stable
        // for the ASCII keys we actually use.
        assert_eq!(utf16_cmp("amount", "currency"), std::cmp::Ordering::Less);
        assert_eq!(utf16_cmp("z", "aa"), std::cmp::Ordering::Greater);
    }
    #[test]
    fn reversal_codec_is_strict_and_owner_bound() {
        use aggountant_model::{Hash, VoucherReversal, VoucherSnapshot};
        let id = aggountant_model::VoucherId::from_entropy([4u8; 16]);
        let target = VoucherSnapshot::new(
            aggountant_model::VoucherId::from_entropy([5u8; 16]),
            1,
            Hash::from_bytes([8; 32]),
        )
        .unwrap();
        let body = VoucherReversal::from_target(id.clone(), target, 3).unwrap();
        let (canonical, hash) = seal_voucher_reversal(&Hash::zero(), &body).unwrap();
        assert_eq!(
            decode_voucher_reversal(&canonical, &id).unwrap(),
            body
        );
        let wrong = aggountant_model::VoucherId::from_entropy([6u8; 16]);
        assert!(matches!(
            decode_voucher_reversal(&canonical, &wrong),
            Err(WireError::VoucherIdMismatch(_))
        ));
        let mut value: serde_json::Value = serde_json::from_slice(&canonical).unwrap();
        value["target"]["amount"] = serde_json::json!("5.00");
        assert!(decode_voucher_reversal(&serde_json::to_vec(&value).unwrap(), &id).is_err());
        let mut value: serde_json::Value = serde_json::from_slice(&canonical).unwrap();
        value["number"] = serde_json::json!(1);
        assert!(decode_voucher_reversal(&serde_json::to_vec(&value).unwrap(), &id).is_err());
        let spaced = String::from_utf8(canonical).unwrap().replace(',', ", ");
        assert!(decode_voucher_reversal(spaced.as_bytes(), &id).is_err());
        assert!(verify_voucher_entry(&spaced.into_bytes(), &id, &Hash::zero(), &hash).is_err());
    }

}
