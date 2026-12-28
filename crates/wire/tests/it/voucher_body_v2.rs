//! Strict wire codec for the identity-bearing, numberless voucher body.

use aggountant_model::*;
use aggountant_wire::{
    canonical_bytes, chain_hash, decode_voucher_body, decode_voucher_body_v2, seal_voucher,
    seal_voucher_body_v2, verify_voucher, verify_voucher_body_v2,
};

fn fixture_draft() -> VoucherDraft {
    let d = Date::parse("2026-03-14").unwrap();
    let eur = Currency::new("EUR").unwrap();
    let postings = vec![
        Posting {
            account: AccountId::new("7690").unwrap(),
            amount: Money::parse("124.00", eur.clone()).unwrap(),
            side: Side::Debit,
            vat_code: Some(VatCode::new("purchase-domestic-standard").unwrap()),
        },
        Posting {
            account: AccountId::new("1910").unwrap(),
            amount: Money::parse("124.00", eur).unwrap(),
            side: Side::Credit,
            vat_code: None,
        },
    ];
    VoucherDraft::new(
        d,
        d,
        "Hosting invoice — Q1".into(),
        postings,
        Some(Hash::from_bytes([0x11; 32])),
    )
    .unwrap()
}

fn fixture_body() -> VoucherBodyV2 {
    let id = VoucherId::from_entropy([0x11; 16]);
    VoucherBodyV2::from_draft(
        &fixture_draft(),
        id,
        "chart-fi-2026@0000000000000001".into(),
    )
    .unwrap()
}

fn fixture_hash() -> Hash {
    Hash::parse_hex("93ceeb6ad724a8f1eea40f8e0d0f9e2781eb30695a207ab486204b0cf3f11fbf").unwrap()
}

#[test]
fn numberless_body_roundtrips_with_pinned_canonical_bytes_and_hash() {
    let body = fixture_body();
    let (canonical, hash) = seal_voucher_body_v2(&Hash::zero(), &body).unwrap();
    let text = String::from_utf8(canonical.clone()).unwrap();
    assert!(!text.contains("\"number\""), "{text}");
    assert_eq!(
        text,
        "{\"attachment_ref\":\"1111111111111111111111111111111111111111111111111111111111111111\",\"chart_version\":\"chart-fi-2026@0000000000000001\",\"description\":\"Hosting invoice — Q1\",\"document_date\":\"2026-03-14\",\"id\":\"v-f503dd8415998fdece0828b97bc71413\",\"posting_date\":\"2026-03-14\",\"postings\":[{\"account\":\"7690\",\"amount\":{\"amount\":\"124.00\",\"currency\":\"EUR\"},\"side\":\"debit\",\"vat_code\":\"purchase-domestic-standard\"},{\"account\":\"1910\",\"amount\":{\"amount\":\"124.00\",\"currency\":\"EUR\"},\"side\":\"credit\"}],\"record_type\":\"voucher-v2\",\"schema_version\":2,\"wire_version\":1}"
    );
    assert_eq!(hash, fixture_hash());
    assert_eq!(hash, chain_hash(&Hash::zero(), &canonical));

    assert_eq!(decode_voucher_body_v2(&canonical, body.id()).unwrap(), body);
    assert_eq!(
        verify_voucher_body_v2(&canonical, body.id(), &Hash::zero(), &hash).unwrap(),
        body
    );
    assert_eq!(
        canonical_bytes(&body).unwrap(),
        canonical,
        "sealed bytes come from the frozen encoder"
    );
}

#[test]
fn strict_v2_decoder_rejects_malformed_fields_tags_and_numbers() {
    let body = fixture_body();
    let canonical = String::from_utf8(canonical_bytes(&body).unwrap()).unwrap();
    let owner = body.id().clone();

    let mut with_unknown = canonical.clone();
    with_unknown.insert_str(1, "\"extra\":1,");
    assert!(decode_voucher_body_v2(with_unknown.as_bytes(), &owner).is_err());

    for injected in [
        "\"number\":1,",
        "\"number\":0,",
        "\"number\":null,",
        "\"final_number\":1,",
    ] {
        let mut with_number = canonical.clone();
        with_number.insert_str(1, injected);
        let err = decode_voucher_body_v2(with_number.as_bytes(), &owner).unwrap_err();
        assert!(
            err.to_string().contains("unknown field"),
            "{injected}: {err}"
        );
    }

    for (from, to, expected) in [
        (
            "\"record_type\":\"voucher-v2\"",
            "\"record_type\":\"voucher\"",
            "INVALID_RECORD_TYPE",
        ),
        (
            "\"schema_version\":2",
            "\"schema_version\":1",
            "unsupported schema_version",
        ),
        (
            "\"wire_version\":1",
            "\"wire_version\":2",
            "unsupported wire_version",
        ),
        (
            "\"amount\":\"124.00\"",
            "\"amount\":\"123.00\"",
            "UNBALANCED_VOUCHER",
        ),
        (
            "\"id\":\"v-f503dd8415998fdece0828b97bc71413\"",
            "\"id\":\"v-F503DD8415998FDECE0828B97BC71413\"",
            "INVALID_VOUCHER_ID",
        ),
    ] {
        let tampered = canonical.replacen(from, to, 1);
        assert_ne!(tampered, canonical);
        let err = decode_voucher_body_v2(tampered.as_bytes(), &owner).unwrap_err();
        assert!(err.to_string().contains(expected), "{from} -> {to}: {err}");
    }

    let mut noncanonical = vec![b' '];
    noncanonical.extend_from_slice(canonical.as_bytes());
    let err = decode_voucher_body_v2(&noncanonical, &owner).unwrap_err();
    assert!(err.to_string().contains("NON_CANONICAL_WIRE"), "{err}");
}

#[test]
fn decoder_refuses_a_body_whose_id_does_not_match_its_owner() {
    let body = fixture_body();
    let (canonical, hash) = seal_voucher_body_v2(&Hash::zero(), &body).unwrap();
    let other_owner = VoucherId::from_entropy([0x22; 16]);
    let err = decode_voucher_body_v2(&canonical, &other_owner).unwrap_err();
    assert!(err.to_string().contains("VOUCHER_ID_MISMATCH"), "{err}");
    let err = verify_voucher_body_v2(&canonical, &other_owner, &Hash::zero(), &hash).unwrap_err();
    assert!(err.to_string().contains("VOUCHER_ID_MISMATCH"), "{err}");

    let wrong_hash = Hash::from_bytes([0x99; 32]);
    let err =
        verify_voucher_body_v2(&canonical, body.id(), &Hash::zero(), &wrong_hash).unwrap_err();
    assert!(err.to_string().contains("HASH_CHAIN_BROKEN"), "{err}");
}

#[test]
fn legacy_and_v2_codecs_do_not_accept_each_other() {
    let legacy =
        VoucherBody::from_draft(&fixture_draft(), 1, "chart-fi-2026@0000000000000001".into())
            .unwrap();
    let (legacy_bytes, legacy_hash) = seal_voucher(&Hash::zero(), &legacy).unwrap();
    let v2_body = fixture_body();
    let (v2_bytes, v2_hash) = seal_voucher_body_v2(&Hash::zero(), &v2_body).unwrap();

    assert!(decode_voucher_body(&v2_bytes).is_err());
    assert!(verify_voucher(&v2_bytes, &Hash::zero(), &v2_hash).is_err());

    assert!(decode_voucher_body_v2(&legacy_bytes, v2_body.id()).is_err());
    assert!(
        decode_voucher_body_v2(&legacy_bytes, &VoucherId::legacy(1).unwrap()).is_err(),
        "a legacy numbered body is not a numberless body under a legacy ID"
    );
    assert!(
        verify_voucher_body_v2(&legacy_bytes, v2_body.id(), &Hash::zero(), &legacy_hash).is_err()
    );

    assert_eq!(
        decode_voucher_body(&legacy_bytes).unwrap(),
        legacy,
        "the legacy strict decoder still reads its own bytes"
    );
    assert_eq!(
        verify_voucher(&legacy_bytes, &Hash::zero(), &legacy_hash).unwrap(),
        legacy
    );
}

#[test]
fn v2_codec_shares_all_accounting_fields_including_vat_and_correction() {
    let d = Date::parse("2026-03-14").unwrap();
    let eur = Currency::new("EUR").unwrap();
    let postings = vec![
        Posting {
            account: AccountId::new("7660").unwrap(),
            amount: Money::parse("100.00", eur.clone()).unwrap(),
            side: Side::Debit,
            vat_code: None,
        },
        Posting {
            account: AccountId::new("1763").unwrap(),
            amount: Money::parse("25.50", eur.clone()).unwrap(),
            side: Side::Debit,
            vat_code: None,
        },
        Posting {
            account: AccountId::new("1910").unwrap(),
            amount: Money::parse("125.50", eur.clone()).unwrap(),
            side: Side::Credit,
            vat_code: None,
        },
    ];
    let expansion = VatExpansion::new(
        1,
        VatExpansionTreatment::DomesticInputPartial {
            rate_class: "domestic-standard".into(),
            deductibility: VatExpansionDeductibility::new(
                2,
                4,
                VatExpansionDeductibilityProvenance::DocumentedUseAllocation {
                    reference: "logbook".into(),
                },
            )
            .unwrap(),
        },
        Money::parse("125.50", eur).unwrap(),
        AccountId::new("7660").unwrap(),
        AccountId::new("1910").unwrap(),
        Some("25.5".into()),
        "fi.core.2026-01@stub".into(),
        Hash::from_bytes([3; 32]),
        vec![GeneratedVatLeg {
            posting_index: 1,
            role: GeneratedVatRole::Input,
        }],
    )
    .unwrap();
    let draft = VoucherDraft::new(
        d,
        d,
        "Corrected VAT purchase".into(),
        postings,
        Some(Hash::from_bytes([0x33; 32])),
    )
    .unwrap()
    .with_buyer_vat_id("SE556677889901".into())
    .unwrap()
    .with_vat_expansion(expansion)
    .unwrap()
    .with_corrects_vat_period(PeriodId::new_month(2026, 1).unwrap())
    .unwrap()
    .with_corrects(
        VoucherSnapshot::new(
            VoucherId::legacy(3).unwrap(),
            2,
            Hash::from_bytes([0x44; 32]),
        )
        .unwrap(),
    )
    .unwrap();
    let id = VoucherId::legacy(12).unwrap();
    let body = VoucherBodyV2::from_draft(&draft, id.clone(), "chart@v1".into()).unwrap();
    let (bytes, hash) = seal_voucher_body_v2(&Hash::zero(), &body).unwrap();

    let decoded = verify_voucher_body_v2(&bytes, &id, &Hash::zero(), &hash).unwrap();
    assert_eq!(decoded, body);
    assert_eq!(decoded.attachment_ref(), Some(Hash::from_bytes([0x33; 32])));
    assert_eq!(decoded.buyer_vat_id(), Some("SE556677889901"));
    assert_eq!(decoded.vat_expansions().len(), 1);
    assert_eq!(
        decoded.corrects_vat_period().unwrap().to_string(),
        "2026-01"
    );
    assert_eq!(
        decoded.corrects().unwrap().id(),
        &VoucherId::legacy(3).unwrap()
    );
    assert_eq!(decoded.corrects().unwrap().version(), 2);
    assert_eq!(decoded.chart_version(), "chart@v1");
    assert_eq!(decoded.draft(), draft);

    let changed_draft = VoucherDraft::new(
        draft.document_date(),
        draft.posting_date(),
        draft.description().to_owned(),
        draft.postings().to_vec(),
        draft.attachment_ref(),
    )
    .unwrap()
    .with_buyer_vat_id(draft.buyer_vat_id().unwrap().to_owned())
    .unwrap()
    .with_vat_expansion(draft.vat_expansions()[0].clone())
    .unwrap()
    .with_corrects_vat_period(draft.corrects_vat_period().unwrap().clone())
    .unwrap()
    .with_corrects(
        VoucherSnapshot::new(
            VoucherId::legacy(4).unwrap(),
            2,
            Hash::from_bytes([0x44; 32]),
        )
        .unwrap(),
    )
    .unwrap();
    let changed = VoucherBodyV2::from_draft(&changed_draft, id, "chart@v1".into()).unwrap();
    let (changed_bytes, changed_hash) = seal_voucher_body_v2(&Hash::zero(), &changed).unwrap();
    assert_ne!(changed_bytes, bytes);
    assert_ne!(changed_hash, hash);
}
