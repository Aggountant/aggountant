use std::time::Duration;

use aggountant_broker::{
    project_file_vat_return, AttemptOutcome, Broker, Envelope, FileVatReceipt, FiledVatReturn,
    RawResponse, Registry, RemoteOutcome, ScriptedTransport, ScriptedVeroFileVatReturnAdapter,
    Vault, VeroFileVatReturnAdapter, VeroFiledVatReturnAdapter, VeroVatPeriodsAdapter,
    SVC_VERO_FILED_VAT_RETURN, SVC_VERO_FILE_VAT_RETURN, SVC_VERO_VAT_PERIODS,
};
use aggountant_domain::{VatReturnField, VatReturnFields};
use aggountant_model::{
    BusinessId, Currency, FilingContactName, FilingContactPhone, Money, PeriodId,
};
use aggountant_vero_vat_api_mock::{
    FileVatReturnFixture, GetFiledVatReturnFixture, MockVeroVatServer, MtlsTestCredentials,
    Scenario,
};
use serde_json::json;

fn credential_json(certificate: &[u8], key: &[u8], token: Option<&str>) -> String {
    json!({
        "target":"test",
        "business_id":"1572860-0",
        "software_key":"test-software-key",
        "client_certificate_pem":String::from_utf8_lossy(certificate),
        "client_private_key_pem":String::from_utf8_lossy(key),
        "ca_certificate_pem":String::from_utf8_lossy(MtlsTestCredentials::CA_CERTIFICATE_PEM),
        "authorization_token":token,
    })
    .to_string()
}

fn broker(server: &MockVeroVatServer, credentials: String, timeout: Duration) -> Broker {
    let url = format!("https://localhost:{}", server.addr().port());
    let mut registry = Registry::new();
    registry.register(Box::new(VeroVatPeriodsAdapter::new(&url, timeout).unwrap()));
    registry.register(Box::new(
        VeroFileVatReturnAdapter::new(&url, timeout).unwrap(),
    ));
    registry.register(Box::new(
        VeroFiledVatReturnAdapter::new(&url, timeout).unwrap(),
    ));
    let mut vault = Vault::new();
    for service in [
        SVC_VERO_VAT_PERIODS,
        SVC_VERO_FILE_VAT_RETURN,
        SVC_VERO_FILED_VAT_RETURN,
    ] {
        vault.set(service, credentials.clone());
    }
    Broker::new(
        tempfile::tempdir().unwrap().keep().as_path(),
        vault,
        registry,
    )
}

fn trusted_broker(server: &MockVeroVatServer, timeout: Duration) -> Broker {
    broker(
        server,
        credential_json(
            MtlsTestCredentials::CLIENT_CERTIFICATE_PEM,
            MtlsTestCredentials::CLIENT_PRIVATE_KEY_PEM,
            None,
        ),
        timeout,
    )
}

fn request() -> aggountant_broker::FileVatReturn {
    let mut fields = VatReturnFields::new();
    let eur = Currency::new("EUR").unwrap();
    fields
        .try_insert(
            VatReturnField::DomesticSalesTaxStandard,
            Money::parse("25.50", eur.clone()).unwrap(),
        )
        .unwrap();
    fields
        .try_insert(
            VatReturnField::DeductibleTax,
            Money::parse("5.00", eur).unwrap(),
        )
        .unwrap();
    project_file_vat_return(
        &PeriodId::parse("2026-07").unwrap(),
        &fields,
        &BusinessId::parse("1572860-0").unwrap(),
        &FilingContactName::parse("Ada Operator").unwrap(),
        &FilingContactPhone::parse("+358401234567").unwrap(),
    )
    .unwrap()
}

fn env(service: &str, operation: &str, bytes: &[u8]) -> Envelope {
    Envelope::new(
        service,
        operation,
        "test-effect",
        json!({"request_bytes":String::from_utf8(bytes.to_vec()).unwrap()}),
    )
}

#[test]
fn trusted_mtls_client_sends_exact_projected_bytes_and_required_headers() {
    let server = MockVeroVatServer::start_mtls(Scenario::file_receipt("adapter-success")).unwrap();
    let broker = trusted_broker(&server, Duration::from_secs(2));
    let request = request();
    let bytes = request.bytes().unwrap();

    let periods = broker
        .fetch(&env(
            SVC_VERO_VAT_PERIODS,
            "GetVATPeriods/v1",
            br#"{"BusinessId":"1572860-0","FilingYear":2026}"#,
        ))
        .unwrap();
    assert_eq!(periods["FilingPeriod"][0]["DueDate"], "2026-09-14");

    let outcome = broker
        .submit(
            "test",
            "file:2026-07",
            &env(SVC_VERO_FILE_VAT_RETURN, "FileVATReturn/v2", &bytes),
        )
        .unwrap();
    let receipt = match outcome {
        RemoteOutcome::Delivered { receipt } => FileVatReceipt::decode(&receipt).unwrap(),
        other => panic!("unexpected outcome {other:?}"),
    };
    assert_eq!(receipt.unique_identifier, "mock-vat-return-0001");

    let filed_value = broker
        .fetch(&env(
            SVC_VERO_FILED_VAT_RETURN,
            "GetFiledVATReturn/v2",
            br#"{"BusinessId":"1572860-0","FilingPeriod":"2026-07-31"}"#,
        ))
        .unwrap();
    let filed: FiledVatReturn = serde_json::from_value(filed_value).unwrap();
    assert!(filed.semantically_matches(&request));

    let requests = server.requests();
    assert_eq!(requests[1].body, bytes);
    assert_eq!(requests[1].headers["vero-softwarekey"], "test-software-key");
    assert_eq!(requests[1].headers["accept"], "application/json");
    assert_eq!(requests[1].headers["user-agent"], "aggountant/0.1");
    assert!(!requests[1].headers.contains_key("vero-authorizationtoken"));
}

#[test]
fn optional_behalf_of_token_is_sent_only_when_configured() {
    let server = MockVeroVatServer::start_mtls(Scenario::file_receipt("behalf-of")).unwrap();
    let broker = broker(
        &server,
        credential_json(
            MtlsTestCredentials::CLIENT_CERTIFICATE_PEM,
            MtlsTestCredentials::CLIENT_PRIVATE_KEY_PEM,
            Some("documented-token"),
        ),
        Duration::from_secs(2),
    );
    broker
        .fetch(&env(SVC_VERO_VAT_PERIODS, "GetVATPeriods/v1", b"{}"))
        .unwrap();
    assert_eq!(
        server.requests()[0].headers["vero-authorizationtoken"],
        "documented-token"
    );
}

#[test]
fn dispatch_reuses_transport_material_validation_before_network_io() {
    let server = MockVeroVatServer::start_mtls(Scenario::file_receipt("invalid-material")).unwrap();
    let mut credentials: serde_json::Value = serde_json::from_str(&credential_json(
        MtlsTestCredentials::CLIENT_CERTIFICATE_PEM,
        MtlsTestCredentials::CLIENT_PRIVATE_KEY_PEM,
        None,
    ))
    .unwrap();
    credentials["software_key"] = json!("  ");
    let broker = broker(&server, credentials.to_string(), Duration::from_secs(1));

    let error = broker
        .fetch(&env(SVC_VERO_VAT_PERIODS, "GetVATPeriods/v1", b"{}"))
        .unwrap_err();
    assert!(error.to_string().contains("Vero SoftwareKey is missing"));
    assert!(server.requests().is_empty());
}

#[test]
fn absent_and_untrusted_client_identity_never_reaches_an_operation() {
    let server = MockVeroVatServer::start_mtls(Scenario::file_receipt("client-auth")).unwrap();
    let absent = broker(
        &server,
        credential_json(b"", b"", None),
        Duration::from_secs(1),
    );
    assert!(absent
        .fetch(&env(SVC_VERO_VAT_PERIODS, "GetVATPeriods/v1", b"{}"))
        .is_err());

    let untrusted = broker(
        &server,
        credential_json(
            include_bytes!("../../../vero-vat-api-mock/src/test_pki/untrusted-client.pem.fixture"),
            include_bytes!(
                "../../../vero-vat-api-mock/src/test_pki/untrusted-client-key.pem.fixture"
            ),
            None,
        ),
        Duration::from_secs(1),
    );
    assert!(untrusted
        .fetch(&env(SVC_VERO_VAT_PERIODS, "GetVATPeriods/v1", b"{}"))
        .is_err());
    assert!(server.requests().is_empty());
}

#[test]
fn structured_400_is_rejected_while_timeout_and_5xx_are_unknown() {
    for (scenario, expected_code) in [
        (
            Scenario::file_structured_error("bad-request"),
            Some("INVALID_DATA"),
        ),
        (
            Scenario::file_timeout("timeout", Duration::from_millis(250)),
            None,
        ),
        (Scenario::file_server_error("server-error"), None),
    ] {
        let server = MockVeroVatServer::start_mtls(scenario).unwrap();
        let broker = trusted_broker(&server, Duration::from_millis(50));
        let result = broker
            .submit(
                "test",
                "file:2026-07",
                &env(
                    SVC_VERO_FILE_VAT_RETURN,
                    "FileVATReturn/v2",
                    &request().bytes().unwrap(),
                ),
            )
            .unwrap();
        match expected_code {
            Some(code) => match result {
                RemoteOutcome::Rejected { code: got, message } => {
                    assert_eq!(got, code);
                    assert!(message.contains("ErrorDetails="), "{message}");
                }
                other => panic!("expected structured rejection, got {other:?}"),
            },
            None => assert_eq!(result, RemoteOutcome::Unknown),
        }
    }
}

fn file_env() -> Envelope {
    env(
        SVC_VERO_FILE_VAT_RETURN,
        "FileVATReturn/v2",
        &request().bytes().unwrap(),
    )
}

fn receipt_of(outcome: RemoteOutcome) -> FileVatReceipt {
    match outcome {
        RemoteOutcome::Delivered { receipt } => FileVatReceipt::decode(&receipt).unwrap(),
        other => panic!("expected a delivered filing, got {other:?}"),
    }
}

/// A receipt with a field the Tax Administration might add later. Only the two
/// receipt fields are kept.
fn receipt_with_extra_field() -> serde_json::Value {
    json!({
        "UniqueIdentifier": "esimerkki-vat-0001",
        "AcceptedTimestamp": "2026-09-14T10:15:30Z",
        "ProcessingNote": "added by a later API version",
    })
}

/// 2xx answers that carry no readable receipt. None of them is a rejection.
fn receiptless_success_answers() -> Vec<(u16, serde_json::Value)> {
    vec![
        (200, json!({"AcceptedTimestamp": "2026-09-14T10:15:30Z"})),
        (
            200,
            json!({"UniqueIdentifier": "", "AcceptedTimestamp": "2026-09-14T10:15:30Z"}),
        ),
        (
            200,
            json!({"UniqueIdentifier": "esimerkki-vat-0001", "AcceptedTimestamp": "  "}),
        ),
        (200, json!("accepted")),
        (200, json!(["esimerkki-vat-0001", "2026-09-14T10:15:30Z"])),
        (200, json!(null)),
        (202, receipt_with_extra_field()),
        (204, json!(null)),
    ]
}

fn assert_parked_unknown(broker: &Broker, outcome: RemoteOutcome, case: &str) {
    assert_eq!(outcome, RemoteOutcome::Unknown, "{case}");
    let entry = broker
        .outbox_entry(SVC_VERO_FILE_VAT_RETURN, "file:2026-07")
        .unwrap()
        .expect("the attempt was recorded");
    assert_eq!(entry.attempts.len(), 1, "{case}: no blind retry");
    match &entry.attempts[0].outcome {
        AttemptOutcome::Unknown { code, .. } => {
            assert!(code.ends_with("_WITHOUT_RECEIPT"), "{case}: {code}")
        }
        other => panic!("{case}: expected an unknown attempt, got {other:?}"),
    }
}

#[test]
fn live_receipt_with_an_extra_field_is_delivered() {
    let server = MockVeroVatServer::start_mtls(Scenario {
        file_vat_return: FileVatReturnFixture::ServerError {
            status: 200,
            body: receipt_with_extra_field(),
        },
        ..Scenario::file_receipt("extra-field")
    })
    .unwrap();
    let broker = trusted_broker(&server, Duration::from_secs(2));
    let receipt = receipt_of(broker.submit("test", "file:2026-07", &file_env()).unwrap());
    assert_eq!(receipt.unique_identifier, "esimerkki-vat-0001");
    assert_eq!(receipt.accepted_timestamp, "2026-09-14T10:15:30Z");
    assert!(!receipt.encode().unwrap().contains("ProcessingNote"));
}

#[test]
fn live_success_status_without_a_receipt_is_unknown_not_rejected() {
    let empty_identifier = FileVatReturnFixture::Receipt {
        unique_identifier: String::new(),
        accepted_timestamp: "2026-09-14T10:15:30Z".into(),
    };
    let empty_timestamp = FileVatReturnFixture::Receipt {
        unique_identifier: "esimerkki-vat-0001".into(),
        accepted_timestamp: String::new(),
    };
    let mut fixtures = vec![
        ("empty UniqueIdentifier".to_string(), empty_identifier),
        ("empty AcceptedTimestamp".to_string(), empty_timestamp),
    ];
    for (status, body) in receiptless_success_answers() {
        // A 204 cannot carry a body over HTTP; the scripted test covers it.
        if status != 204 {
            fixtures.push((
                format!("{status} {body}"),
                FileVatReturnFixture::ServerError { status, body },
            ));
        }
    }
    for (case, file_vat_return) in fixtures {
        let server = MockVeroVatServer::start_mtls(Scenario {
            file_vat_return,
            ..Scenario::file_receipt("receiptless")
        })
        .unwrap();
        let broker = trusted_broker(&server, Duration::from_secs(2));
        let outcome = broker.submit("test", "file:2026-07", &file_env()).unwrap();
        assert_parked_unknown(&broker, outcome, &case);
    }
}

fn scripted_broker(response: RawResponse) -> Broker {
    let mut registry = Registry::new();
    registry.register(Box::new(ScriptedVeroFileVatReturnAdapter::new(Box::new(
        ScriptedTransport::new(vec![Ok(response)]),
    ))));
    let mut vault = Vault::new();
    vault.set(SVC_VERO_FILE_VAT_RETURN, "scripted");
    Broker::new(
        tempfile::tempdir().unwrap().keep().as_path(),
        vault,
        registry,
    )
}

#[test]
fn an_uncertain_vat_effect_fences_other_keys_for_the_period() {
    let broker = scripted_broker(RawResponse::new(503, json!({})));
    let first = file_env();
    assert_eq!(
        broker.submit("first", "first:2026-07", &first).unwrap(),
        RemoteOutcome::Unknown
    );
    let mut replacement = file_env();
    replacement.body = json!({"different_request": true});
    let error = broker
        .submit("other-run", "replacement:2026-07", &replacement)
        .unwrap_err();
    assert_eq!(error.error_code(), "OUTBOX_DISPATCH_BLOCKED");
    assert!(broker
        .outbox_entry(SVC_VERO_FILE_VAT_RETURN, "replacement:2026-07")
        .unwrap()
        .is_none());
}

#[test]
fn scripted_adapter_classifies_success_statuses_like_the_live_one() {
    let broker = scripted_broker(RawResponse::new(200, receipt_with_extra_field()));
    let receipt = receipt_of(broker.submit("test", "file:2026-07", &file_env()).unwrap());
    assert_eq!(receipt.unique_identifier, "esimerkki-vat-0001");

    for (status, body) in receiptless_success_answers() {
        let case = format!("{status} {body}");
        let broker = scripted_broker(RawResponse::new(status, body));
        let outcome = broker.submit("test", "file:2026-07", &file_env()).unwrap();
        assert_parked_unknown(&broker, outcome, &case);
    }
}

#[test]
fn scripted_adapter_keeps_the_meaning_of_error_statuses() {
    let structured = json!({"ErrorCode":"INVALID_DATA","ErrorText":"Field missing"});
    let rejected = scripted_broker(RawResponse::new(400, structured))
        .submit("test", "file:2026-07", &file_env())
        .unwrap();
    assert!(
        matches!(&rejected, RemoteOutcome::Rejected { code, .. } if code == "INVALID_DATA"),
        "{rejected:?}"
    );
    let server_error = scripted_broker(RawResponse::new(503, json!({})))
        .submit("test", "file:2026-07", &file_env())
        .unwrap();
    assert_eq!(server_error, RemoteOutcome::Unknown);
    let forbidden = scripted_broker(RawResponse::new(403, json!({})))
        .submit("test", "file:2026-07", &file_env())
        .unwrap();
    assert!(
        matches!(&forbidden, RemoteOutcome::Rejected { code, .. } if code == "HTTP_403"),
        "{forbidden:?}"
    );
}

#[test]
fn reconciliation_distinguishes_matching_stale_missing_and_mismatch() {
    let expected = request();
    let expected_value = serde_json::to_value(&expected).unwrap();
    let details = &expected_value["VATDetails"];
    let matching = json!({
        "Status":"Processed", "SubmittedDate":"2026-09-14",
        "VATOnDomesticSales":details["VATOnDomesticSalesByTaxRate"],
        "DeductibleTax":{"DeductibleVAT":details["DeductibleVAT"]}
    });
    let mut mismatch = matching.clone();
    mismatch["DeductibleTax"]["DeductibleVAT"] = json!(999);

    for (fixture, should_match) in [
        (
            GetFiledVatReturnFixture::Stale {
                body: json!({"Status":"Processed","BusinessId":"1572860-0"}),
            },
            false,
        ),
        (GetFiledVatReturnFixture::Missing, false),
        (GetFiledVatReturnFixture::Mismatch { body: mismatch }, false),
        (GetFiledVatReturnFixture::Mismatch { body: matching }, true),
    ] {
        let mut scenario = Scenario::file_receipt("reconcile");
        scenario.get_filed_vat_return = fixture;
        let server = MockVeroVatServer::start_mtls(scenario).unwrap();
        let broker = trusted_broker(&server, Duration::from_secs(2));
        let value = broker
            .fetch(&env(
                SVC_VERO_FILED_VAT_RETURN,
                "GetFiledVATReturn/v2",
                br#"{"BusinessId":"1572860-0","FilingPeriod":"2026-07-31"}"#,
            ))
            .unwrap();
        let filed: FiledVatReturn = serde_json::from_value(value).unwrap();
        assert_eq!(filed.semantically_matches(&expected), should_match);
    }
}
