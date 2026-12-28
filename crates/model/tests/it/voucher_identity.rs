//! Stable voucher identity, discovery prefixes, snapshots and the validated
//! accounting fields shared by both voucher body schemas.

use std::collections::{HashSet, VecDeque};

use aggountant_model::*;

fn draft() -> VoucherDraft {
    let date = Date::parse("2026-03-14").unwrap();
    let eur = Currency::new("EUR").unwrap();
    VoucherDraft::new(
        date,
        date,
        "Hosting invoice".into(),
        vec![
            Posting {
                account: AccountId::new("7690").unwrap(),
                amount: Money::parse("124.00", eur.clone()).unwrap(),
                side: Side::Debit,
                vat_code: None,
            },
            Posting {
                account: AccountId::new("1910").unwrap(),
                amount: Money::parse("124.00", eur).unwrap(),
                side: Side::Credit,
                vat_code: None,
            },
        ],
        None,
    )
    .unwrap()
}

struct SequenceEntropy {
    draws: VecDeque<Result<[u8; VOUCHER_ID_ENTROPY_BYTES], &'static str>>,
}

impl SequenceEntropy {
    fn new(
        draws: impl IntoIterator<Item = Result<[u8; VOUCHER_ID_ENTROPY_BYTES], &'static str>>,
    ) -> Self {
        SequenceEntropy {
            draws: draws.into_iter().collect(),
        }
    }
}

impl VoucherIdEntropy for SequenceEntropy {
    fn fill(&mut self, bytes: &mut [u8; VOUCHER_ID_ENTROPY_BYTES]) -> Result<(), ModelError> {
        match self.draws.pop_front() {
            Some(Ok(draw)) => {
                *bytes = draw;
                Ok(())
            }
            Some(Err(reason)) => Err(ModelError::VoucherIdEntropy(reason.to_string())),
            None => Err(ModelError::VoucherIdEntropy(
                "entropy source exhausted".into(),
            )),
        }
    }
}

#[test]
fn generated_id_hashes_domain_and_entropy() {
    assert_eq!(
        VoucherId::from_entropy([0u8; 16]).as_str(),
        "v-8eedbdb9146bd72e0ce628e40f0b06fd"
    );
    assert_eq!(
        VoucherId::from_entropy([0xab; 16]).as_str(),
        "v-95a4f746d90daf69a974055fa9518c28"
    );
    assert_eq!(
        VoucherId::from_entropy([0x11; 16]).as_str(),
        "v-f503dd8415998fdece0828b97bc71413"
    );
    let id = VoucherId::from_entropy([0u8; 16]);
    assert!(id.is_generated());
    assert!(!id.is_legacy());
    assert_eq!(id.legacy_number(), None);
    assert_eq!(VoucherId::parse(id.as_str()).unwrap(), id);
}

#[test]
fn strict_id_parser_accepts_both_disjoint_forms_only() {
    let generated = VoucherId::parse("v-0123456789abcdef0123456789abcdef").unwrap();
    assert!(generated.is_generated());
    let legacy = VoucherId::parse("legacy-42").unwrap();
    assert!(legacy.is_legacy());
    assert_eq!(legacy.legacy_number(), Some(42));
    assert_eq!(VoucherId::legacy(42).unwrap(), legacy);
    assert_eq!(
        VoucherId::parse("legacy-18446744073709551615")
            .unwrap()
            .legacy_number(),
        Some(u64::MAX)
    );
    assert_ne!(generated, legacy);
    assert!(!VoucherIdPrefix::parse("v-01234567")
        .unwrap()
        .matches(&legacy));

    for bad in [
        "",
        "v-",
        "v-01234567",
        "v-0123456789ABCDEF0123456789abcdef",
        "v-0123456789abcdef0123456789abcdeg",
        "v-0123456789abcdef0123456789abcdef0",
        "0123456789abcdef0123456789abcdef",
        "legacy-",
        "legacy-0",
        "legacy-01",
        "legacy-+1",
        "legacy--1",
        "legacy-abc",
        "legacy-18446744073709551616",
        "legacy-1 ",
        " legacy-1",
    ] {
        let err = VoucherId::parse(bad).unwrap_err();
        assert_eq!(err.error_code(), "INVALID_VOUCHER_ID", "{bad:?}: {err}");
    }
    assert_eq!(
        VoucherId::legacy(0).unwrap_err().error_code(),
        "INVALID_VOUCHER_ID"
    );
}

#[test]
fn identical_drafts_get_distinct_generated_ids() {
    let first = VoucherId::generate().unwrap();
    let second = VoucherId::generate().unwrap();
    assert_ne!(first, second);
    let with_first =
        VoucherBodyV2::from_draft(&draft(), first.clone(), "chart@hash".into()).unwrap();
    let with_second =
        VoucherBodyV2::from_draft(&draft(), second.clone(), "chart@hash".into()).unwrap();
    assert_eq!(draft(), with_first.draft());
    assert_eq!(draft(), with_second.draft());
    assert_ne!(with_first.id(), with_second.id());
}

#[test]
fn collision_retries_a_fresh_draw() {
    let taken_id = VoucherId::from_entropy([1; 16]);
    let mut taken = HashSet::new();
    taken.insert(taken_id.clone());
    let mut entropy = SequenceEntropy::new([Ok([1; 16]), Ok([1; 16]), Ok([2; 16])]);
    let fresh = VoucherId::generate_unused_with(&mut entropy, |id| taken.contains(id)).unwrap();
    assert_eq!(fresh, VoucherId::from_entropy([2; 16]));
    assert!(!taken.contains(&fresh));
    assert!(entropy.draws.is_empty());
}

#[test]
fn exhausted_entropy_and_repeated_collisions_fail_closed() {
    let mut failed = SequenceEntropy::new([Err("no OS entropy")]);
    let err = VoucherId::generate_with(&mut failed).unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_ID_ENTROPY");

    let taken_id = VoucherId::from_entropy([3; 16]);
    let mut colliding = SequenceEntropy::new(
        std::iter::repeat_with(|| Ok([3; 16])).take(VOUCHER_ID_GENERATION_ATTEMPTS),
    );
    let err = VoucherId::generate_unused_with(&mut colliding, |id| *id == taken_id).unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_ID_COLLISION");
    assert!(colliding.draws.is_empty());

    let mut short = SequenceEntropy::new([Ok([3; 16]), Ok([3; 16]), Err("entropy stream ended")]);
    let err = VoucherId::generate_unused_with(&mut short, |id| *id == taken_id).unwrap_err();
    assert_eq!(err.error_code(), "VOUCHER_ID_ENTROPY");
}

#[test]
fn prefix_lookup_needs_eight_digits_and_refuses_ambiguity() {
    for bad in [
        "v-",
        "v-1234567",
        "v-1234567z",
        "v-ABCDEF12",
        "legacy-1",
        "12345678",
    ] {
        let err = VoucherIdPrefix::parse(bad).unwrap_err();
        assert_eq!(
            err.error_code(),
            "INVALID_VOUCHER_ID_PREFIX",
            "{bad:?}: {err}"
        );
    }

    let first = VoucherId::parse("v-abcdef12a00000000000000000000001").unwrap();
    let second = VoucherId::parse("v-abcdef12b00000000000000000000002").unwrap();
    let other = VoucherId::parse("v-12345678000000000000000000000000").unwrap();
    let legacy = VoucherId::legacy(1).unwrap();
    let history = vec![first.clone(), second.clone(), other.clone(), legacy.clone()];

    let ambiguous = VoucherIdPrefix::parse("v-abcdef12").unwrap();
    let err = ambiguous.resolve(history.iter()).unwrap_err();
    assert_eq!(err.error_code(), "AMBIGUOUS_VOUCHER_ID_PREFIX");

    let unique = VoucherIdPrefix::parse("v-abcdef12a").unwrap();
    assert_eq!(unique.resolve(history.iter()).unwrap(), first);

    let eight = VoucherIdPrefix::parse("v-12345678").unwrap();
    assert_eq!(eight.resolve(history.iter()).unwrap(), other);

    let absent = VoucherIdPrefix::parse("v-ffffffff").unwrap();
    assert_eq!(
        absent.resolve(history.iter()).unwrap_err().error_code(),
        "VOUCHER_ID_NOT_FOUND"
    );

    let full = VoucherIdPrefix::parse(second.as_str()).unwrap();
    assert_eq!(full.resolve(history.iter()).unwrap(), second);

    let repeated = vec![first.clone(), first.clone(), legacy.clone()];
    assert_eq!(
        VoucherIdPrefix::parse("v-abcdef12a")
            .unwrap()
            .resolve(repeated.iter())
            .unwrap(),
        first,
        "the same ID repeated in history is not an ambiguous match"
    );
    let repeated_with_distinct = vec![first.clone(), first.clone(), second.clone()];
    assert_eq!(
        ambiguous
            .resolve(repeated_with_distinct.iter())
            .unwrap_err()
            .error_code(),
        "AMBIGUOUS_VOUCHER_ID_PREFIX"
    );
}

#[test]
fn snapshot_is_a_strict_id_version_hash_triple() {
    let id = VoucherId::legacy(7).unwrap();
    let hash = Hash::from_bytes([0x22; 32]);
    let snapshot = VoucherSnapshot::new(id.clone(), 3, hash).unwrap();
    assert_eq!(snapshot.id(), &id);
    assert_eq!(snapshot.version(), 3);
    assert_eq!(snapshot.content_hash(), hash);
    assert_eq!(
        VoucherSnapshot::new(id.clone(), 0, hash)
            .unwrap_err()
            .error_code(),
        "INVALID_VOUCHER_SNAPSHOT"
    );

    let bytes = serde_json::to_vec(&snapshot).unwrap();
    assert_eq!(
        serde_json::from_slice::<VoucherSnapshot>(&bytes).unwrap(),
        snapshot
    );

    for bad in [
        r#"{"id":"legacy-7","version":0,"content_hash":"2222222222222222222222222222222222222222222222222222222222222222"}"#,
        r#"{"id":"legacy-7","version":1,"content_hash":"2222222222222222222222222222222222222222222222222222222222222222","extra":1}"#,
        r#"{"id":"legacy-07","version":1,"content_hash":"2222222222222222222222222222222222222222222222222222222222222222"}"#,
        r#"{"id":"legacy-7","version":1}"#,
    ] {
        assert!(
            serde_json::from_str::<VoucherSnapshot>(bad).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn both_bodies_share_the_same_validated_accounting_fields() {
    let id = VoucherId::generate().unwrap();
    let body_v2 = VoucherBodyV2::from_draft(&draft(), id.clone(), "chart@v1".into()).unwrap();
    let body = VoucherBody::from_draft(&draft(), 9, "chart@v1".into()).unwrap();

    assert_eq!(body_v2.id(), &id);
    assert_eq!(body_v2.schema_version(), SCHEMA_VERSION_VOUCHER_V2);
    assert_eq!(body_v2.wire_version(), WIRE_VERSION);
    assert_eq!(body_v2.fields(), body.fields());
    assert_eq!(body_v2.document_date(), body.document_date());
    assert_eq!(body_v2.posting_date(), body.posting_date());
    assert_eq!(body_v2.description(), body.description());
    assert_eq!(body_v2.postings(), body.postings());
    assert_eq!(body_v2.attachment_ref(), body.attachment_ref());
    assert_eq!(body_v2.chart_version(), body.chart_version());
    assert_eq!(body_v2.buyer_vat_id(), body.buyer_vat_id());
    assert_eq!(body_v2.vat_expansions(), body.vat_expansions());
    assert_eq!(body_v2.corrects_vat_period(), body.corrects_vat_period());
    assert_eq!(body_v2.draft(), draft());
    assert_eq!(body.draft(), draft());

    let fields = VoucherFields::from_draft(&draft(), "chart@v1".into()).unwrap();
    assert_eq!(fields, *body_v2.fields());
    assert_eq!(fields.own_vat_period(), body_v2.own_vat_period());
    assert!(fields.in_vat_period(&PeriodId::new(2026, 1).unwrap()));
}

#[test]
fn structured_correction_target_is_part_of_the_numberless_body_only() {
    let target_id = VoucherId::legacy(3).unwrap();
    let target = VoucherSnapshot::new(target_id.clone(), 2, Hash::from_bytes([0x44; 32])).unwrap();
    let correction_draft = draft().with_corrects(target.clone()).unwrap();
    assert_eq!(correction_draft.corrects(), Some(&target));
    assert_eq!(
        correction_draft
            .clone()
            .with_corrects(target.clone())
            .unwrap_err()
            .error_code(),
        "INVALID_VOUCHER_BODY"
    );

    let err = VoucherBody::from_draft(&correction_draft, 9, "chart@v1".into()).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_VOUCHER_BODY");
    assert!(err.to_string().contains("structured correction"));

    let id = VoucherId::generate().unwrap();
    let body = VoucherBodyV2::from_draft(&correction_draft, id, "chart@v1".into()).unwrap();
    assert_eq!(body.corrects(), Some(&target));
    assert_eq!(body.fields().corrects(), Some(&target));
    let bytes = serde_json::to_vec(&body).unwrap();
    assert_eq!(
        serde_json::from_slice::<VoucherBodyV2>(&bytes).unwrap(),
        body
    );

    let self_correction =
        VoucherSnapshot::new(body.id().clone(), 1, Hash::from_bytes([0x55; 32])).unwrap();
    let self_draft = draft().with_corrects(self_correction).unwrap();
    let err =
        VoucherBodyV2::from_draft(&self_draft, body.id().clone(), "chart@v1".into()).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_VOUCHER_BODY");
    assert!(err.to_string().contains("cannot correct itself"));
}
