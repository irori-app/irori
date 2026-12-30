//! GOG user wishlist lookup via `embed.gog.com/user/wishlist.json`.

use anyhow::{Context as _, Result};

use crate::auth::Auth;

pub(crate) async fn fetch_ids(auth: &Auth) -> Result<Vec<String>> {
    let creds = auth.credentials().await?;
    let resp: serde_json::Value = irori_core_io::http::client()
        .get("https://embed.gog.com/user/wishlist.json")
        .bearer_auth(&creds.access_token)
        .timeout(std::time::Duration::from_secs(12))
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("GOG wishlist request failed: {}", e.without_url()))?
        .error_for_status()
        .map_err(|e| anyhow::anyhow!("GOG wishlist refused: {}", e.without_url()))?
        .json()
        .await
        .context("parsing GOG wishlist JSON")?;
    let mut ids: Vec<String> = resp
        .get("wishlist")
        .and_then(|v| v.as_object())
        .map(|m| {
            m.iter()
                .filter(|(_, on)| on.as_bool().unwrap_or(false))
                .map(|(id, _)| id.clone())
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    Ok(ids)
}
