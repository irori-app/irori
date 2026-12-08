use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct MSATokenRequest {
    pub client_id: String,
    #[serde(default)]
    pub allow_ui: bool,
    #[serde(default, alias = "MSAFullTrust")]
    pub msa_full_trust: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct MSATokenResponse {
    pub token: String,
    pub expiry: i64,
    pub device_rps: String,
    pub device_expiry: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xbox_msa_account_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_msa_account_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct StoreLicenseTokenRequest {
    pub parent_product_id: String,
    #[serde(default, rename = "ProductId")]
    pub product_ids: Vec<String>,
    pub custom_developer_string: String,
    /// Optional adjunct. Ordinary license-token callers leave this absent/false
    /// so they never pay for a second collection request.
    #[serde(default)]
    pub include_collection_data: bool,
}

/// One normalized, first-party collection row. Dates are UTC seconds since the
/// epoch (the Store ABI is INT64), never raw service strings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct StoreCollectionItem {
    pub product_id: String,
    pub sku_id: String,
    pub acquired_date: i64,
    pub start_date: i64,
    pub end_date: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct StoreCollectionMetadata {
    #[serde(default, rename = "Item")]
    pub items: Vec<StoreCollectionItem>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct StoreLicenseTokenResponse {
    pub hresult: u32,
    pub token: String,
    /// Optional typed adjunct beside the unchanged genuine JWT. It is never
    /// ownership proof; the SDK applies it only after receipt verification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection_metadata: Option<StoreCollectionMetadata>,
}

/// Which Microsoft Store User Store ID service the runtime is asking for.
/// Both keys are minted by Microsoft from the publisher's service ticket;
/// Irori never generates one locally.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum StoreUserStoreIdKind {
    Collections,
    Purchase,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct StoreUserStoreIdRequest {
    pub key_type: StoreUserStoreIdKind,
    pub service_ticket: String,
    #[serde(default)]
    pub publisher_user_id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct StoreUserStoreIdResponse {
    pub hresult: u32,
    pub key: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_license_token_request_deserializes_include_collection_data_variants() {
        let xml_omitted = "<StoreLicenseTokenRequest>\
            <ParentProductId>9NBLGGH4R315</ParentProductId>\
            <ProductId>9P1111111111</ProductId>\
            <ProductId>9P2222222222</ProductId>\
            <CustomDeveloperString>dev &amp; &lt;ctx&gt; &quot;1&quot;</CustomDeveloperString>\
        </StoreLicenseTokenRequest>";
        let req_omitted: StoreLicenseTokenRequest =
            quick_xml::de::from_str(xml_omitted).expect("deserialize request without flag");
        assert_eq!(req_omitted.parent_product_id, "9NBLGGH4R315");
        assert_eq!(
            req_omitted.product_ids,
            vec!["9P1111111111", "9P2222222222"]
        );
        assert_eq!(req_omitted.custom_developer_string, "dev & <ctx> \"1\"");
        assert!(!req_omitted.include_collection_data);

        let xml_true = "<StoreLicenseTokenRequest>\
            <ParentProductId>9NBLGGH4R315</ParentProductId>\
            <ProductId>9P1111111111</ProductId>\
            <ProductId>9P2222222222</ProductId>\
            <CustomDeveloperString>a &amp; b</CustomDeveloperString>\
            <IncludeCollectionData>true</IncludeCollectionData>\
        </StoreLicenseTokenRequest>";
        let req_true: StoreLicenseTokenRequest =
            quick_xml::de::from_str(xml_true).expect("deserialize request with true");
        assert_eq!(req_true.parent_product_id, "9NBLGGH4R315");
        assert_eq!(req_true.product_ids, vec!["9P1111111111", "9P2222222222"]);
        assert_eq!(req_true.custom_developer_string, "a & b");
        assert!(req_true.include_collection_data);

        let xml_false = "<StoreLicenseTokenRequest>\
            <ParentProductId>9NBLGGH4R315</ParentProductId>\
            <ProductId>9P1111111111</ProductId>\
            <CustomDeveloperString>&lt;none&gt;</CustomDeveloperString>\
            <IncludeCollectionData>false</IncludeCollectionData>\
        </StoreLicenseTokenRequest>";
        let req_false: StoreLicenseTokenRequest =
            quick_xml::de::from_str(xml_false).expect("deserialize request with false");
        assert_eq!(req_false.product_ids, vec!["9P1111111111"]);
        assert_eq!(req_false.custom_developer_string, "<none>");
        assert!(!req_false.include_collection_data);
    }

    #[test]
    fn store_license_token_response_omits_collection_metadata_when_none() {
        let response = StoreLicenseTokenResponse {
            hresult: 0,
            token: "eyJhbGciOiJSUzI1NiJ9.payload.sig".to_owned(),
            collection_metadata: None,
        };

        let xml = quick_xml::se::to_string(&response).expect("serialize response without metadata");
        assert_eq!(
            xml,
            "<StoreLicenseTokenResponse><Hresult>0</Hresult><Token>eyJhbGciOiJSUzI1NiJ9.payload.sig</Token></StoreLicenseTokenResponse>"
        );
        assert!(!xml.contains("CollectionMetadata"));

        let parsed: StoreLicenseTokenResponse =
            quick_xml::de::from_str(&xml).expect("deserialize response without metadata");
        assert_eq!(parsed.hresult, 0);
        assert_eq!(parsed.token, response.token);
        assert_eq!(parsed.collection_metadata, None);
    }

    #[test]
    fn store_license_token_response_roundtrips_collection_metadata() {
        let items = vec![
            StoreCollectionItem {
                product_id: "9NBLGGH4R315".to_owned(),
                sku_id: "0010".to_owned(),
                acquired_date: 1_700_000_000,
                start_date: 1_700_000_100,
                end_date: 1_800_000_000,
            },
            StoreCollectionItem {
                product_id: "9P2222222222".to_owned(),
                sku_id: "0011".to_owned(),
                acquired_date: 1_710_000_000,
                start_date: 0,
                end_date: 0,
            },
        ];
        let response = StoreLicenseTokenResponse {
            hresult: 0,
            token: "jwt-token".to_owned(),
            collection_metadata: Some(StoreCollectionMetadata {
                items: items.clone(),
            }),
        };

        let xml = quick_xml::se::to_string(&response).expect("serialize response with metadata");
        assert_eq!(
            xml,
            "<StoreLicenseTokenResponse>\
                <Hresult>0</Hresult>\
                <Token>jwt-token</Token>\
                <CollectionMetadata>\
                    <Item>\
                        <ProductId>9NBLGGH4R315</ProductId>\
                        <SkuId>0010</SkuId>\
                        <AcquiredDate>1700000000</AcquiredDate>\
                        <StartDate>1700000100</StartDate>\
                        <EndDate>1800000000</EndDate>\
                    </Item>\
                    <Item>\
                        <ProductId>9P2222222222</ProductId>\
                        <SkuId>0011</SkuId>\
                        <AcquiredDate>1710000000</AcquiredDate>\
                        <StartDate>0</StartDate>\
                        <EndDate>0</EndDate>\
                    </Item>\
                </CollectionMetadata>\
            </StoreLicenseTokenResponse>"
        );

        let parsed: StoreLicenseTokenResponse =
            quick_xml::de::from_str(&xml).expect("deserialize response with metadata");
        assert_eq!(parsed.hresult, 0);
        assert_eq!(parsed.token, "jwt-token");
        assert_eq!(
            parsed.collection_metadata,
            Some(StoreCollectionMetadata { items })
        );
    }

    #[test]
    fn store_license_token_response_roundtrips_empty_collection_metadata() {
        let response = StoreLicenseTokenResponse {
            hresult: 0,
            token: "jwt-token".to_owned(),
            collection_metadata: Some(StoreCollectionMetadata { items: Vec::new() }),
        };

        let xml = quick_xml::se::to_string(&response).expect("serialize empty collection metadata");
        let parsed: StoreLicenseTokenResponse =
            quick_xml::de::from_str(&xml).expect("deserialize empty collection metadata");
        assert_eq!(
            parsed.collection_metadata,
            Some(StoreCollectionMetadata { items: Vec::new() })
        );
    }

    #[test]
    fn user_store_id_request_requires_a_known_key_type() {
        let parsed: StoreUserStoreIdRequest = quick_xml::de::from_str(
            "<StoreUserStoreIdRequest><KeyType>Collections</KeyType>\
             <ServiceTicket>synthetic</ServiceTicket>\
             <PublisherUserId>publisher</PublisherUserId></StoreUserStoreIdRequest>",
        )
        .unwrap();
        assert_eq!(parsed.key_type, StoreUserStoreIdKind::Collections);
        assert_eq!(parsed.service_ticket, "synthetic");
        assert_eq!(parsed.publisher_user_id, "publisher");
        let purchase: StoreUserStoreIdRequest = quick_xml::de::from_str(
            "<StoreUserStoreIdRequest><KeyType>Purchase</KeyType>\
             <ServiceTicket>synthetic</ServiceTicket></StoreUserStoreIdRequest>",
        )
        .unwrap();
        assert_eq!(purchase.key_type, StoreUserStoreIdKind::Purchase);
        assert!(purchase.publisher_user_id.is_empty());
        assert!(
            quick_xml::de::from_str::<StoreUserStoreIdRequest>(
                "<StoreUserStoreIdRequest><KeyType>Other</KeyType>\
                 <ServiceTicket>synthetic</ServiceTicket></StoreUserStoreIdRequest>"
            )
            .is_err()
        );
    }

    #[test]
    fn user_store_id_response_roundtrips_the_key() {
        let response = StoreUserStoreIdResponse {
            hresult: 0,
            key: "a.b.c".into(),
        };
        let xml = quick_xml::se::to_string(&response).unwrap();
        assert_eq!(
            xml,
            "<StoreUserStoreIdResponse><Hresult>0</Hresult><Key>a.b.c</Key></StoreUserStoreIdResponse>"
        );
        let parsed: StoreUserStoreIdResponse = quick_xml::de::from_str(&xml).unwrap();
        assert_eq!(parsed.hresult, 0);
        assert_eq!(parsed.key, "a.b.c");
    }
}
