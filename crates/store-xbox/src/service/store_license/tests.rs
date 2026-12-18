#![expect(clippy::disallowed_methods, reason = "offline unit test HTTP client")]

use super::*;
use irori_depot::test_server::{Resp, TestServer};

const SYNTHETIC_DEVICE_JWE: &str =
    "eyJhbGciOiJkaXIiLCJlbmMiOiJBMTI4Q0JDLUhTMjU2In0..aXY.Y2lwaGVy_dGV4dA.dGFn";
const TEST_PUID: &str = "0003BFFD12345678";
const TEST_NOW: i64 = 1_760_000_000; // 2025-10-09T08:53:20Z

fn device_response(kind: &str, value: Option<&str>) -> soap::RequestSecurityTokenResponse {
    soap::RequestSecurityTokenResponse {
        token_type: kind.into(),
        applies_to: soap::AppliesTo {
            endpoint_reference: soap::EndpointReference {
                address: "synthetic.invalid".into(),
            },
        },
        lifetime: soap::Timestamp {
            id: None,
            created: "2000-01-01T00:00:00Z".into(),
            expires: "2099-01-01T00:00:00Z".into(),
        },
        requested_security_token: soap::RequestedSecurityToken {
            encrypted_data: None,
            binary_security_token: value.map(|value| soap::BinarySecurityTokenRes {
                id: "synthetic".into(),
                value: value.into(),
                value_type: None,
            }),
        },
        requested_proof_token: None,
    }
}

fn collection_row(product_id: &str, sku_id: &str) -> CollectionRow {
    CollectionRow {
        product_id: product_id.into(),
        sku_id: sku_id.into(),
        acquired_date: Some("2024-03-15T12:30:45Z".into()),
        start_date: Some("2024-03-15T12:30:45Z".into()),
        end_date: Some("9999-12-30T00:00:00Z".into()),
        local_ticket_reference: Some(TEST_PUID.into()),
        status: Some("Active".into()),
    }
}

#[test]
fn device_compact_tickets_are_used_unchanged() {
    for value in ["opaque-device-ticket", SYNTHETIC_DEVICE_JWE] {
        assert_eq!(
            device_license_ticket(device_response("urn:passport:compact", Some(value))),
            Ok(value.to_string())
        );
    }
}

#[test]
fn device_delegation_tickets_use_the_licensing_wire_form() {
    assert_eq!(
        device_license_ticket(device_response(
            "urn:passport:delegationcompact",
            Some(SYNTHETIC_DEVICE_JWE)
        )),
        Ok(SYNTHETIC_DEVICE_JWE.to_string())
    );
    assert_eq!(
        device_license_ticket(device_response(
            "urn:passport:delegationcompact",
            Some("opaque-device-ticket")
        )),
        Ok("t=opaque-device-ticket".to_string())
    );
}

#[test]
fn device_unknown_legacy_missing_and_empty_payloads_fail_closed() {
    assert_eq!(
        device_license_ticket(device_response(
            "urn:passport:legacy",
            Some(SYNTHETIC_DEVICE_JWE)
        )),
        Err(FAIL)
    );
    assert_eq!(
        device_license_ticket(device_response(
            "urn:passport:unknown",
            Some(SYNTHETIC_DEVICE_JWE)
        )),
        Err(FAIL)
    );
    assert_eq!(
        device_license_ticket(device_response("urn:passport:compact", None)),
        Err(FAIL)
    );
    assert_eq!(
        device_license_ticket(device_response("urn:passport:delegationcompact", None)),
        Err(FAIL)
    );
    assert_eq!(
        device_license_ticket(device_response("urn:passport:compact", Some(""))),
        Err(FAIL)
    );
    assert_eq!(
        device_license_ticket(device_response("urn:passport:delegationcompact", Some(""))),
        Err(FAIL)
    );
}

#[test]
fn store_license_accepts_delegation_compact_user_tickets() {
    assert!(user_ticket_type("urn:passport:compact"));
    assert!(user_ticket_type("urn:passport:delegationcompact"));
    assert!(!user_ticket_type("urn:passport:legacy"));
    assert_eq!(
        irori_msstore_api::models::secrets::store_ticket("d=abc".into()),
        "t=abc"
    );
    assert_eq!(
        irori_msstore_api::models::secrets::store_ticket("t=abc&p=".into()),
        "t=abc&p="
    );
}

#[test]
fn store_license_jwe_keeps_existing_request_and_opaque_ticket_behavior() {
    let raw = "eyJhbGciOiJkaXIiLCJlbmMiOiJBMTI4Q0JDLUhTMjU2In0..aXY.Y2lwaGVy_dGV4dA.dGFn";
    for (input, expected) in [
        (format!("d={raw}"), raw),
        ("d=opaque".into(), "t=opaque"),
        ("t=compact&p=proof".into(), "t=compact&p=proof"),
    ] {
        let value = license_request(
            request(&["9N4PT8HGCDHQ/0010"]),
            vec![LicenseUserIdentity {
                identity_type: "Msa".into(),
                identity_value: irori_msstore_api::models::secrets::licensing_ticket(input),
                local_ticket_reference: "reference-unchanged".into(),
            }],
        );
        let value = serde_json::to_value(value).unwrap();
        assert_eq!(value["beneficiaries"][0]["identityValue"], expected);
        assert_eq!(
            value["beneficiaries"][0]["localTicketReference"],
            "reference-unchanged"
        );
        assert_eq!(value["parentProductId"], "9N4PT8HGCDHQ");
        assert_eq!(
            value["relatedProductIds"],
            serde_json::json!(["9N4PT8HGCDHQ/0010"])
        );
        assert_eq!(value["enforceSellableBy"], true);
        assert_eq!(value["customDeveloperString"], "nonce<&>");
    }
}

fn request(ids: &[&str]) -> StoreLicenseTokenRequest {
    StoreLicenseTokenRequest {
        parent_product_id: "9N4PT8HGCDHQ".into(),
        product_ids: ids.iter().map(|s| s.to_string()).collect(),
        custom_developer_string: "nonce<&>".into(),
        include_collection_data: false,
    }
}

#[test]
fn accepts_plain_and_sku_selectors_without_changing_them() {
    for id in [
        "9N4PT8HGCDHQ",
        "9N4PT8HGCDHQ/0010",
        "9n4pt8hgcdhq/00aB",
        "A",
        &"A".repeat(32),
    ] {
        let req = request(&[id]);
        assert!(valid(&req), "rejected {id}");
        let json = serde_json::to_value(license_request(
            req,
            vec![LicenseUserIdentity {
                identity_type: "Msa".into(),
                identity_value: "synthetic-user".into(),
                local_ticket_reference: "synthetic-reference".into(),
            }],
        ))
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "parentProductId": "9N4PT8HGCDHQ", "enforceSellableBy": true,
                "relatedProductIds": [id], "customDeveloperString": "nonce<&>",
                "beneficiaries": [{"identityType":"Msa", "identityValue":"synthetic-user",
                    "localTicketReference":"synthetic-reference"}],
            })
        );
    }
}

#[test]
fn rejects_malformed_sku_selectors() {
    for id in [
        "",
        "/0010",
        "9N4PT8HGCDHQ/",
        "bad/id",
        "9N4PT8HGCDH/0010",
        "9N4PT8HGCDHQQ/0010",
        "9N4PT8HGCDHQ/001",
        "9N4PT8HGCDHQ/00100",
        "9N4PT8HGCDHQ//0010",
        "9N4PT8HGCDHQ/00/0",
        "9N4PT8HGCDHQ/0010/ABCDEFGHIJKL",
        "../0010",
        "9N4PT8HGCDHQ/00.0",
        "9N4PT8HGCDHQ/00-0",
        "9N4PT8HGCDHQ/00é",
        "9N4PT8HGCDHQ/00 0",
        "9N4PT8HGCDHQ/00\n0",
        "9N4PT8HGCDHQ/00\x000",
        "9N4PT8HGCDHQ%2F0010",
        "9N4PT8HGCDHQ\\0010",
        &"A".repeat(33),
    ] {
        assert!(!valid(&request(&[id])), "accepted {id:?}");
        assert!(
            !valid(&request(&["9N4PT8HGCDHQ", id])),
            "accepted mixed {id:?}"
        );
    }
}

#[test]
fn keeps_parent_count_and_nonce_bounds() {
    let mut req = request(&["9N4PT8HGCDHQ/0010"]);
    for parent in ["", "9N4PT8HGCDHQ/0010", "bad-id", &"A".repeat(33)] {
        req.parent_product_id = parent.into();
        assert!(!valid(&req));
    }
    req.parent_product_id = "9N4PT8HGCDHQ".into();
    req.product_ids.clear();
    assert!(!valid(&req));
    req.product_ids = vec!["9N4PT8HGCDHQ/0010".into(); 64];
    assert!(valid(&req));
    req.product_ids.push("9N4PT8HGCDHQ".into());
    assert!(!valid(&req));
    req.product_ids.pop();
    req.custom_developer_string.clear();
    assert!(!valid(&req));
    req.custom_developer_string = "é".repeat(2048);
    assert!(valid(&req));
    req.custom_developer_string.push('x');
    assert!(!valid(&req));
}

#[test]
fn xml_to_json_keeps_mixed_sku_ids_nonce_order_and_duplicates() {
    let xml = "<StoreLicenseTokenRequest><ParentProductId>9N4PT8HGCDHQ</ParentProductId><ProductId>9N4PT8HGCDHQ/0010</ProductId><ProductId>OTHER</ProductId><ProductId>9N4PT8HGCDHQ/0010</ProductId><CustomDeveloperString>  nonce&lt;&amp;&gt;é  </CustomDeveloperString></StoreLicenseTokenRequest>";
    let req: StoreLicenseTokenRequest = quick_xml::de::from_str(xml).unwrap();
    assert!(valid(&req));
    let json = serde_json::to_value(license_request(req, Vec::new())).unwrap();
    assert_eq!(
        json["relatedProductIds"],
        serde_json::json!(["9N4PT8HGCDHQ/0010", "OTHER", "9N4PT8HGCDHQ/0010"])
    );
    assert_eq!(json["customDeveloperString"], "  nonce<&>é  ");
    assert_eq!(json["parentProductId"], "9N4PT8HGCDHQ");
    assert_eq!(json["enforceSellableBy"], true);
}

#[test]
fn rejects_empty_or_invalid_request() {
    let mut req = StoreLicenseTokenRequest {
        parent_product_id: "9N4PT8HGCDHQ".into(),
        product_ids: vec!["9N4PT8HGCDHQ".into()],
        custom_developer_string: "probe<&>".into(),
        include_collection_data: false,
    };
    assert!(valid(&req));
    req.custom_developer_string.clear();
    assert!(!valid(&req));
    req.custom_developer_string = "nonce".into();
    req.product_ids[0] = "bad/id".into();
    assert!(!valid(&req));
}

#[test]
fn xml_preserves_exact_nonce_and_multiple_ids() {
    let req: StoreLicenseTokenRequest = quick_xml::de::from_str(
        "<StoreLicenseTokenRequest><ParentProductId>9N4PT8HGCDHQ</ParentProductId><ProductId>9N4PT8HGCDHQ</ProductId><ProductId>OTHER</ProductId><CustomDeveloperString>probe&lt;&amp;&gt;</CustomDeveloperString></StoreLicenseTokenRequest>",
    )
    .unwrap();
    assert_eq!(req.product_ids.len(), 2);
    assert_eq!(req.custom_developer_string, "probe<&>");
    assert!(!req.include_collection_data);
}

#[test]
fn collection_normalizes_real_shape_as_int64_utc() {
    let payload = serde_json::json!({
        "items": [
            {
                "productId": "9NJDD0JGPP2Q",
                "skuId": "0010",
                "acquiredDate": "2023-11-14T22:13:20.1234567Z",
                "startDate": "2023-11-14T23:13:20+01:00",
                "endDate": "9999-12-30T00:00:00Z",
                "localTicketReference": TEST_PUID,
                "status": "Active",
                "quantity": 1,
                "trialData": { "isInTrialPeriod": false }
            },
            {
                "productId": "9N4PT8HGCDHQ",
                "skuId": "0017",
                "acquiredDate": "2024-01-02T03:04:05Z",
                "endDate": "2030-01-01T00:00:00Z",
                "localTicketReference": TEST_PUID,
                "status": "Active"
            }
        ]
    });
    let parsed: CollectionResponse = serde_json::from_value(payload).unwrap();
    let requested = vec![
        ("9NJDD0JGPP2Q".to_string(), None),
        ("9N4PT8HGCDHQ".to_string(), Some("0017".to_string())),
    ];
    let items = normalize_collection(parsed.items, &requested, TEST_PUID, TEST_NOW).unwrap();
    assert_eq!(
        items,
        vec![
            StoreCollectionItem {
                product_id: "9NJDD0JGPP2Q".into(),
                sku_id: "0010".into(),
                acquired_date: 1_700_000_000,
                start_date: 1_700_000_000,
                end_date: 253_402_128_000,
            },
            StoreCollectionItem {
                product_id: "9N4PT8HGCDHQ".into(),
                sku_id: "0017".into(),
                acquired_date: 1_704_164_645,
                start_date: 0,
                end_date: 1_893_456_000,
            },
        ]
    );
}

#[test]
fn collection_accepts_distinct_explicit_skus_for_same_product() {
    let mut req = request(&["9N4PT8HGCDHQ/0010", "9N4PT8HGCDHQ/0017"]);
    req.include_collection_data = true;
    assert!(valid(&req));

    let requested = collection_products(&req.product_ids).unwrap();
    assert_eq!(
        requested,
        vec![
            ("9N4PT8HGCDHQ".to_string(), Some("0010".to_string())),
            ("9N4PT8HGCDHQ".to_string(), Some("0017".to_string())),
        ]
    );

    let rows = vec![
        collection_row("9N4PT8HGCDHQ", "0010"),
        collection_row("9N4PT8HGCDHQ", "0017"),
    ];
    let items = normalize_collection(rows, &requested, TEST_PUID, TEST_NOW).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].sku_id, "0010");
    assert_eq!(items[1].sku_id, "0017");
}

#[test]
fn collection_rejects_wrong_account_sku_status_and_duplicates() {
    let requested_sku = vec![("9N4PT8HGCDHQ".to_string(), Some("0010".to_string()))];

    // Wrong account PUID and missing localTicketReference
    let mut wrong_puid = collection_row("9N4PT8HGCDHQ", "0010");
    wrong_puid.local_ticket_reference = Some("0003BFFDFFFFFFFF".into());
    assert_eq!(
        normalize_collection(vec![wrong_puid], &requested_sku, TEST_PUID, TEST_NOW),
        Err(FAIL)
    );
    let mut missing_puid = collection_row("9N4PT8HGCDHQ", "0010");
    missing_puid.local_ticket_reference = None;
    assert_eq!(
        normalize_collection(vec![missing_puid], &requested_sku, TEST_PUID, TEST_NOW),
        Err(FAIL)
    );

    // Wrong SKU for explicit selector
    let wrong_sku = collection_row("9N4PT8HGCDHQ", "0017");
    assert_eq!(
        normalize_collection(vec![wrong_sku], &requested_sku, TEST_PUID, TEST_NOW),
        Err(FAIL)
    );

    // Invalid SKU shape
    let bad_sku_len = collection_row("9N4PT8HGCDHQ", "001");
    assert_eq!(
        normalize_collection(
            vec![bad_sku_len],
            &[("9N4PT8HGCDHQ".to_string(), None)],
            TEST_PUID,
            TEST_NOW
        ),
        Err(FAIL)
    );
    let bad_sku_char = collection_row("9N4PT8HGCDHQ", "00-0");
    assert_eq!(
        normalize_collection(
            vec![bad_sku_char],
            &[("9N4PT8HGCDHQ".to_string(), None)],
            TEST_PUID,
            TEST_NOW
        ),
        Err(FAIL)
    );

    // Non-Active or missing status
    for status in [None, Some("Revoked"), Some("Expired"), Some("active")] {
        let mut row = collection_row("9N4PT8HGCDHQ", "0010");
        row.status = status.map(str::to_string);
        assert_eq!(
            normalize_collection(vec![row], &requested_sku, TEST_PUID, TEST_NOW),
            Err(FAIL)
        );
    }

    // Duplicate (product_id, sku_id)
    let dup_rows = vec![
        collection_row("9N4PT8HGCDHQ", "0010"),
        collection_row("9N4PT8HGCDHQ", "0010"),
    ];
    assert_eq!(
        normalize_collection(dup_rows, &requested_sku, TEST_PUID, TEST_NOW),
        Err(FAIL)
    );

    // Exceeds COLLECTION_MAX_ITEMS
    let too_many: Vec<CollectionRow> = (0..=COLLECTION_MAX_ITEMS)
        .map(|_| collection_row("9OTHER000001", "0010"))
        .collect();
    assert_eq!(
        normalize_collection(too_many, &requested_sku, TEST_PUID, TEST_NOW),
        Err(FAIL)
    );
}

#[test]
fn collection_rejects_missing_malformed_future_and_past_dates() {
    let requested = vec![("9N4PT8HGCDHQ".to_string(), Some("0010".to_string()))];

    // Missing, malformed, zero/negative, or future acquiredDate
    for acquired in [
        None,
        Some("not-a-date"),
        Some("1970-01-01T00:00:00Z"),
        Some("1969-12-31T23:59:59Z"),
        Some("2025-10-09T08:53:21Z"), // TEST_NOW + 1
    ] {
        let mut row = collection_row("9N4PT8HGCDHQ", "0010");
        row.acquired_date = acquired.map(str::to_string);
        assert_eq!(
            normalize_collection(vec![row], &requested, TEST_PUID, TEST_NOW),
            Err(FAIL),
            "accepted acquiredDate={acquired:?}"
        );
    }

    // Missing, malformed, equal-to-now, or past endDate
    for end in [
        None,
        Some("not-a-date"),
        Some("2025-10-09T08:53:20Z"), // == TEST_NOW
        Some("2025-10-09T08:53:19Z"), // TEST_NOW - 1
        Some("2020-01-01T00:00:00Z"),
    ] {
        let mut row = collection_row("9N4PT8HGCDHQ", "0010");
        row.end_date = end.map(str::to_string);
        assert_eq!(
            normalize_collection(vec![row], &requested, TEST_PUID, TEST_NOW),
            Err(FAIL),
            "accepted endDate={end:?}"
        );
    }

    // Malformed, zero/negative, or future startDate
    for start in [
        Some(""),
        Some("not-a-date"),
        Some("1970-01-01T00:00:00Z"),
        Some("1969-12-31T23:59:59Z"),
        Some("2025-10-09T08:53:21Z"), // TEST_NOW + 1
    ] {
        let mut row = collection_row("9N4PT8HGCDHQ", "0010");
        row.start_date = start.map(str::to_string);
        assert_eq!(
            normalize_collection(vec![row], &requested, TEST_PUID, TEST_NOW),
            Err(FAIL),
            "accepted startDate={start:?}"
        );
    }

    // Absent startDate normalizes to 0; acquiredDate == TEST_NOW and endDate == TEST_NOW + 1 succeed.
    let mut boundary = collection_row("9N4PT8HGCDHQ", "0010");
    boundary.acquired_date = Some("2025-10-09T08:53:20Z".into());
    boundary.start_date = None;
    boundary.end_date = Some("2025-10-09T08:53:21Z".into());
    let items = normalize_collection(vec![boundary], &requested, TEST_PUID, TEST_NOW).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].acquired_date, TEST_NOW);
    assert_eq!(items[0].start_date, 0);
    assert_eq!(items[0].end_date, TEST_NOW + 1);
}

#[test]
fn collection_ignores_unrequested_products_and_keeps_distinct_skus() {
    let requested = vec![("9NJDD0JGPP2Q".to_string(), None)];
    let mut unrequested = collection_row("9UNREQ000001", "0010");
    unrequested.status = Some("Revoked".into());
    unrequested.local_ticket_reference = Some("DIFFERENTPUID".into());

    let rows = vec![
        unrequested,
        collection_row("9NJDD0JGPP2Q", "0010"),
        collection_row("9NJDD0JGPP2Q", "0017"),
    ];
    let items = normalize_collection(rows, &requested, TEST_PUID, TEST_NOW).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].product_id, "9NJDD0JGPP2Q");
    assert_eq!(items[0].sku_id, "0010");
    assert_eq!(items[1].product_id, "9NJDD0JGPP2Q");
    assert_eq!(items[1].sku_id, "0017");
}

#[test]
fn collection_flag_rejects_duplicate_or_ambiguous_selectors() {
    for ids in [
        &["9N4PT8HGCDHQ", "9N4PT8HGCDHQ"][..],
        &["9N4PT8HGCDHQ/0010", "9N4PT8HGCDHQ/0010"][..],
        &["9N4PT8HGCDHQ", "9N4PT8HGCDHQ/0010"][..],
        &["9N4PT8HGCDHQ/0010", "9N4PT8HGCDHQ"][..],
        &["OTHER"][..],
    ] {
        let mut without_flag = request(ids);
        without_flag.include_collection_data = false;
        assert!(
            valid(&without_flag),
            "ordinary license request should stay valid for {ids:?}"
        );

        let mut with_flag = request(ids);
        with_flag.include_collection_data = true;
        assert!(
            !valid(&with_flag),
            "collection request should reject {ids:?}"
        );
    }
}

#[test]
fn collection_request_and_reply_are_optional_typed_adjuncts() {
    let xml_without = "<StoreLicenseTokenRequest><ParentProductId>9NJDD0JGPP2Q</ParentProductId><ProductId>9NJDD0JGPP2Q</ProductId><CustomDeveloperString>nonce</CustomDeveloperString></StoreLicenseTokenRequest>";
    let parsed_without: StoreLicenseTokenRequest = quick_xml::de::from_str(xml_without).unwrap();
    assert!(!parsed_without.include_collection_data);
    assert!(valid(&parsed_without));

    let xml_with = "<StoreLicenseTokenRequest><ParentProductId>9NJDD0JGPP2Q</ParentProductId><ProductId>9NJDD0JGPP2Q</ProductId><CustomDeveloperString>nonce</CustomDeveloperString><IncludeCollectionData>true</IncludeCollectionData></StoreLicenseTokenRequest>";
    let parsed_with: StoreLicenseTokenRequest = quick_xml::de::from_str(xml_with).unwrap();
    assert!(parsed_with.include_collection_data);
    assert!(valid(&parsed_with));

    let plain_reply = StoreLicenseTokenResponse {
        hresult: 0,
        token: "genuine.jwt.token".into(),
        collection_metadata: None,
    };
    let plain_xml = quick_xml::se::to_string(&plain_reply).unwrap();
    assert!(!plain_xml.contains("CollectionMetadata"));
    let round_plain: StoreLicenseTokenResponse = quick_xml::de::from_str(&plain_xml).unwrap();
    assert_eq!(round_plain.token, "genuine.jwt.token");
    assert_eq!(round_plain.collection_metadata, None);

    let item = StoreCollectionItem {
        product_id: "9NJDD0JGPP2Q".into(),
        sku_id: "0010".into(),
        acquired_date: 1_700_000_000,
        start_date: 1_700_000_000,
        end_date: 253_402_214_400,
    };
    let rich_reply = StoreLicenseTokenResponse {
        hresult: 0,
        token: "genuine.jwt.token".into(),
        collection_metadata: Some(StoreCollectionMetadata {
            items: vec![item.clone()],
        }),
    };
    let rich_xml = quick_xml::se::to_string(&rich_reply).unwrap();
    assert!(rich_xml.contains("<CollectionMetadata>"));
    let round_rich: StoreLicenseTokenResponse = quick_xml::de::from_str(&rich_xml).unwrap();
    assert_eq!(round_rich.hresult, 0);
    assert_eq!(round_rich.token, "genuine.jwt.token");
    assert_eq!(
        round_rich.collection_metadata,
        Some(StoreCollectionMetadata { items: vec![item] })
    );
}

#[test]
fn collection_adjunct_is_omitted_when_the_bridge_frame_would_overflow() {
    let item = StoreCollectionItem {
        product_id: "9NJDD0JGPP2Q".into(),
        sku_id: "0010".into(),
        acquired_date: 1_700_000_000,
        start_date: 1_700_000_000,
        end_date: 253_402_214_400,
    };

    let mut small = StoreLicenseTokenResponse {
        hresult: 0,
        token: "T".repeat(1024),
        collection_metadata: Some(StoreCollectionMetadata {
            items: vec![item.clone()],
        }),
    };
    let small_xml = serialize_fitting_bridge_frame(&mut small).unwrap();
    assert!(small.collection_metadata.is_some());
    assert!(small_xml.len() <= u16::MAX as usize);
    assert!(
        String::from_utf8(small_xml)
            .unwrap()
            .contains("<CollectionMetadata>")
    );

    let mut large = StoreLicenseTokenResponse {
        hresult: 0,
        token: "T".repeat(48_000),
        collection_metadata: Some(StoreCollectionMetadata {
            items: vec![item; 128],
        }),
    };
    assert!(quick_xml::se::to_string(&large).unwrap().len() > u16::MAX as usize);
    let large_xml = serialize_fitting_bridge_frame(&mut large).unwrap();
    assert_eq!(large.collection_metadata, None);
    assert_eq!(large.hresult, 0);
    assert_eq!(large.token.len(), 48_000);
    assert!(large_xml.len() <= u16::MAX as usize);
    assert!(
        !String::from_utf8(large_xml)
            .unwrap()
            .contains("<CollectionMetadata>")
    );
}

async fn run_sdk_query(
    server: &TestServer,
    requested: &[(String, Option<String>)],
    deadline: tokio::time::Instant,
) -> Result<Vec<StoreCollectionItem>, u32> {
    let client = reqwest::Client::new();
    sdk_query(
        &client,
        &server.url("/v7.0/collections/sdkQuery"),
        "synthetic-device-token",
        "t=synthetic-user-token",
        TEST_PUID,
        requested,
        deadline,
        TEST_NOW,
    )
    .await
}

#[tokio::test]
async fn sdk_query_posts_expected_headers_and_body_and_normalizes_aoe2_rows() {
    let server = TestServer::start(|_req| {
        Resp::json(serde_json::json!({
            "items": [
                {
                    "productId": "9NJDD0JGPP2Q", "skuId": "0010",
                    "acquiredDate": "2023-11-14T22:13:20Z", "startDate": "2023-11-14T22:13:20Z",
                    "endDate": "9999-12-30T00:00:00Z", "localTicketReference": TEST_PUID, "status": "Active"
                },
                {
                    "productId": "9N4PT8HGCDHQ", "skuId": "0017",
                    "acquiredDate": "2024-03-15T12:30:45Z", "endDate": "9999-12-30T00:00:00Z",
                    "localTicketReference": TEST_PUID, "status": "Active"
                },
                {
                    "productId": "9UNREQ000001", "skuId": "0010",
                    "acquiredDate": "2024-03-15T12:30:45Z", "endDate": "9999-12-30T00:00:00Z",
                    "localTicketReference": "OTHERPUID", "status": "Revoked"
                }
            ]
        }))
    });

    let requested = vec![
        ("9NJDD0JGPP2Q".to_string(), None),
        ("9N4PT8HGCDHQ".to_string(), Some("0017".to_string())),
    ];
    let items = run_sdk_query(
        &server,
        &requested,
        tokio::time::Instant::now() + COLLECTION_BUDGET,
    )
    .await
    .unwrap();

    assert_eq!(
        items,
        vec![
            StoreCollectionItem {
                product_id: "9NJDD0JGPP2Q".into(),
                sku_id: "0010".into(),
                acquired_date: 1_700_000_000,
                start_date: 1_700_000_000,
                end_date: 253_402_128_000,
            },
            StoreCollectionItem {
                product_id: "9N4PT8HGCDHQ".into(),
                sku_id: "0017".into(),
                acquired_date: 1_710_505_845,
                start_date: 0,
                end_date: 253_402_128_000,
            },
        ]
    );

    let reqs = server.requests();
    assert_eq!(reqs.len(), 1);
    let req = &reqs[0];
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/v7.0/collections/sdkQuery");
    assert_eq!(req.header("authorization"), Some("synthetic-device-token"));
    assert_eq!(req.header("user-agent"), Some("XboxGameRuntime"));

    let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({
            "validityType": "Valid",
            "beneficiaries": [{
                "identityType": "Msa",
                "identityValue": "t=synthetic-user-token",
                "localTicketReference": TEST_PUID
            }],
            "productSkuIds": [
                { "productId": "9NJDD0JGPP2Q" },
                { "productId": "9N4PT8HGCDHQ", "skuId": "0017" }
            ]
        })
    );
}

#[tokio::test]
async fn sdk_query_fails_closed_on_http_500() {
    let server = TestServer::start(|_req| Resp::status(500));
    let requested = vec![("9NJDD0JGPP2Q".to_string(), None)];
    let result = run_sdk_query(
        &server,
        &requested,
        tokio::time::Instant::now() + COLLECTION_BUDGET,
    )
    .await;
    assert_eq!(result, Err(FAIL));
}

#[tokio::test]
async fn sdk_query_rejects_oversized_response() {
    let server = TestServer::start(|_req| Resp {
        status: 200,
        headers: vec![("Content-Type".into(), "application/json".into())],
        body: vec![b' '; COLLECTION_MAX_BYTES + 1],
        ..Default::default()
    });
    let requested = vec![("9NJDD0JGPP2Q".to_string(), None)];
    let result = run_sdk_query(
        &server,
        &requested,
        tokio::time::Instant::now() + COLLECTION_BUDGET,
    )
    .await;
    assert_eq!(result, Err(FAIL));
}

#[tokio::test]
async fn sdk_query_fails_closed_when_budget_is_exhausted() {
    let server = TestServer::start(|_req| Resp::json(serde_json::json!({ "items": [] })));
    let requested = vec![("9NJDD0JGPP2Q".to_string(), None)];
    let result = run_sdk_query(&server, &requested, tokio::time::Instant::now()).await;
    assert_eq!(result, Err(FAIL));
    assert!(server.requests().is_empty());
}
