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
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct StoreLicenseTokenResponse {
    pub hresult: u32,
    pub token: String,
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
