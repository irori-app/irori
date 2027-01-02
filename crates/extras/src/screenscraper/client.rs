//! HTTP client for ScreenScraper API v2 (`ssuserInfos.php`, `jeuInfos.php`,
//! and atomic media downloads).
//!
//! Every `reqwest::Error` passes through `.without_url()` so `devpassword` and
//! `sspassword` query parameters can never enter logs or UI messages.

use std::path::Path;
use std::time::Duration;

use irori_core::CancellationToken;
use serde_json::Value;
use tokio::io::AsyncWriteExt as _;

use super::credentials::{SOFTNAME, dev_credentials};
use super::types::{
    DevCredentials, GameMedia, GameQuery, GameRecord, ScrapeError, UserCredentials, UserInfo,
};

const API_BASE: &str = "https://api.screenscraper.fr/api2";
const MAX_MEDIA_BYTES: u64 = 150 * 1024 * 1024;

pub struct Client {
    http: reqwest::Client,
    base: String,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub fn new() -> Self {
        Self::with_base(API_BASE)
    }

    pub fn with_base(base: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .user_agent(format!("{SOFTNAME}/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self {
            http,
            base: base.into(),
        }
    }

    fn base_params_with_dev(
        creds: &UserCredentials,
        dev: Option<&DevCredentials>,
    ) -> Result<Vec<(&'static str, String)>, ScrapeError> {
        let (devid, devpassword) = match dev {
            Some(d) => (d.dev_id.clone(), d.dev_password.clone()),
            None => dev_credentials().ok_or(ScrapeError::NotConfigured)?,
        };
        Ok(vec![
            ("devid", devid),
            ("devpassword", devpassword),
            ("softname", SOFTNAME.to_string()),
            ("output", "json".to_string()),
            ("ssid", creds.username.clone()),
            ("sspassword", creds.password.clone()),
        ])
    }

    /// Verify user credentials and retrieve thread/quota limits using the
    /// active developer credentials.
    pub async fn user_infos(&self, creds: &UserCredentials) -> Result<UserInfo, ScrapeError> {
        self.user_infos_with_dev(creds, None).await
    }

    /// Verify user credentials (and optionally explicit developer credentials)
    /// against `ssuserInfos.php` before saving them to disk.
    pub async fn user_infos_with_dev(
        &self,
        creds: &UserCredentials,
        dev: Option<&DevCredentials>,
    ) -> Result<UserInfo, ScrapeError> {
        let params = Self::base_params_with_dev(creds, dev)?;
        let resp = self
            .http
            .get(format!("{}/ssuserInfos.php", self.base))
            .query(&params)
            .send()
            .await
            .map_err(|e| ScrapeError::Http(e.without_url().to_string()))?;
        let status = resp.status();
        let code = status.as_u16();
        if code == 401 || code == 403 {
            let text = resp.text().await.unwrap_or_default();
            return Err(classify_auth_error(code, &text));
        }
        if matches!(code, 430 | 429) {
            return Err(ScrapeError::QuotaExceeded);
        }
        if !status.is_success() {
            return Err(ScrapeError::Http(format!("HTTP {code}")));
        }
        let raw = resp
            .text()
            .await
            .map_err(|e| ScrapeError::Http(e.without_url().to_string()))?;
        let body: Value =
            serde_json::from_str(&raw).map_err(|_| classify_auth_error(code, &raw))?;
        let user = body
            .pointer("/response/ssuser")
            .ok_or_else(|| classify_auth_error(code, &raw))?;
        let parse_u32 = |k: &str| {
            user.get(k)
                .and_then(|v| {
                    v.as_str()
                        .and_then(|s| s.parse().ok())
                        .or_else(|| v.as_u64().map(|n| n as u32))
                })
                .unwrap_or(0)
        };
        Ok(UserInfo {
            username: user
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or(&creds.username)
                .to_string(),
            max_threads: parse_u32("maxthreads").clamp(1, 8),
            requests_today: parse_u32("requeststoday"),
            max_requests_per_day: parse_u32("maxrequestsperday"),
        })
    }

    /// Look up game metadata and downloadable media URLs via `jeuInfos.php`.
    pub async fn game_infos(
        &self,
        creds: &UserCredentials,
        query: &GameQuery,
    ) -> Result<GameRecord, ScrapeError> {
        let mut params = Self::base_params_with_dev(creds, None)?;
        params.push(("romtype", "rom".into()));
        params.push(("romnom", query.rom_name.clone()));
        if let Some(sys) = query.system_id {
            params.push(("systemeid", sys.to_string()));
        }
        if let Some(sz) = query.rom_size {
            params.push(("romtaille", sz.to_string()));
        }
        if let Some(crc) = &query.crc {
            params.push(("crc", crc.clone()));
        }
        if let Some(md5) = &query.md5 {
            params.push(("md5", md5.clone()));
        }
        if let Some(sha1) = &query.sha1 {
            params.push(("sha1", sha1.clone()));
        }
        let body = self.lookup("jeuInfos.php", params).await?;
        let jeu = body.pointer("/response/jeu").ok_or(ScrapeError::NotFound)?;
        let mut record = parse_game(jeu);
        record.verified = matches_rom(jeu, query);
        Ok(record)
    }

    pub async fn search_games(
        &self,
        creds: &UserCredentials,
        title: &str,
        system: Option<u32>,
    ) -> Result<Vec<GameRecord>, ScrapeError> {
        let mut params = Self::base_params_with_dev(creds, None)?;
        params.push(("recherche", title.to_owned()));
        if let Some(id) = system {
            params.push(("systemeid", id.to_string()));
        }
        let body = self.lookup("jeuRecherche.php", params).await?;
        Ok(body
            .pointer("/response/jeux")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(parse_game)
            .filter(|g| system.is_none() || g.system == system)
            .collect())
    }

    pub async fn by_id(&self, creds: &UserCredentials, id: u64) -> Result<GameRecord, ScrapeError> {
        let mut params = Self::base_params_with_dev(creds, None)?;
        params.push(("gameid", id.to_string()));
        let body = self.lookup("jeuInfos.php", params).await?;
        let rec = parse_game(body.pointer("/response/jeu").ok_or(ScrapeError::NotFound)?);
        if rec.id != Some(id) {
            return Err(ScrapeError::NotFound);
        }
        Ok(rec)
    }

    async fn lookup(
        &self,
        endpoint: &str,
        params: Vec<(&str, String)>,
    ) -> Result<Value, ScrapeError> {
        let resp = self
            .http
            .get(format!("{}/{}", self.base, endpoint))
            .query(&params)
            .send()
            .await
            .map_err(|e| ScrapeError::Http(e.without_url().to_string()))?;
        let code = resp.status().as_u16();
        if code == 401 || code == 403 {
            let text = resp.text().await.unwrap_or_default();
            return Err(classify_auth_error(code, &text));
        }
        if matches!(code, 430 | 429) {
            return Err(ScrapeError::QuotaExceeded);
        }
        if code == 404 {
            return Err(ScrapeError::NotFound);
        }
        if !resp.status().is_success() {
            return Err(ScrapeError::Http(format!("HTTP {code}")));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| ScrapeError::Http(e.without_url().to_string()))?;
        Ok(body)
    }

    /// Download `url` into `dest` using a `.part` sibling and atomic `rename`.
    /// Removes the `.part` file on error or cancellation.
    pub async fn download_atomic(
        &self,
        url: &str,
        dest: &Path,
        cancel: &CancellationToken,
    ) -> Result<(), ScrapeError> {
        if let Some(parent) = dest.parent()
            && let Err(e) = tokio::fs::create_dir_all(parent).await
        {
            tracing::debug!("screenscraper mkdir {}: {e}", parent.display());
        }
        let mut part = dest.as_os_str().to_os_string();
        static TRANSFER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        part.push(format!(
            ".{}.part",
            TRANSFER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let part = std::path::PathBuf::from(part);
        let res = async {
            let mut resp = self
                .http
                .get(url)
                .timeout(Duration::from_secs(120))
                .send()
                .await
                .map_err(|e| ScrapeError::Http(e.without_url().to_string()))?;
            let code = resp.status().as_u16();
            if matches!(code,430|429) {
                return Err(ScrapeError::QuotaExceeded);
            }
            if matches!(code,401|403){return Err(ScrapeError::Unauthorized)}
            if resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v|v.to_str().ok()).is_some_and(|s|s.starts_with("text/")||s.contains("json")){return Err(ScrapeError::Http("unexpected media response".into()))}
            if !resp.status().is_success() {
                return Err(ScrapeError::Http(format!("HTTP {code}")));
            }
            let mut file = tokio::fs::File::create(&part)
                .await
                .map_err(|e| ScrapeError::Http(e.to_string()))?;
            let mut written = 0u64;
            loop {
                let chunk = tokio::select! {
                    _ = cancel.cancelled() => return Err(ScrapeError::Http("cancelled".into())),
                    c = resp.chunk() => c.map_err(|e| ScrapeError::Http(e.without_url().to_string()))?,
                };
                let Some(bytes) = chunk else { break };
                written += bytes.len() as u64;
                if written > MAX_MEDIA_BYTES {
                    return Err(ScrapeError::Http("media file exceeds size limit".into()));
                }
                file.write_all(&bytes)
                    .await
                    .map_err(|e| ScrapeError::Http(e.to_string()))?;
            }
            file.flush()
                .await
                .map_err(|e| ScrapeError::Http(e.to_string()))?;
            drop(file);
            if written==0 || cancel.is_cancelled(){return Err(ScrapeError::Http("incomplete download".into()))}
            tokio::fs::rename(&part, dest)
                .await
                .map_err(|e| ScrapeError::Http(e.to_string()))
        }
        .await;
        if res.is_err()
            && let Err(e) = tokio::fs::remove_file(&part).await
        {
            tracing::debug!("screenscraper cleanup {}: {e}", part.display());
        }
        res
    }
}

fn pick_region_text(arr: Option<&Value>, key: &str) -> Option<String> {
    let items = arr?.as_array()?;
    for pref in ["wor", "us", "en", "eu", "pt", "br"] {
        if let Some(t) = items.iter().find_map(|item| {
            let r = item
                .get("region")
                .or_else(|| item.get("langue"))
                .and_then(Value::as_str)?;
            (r == pref)
                .then(|| item.get(key).and_then(Value::as_str))
                .flatten()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        }) {
            return Some(t.to_string());
        }
    }
    items.iter().find_map(|item| {
        item.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    })
}

fn pick_media(medias: &[Value], kind: &str) -> Option<String> {
    for pref in ["wor", "us", "eu", "ss", "jp"] {
        if let Some(url) = medias.iter().find_map(|m| {
            let t = m.get("type").and_then(Value::as_str)?;
            let r = m.get("region").and_then(Value::as_str).unwrap_or("");
            (t == kind && (r == pref || r.is_empty()))
                .then(|| m.get("url").and_then(Value::as_str))
                .flatten()
                .filter(|u| u.starts_with("https://"))
        }) {
            return Some(url.to_string());
        }
    }
    medias.iter().find_map(|m| {
        let t = m.get("type").and_then(Value::as_str)?;
        (t == kind)
            .then(|| m.get("url").and_then(Value::as_str))
            .flatten()
            .filter(|u| u.starts_with("https://"))
            .map(str::to_string)
    })
}

fn matches_rom(jeu: &Value, q: &GameQuery) -> bool {
    jeu.get("rom")
        .into_iter()
        .chain(
            jeu.get("roms")
                .and_then(Value::as_array)
                .into_iter()
                .flatten(),
        )
        .any(|rom| {
            let mut matched = false;
            for (key, want) in [("sha1", &q.sha1), ("md5", &q.md5), ("crc", &q.crc)] {
                if let (Some(actual), Some(expected)) = (
                    rom.get(key)
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty()),
                    want,
                ) {
                    if !actual.eq_ignore_ascii_case(expected) {
                        return false;
                    }
                    matched = true;
                }
            }
            matched
        })
}

fn number(v: Option<&Value>) -> Option<u64> {
    let v = v?;
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

fn parse_game(jeu: &Value) -> GameRecord {
    let medias = jeu
        .get("medias")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let genres = jeu
        .get("genres")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|g| pick_region_text(g.get("noms"), "text"))
                .collect()
        })
        .unwrap_or_default();
    GameRecord {
        id: number(jeu.get("id")),
        system: number(jeu.pointer("/systeme/id")).and_then(|n| n.try_into().ok()),
        verified: false,
        name: pick_region_text(jeu.get("noms"), "text"),
        synopsis: pick_region_text(jeu.get("synopsis"), "text"),
        developer: jeu
            .pointer("/developpeur/text")
            .and_then(Value::as_str)
            .map(str::to_string),
        publisher: jeu
            .pointer("/editeur/text")
            .and_then(Value::as_str)
            .map(str::to_string),
        genres,
        release_date: pick_region_text(jeu.get("dates"), "text"),
        media: GameMedia {
            video: pick_media(medias, "video"),
            video_normalized: pick_media(medias, "video-normalized"),
            box_2d: pick_media(medias, "box-2D"),
            wheel: pick_media(medias, "wheel"),
            fanart: pick_media(medias, "fanart"),
            screenshot: pick_media(medias, "ss"),
            manual: pick_media(medias, "manuel"),
        },
    }
}

fn classify_auth_error(code: u16, body: &str) -> ScrapeError {
    let lower = body.to_lowercase();
    if lower.contains("devid")
        || lower.contains("devpassword")
        || lower.contains("developpeur")
        || lower.contains("développeur")
        || lower.contains("developer")
        || lower.contains("softname")
    {
        return ScrapeError::InvalidDevCredentials;
    }
    if lower.contains("ssid")
        || lower.contains("sspassword")
        || lower.contains("membre")
        || lower.contains("utilisateur")
        || lower.contains("login")
    {
        return ScrapeError::Unauthorized;
    }
    if code == 403 {
        ScrapeError::InvalidDevCredentials
    } else {
        ScrapeError::Unauthorized
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt as _;
    use tokio::net::TcpListener;

    async fn serve_once(status: &str, body: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf).await;
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn user_infos_distinguishes_dev_key_from_user_auth() {
        let creds = UserCredentials::new("alice", "pass").unwrap();
        let dev = DevCredentials::new("baddev", "badpw").unwrap();

        let base_403 = serve_once(
            "403 Forbidden",
            "Erreur de login : Vérifiez vos identifiants développeur !",
        )
        .await;
        let err = Client::with_base(base_403)
            .user_infos_with_dev(&creds, Some(&dev))
            .await
            .unwrap_err();
        assert!(matches!(err, ScrapeError::InvalidDevCredentials));

        let base_401_dev = serve_once("401 Unauthorized", "Invalid devid").await;
        let err = Client::with_base(base_401_dev)
            .user_infos_with_dev(&creds, Some(&dev))
            .await
            .unwrap_err();
        assert!(matches!(err, ScrapeError::InvalidDevCredentials));

        let base_401_user = serve_once("401 Unauthorized", "Invalid ssid or sspassword").await;
        let err = Client::with_base(base_401_user)
            .user_infos_with_dev(&creds, Some(&dev))
            .await
            .unwrap_err();
        assert!(matches!(err, ScrapeError::Unauthorized));

        let base_ok = serve_once(
            "200 OK",
            r#"{"response":{"ssuser":{"id":"alice","maxthreads":"2","requeststoday":"10","maxrequestsperday":"20000"}}}"#,
        )
        .await;
        let info = Client::with_base(base_ok)
            .user_infos_with_dev(&creds, Some(&dev))
            .await
            .unwrap();
        assert_eq!(info.username, "alice");
        assert_eq!(info.max_threads, 2);
        assert_eq!(info.remaining(), 19990);
    }
}

#[test]
fn screenscraper_hash_must_be_returned_without_conflicts() {
    let query = GameQuery {
        crc: Some("1234abcd".into()),
        sha1: Some("ABC".into()),
        ..Default::default()
    };
    let body = serde_json::json!({"id":"77","systeme":{"id":"15"},"roms":[{"crc":"1234ABCD"}]});
    assert_eq!(parse_game(&body).system, Some(15));
    assert_eq!(parse_game(&body).id, Some(77));
    assert!(matches_rom(&body, &query));
    assert!(!matches_rom(
        &serde_json::json!({"rom":{"crc":"1234ABCD","sha1":"wrong"}}),
        &query
    ));
    assert!(!matches_rom(
        &serde_json::json!({"rom":{"nom":"ABC"}}),
        &query
    ));
}
