//! Read-only Xbox Achievements V2. Never emits achievement progress or unlock writes.
use super::profile::{bounded, xbox_session_identity};
use crate::tokens::TokenManager;
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};

const DEFAULT_LOCALE: &str = "en-US";

/// Normalize and validate a BCP-47 language tag (e.g. `pt_BR`, `en-US`,
/// `zh-Hant`) for the Xbox Achievements `Accept-Language` header, falling back
/// to `"en-US"` on empty or invalid input.
pub fn parse_locale(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 35 || trimmed.chars().any(char::is_control) {
        return DEFAULT_LOCALE.to_owned();
    }
    let base = trimmed.split(['.', '@']).next().unwrap_or("");
    let parts: Vec<&str> = base.split(['-', '_']).filter(|s| !s.is_empty()).collect();
    let Some(&lang) = parts.first() else {
        return DEFAULT_LOCALE.to_owned();
    };
    if !(2..=3).contains(&lang.len()) || !lang.bytes().all(|b| b.is_ascii_alphabetic()) {
        return DEFAULT_LOCALE.to_owned();
    }
    let mut normalized = lang.to_ascii_lowercase();
    for part in parts.iter().skip(1) {
        if !part.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return DEFAULT_LOCALE.to_owned();
        }
        normalized.push('-');
        if part.len() == 4 && part.bytes().all(|b| b.is_ascii_alphabetic()) {
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                normalized.push(first.to_ascii_uppercase());
                for c in chars {
                    normalized.push(c.to_ascii_lowercase());
                }
            }
        } else if (part.len() == 2 && part.bytes().all(|b| b.is_ascii_alphabetic()))
            || (part.len() == 3 && part.bytes().all(|b| b.is_ascii_digit()))
        {
            normalized.push_str(&part.to_ascii_uppercase());
        } else if (5..=8).contains(&part.len()) {
            normalized.push_str(&part.to_ascii_lowercase());
        } else {
            return DEFAULT_LOCALE.to_owned();
        }
    }
    normalized
}

fn valid_xuid(value: &str) -> Option<&str> {
    (!value.is_empty()
        && value.len() <= 20
        && value.bytes().all(|c| c.is_ascii_digit())
        && value.parse::<u64>().is_ok_and(|n| n > 0))
    .then_some(value)
}

fn short(value: &Value, limit: usize) -> Option<String> {
    let s = value.as_str()?;
    if s.chars()
        .any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
    {
        return None;
    }
    let mut result = String::new();
    let mut length = 0;
    for c in s.chars() {
        length += c.len_utf16();
        if length > limit {
            break;
        }
        result.push(c);
    }
    Some(result)
}
fn scid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
fn title_matches(value: &Value, title: u32) -> bool {
    value.as_u64() == Some(u64::from(title)) || value.as_str() == Some(title.to_string().as_str())
}
fn safe_icon(value: &Value) -> Option<String> {
    let raw = value.as_str()?;
    if raw.len() > 2048 {
        return None;
    }
    let url = reqwest::Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    if ![
        "images-eds-ssl.xboxlive.com",
        "images-eds.xboxlive.com",
        "store-images.s-microsoft.com",
    ]
    .contains(&url.host_str()?)
    {
        return None;
    }
    Some(url.to_string())
}
fn number(value: &Value) -> Option<f64> {
    let s = value.as_str()?;
    if s.is_empty() || s.len() > 32 || !s.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        return None;
    }
    s.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0)
}

fn achievement(value: &Value, title_id: u32) -> Result<Value, &'static str> {
    let id = short(&value["id"], 128)
        .filter(|s| !s.is_empty())
        .ok_or("achievement-id")?;
    let service = value["serviceConfigId"]
        .as_str()
        .filter(|s| scid(s))
        .ok_or("achievement-service")?;
    if !value["titleAssociations"]
        .as_array()
        .ok_or("achievement-titles")?
        .iter()
        .any(|v| title_matches(&v["id"], title_id))
    {
        return Err("achievement-title");
    }
    if value["achievementType"].as_str() != Some("Persistent") {
        return Err("achievement-type");
    }
    let revoked = value["isRevoked"].as_bool().ok_or("achievement-revoked")?;
    let secret = value["isSecret"].as_bool().ok_or("achievement-secret")?;
    let state = match value["progressState"].as_str() {
        Some("Achieved") if !revoked => "unlocked",
        Some("Achieved") | Some("NotStarted") => "locked",
        Some("InProgress") => {
            if revoked {
                "locked"
            } else {
                "in-progress"
            }
        }
        _ => return Err("achievement-state"),
    };
    let name = short(&value["name"], 256)
        .filter(|s| !s.is_empty())
        .ok_or("achievement-name")?;
    let description = short(
        &value[if state == "unlocked" {
            "description"
        } else {
            "lockedDescription"
        }],
        1500,
    )
    .ok_or("achievement-description")?;
    let mut score = None;
    for reward in value["rewards"].as_array().ok_or("achievement-rewards")? {
        if reward["type"].as_str() != Some("Gamerscore") {
            continue;
        }
        let n = reward["value"]
            .as_str()
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|n| *n <= 10_000)
            .ok_or("achievement-score")?;
        if score.is_some_and(|old| old != n) {
            return Err("achievement-score-conflict");
        }
        score = Some(n);
    }
    let date = if state == "unlocked" {
        short(&value["progression"]["timeUnlocked"], 40).filter(|s| {
            s.len() >= 20
                && s.is_ascii()
                && s.as_bytes().get(4) == Some(&b'-')
                && s.as_bytes().get(10) == Some(&b'T')
        })
    } else {
        None
    };
    let progress = if state != "unlocked" && !revoked {
        value["progression"]["requirements"]
            .as_array()
            .filter(|v| v.len() == 1)
            .and_then(|v| {
                let current = number(&v[0]["current"])?;
                let target = number(&v[0]["target"])?;
                (target > 0.0 && current <= target).then_some(current / target * 100.0)
            })
    } else {
        None
    };
    let icon = value["mediaAssets"].as_array().and_then(|v| {
        v.iter()
            .take(20)
            .filter(|asset| asset["type"].as_str() == Some("Icon"))
            .find_map(|asset| safe_icon(&asset["url"]))
    });
    Ok(
        json!({"id":format!("{}:{id}",service.to_ascii_lowercase()),"name":name,"description":description,
        "state":state,"secret":secret,"revoked":revoked,"gamerscore":score,"unlockedAt":date,"iconUrl":icon,"progress":progress}),
    )
}

fn page(value: &Value, title: u32) -> Result<(Vec<Value>, Option<String>, bool), &'static str> {
    let rows = value["achievements"]
        .as_array()
        .filter(|v| v.len() <= 500)
        .ok_or("achievements-shape")?;
    let paging = value["pagingInfo"]
        .as_object()
        .ok_or("achievements-paging")?;
    let token = match paging.get("continuationToken") {
        Some(Value::Null) => None,
        Some(Value::String(s))
            if !s.is_empty() && s.len() <= 4096 && !s.chars().any(char::is_control) =>
        {
            Some(s.clone())
        }
        _ => return Err("achievements-token"),
    };
    let mut items = Vec::new();
    let mut partial = false;
    for row in rows {
        // A response for another title must never become a valid partial list.
        if !row["titleAssociations"]
            .as_array()
            .is_some_and(|v| v.iter().any(|a| title_matches(&a["id"], title)))
        {
            return Err("achievement-title");
        }
        match achievement(row, title) {
            Ok(item) => items.push(item),
            Err(_) => partial = true,
        }
    }
    Ok((items, token, partial))
}

async fn lookup(tokens: &TokenManager, title: u32, locale: &str) -> Result<Value, &'static str> {
    let snapshot = tokens
        .user_token_snapshot()
        .map_err(|_| "account-changed")?;
    let (client, authorization, account, session_xuid) = xbox_session_identity(tokens).await?;
    let xuid = match session_xuid.as_deref().and_then(valid_xuid) {
        Some(xuid) => xuid.to_owned(),
        None => {
            let response = client
                .get("https://profile.xboxlive.com/users/me/profile/settings?settings=Gamertag")
                .header("Authorization", &authorization)
                .header("x-xbl-contract-version", "2")
                .send()
                .await
                .map_err(|_| "profile-request")?;
            let profile: Value = serde_json::from_slice(&bounded(response, 128 * 1024).await?)
                .map_err(|_| "profile-json")?;
            let users = profile["profileUsers"]
                .as_array()
                .filter(|v| v.len() == 1)
                .ok_or("profile-count")?;
            users[0]["id"]
                .as_str()
                .and_then(valid_xuid)
                .ok_or("profile-id")?
                .to_owned()
        }
    };
    let mut items = Vec::new();
    let mut token: Option<String> = None;
    let mut seen = HashSet::new();
    let mut ids = HashSet::new();
    let mut partial = false;
    for index in 0..10 {
        let mut url = reqwest::Url::parse(&format!(
            "https://achievements.xboxlive.com/users/xuid({xuid})/achievements"
        ))
        .map_err(|_| "request-url")?;
        url.query_pairs_mut()
            .append_pair("titleId", &title.to_string())
            .append_pair("types", "Persistent")
            .append_pair("maxItems", "100");
        if let Some(ref next) = token {
            url.query_pairs_mut().append_pair("continuationToken", next);
        }
        let response = client
            .get(url)
            .header("Authorization", &authorization)
            .header("x-xbl-contract-version", "2")
            .header("Accept-Language", locale)
            .send()
            .await
            .map_err(|_| "achievements-request")?;
        let body: Value = serde_json::from_slice(&bounded(response, 2 * 1024 * 1024).await?)
            .map_err(|_| "achievements-json")?;
        let (rows, next, omitted) = page(&body, title)?;
        partial |= omitted;
        for row in rows {
            if !ids.insert(row["id"].as_str().ok_or("achievement-id")?.to_owned()) {
                return Err("achievement-duplicate");
            }
            if items.len() == 500 {
                partial = true;
                break;
            }
            items.push(row);
        }
        let Some(next) = next else {
            break;
        };
        if !seen.insert(next.clone()) {
            return Err("achievements-pagination-loop");
        }
        if items.len() == 500 || index == 9 {
            partial = true;
            break;
        }
        token = Some(next);
    }
    tokens
        .validate_user_token_snapshot(&snapshot)
        .map_err(|_| "account-changed")?;
    Ok(
        json!({"schema":1,"account":account,"titleId":title.to_string(),"items":items,"partial":partial}),
    )
}

/// The player's achievements of an Xbox title (schema 1: account, title id,
/// up to 500 items, whether the list is partial), localized to `locale`
/// (falling back to `en-US`), within 30 seconds.
pub async fn achievements(
    tokens: &TokenManager,
    title_id: u32,
    locale: &str,
) -> Result<Value, &'static str> {
    if title_id == 0 {
        return Err("invalid-title");
    }
    let locale = parse_locale(locale);
    tokio::time::timeout(Duration::from_secs(30), lookup(tokens, title_id, &locale))
        .await
        .unwrap_or(Err("achievements-timeout"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row() -> Value {
        json!({"id":"1","serviceConfigId":"11111111-1111-4111-8111-111111111111","titleAssociations":[{"id":42}],"achievementType":"Persistent","name":"First step","description":"Unlocked","lockedDescription":"Do something","progressState":"Achieved","isSecret":false,"isRevoked":false,"rewards":[{"type":"Gamerscore","value":"10"}],"progression":{"timeUnlocked":"2026-01-01T12:00:00Z"},"mediaAssets":[{"type":"Icon","url":"https://images-eds-ssl.xboxlive.com/image"}]})
    }
    #[test]
    fn reads_unlocked_and_missing_does_not_mean_zero() {
        let v = achievement(&row(), 42).unwrap();
        assert_eq!(v["state"], "unlocked");
        assert_eq!(v["gamerscore"], 10);
        assert!(v["unlockedAt"].is_string());
        let mut r = row();
        r["rewards"] = json!([]);
        assert!(achievement(&r, 42).unwrap()["gamerscore"].is_null());
        r["rewards"] = json!([{"type":"Gamerscore","value":"0"}]);
        assert_eq!(achievement(&r, 42).unwrap()["gamerscore"], 0);
    }
    #[test]
    fn revoked_and_locked_never_keep_unlock_date() {
        let mut r = row();
        r["isRevoked"] = json!(true);
        let v = achievement(&r, 42).unwrap();
        assert_eq!(v["state"], "locked");
        assert!(v["unlockedAt"].is_null());
        r["isRevoked"] = json!(false);
        r["progressState"] = json!("InProgress");
        r["isSecret"] = json!(true);
        r["progression"]["requirements"] = json!([{"current":"2","target":"5"}]);
        let v = achievement(&r, 42).unwrap();
        assert_eq!(v["progress"], 40.0);
        assert_eq!(v["description"], "Do something");
        assert_eq!(v["secret"], true);
    }
    #[test]
    fn rejects_wrong_title_bad_envelope_and_malformed_paging() {
        assert!(achievement(&row(), 43).is_err());
        assert!(page(&json!({}), 42).is_err());
        assert!(
            page(
                &json!({"achievements":[row()],"pagingInfo":{"continuationToken":"bad\n"}}),
                42
            )
            .is_err()
        );
        assert!(
            page(
                &json!({"achievements":[row()],"pagingInfo":{"continuationToken":null}}),
                43
            )
            .is_err()
        );
        let (v, next, partial) = page(
            &json!({"achievements":[],"pagingInfo":{"continuationToken":null}}),
            42,
        )
        .unwrap();
        assert!(v.is_empty());
        assert!(next.is_none());
        assert!(!partial);
    }
    #[test]
    fn icons_and_progress_are_bounded_not_guessed() {
        for url in [
            "file:///etc/passwd",
            "https://evil.test/icon",
            "https://user:secret@images-eds-ssl.xboxlive.com/a",
            "http://images-eds-ssl.xboxlive.com/a",
        ] {
            assert!(safe_icon(&json!(url)).is_none());
        }
        let mut r = row();
        r["progressState"] = json!("InProgress");
        r["progression"]["requirements"] =
            json!([{"current":"2","target":"5"},{"current":"0","target":"3"}]);
        assert!(achievement(&r, 42).unwrap()["progress"].is_null());
        r["progressState"] = json!("Unknown");
        assert!(achievement(&r, 42).is_err());
    }

    #[test]
    fn normalizes_locales_and_validates_xuids() {
        assert_eq!(parse_locale("pt_BR"), "pt-BR");
        assert_eq!(parse_locale("pt_BR.UTF-8"), "pt-BR");
        assert_eq!(parse_locale("en-us"), "en-US");
        assert_eq!(parse_locale("zh-hant"), "zh-Hant");
        assert_eq!(parse_locale("zh_Hant_TW"), "zh-Hant-TW");
        assert_eq!(parse_locale("pl-PL"), "pl-PL");
        assert_eq!(parse_locale("fr"), "fr");
        assert_eq!(parse_locale(""), "en-US");
        assert_eq!(parse_locale("bad\r\nheader"), "en-US");
        assert_eq!(parse_locale("12345"), "en-US");

        assert_eq!(valid_xuid("2533274790395904"), Some("2533274790395904"));
        assert_eq!(valid_xuid("0"), None);
        assert_eq!(valid_xuid(""), None);
        assert_eq!(valid_xuid("abc"), None);
    }
}
