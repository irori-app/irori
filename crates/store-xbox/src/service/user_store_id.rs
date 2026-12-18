//! Microsoft Store User Store ID keys (collections and purchase), minted by
//! Microsoft from the publisher's service ticket and the signed-in Xbox
//! account. Irori forwards that exchange; it never generates a key itself.
use crate::service::context::SimpleContext;
use crate::service::http::read_bounded_body;
use irori_msstore_api::api::xbox::SessionError;
use irori_msstore_api::models::secrets::Token;
use irori_msstore_api::models::xgameruntime::xuser::{
    StoreUserStoreIdKind, StoreUserStoreIdRequest, StoreUserStoreIdResponse,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const FAIL: u32 = 0x8000_4005;
const INVALID: u32 = 0x8007_0057;
const DENIED: u32 = 0x8007_0005;

const COLLECTIONS_URL: &str = "https://collections.mp.microsoft.com/v7.0/beneficiaries/me/keys";
const PURCHASE_URL: &str = "https://purchase.mp.microsoft.com/v7.0/users/me/keys";
const COLLECTIONS_RELYING_PARTY: &str = "http://licensing.xboxlive.com";
const PURCHASE_RELYING_PARTY: &str = "http://mp.microsoft.com/";

const MAX_TICKET_BYTES: usize = 32 * 1024;
const MAX_PUBLISHER_USER_BYTES: usize = 512;
const MAX_KEY_BYTES: usize = 32 * 1024;
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(45);
const TOTAL_BUDGET: Duration = Duration::from_secs(85);

/// The Microsoft endpoint and the Xbox relying party that authorizes it.
fn endpoint(kind: StoreUserStoreIdKind) -> (&'static str, &'static str) {
    match kind {
        StoreUserStoreIdKind::Collections => (COLLECTIONS_URL, COLLECTIONS_RELYING_PARTY),
        StoreUserStoreIdKind::Purchase => (PURCHASE_URL, PURCHASE_RELYING_PARTY),
    }
}

fn valid(request: &StoreUserStoreIdRequest) -> bool {
    !request.service_ticket.is_empty()
        && request.service_ticket.len() <= MAX_TICKET_BYTES
        && request.publisher_user_id.len() <= MAX_PUBLISHER_USER_BYTES
        && !request.service_ticket.chars().any(char::is_control)
        && !request.publisher_user_id.chars().any(char::is_control)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeyRequest<'a> {
    service_ticket: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    publisher_user_id: &'a str,
}

#[derive(Deserialize)]
struct KeyResponse {
    key: String,
}

/// A key is an opaque Microsoft-signed JWT. Accept only a bounded, printable,
/// non-empty value: a malformed or empty answer is never success.
fn normalize_key(bytes: &[u8]) -> Result<String, u32> {
    let response: KeyResponse = serde_json::from_slice(bytes).map_err(|_| FAIL)?;
    if response.key.is_empty()
        || response.key.len() > MAX_KEY_BYTES
        || response.key.chars().any(char::is_control)
    {
        return Err(FAIL);
    }
    Ok(response.key)
}

/// Serialize `response` once, returning a `FAIL` error reply when the XML
/// frame would exceed the `u16::MAX` bridge ceiling.
fn serialize_fitting_bridge_frame(
    response: &StoreUserStoreIdResponse,
) -> Result<Vec<u8>, quick_xml::SeError> {
    let xml = quick_xml::se::to_string(response)?;
    if xml.len() <= u16::MAX as usize {
        return Ok(xml.into_bytes());
    }
    tracing::warn!("User Store ID response exceeded bridge frame limit");
    quick_xml::se::to_string(&StoreUserStoreIdResponse {
        hresult: FAIL,
        key: String::new(),
    })
    .map(String::into_bytes)
}

pub async fn handle_xml(
    context: &SimpleContext,
    body: &[u8],
) -> Result<Vec<u8>, quick_xml::SeError> {
    let request = std::str::from_utf8(body)
        .ok()
        .and_then(|text| quick_xml::de::from_str::<StoreUserStoreIdRequest>(text).ok());
    let result = match request {
        Some(req) if valid(&req) => {
            tokio::time::timeout(Duration::from_secs(90), Box::pin(issue(context, req)))
                .await
                .unwrap_or(Err(FAIL))
        }
        _ => Err(INVALID),
    };
    let response = match result {
        Ok(key) => StoreUserStoreIdResponse { hresult: 0, key },
        Err(hresult) => {
            tracing::warn!(hresult, "User Store ID request failed");
            StoreUserStoreIdResponse {
                hresult,
                key: String::new(),
            }
        }
    };
    serialize_fitting_bridge_frame(&response)
}

async fn issue(context: &SimpleContext, request: StoreUserStoreIdRequest) -> Result<String, u32> {
    let deadline = tokio::time::Instant::now() + TOTAL_BUDGET;
    let (url, relying_party) = endpoint(request.key_type);
    let device = context.device_token.clone().ok_or(DENIED)?;
    let snapshot = context
        .tokens()
        .user_token_snapshot_role(irori_msstore_api::tokens::AccountRole::License)
        .map_err(|_| DENIED)?;
    let Token::Legacy(user) = snapshot.token() else {
        return Err(DENIED);
    };
    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    if remaining.is_zero() {
        return Err(FAIL);
    }
    let xsts = match tokio::time::timeout(
        remaining.min(Duration::from_secs(60)),
        Box::pin(irori_msstore_api::api::xbox::run(
            &context.client,
            device,
            user,
            relying_party,
        )),
    )
    .await
    {
        Ok(Ok(xsts)) => xsts,
        Ok(Err(SessionError::Refused)) => return Err(DENIED),
        _ => return Err(FAIL),
    };
    context
        .tokens()
        .validate_user_token_snapshot(&snapshot)
        .map_err(|_| DENIED)?;
    let authorization =
        irori_msstore_api::api::xbox::get_xsts_auth_header(xsts).map_err(|_| FAIL)?;
    let key = Box::pin(request_key(
        &context.client,
        url,
        &authorization,
        &request.service_ticket,
        &request.publisher_user_id,
        deadline,
    ))
    .await?;
    context
        .tokens()
        .validate_user_token_snapshot(&snapshot)
        .map_err(|_| DENIED)?;
    Ok(key)
}

async fn request_key(
    client: &reqwest::Client,
    url: &str,
    authorization: &str,
    service_ticket: &str,
    publisher_user_id: &str,
    deadline: tokio::time::Instant,
) -> Result<String, u32> {
    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    if remaining.is_zero() {
        return Err(FAIL);
    }
    let response = client
        .post(url)
        .timeout(remaining.min(REQUEST_TIMEOUT))
        .header("Authorization", authorization)
        .header("User-Agent", "XboxGameRuntime")
        .json(&KeyRequest {
            service_ticket,
            publisher_user_id,
        })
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
        MAX_RESPONSE_BYTES,
        REQUEST_TIMEOUT,
        deadline,
        FAIL,
    )
    .await?;
    normalize_key(&bytes)
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "offline unit test HTTP client")]
mod tests {
    use super::*;
    use irori_depot::test_server::{Resp, TestServer};
    use irori_msstore_api::models::secrets::LegacyToken;
    use irori_msstore_api::tokens::TokenManager;
    use std::sync::Arc;

    fn request(ticket: &str, publisher: &str) -> StoreUserStoreIdRequest {
        StoreUserStoreIdRequest {
            key_type: StoreUserStoreIdKind::Collections,
            service_ticket: ticket.into(),
            publisher_user_id: publisher.into(),
        }
    }

    fn test_context() -> SimpleContext {
        let device = LegacyToken {
            key_name: None,
            token: "synthetic-device".into(),
            binary_secret: None,
            tpm_key: None,
            lifetime: irori_msstore_api::models::soap::Timestamp {
                id: None,
                created: "2026-01-01T00:00:00Z".into(),
                expires: "2099-01-01T00:00:00Z".into(),
            },
        };
        SimpleContext::new(device, Arc::new(TokenManager::with_memory()))
    }

    #[test]
    fn key_types_map_to_their_services() {
        assert_eq!(
            endpoint(StoreUserStoreIdKind::Collections),
            (COLLECTIONS_URL, COLLECTIONS_RELYING_PARTY)
        );
        assert_eq!(
            endpoint(StoreUserStoreIdKind::Purchase),
            (PURCHASE_URL, PURCHASE_RELYING_PARTY)
        );
    }

    #[test]
    fn requests_are_bounded_and_control_free() {
        assert!(valid(&request("ticket", "")));
        assert!(!valid(&request("", "")));
        assert!(!valid(&request("tik\0et", "")));
        assert!(!valid(&request("ticket", "pub\nuser")));
        assert!(!valid(&request(&"a".repeat(MAX_TICKET_BYTES + 1), "")));
        assert!(!valid(&request(
            "ticket",
            &"p".repeat(MAX_PUBLISHER_USER_BYTES + 1)
        )));
    }

    #[test]
    fn keys_are_opaque_bounded_and_never_empty() {
        assert_eq!(normalize_key(br#"{"key":"a.b.c"}"#).as_deref(), Ok("a.b.c"));
        assert_eq!(normalize_key(br#"{"key":""}"#), Err(FAIL));
        assert_eq!(normalize_key(br#"{"Key":"wrong-case"}"#), Err(FAIL));
        assert_eq!(normalize_key(br#"{"key":"a\u0000b"}"#), Err(FAIL));
        assert_eq!(normalize_key(br#"not json"#), Err(FAIL));
        let large = format!(r#"{{"key":"{}"}}"#, "a".repeat(MAX_KEY_BYTES + 1));
        assert_eq!(normalize_key(large.as_bytes()), Err(FAIL));
    }

    #[test]
    fn oversized_escaped_xml_response_falls_back_to_fail_before_framing() {
        let ok_response = StoreUserStoreIdResponse {
            hresult: 0,
            key: "a.b.c".into(),
        };
        let ok_xml = serialize_fitting_bridge_frame(&ok_response).unwrap();
        let parsed_ok: StoreUserStoreIdResponse =
            quick_xml::de::from_str(&String::from_utf8(ok_xml).unwrap()).unwrap();
        assert_eq!(parsed_ok.hresult, 0);
        assert_eq!(parsed_ok.key, "a.b.c");

        let expanded = StoreUserStoreIdResponse {
            hresult: 0,
            key: "&".repeat(20_000),
        };
        let fail_xml = serialize_fitting_bridge_frame(&expanded).unwrap();
        assert!(fail_xml.len() <= u16::MAX as usize);
        let parsed_fail: StoreUserStoreIdResponse =
            quick_xml::de::from_str(&String::from_utf8(fail_xml).unwrap()).unwrap();
        assert_eq!(parsed_fail.hresult, FAIL);
        assert!(parsed_fail.key.is_empty());
    }

    #[tokio::test]
    async fn handle_rejects_malformed_or_invalid_inputs_before_network() {
        let context = test_context();
        for body in [
            &b"\xff\xfe"[..],
            b"<Wrong/>",
            b"<StoreUserStoreIdRequest><KeyType>Other</KeyType><ServiceTicket>t</ServiceTicket></StoreUserStoreIdRequest>",
            b"<StoreUserStoreIdRequest><KeyType>Collections</KeyType><ServiceTicket></ServiceTicket></StoreUserStoreIdRequest>",
        ] {
            let xml = handle_xml(&context, body).await.unwrap();
            let reply: StoreUserStoreIdResponse =
                quick_xml::de::from_str(&String::from_utf8(xml).unwrap()).unwrap();
            assert_eq!(reply.hresult, INVALID);
            assert!(reply.key.is_empty());
        }
    }

    #[tokio::test]
    async fn key_requests_forward_the_store_authorization_and_bound_the_answer() {
        let server =
            TestServer::start(|_| Resp::json(serde_json::json!({"key": "synthetic.key.value"})));
        let deadline = tokio::time::Instant::now() + TOTAL_BUDGET;
        let key = request_key(
            &reqwest::Client::new(),
            &server.url("/v7.0/beneficiaries/me/keys"),
            "XBL3.0 x=user;synthetic",
            "synthetic-ticket",
            "publisher",
            deadline,
        )
        .await;
        assert_eq!(key, Ok("synthetic.key.value".into()));
        let key_no_pub = request_key(
            &reqwest::Client::new(),
            &server.url("/v7.0/beneficiaries/me/keys"),
            "XBL3.0 x=user;synthetic",
            "synthetic-ticket",
            "",
            deadline,
        )
        .await;
        assert_eq!(key_no_pub, Ok("synthetic.key.value".into()));
        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].path, "/v7.0/beneficiaries/me/keys");
        assert_eq!(
            requests[0].header("authorization"),
            Some("XBL3.0 x=user;synthetic")
        );
        let body = String::from_utf8_lossy(&requests[0].body);
        assert!(body.contains("\"serviceTicket\":\"synthetic-ticket\""));
        assert!(body.contains("\"publisherUserId\":\"publisher\""));
        let body_no_pub = String::from_utf8_lossy(&requests[1].body);
        assert!(body_no_pub.contains("\"serviceTicket\":\"synthetic-ticket\""));
        assert!(!body_no_pub.contains("publisherUserId"));
    }

    #[tokio::test]
    async fn key_request_fails_closed_when_budget_is_exhausted() {
        let server =
            TestServer::start(|_| Resp::json(serde_json::json!({"key": "synthetic.key.value"})));
        let result = request_key(
            &reqwest::Client::new(),
            &server.url("/keys"),
            "XBL3.0 x=user;t",
            "ticket",
            "",
            tokio::time::Instant::now(),
        )
        .await;
        assert_eq!(result, Err(FAIL));
        assert!(server.requests().is_empty());
    }

    #[tokio::test]
    async fn key_request_failures_are_single_shot_and_not_normalized() {
        let deadline = tokio::time::Instant::now() + TOTAL_BUDGET;
        for status in [401u16, 403, 500] {
            let server = TestServer::start(move |_| Resp::status(status));
            let result = request_key(
                &reqwest::Client::new(),
                &server.url("/keys"),
                "XBL3.0 x=user;t",
                "ticket",
                "",
                deadline,
            )
            .await;
            assert_eq!(
                result,
                Err(if matches!(status, 401 | 403) {
                    DENIED
                } else {
                    FAIL
                })
            );
            assert_eq!(server.requests().len(), 1);
        }
    }

    #[tokio::test]
    async fn oversized_key_responses_are_rejected() {
        let server = TestServer::start(|_| Resp {
            status: 200,
            body: vec![b'a'; MAX_RESPONSE_BYTES + 1],
            ..Default::default()
        });
        let result = request_key(
            &reqwest::Client::new(),
            &server.url("/keys"),
            "XBL3.0 x=user;t",
            "ticket",
            "",
            tokio::time::Instant::now() + TOTAL_BUDGET,
        )
        .await;
        assert_eq!(result, Err(FAIL));
    }
}
