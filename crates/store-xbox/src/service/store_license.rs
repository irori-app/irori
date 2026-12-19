//! Real Store receipt issuance. No locally generated JWTs or entitlement grants.
use crate::service::context::SimpleContext;
use crate::service::http::read_bounded_body;
use chrono::{DateTime, Utc};
use irori_msstore_api::models::licensing::{
    LicenseTokenRequest, LicenseTokenResponse, LicenseUserIdentity,
};
use irori_msstore_api::models::xgameruntime::xuser::{
    StoreCollectionItem, StoreCollectionMetadata, StoreLicenseTokenRequest,
    StoreLicenseTokenResponse,
};
use irori_msstore_api::models::{live::ExchangeUserTokenOutcome, secrets::Token, soap};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const FAIL: u32 = 0x80004005;
const INVALID: u32 = 0x80070057;
const DENIED: u32 = 0x80070005;

const COLLECTION_URL: &str = "https://collections.md.mp.microsoft.com/v7.0/collections/sdkQuery";
const COLLECTION_MAX_BYTES: usize = 2 * 1024 * 1024;
const COLLECTION_MAX_ITEMS: usize = 128;
const COLLECTION_TIMEOUT: Duration = Duration::from_secs(45);
const COLLECTION_BUDGET: Duration = Duration::from_secs(85);
const LICENSE_MAX_BYTES: usize = 60_000;
const LICENSE_TIMEOUT: Duration = Duration::from_secs(60);

fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|c| c.is_ascii_alphanumeric())
}

fn product_id(id: &str) -> bool {
    match id.split_once('/') {
        // A SKU Store ID is a 12-character product ID and a 4-character SKU.
        // Keep the selector intact for the real licensing service to evaluate.
        Some((product, sku)) => {
            product.len() == 12 && sku.len() == 4 && plain_id(product) && plain_id(sku)
        }
        None => plain_id(id),
    }
}

fn collection_products(ids: &[String]) -> Option<Vec<(String, Option<String>)>> {
    let mut out: Vec<(String, Option<String>)> = Vec::with_capacity(ids.len());
    for id in ids {
        let (product, sku) = match id.split_once('/') {
            Some((product, sku)) => (product, Some(sku)),
            None => (id.as_str(), None),
        };
        if product.len() != 12
            || !plain_id(product)
            || sku.is_some_and(|s| s.len() != 4 || !plain_id(s))
        {
            return None;
        }
        if out.iter().any(|(known, known_sku)| {
            known.as_str() == product
                && (known_sku.is_none() || sku.is_none() || known_sku.as_deref() == sku)
        }) {
            return None;
        }
        out.push((product.to_string(), sku.map(str::to_string)));
    }
    Some(out)
}

fn validate_request(req: &StoreLicenseTokenRequest) -> Option<Vec<(String, Option<String>)>> {
    let base_ok = plain_id(&req.parent_product_id)
        && !req.product_ids.is_empty()
        && req.product_ids.len() <= 64
        && req.product_ids.iter().all(|id| product_id(id))
        && !req.custom_developer_string.is_empty()
        && req.custom_developer_string.len() <= 4096;
    if !base_ok {
        return None;
    }
    if req.include_collection_data {
        collection_products(&req.product_ids)
    } else {
        Some(Vec::new())
    }
}

#[cfg(test)]
fn valid(req: &StoreLicenseTokenRequest) -> bool {
    validate_request(req).is_some()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeviceTicketKind {
    Compact,
    DelegationCompact,
}

fn device_ticket_kind(token_type: &str) -> Option<DeviceTicketKind> {
    match token_type {
        "urn:passport:compact" => Some(DeviceTicketKind::Compact),
        "urn:passport:delegationcompact" => Some(DeviceTicketKind::DelegationCompact),
        _ => None,
    }
}

// Device authorization accepts exactly the two compact token types that
// Token::try_from already parses. The plain compact value is used unchanged as
// before. Delegation compact tickets carry the d=/t= wire form that content
// licensing normalizes with licensing_ticket, so only that form is normalized
// here. No granting, no legacy tokens, no decryption, no payload rewriting.
fn device_license_ticket(response: soap::RequestSecurityTokenResponse) -> Result<String, u32> {
    let kind = match device_ticket_kind(&response.token_type) {
        Some(kind) => kind,
        None => return Err(FAIL),
    };
    let empty_payload = response
        .requested_security_token
        .binary_security_token
        .as_ref()
        .is_none_or(|token| token.value.is_empty());
    if empty_payload {
        return Err(FAIL);
    }
    let Token::Compact(ticket) = Token::try_from(response).map_err(|_| FAIL)? else {
        return Err(FAIL);
    };
    if ticket.is_empty() {
        return Err(FAIL);
    }
    match kind {
        DeviceTicketKind::Compact => Ok(ticket),
        DeviceTicketKind::DelegationCompact => {
            Ok(irori_msstore_api::models::secrets::licensing_ticket(ticket))
        }
    }
}

fn license_request(
    request: StoreLicenseTokenRequest,
    beneficiaries: Vec<LicenseUserIdentity>,
) -> LicenseTokenRequest {
    LicenseTokenRequest {
        parent_product_id: request.parent_product_id,
        enforce_sellable_by: true,
        related_product_ids: request.product_ids,
        custom_developer_string: request.custom_developer_string,
        beneficiaries,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CollectionQueryRequest<'a> {
    validity_type: &'static str,
    beneficiaries: [CollectionBeneficiary<'a>; 1],
    product_sku_ids: Vec<CollectionProductSku<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CollectionBeneficiary<'a> {
    identity_type: &'static str,
    identity_value: &'a str,
    local_ticket_reference: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CollectionProductSku<'a> {
    product_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    sku_id: Option<&'a str>,
}

#[derive(Deserialize)]
struct CollectionResponse {
    #[serde(default)]
    items: Vec<CollectionRow>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CollectionRow {
    product_id: String,
    sku_id: String,
    acquired_date: Option<String>,
    start_date: Option<String>,
    end_date: Option<String>,
    local_ticket_reference: Option<String>,
    status: Option<String>,
}

fn rfc3339_seconds(text: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|v| v.timestamp())
}

fn normalize_collection(
    rows: Vec<CollectionRow>,
    requested: &[(String, Option<String>)],
    puid: &str,
    now: i64,
) -> Result<Vec<StoreCollectionItem>, u32> {
    if rows.len() > COLLECTION_MAX_ITEMS {
        return Err(FAIL);
    }
    let mut out: Vec<StoreCollectionItem> = Vec::new();
    for row in rows {
        if !requested
            .iter()
            .any(|(product, _)| product == &row.product_id)
        {
            continue;
        }
        if row.product_id.len() != 12
            || row.sku_id.len() != 4
            || !plain_id(&row.product_id)
            || !plain_id(&row.sku_id)
        {
            return Err(FAIL);
        }
        if !requested.iter().any(|(product, sku)| {
            product == &row.product_id
                && sku.as_deref().is_none_or(|sku| sku == row.sku_id.as_str())
        }) {
            return Err(FAIL);
        }
        if row.status.as_deref() != Some("Active") {
            return Err(FAIL);
        }
        if row.local_ticket_reference.as_deref() != Some(puid) {
            return Err(FAIL);
        }
        let acquired_date = row
            .acquired_date
            .as_deref()
            .and_then(rfc3339_seconds)
            .filter(|&ts| ts > 0 && ts <= now)
            .ok_or(FAIL)?;
        let end_date = row
            .end_date
            .as_deref()
            .and_then(rfc3339_seconds)
            .filter(|&ts| ts > now)
            .ok_or(FAIL)?;
        let start_date = match row.start_date.as_deref() {
            Some(text) => rfc3339_seconds(text)
                .filter(|&ts| ts > 0 && ts <= now)
                .ok_or(FAIL)?,
            None => 0,
        };
        if out
            .iter()
            .any(|item| item.product_id == row.product_id && item.sku_id == row.sku_id)
        {
            return Err(FAIL);
        }
        out.push(StoreCollectionItem {
            product_id: row.product_id,
            sku_id: row.sku_id,
            acquired_date,
            start_date,
            end_date,
        });
    }
    Ok(out)
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)] // Explicit dependencies keep sdk_query offline-testable without a mock context.
async fn sdk_query(
    client: &reqwest::Client,
    collection_url: &str,
    device_token: &str,
    user_token: &str,
    puid: &str,
    requested: &[(String, Option<String>)],
    deadline: tokio::time::Instant,
    now: i64,
) -> Result<Vec<StoreCollectionItem>, u32> {
    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    if remaining.is_zero() {
        return Err(FAIL);
    }
    let body = CollectionQueryRequest {
        validity_type: "Valid",
        beneficiaries: [CollectionBeneficiary {
            identity_type: "Msa",
            identity_value: user_token,
            local_ticket_reference: puid,
        }],
        product_sku_ids: requested
            .iter()
            .map(|(product_id, sku_id)| CollectionProductSku {
                product_id: product_id.as_str(),
                sku_id: sku_id.as_deref(),
            })
            .collect(),
    };
    let response = client
        .post(collection_url)
        .timeout(remaining.min(COLLECTION_TIMEOUT))
        .header("Authorization", device_token)
        .header("User-Agent", "XboxGameRuntime")
        .json(&body)
        .send()
        .await
        .map_err(|_| FAIL)?;
    if !response.status().is_success() {
        return Err(if matches!(response.status().as_u16(), 401 | 403) {
            DENIED
        } else {
            FAIL
        });
    }
    let bytes = read_bounded_body(
        response,
        COLLECTION_MAX_BYTES,
        COLLECTION_TIMEOUT,
        deadline,
        FAIL,
    )
    .await?;
    let parsed: CollectionResponse = serde_json::from_slice(&bytes).map_err(|_| FAIL)?;
    normalize_collection(parsed.items, requested, puid, now)
}

/// Serialize `response` once, dropping `collection_metadata` only when the
/// XML frame would exceed the `u16` (`0xffff`) bridge ceiling.
fn serialize_fitting_bridge_frame(
    response: &mut StoreLicenseTokenResponse,
) -> Result<Vec<u8>, quick_xml::SeError> {
    let xml = quick_xml::se::to_string(response)?;
    if response.collection_metadata.is_some() && xml.len() > u16::MAX as usize {
        response.collection_metadata = None;
        return quick_xml::se::to_string(response).map(String::into_bytes);
    }
    Ok(xml.into_bytes())
}

pub async fn handle_xml(
    context: &SimpleContext,
    body: &[u8],
) -> Result<Vec<u8>, quick_xml::SeError> {
    let parsed = std::str::from_utf8(body)
        .ok()
        .and_then(|text| quick_xml::de::from_str::<StoreLicenseTokenRequest>(text).ok())
        .and_then(|req| {
            let products = validate_request(&req)?;
            Some((req, products))
        });
    let result = match parsed {
        Some((req, products)) => tokio::time::timeout(
            Duration::from_secs(90),
            Box::pin(issue(context, req, products)),
        )
        .await
        .unwrap_or(Err(FAIL)),
        None => Err(INVALID),
    };
    let mut response = match result {
        Ok((token, collection_metadata)) => StoreLicenseTokenResponse {
            hresult: 0,
            token,
            collection_metadata,
        },
        Err(hresult) => {
            tracing::warn!(hresult, "Store license token request failed");
            StoreLicenseTokenResponse {
                hresult,
                token: String::new(),
                collection_metadata: None,
            }
        }
    };
    serialize_fitting_bridge_frame(&mut response)
}

async fn issue(
    context: &SimpleContext,
    request: StoreLicenseTokenRequest,
    requested_products: Vec<(String, Option<String>)>,
) -> Result<(String, Option<StoreCollectionMetadata>), u32> {
    let deadline = tokio::time::Instant::now() + COLLECTION_BUDGET;
    let include_collection_data = request.include_collection_data;
    let device = context.device_token.as_ref().ok_or(DENIED)?.clone();
    let snapshot = context
        .tokens()
        .user_token_snapshot_role(irori_msstore_api::tokens::AccountRole::License)
        .map_err(|_| DENIED)?;
    let Token::Legacy(user_sts) = snapshot.token() else {
        return Err(DENIED);
    };
    let account = snapshot.user().ok_or(DENIED)?.clone();
    // Same genuine MSA audience/client used by upstream's content licensing.
    let client_id = "{d6d5a677-0872-4ab0-9442-bb792fce85c5}";
    let device_response = irori_msstore_api::api::live::exchange_device_token(
        &context.client,
        device.clone(),
        client_id.into(),
        "www.microsoft.com".into(),
        Some(soap::PolicyReference::mbi_ssl()),
    )
    .await
    .map_err(|_| FAIL)?;
    let device_token = device_license_ticket(device_response)?;
    let user_response = irori_msstore_api::api::live::exchange_user_token(
        &context.client,
        user_sts,
        account.username,
        device,
        None,
        Some("Silent".into()),
        client_id.into(),
        &[(
            "www.microsoft.com".into(),
            Some(soap::PolicyReference::mbi_ssl()),
        )],
    )
    .await
    .map_err(|_| FAIL)?;
    let response = match user_response {
        ExchangeUserTokenOutcome::Issued(
            soap::BodyContent::RequestSecurityTokenResponseCollection(collection),
        ) => collection
            .security_tokens
            .into_iter()
            .find(|r| user_ticket_type(&r.token_type))
            .ok_or(FAIL)?,
        ExchangeUserTokenOutcome::Issued(soap::BodyContent::RequestSecurityTokenResponse(
            response,
        )) => *response,
        _ => return Err(DENIED),
    };
    if !user_ticket_type(&response.token_type) {
        return Err(FAIL);
    }
    let Token::Compact(user_token) = Token::try_from(response).map_err(|_| FAIL)? else {
        return Err(FAIL);
    };
    let user_token = irori_msstore_api::models::secrets::licensing_ticket(user_token);
    let puid = account.puid;
    context
        .tokens()
        .validate_user_token_snapshot(&snapshot)
        .map_err(|_| DENIED)?;
    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    if remaining.is_zero() {
        return Err(FAIL);
    }
    let response = context
        .client
        .post("https://licensing.mp.microsoft.com/v8.0/licenseToken")
        .timeout(remaining.min(LICENSE_TIMEOUT))
        .header("from", "XboxLicenseManager")
        .header("Authorization", &device_token)
        .header("User-Agent", "XboxGameRuntime")
        .json(&license_request(
            request,
            vec![LicenseUserIdentity {
                identity_type: "Msa".into(),
                identity_value: user_token.clone(),
                local_ticket_reference: puid.clone(),
            }],
        ))
        .send()
        .await
        .map_err(|_| FAIL)?;
    if !response.status().is_success() {
        return Err(if matches!(response.status().as_u16(), 401 | 403) {
            DENIED
        } else {
            FAIL
        });
    }
    let body =
        read_bounded_body(response, LICENSE_MAX_BYTES, LICENSE_TIMEOUT, deadline, FAIL).await?;
    let response: LicenseTokenResponse = serde_json::from_slice(&body).map_err(|_| FAIL)?;
    if response.license_token.is_empty() || response.license_token.len() > 48000 {
        return Err(FAIL);
    }
    context
        .tokens()
        .validate_user_token_snapshot(&snapshot)
        .map_err(|_| DENIED)?;
    let collection_metadata = if include_collection_data {
        let query = Box::pin(sdk_query(
            &context.client,
            COLLECTION_URL,
            &device_token,
            &user_token,
            &puid,
            &requested_products,
            deadline,
            Utc::now().timestamp(),
        ))
        .await;
        context
            .tokens()
            .validate_user_token_snapshot(&snapshot)
            .map_err(|_| DENIED)?;
        match query {
            Ok(items) if !items.is_empty() => Some(StoreCollectionMetadata { items }),
            Ok(_) => None,
            Err(hresult) => {
                tracing::warn!(hresult, "Store collection metadata request failed");
                None
            }
        }
    } else {
        None
    };
    Ok((response.license_token, collection_metadata))
}

fn user_ticket_type(token_type: &str) -> bool {
    matches!(
        token_type,
        "urn:passport:compact" | "urn:passport:delegationcompact"
    )
}

#[cfg(test)]
mod tests;
