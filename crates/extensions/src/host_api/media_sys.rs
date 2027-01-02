//! Mediated `host.auth.{web_login,oauth,open_browser}`, `host.system.hardware`,
//! and `host.images.{palette,render}` capabilities.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail, ensure};
use base64::Engine as _;
use futures::future::BoxFuture;
use image::GenericImageView as _;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::files::{FileHandleStore, MAX_HANDLE_READ_BYTES};
use super::http::validate_mediated_url;
use super::http_ext::HttpBroker;

pub const MAX_IMAGE_DIM: u32 = 8_192;
pub const MAX_RENDER_PNG_BYTES: usize = 4 * 1024 * 1024;
const MAX_RENDER_LAYERS: usize = 16;

pub type OAuthCallbackHook =
    Arc<dyn Fn(String, String, String) -> BoxFuture<'static, Result<Value>> + Send + Sync>;
pub type BrowserOpenHook = Arc<dyn Fn(&str) -> Result<()> + Send + Sync>;
pub type EmulatorsProvider = Arc<dyn Fn() -> Vec<Value> + Send + Sync>;

pub(crate) fn generate_pkce_pair() -> (String, String) {
    let raw = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let challenge =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(raw.as_bytes()));
    (raw, challenge)
}

/// Seal captured web-login credentials into `HttpBroker` (`session_for`) and/or
/// `SecretsStore` (`secret_key`). Raw captured session values are never returned to JS.
pub(crate) fn seal_web_login_capture(
    wk: &crate::ext_host::WorkerKey,
    allowed_hosts: &[String],
    secrets: &super::SecretsStore,
    http_broker: &HttpBroker,
    session_for: Option<&str>,
    secret_key: Option<&str>,
    captured: &str,
) -> Result<Value> {
    ensure!(
        session_for.is_some() || secret_key.is_some(),
        "web_login requires 'session_for' or 'secret_key'"
    );
    let mut sealed_cookies = 0usize;
    if let Some(host_raw) = session_for {
        let host = host_raw.trim().to_ascii_lowercase();
        let allowed = allowed_hosts.iter().any(|h| {
            url::Url::parse(h)
                .ok()
                .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
                .is_some_and(|h2| h2 == host)
        });
        ensure!(
            allowed,
            "session_for host '{host}' is not in permissions.hosts"
        );
        let trimmed = captured.trim();
        let pairs: BTreeMap<String, String> = if trimmed.starts_with('{')
            && let Ok(map) = serde_json::from_str(trimmed)
        {
            map
        } else {
            trimmed
                .split([';', '\n'])
                .filter_map(|p| p.split_once('='))
                .map(|(k, v)| (k.trim(), v.trim()))
                .filter(|(k, _)| {
                    !k.is_empty()
                        && !k.eq_ignore_ascii_case("path")
                        && !k.eq_ignore_ascii_case("domain")
                })
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect()
        };
        ensure!(
            !pairs.is_empty(),
            "captured web_login payload contained no cookies"
        );
        sealed_cookies = http_broker.seal_cookies(wk, &host, pairs)?;
    }
    if let Some(sk) = secret_key {
        secrets.set(wk, sk, captured)?;
    }
    Ok(json!({ "ok": true, "sealed": true, "cookies_sealed": sealed_cookies }))
}

pub(crate) async fn dispatch_auth_op(
    ctx: &crate::ext_host::ReverseRpcContext,
    offline: bool,
    cache_dir: &Path,
    (secrets, http_broker): (&super::SecretsStore, &HttpBroker),
    (browser_hook, oauth_hook): (Option<&BrowserOpenHook>, Option<OAuthCallbackHook>),
    (method, params): (&str, &Value),
) -> Result<Value> {
    let (wk, allowed_hosts) = (&ctx.key, &ctx.manifest.permissions.hosts);
    let s = |k: &str| params.get(k).and_then(Value::as_str);
    let raw_url = s("url").context("missing 'url'")?;
    match method {
        "host.auth.open_browser" => {
            let parsed = validate_mediated_url(allowed_hosts, offline, raw_url)?;
            match browser_hook {
                Some(f) => f(parsed.as_str())?,
                None => open::that_detached(parsed.as_str()).context("open system browser")?,
            }
            Ok(json!({ "opened": true }))
        }
        "host.auth.oauth" => {
            let mut auth_url = validate_mediated_url(allowed_hosts, offline, raw_url)?;
            let (verifier, challenge) = generate_pkce_pair();
            let state = uuid::Uuid::new_v4().simple().to_string();
            let redirect = s("redirect_uri")
                .unwrap_or("http://127.0.0.1/callback")
                .to_owned();
            auth_url
                .query_pairs_mut()
                .append_pair("code_challenge", &challenge)
                .append_pair("code_challenge_method", "S256")
                .append_pair("state", &state);
            let mut res = oauth_hook.context("OAuth callback handler unavailable")?(
                wk.ext_id.clone(),
                auth_url.to_string(),
                redirect,
            )
            .await?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("code_verifier".into(), Value::String(verifier));
                obj.insert("state".into(), Value::String(state));
            }
            Ok(res)
        }
        "host.auth.web_login" => {
            let (session_for, secret_key) = (s("session_for"), s("secret_key"));
            ensure!(
                session_for.is_some() || secret_key.is_some(),
                "web_login requires 'session_for' or 'secret_key'"
            );
            let (hosts, cap_url) =
                crate::sign_in::validate_extension_sign_in_url(raw_url, allowed_hosts)?;
            let req = crate::sign_in::ExtensionAuthRequest {
                url: raw_url.to_owned(),
                capture: s("capture").context("missing 'capture'")?.to_owned(),
                capture_url: s("capture_url").map(str::to_owned).unwrap_or(cap_url),
                allow_hosts: hosts,
                title: s("title").map(str::to_owned),
                hint: s("hint").map(str::to_owned),
            };
            let res = crate::sign_in::run_extension_auth(cache_dir, &req, None).await?;
            seal_web_login_capture(
                wk,
                allowed_hosts,
                secrets,
                http_broker,
                session_for,
                secret_key,
                &res.captured,
            )
        }
        _ => bail!("unknown auth method '{method}'"),
    }
}

pub(crate) fn system_hardware_summary() -> Value {
    let (brand, cores, ram_gib) = match sysinfo::System::new() {
        Ok(mut sys) => {
            sys.refresh_cpu_all();
            sys.refresh_memory();
            let b = sys
                .cpus()
                .first()
                .map(|c| c.brand().trim().to_owned())
                .unwrap_or_default();
            let g = (sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0)).round() as u64;
            (b, sys.cpus().len(), g)
        }
        Err(_) => (String::new(), 0, 0),
    };
    json!({ "os": std::env::consts::OS, "arch": std::env::consts::ARCH, "cpu_brand": brand, "logical_cores": cores, "ram_gib": ram_gib })
}

pub fn image_magic_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if bytes.len() >= 12
        && bytes.get(0..4) == Some(b"RIFF")
        && bytes.get(8..12) == Some(b"WEBP")
    {
        Some("webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else {
        None
    }
}

pub fn validate_image_bytes(bytes: &[u8]) -> Result<&'static str> {
    let ext = image_magic_ext(bytes).context("unsupported image format")?;
    let (w, h) = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()?
        .into_dimensions()?;
    ensure!(
        w > 0 && h > 0 && w <= MAX_IMAGE_DIM && h <= MAX_IMAGE_DIM,
        "image > {MAX_IMAGE_DIM}px"
    );
    Ok(ext)
}

fn load_bounded_image(
    files: &FileHandleStore,
    ext_id: &str,
    h: Option<&str>,
    rel: Option<&str>,
    asset: Option<&str>,
) -> Result<image::DynamicImage> {
    let bytes = if let Some(h) = h {
        files.read_file_bounded(ext_id, h, rel, 8 * 1024 * 1024)?
    } else if let Some(a) = asset {
        files.read_asset_bytes(ext_id, a, MAX_HANDLE_READ_BYTES as u64)?
    } else {
        bail!("image input requires handle or asset");
    };
    validate_image_bytes(&bytes)?;
    image::load_from_memory(&bytes).context("decode image")
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RenderLayer {
    handle: Option<String>,
    rel: Option<String>,
    asset: Option<String>,
    x: i64,
    y: i64,
    width: Option<u32>,
    height: Option<u32>,
}

pub(crate) fn dispatch_image_op(
    files: &FileHandleStore,
    ext_id: &str,
    method: &str,
    p: &Value,
) -> Result<Value> {
    match method {
        "host.images.palette" => {
            let img = load_bounded_image(
                files,
                ext_id,
                p.get("handle").and_then(Value::as_str),
                p.get("rel").and_then(Value::as_str),
                p.get("asset").and_then(Value::as_str),
            )?;
            let max_colors = p
                .get("count")
                .and_then(Value::as_u64)
                .unwrap_or(5)
                .clamp(1, 12) as usize;
            let mut hist: BTreeMap<(u8, u8, u8), usize> = BTreeMap::new();
            for px in img.thumbnail(64, 64).to_rgba8().pixels() {
                if px[3] >= 128 {
                    *hist
                        .entry((px[0] & 0xf0, px[1] & 0xf0, px[2] & 0xf0))
                        .or_insert(0) += 1;
                }
            }
            let mut buckets: Vec<_> = hist.into_iter().collect();
            buckets.sort_by_key(|b| std::cmp::Reverse(b.1));
            let colors: Vec<String> = buckets
                .into_iter()
                .take(max_colors)
                .map(|((r, g, b), _)| format!("#{r:02x}{g:02x}{b:02x}"))
                .collect();
            let (w, h) = img.dimensions();
            Ok(json!({ "width": w, "height": h, "colors": colors }))
        }
        "host.images.render" => {
            let w = p
                .get("width")
                .and_then(Value::as_u64)
                .context("missing width")? as u32;
            let h = p
                .get("height")
                .and_then(Value::as_u64)
                .context("missing height")? as u32;
            ensure!(
                (1..=2048).contains(&w) && (1..=2048).contains(&h),
                "render canvas must be 1..=2048"
            );
            let layers: Vec<RenderLayer> =
                serde_json::from_value(p.get("layers").cloned().unwrap_or(json!([])))?;
            ensure!(
                layers.len() <= MAX_RENDER_LAYERS,
                "render accepts at most {MAX_RENDER_LAYERS} layers"
            );
            let mut canvas = image::RgbaImage::new(w, h);
            for l in layers {
                let mut img = load_bounded_image(
                    files,
                    ext_id,
                    l.handle.as_deref(),
                    l.rel.as_deref(),
                    l.asset.as_deref(),
                )?;
                if let (Some(lw), Some(lh)) = (l.width, l.height) {
                    ensure!(
                        (1..=2048).contains(&lw) && (1..=2048).contains(&lh),
                        "invalid layer dimensions"
                    );
                    img = img.resize_exact(lw, lh, image::imageops::FilterType::Triangle);
                }
                image::imageops::overlay(&mut canvas, &img.to_rgba8(), l.x, l.y);
            }
            let mut png = Vec::new();
            image::DynamicImage::ImageRgba8(canvas)
                .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)?;
            ensure!(
                png.len() <= MAX_RENDER_PNG_BYTES,
                "rendered PNG exceeds 4 MiB"
            );
            Ok(
                json!({ "width": w, "height": h, "bytes": png.len(), "base64": base64::engine::general_purpose::STANDARD.encode(&png) }),
            )
        }
        _ => bail!("unknown images method '{method}'"),
    }
}
