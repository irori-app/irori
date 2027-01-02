//! Google Drive API v3 transport operations: directory resolution, bounded
//! pagination, multipart/resumable uploads, and streaming downloads.

use std::io::SeekFrom;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;
use tokio::io::AsyncSeekExt as _;

use super::{
    DriveOutcome, FileIdResponse, GoogleDrive, dir_cache_key, encode_segment, escape_q,
    file_cache_key, is_stale_status, parse_optional_id, parse_range_next_offset, read_bounded_body,
    read_full_chunk, resolve_location, stream_to_part_and_rename, validate_leaf_name, without_url,
};
use crate::target::{RemoteEntry, is_device_file};

const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
/// 4 MiB resumable upload chunk size (multiple of 256 KiB as required by Drive).
const RESUMABLE_CHUNK_BYTES: usize = 4 * 1024 * 1024;
/// Upper bound on in-memory device JSON reads (`read`).
const MAX_DEVICE_FILE_BYTES: usize = 32 * 1024 * 1024;
/// Upper bound on `files.list` pages walked per listing call.
const MAX_LIST_PAGES: usize = 100;

#[derive(Debug, Deserialize)]
struct DriveFile {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default, rename = "mimeType")]
    mime_type: String,
}

#[derive(Debug, Deserialize)]
struct FileListResponse {
    #[serde(default)]
    files: Vec<DriveFile>,
    #[serde(default, rename = "nextPageToken")]
    next_page_token: Option<String>,
}

impl GoogleDrive {
    /// Device JSON filenames inside the root sync folder (empty if the folder
    /// has not been created yet).
    pub async fn list(&self) -> Result<Vec<String>> {
        for attempt in 0..2 {
            let root_id = match self.resolve_dir_id(&self.inner.root_segments).await? {
                DriveOutcome::Ok(Some(id)) => id,
                DriveOutcome::Ok(None) => return Ok(Vec::new()),
                DriveOutcome::NotFound if attempt == 0 => {
                    self.invalidate_all();
                    continue;
                }
                DriveOutcome::NotFound => return Ok(Vec::new()),
            };
            match self.list_children(&root_id).await? {
                DriveOutcome::Ok(files) => {
                    self.cache_drive_files(&self.inner.root_segments, &files);
                    let mut names: Vec<String> = files
                        .into_iter()
                        .filter(|f| f.mime_type != FOLDER_MIME && is_device_file(&f.name))
                        .map(|f| f.name)
                        .collect();
                    names.sort();
                    names.dedup();
                    return Ok(names);
                }
                DriveOutcome::NotFound if attempt == 0 => self.invalidate_all(),
                DriveOutcome::NotFound => return Ok(Vec::new()),
            }
        }
        Ok(Vec::new())
    }

    /// Bounded read of one device JSON file inside the root sync folder.
    pub async fn read(&self, name: &str) -> Result<Vec<u8>> {
        validate_leaf_name(name)?;
        let mut segments = self.inner.root_segments.clone();
        segments.push(name.to_string());

        for attempt in 0..2 {
            let file_id = match self.resolve_file_id(&segments).await? {
                DriveOutcome::Ok(Some(id)) => id,
                DriveOutcome::Ok(None) => bail!("File '{name}' not found on Google Drive"),
                DriveOutcome::NotFound if attempt == 0 => {
                    self.invalidate_all();
                    continue;
                }
                DriveOutcome::NotFound => bail!("File '{name}' not found on Google Drive"),
            };
            let url = format!(
                "{}/files/{}?alt=media",
                self.api_base(),
                encode_segment(&file_id)
            );
            let resp = self
                .send_authed(|token| irori_core_io::http::client().get(&url).bearer_auth(token))
                .await?;
            let status = resp.status();
            if is_stale_status(status) && attempt == 0 {
                self.invalidate_all();
                continue;
            }
            if !status.is_success() {
                bail!("Google Drive download failed for '{name}' with HTTP {status}");
            }
            return read_bounded_body(resp, MAX_DEVICE_FILE_BYTES).await;
        }
        bail!("File '{name}' not found on Google Drive")
    }

    /// Create or update one device JSON file inside the root sync folder.
    pub async fn write(&self, name: &str, bytes: Vec<u8>) -> Result<()> {
        validate_leaf_name(name)?;
        let mut full_segments = self.inner.root_segments.clone();
        full_segments.push(name.to_string());
        let full_key = file_cache_key(&full_segments);

        for attempt in 0..2 {
            let parent_id = self.ensure_dir(&self.inner.root_segments).await?;
            let existing_id = match self
                .resolve_existing_file_id(&parent_id, name, &full_key)
                .await?
            {
                DriveOutcome::Ok(id) => id,
                DriveOutcome::NotFound if attempt == 0 => {
                    self.invalidate_all();
                    continue;
                }
                DriveOutcome::NotFound => {
                    bail!("Google Drive upload target disappeared for '{name}'");
                }
            };

            let outcome = match existing_id {
                Some(file_id) => self.patch_media(&file_id, &bytes).await?,
                None => self.create_multipart(&parent_id, name, &bytes).await?,
            };
            match outcome {
                DriveOutcome::Ok(id) => {
                    self.cache_insert(full_key, id);
                    return Ok(());
                }
                DriveOutcome::NotFound if attempt == 0 => self.invalidate_all(),
                DriveOutcome::NotFound => {
                    bail!("Google Drive upload target disappeared for '{name}'");
                }
            }
        }
        bail!("Google Drive write failed for '{name}'")
    }

    /// List entries of a folder relative to the sync root (`RemoteEntry`,
    /// sorted and deduplicated); returns empty if the folder does not exist.
    pub async fn list_dir(&self, rel: &str) -> Result<Vec<RemoteEntry>> {
        let segments = self.join_rel_segments(rel)?;
        for attempt in 0..2 {
            let dir_id = match self.resolve_dir_id(&segments).await? {
                DriveOutcome::Ok(Some(id)) => id,
                DriveOutcome::Ok(None) => return Ok(Vec::new()),
                DriveOutcome::NotFound if attempt == 0 => {
                    self.invalidate_all();
                    continue;
                }
                DriveOutcome::NotFound => return Ok(Vec::new()),
            };
            match self.list_children(&dir_id).await? {
                DriveOutcome::Ok(files) => {
                    self.cache_drive_files(&segments, &files);
                    let mut out: Vec<RemoteEntry> = files
                        .into_iter()
                        .filter(|f| !f.name.is_empty())
                        .map(|f| RemoteEntry {
                            name: f.name,
                            is_dir: f.mime_type == FOLDER_MIME,
                        })
                        .collect();
                    irori_core::util::sort_by(&mut out, |a, b| {
                        a.name.cmp(&b.name).then_with(|| a.is_dir.cmp(&b.is_dir))
                    });
                    out.dedup();
                    return Ok(out);
                }
                DriveOutcome::NotFound if attempt == 0 => self.invalidate_all(),
                DriveOutcome::NotFound => return Ok(Vec::new()),
            }
        }
        Ok(Vec::new())
    }

    /// Stream a local file to `rel` using Google Drive resumable upload in
    /// bounded 4 MiB chunks.
    pub async fn put_file(&self, rel: &str, from: &Path) -> Result<()> {
        let mut all_segments = self.join_rel_segments(rel)?;
        let Some(file_name) = all_segments.pop() else {
            bail!("Google Drive upload path must include a file name");
        };
        if all_segments.len() < self.inner.root_segments.len() {
            bail!("Google Drive upload path must include a file name");
        }
        let parent_segments = all_segments;
        let mut full_segments = parent_segments.clone();
        full_segments.push(file_name.clone());
        let full_key = file_cache_key(&full_segments);

        for attempt in 0..2 {
            let parent_id = self.ensure_dir(&parent_segments).await?;
            let existing_id = match self
                .resolve_existing_file_id(&parent_id, &file_name, &full_key)
                .await?
            {
                DriveOutcome::Ok(id) => id,
                DriveOutcome::NotFound if attempt == 0 => {
                    self.invalidate_all();
                    continue;
                }
                DriveOutcome::NotFound => {
                    bail!("Google Drive upload destination disappeared for '{rel}'");
                }
            };
            let file = tokio::fs::File::open(from)
                .await
                .with_context(|| format!("Cannot read {}", from.display()))?;
            let total_len = file
                .metadata()
                .await
                .with_context(|| format!("Cannot stat {}", from.display()))?
                .len();

            let session_uri = match self
                .start_resumable_session(&parent_id, existing_id.as_deref(), &file_name, total_len)
                .await?
            {
                DriveOutcome::Ok(uri) => uri,
                DriveOutcome::NotFound if attempt == 0 => {
                    self.invalidate_all();
                    continue;
                }
                DriveOutcome::NotFound => {
                    bail!("Google Drive upload destination disappeared for '{rel}'");
                }
            };

            let uploaded_id = self
                .upload_resumable_chunks(&session_uri, file, total_len)
                .await?;
            if let Some(id) = uploaded_id {
                self.cache_insert(full_key, id);
            }
            return Ok(());
        }
        bail!("Google Drive upload failed for '{rel}'")
    }

    /// Stream a remote file at `rel` directly to `<to>.irori-part` and
    /// atomically rename it to `to`.
    pub async fn get_file(&self, rel: &str, to: &Path) -> Result<()> {
        let segments = self.join_rel_segments(rel)?;
        if segments.len() <= self.inner.root_segments.len() {
            bail!("Google Drive download path must include a file name");
        }
        if let Some(parent) = to.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .with_context(|| format!("Cannot create {}", parent.display()))?;
        }

        for attempt in 0..2 {
            let file_id = match self.resolve_file_id(&segments).await? {
                DriveOutcome::Ok(Some(id)) => id,
                DriveOutcome::Ok(None) => bail!("File '{rel}' not found on Google Drive"),
                DriveOutcome::NotFound if attempt == 0 => {
                    self.invalidate_all();
                    continue;
                }
                DriveOutcome::NotFound => bail!("File '{rel}' not found on Google Drive"),
            };
            let url = format!(
                "{}/files/{}?alt=media",
                self.api_base(),
                encode_segment(&file_id)
            );
            let resp = self
                .send_authed(|token| {
                    irori_core_io::http::download_client()
                        .get(&url)
                        .bearer_auth(token)
                })
                .await?;
            let status = resp.status();
            if is_stale_status(status) && attempt == 0 {
                self.invalidate_all();
                continue;
            }
            if !status.is_success() {
                bail!("Google Drive download failed for '{rel}' with HTTP {status}");
            }
            return stream_to_part_and_rename(resp, to).await;
        }
        bail!("File '{rel}' not found on Google Drive")
    }

    fn cache_drive_files(&self, parent_segments: &[String], files: &[DriveFile]) {
        let triples: Vec<(&str, &str, bool)> = files
            .iter()
            .map(|f| (f.name.as_str(), f.id.as_str(), f.mime_type == FOLDER_MIME))
            .collect();
        self.cache_entries(parent_segments, &triples);
    }

    async fn resolve_dir_id(&self, segments: &[String]) -> Result<DriveOutcome<Option<String>>> {
        if segments.is_empty() {
            return Ok(DriveOutcome::Ok(Some("root".to_string())));
        }
        let full = dir_cache_key(segments);
        if let Some(id) = self.cache_get(&full) {
            return Ok(DriveOutcome::Ok(Some(id)));
        }

        let mut parent_id = "root".to_string();
        let mut prefix: Vec<String> = Vec::with_capacity(segments.len());
        for seg in segments {
            prefix.push(seg.clone());
            let key = dir_cache_key(&prefix);
            if let Some(cached) = self.cache_get(&key) {
                parent_id = cached;
                continue;
            }
            match self.find_child(&parent_id, seg, true).await? {
                DriveOutcome::Ok(Some(found)) => {
                    self.cache_insert(key, found.clone());
                    parent_id = found;
                }
                DriveOutcome::Ok(None) => return Ok(DriveOutcome::Ok(None)),
                DriveOutcome::NotFound => return Ok(DriveOutcome::NotFound),
            }
        }
        Ok(DriveOutcome::Ok(Some(parent_id)))
    }

    async fn resolve_file_id(&self, segments: &[String]) -> Result<DriveOutcome<Option<String>>> {
        let Some((file_name, parent_segments)) = segments.split_last() else {
            return Ok(DriveOutcome::Ok(None));
        };
        let full = file_cache_key(segments);
        if let Some(id) = self.cache_get(&full) {
            return Ok(DriveOutcome::Ok(Some(id)));
        }
        let parent_id = match self.resolve_dir_id(parent_segments).await? {
            DriveOutcome::Ok(Some(id)) => id,
            DriveOutcome::Ok(None) => return Ok(DriveOutcome::Ok(None)),
            DriveOutcome::NotFound => return Ok(DriveOutcome::NotFound),
        };
        match self.find_child(&parent_id, file_name, false).await? {
            DriveOutcome::Ok(Some(id)) => {
                self.cache_insert(full, id.clone());
                Ok(DriveOutcome::Ok(Some(id)))
            }
            DriveOutcome::Ok(None) => Ok(DriveOutcome::Ok(None)),
            DriveOutcome::NotFound => Ok(DriveOutcome::NotFound),
        }
    }

    async fn resolve_existing_file_id(
        &self,
        parent_id: &str,
        file_name: &str,
        full_key: &str,
    ) -> Result<DriveOutcome<Option<String>>> {
        if let Some(cached) = self.cache_get(full_key) {
            return Ok(DriveOutcome::Ok(Some(cached)));
        }
        match self.find_child(parent_id, file_name, false).await? {
            DriveOutcome::Ok(found) => {
                if let Some(ref id) = found {
                    self.cache_insert(full_key.to_string(), id.clone());
                }
                Ok(DriveOutcome::Ok(found))
            }
            DriveOutcome::NotFound => Ok(DriveOutcome::NotFound),
        }
    }

    /// Ensure every folder in `segments` exists, serializing folder creation
    /// with `dir_lock` to avoid creating duplicate folders under concurrency.
    async fn ensure_dir(&self, segments: &[String]) -> Result<String> {
        if segments.is_empty() {
            return Ok("root".to_string());
        }
        let full = dir_cache_key(segments);
        if let Some(id) = self.cache_get(&full) {
            return Ok(id);
        }

        let _guard = self.inner.dir_lock.lock().await;
        if let Some(id) = self.cache_get(&full) {
            return Ok(id);
        }

        for attempt in 0..2 {
            match self.ensure_dir_walk(segments).await? {
                DriveOutcome::Ok(id) => return Ok(id),
                DriveOutcome::NotFound if attempt == 0 => self.invalidate_all(),
                DriveOutcome::NotFound => {
                    bail!("Google Drive parent folder disappeared while creating directories");
                }
            }
        }
        bail!("Could not ensure Google Drive folder path")
    }

    async fn ensure_dir_walk(&self, segments: &[String]) -> Result<DriveOutcome<String>> {
        let mut parent_id = "root".to_string();
        let mut prefix: Vec<String> = Vec::with_capacity(segments.len());
        for seg in segments {
            prefix.push(seg.clone());
            let key = dir_cache_key(&prefix);
            if let Some(cached) = self.cache_get(&key) {
                parent_id = cached;
                continue;
            }
            let id = match self.find_child(&parent_id, seg, true).await? {
                DriveOutcome::Ok(Some(found)) => found,
                DriveOutcome::Ok(None) => match self.create_folder(&parent_id, seg).await? {
                    DriveOutcome::Ok(created) => created,
                    DriveOutcome::NotFound => return Ok(DriveOutcome::NotFound),
                },
                DriveOutcome::NotFound => return Ok(DriveOutcome::NotFound),
            };
            self.cache_insert(key, id.clone());
            parent_id = id;
        }
        Ok(DriveOutcome::Ok(parent_id))
    }

    async fn create_folder(&self, parent_id: &str, name: &str) -> Result<DriveOutcome<String>> {
        let url = format!("{}/files?fields=id", self.api_base());
        let payload = serde_json::to_vec(&serde_json::json!({
            "name": name,
            "mimeType": FOLDER_MIME,
            "parents": [parent_id],
        }))
        .context("Cannot encode folder metadata")?;
        let resp = self
            .send_authed(|token| {
                irori_core_io::http::client()
                    .post(&url)
                    .bearer_auth(token)
                    .header(reqwest::header::CONTENT_TYPE, "application/json")
                    .body(payload.clone())
            })
            .await?;
        let status = resp.status();
        if is_stale_status(status) {
            return Ok(DriveOutcome::NotFound);
        }
        if !status.is_success() {
            bail!("Google Drive folder creation failed for '{name}' with HTTP {status}");
        }
        let created: FileIdResponse = resp
            .json()
            .await
            .map_err(|e| without_url(e, "Invalid Google Drive folder response"))?;
        Ok(DriveOutcome::Ok(created.id))
    }

    async fn find_child(
        &self,
        parent_id: &str,
        name: &str,
        is_dir: bool,
    ) -> Result<DriveOutcome<Option<String>>> {
        let mime_clause = if is_dir {
            format!("and mimeType = '{FOLDER_MIME}'")
        } else {
            format!("and mimeType != '{FOLDER_MIME}'")
        };
        let query = format!(
            "'{}' in parents and name = '{}' {mime_clause} and trashed = false",
            escape_q(parent_id),
            escape_q(name)
        );
        let url = format!("{}/files", self.api_base());
        let resp = self
            .send_authed(|token| {
                irori_core_io::http::client()
                    .get(&url)
                    .bearer_auth(token)
                    .query(&[
                        ("q", query.as_str()),
                        ("fields", "files(id,name,mimeType)"),
                        ("spaces", "drive"),
                        ("pageSize", "1"),
                    ])
            })
            .await?;
        let status = resp.status();
        if is_stale_status(status) {
            return Ok(DriveOutcome::NotFound);
        }
        if !status.is_success() {
            bail!("Google Drive lookup failed for '{name}' with HTTP {status}");
        }
        let parsed: FileListResponse = resp
            .json()
            .await
            .map_err(|e| without_url(e, "Invalid Google Drive lookup response"))?;
        Ok(DriveOutcome::Ok(
            parsed.files.into_iter().next().map(|f| f.id),
        ))
    }

    async fn list_children(&self, parent_id: &str) -> Result<DriveOutcome<Vec<DriveFile>>> {
        let query = format!("'{}' in parents and trashed = false", escape_q(parent_id));
        let url = format!("{}/files", self.api_base());
        let mut all = Vec::new();
        let mut page_token: Option<String> = None;

        for page in 0..MAX_LIST_PAGES {
            let resp = self
                .send_authed(|token| {
                    let mut req = irori_core_io::http::client()
                        .get(&url)
                        .bearer_auth(token)
                        .query(&[
                            ("q", query.as_str()),
                            ("fields", "nextPageToken,files(id,name,mimeType)"),
                            ("spaces", "drive"),
                            ("pageSize", "1000"),
                        ]);
                    if let Some(ref pt) = page_token {
                        req = req.query(&[("pageToken", pt.as_str())]);
                    }
                    req
                })
                .await?;
            let status = resp.status();
            if is_stale_status(status) {
                return Ok(DriveOutcome::NotFound);
            }
            if !status.is_success() {
                bail!("Google Drive list failed with HTTP {status}");
            }
            let parsed: FileListResponse = resp
                .json()
                .await
                .map_err(|e| without_url(e, "Invalid Google Drive list response"))?;
            all.extend(parsed.files);
            match parsed.next_page_token.filter(|t| !t.is_empty()) {
                Some(next) => {
                    if page + 1 == MAX_LIST_PAGES {
                        tracing::warn!(
                            "Google Drive listing reached page limit ({MAX_LIST_PAGES}); truncating"
                        );
                        break;
                    }
                    page_token = Some(next);
                }
                None => break,
            }
        }
        Ok(DriveOutcome::Ok(all))
    }

    async fn start_resumable_session(
        &self,
        parent_id: &str,
        existing_id: Option<&str>,
        name: &str,
        total_len: u64,
    ) -> Result<DriveOutcome<String>> {
        let (method, url, meta_bytes) = match existing_id {
            Some(file_id) => {
                let url = format!(
                    "{}/files/{}?uploadType=resumable&fields=id",
                    self.upload_base(),
                    encode_segment(file_id)
                );
                let payload = serde_json::to_vec(&serde_json::json!({ "name": name }))
                    .context("Cannot encode upload metadata")?;
                (reqwest::Method::PATCH, url, payload)
            }
            None => {
                let url = format!(
                    "{}/files?uploadType=resumable&fields=id",
                    self.upload_base()
                );
                let payload = serde_json::to_vec(&serde_json::json!({
                    "name": name,
                    "parents": [parent_id],
                }))
                .context("Cannot encode upload metadata")?;
                (reqwest::Method::POST, url, payload)
            }
        };

        let len_str = total_len.to_string();
        let resp = self
            .send_authed(|token| {
                irori_core_io::http::client()
                    .request(method.clone(), &url)
                    .bearer_auth(token)
                    .header(
                        reqwest::header::CONTENT_TYPE,
                        "application/json; charset=UTF-8",
                    )
                    .header("X-Upload-Content-Type", "application/octet-stream")
                    .header("X-Upload-Content-Length", &len_str)
                    .body(meta_bytes.clone())
            })
            .await?;
        let status = resp.status();
        if is_stale_status(status) {
            return Ok(DriveOutcome::NotFound);
        }
        if !status.is_success() {
            bail!("Google Drive resumable upload init failed for '{name}' with HTTP {status}");
        }
        let Some(raw_loc) = resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .filter(|v| !v.is_empty())
        else {
            bail!("Google Drive resumable upload response missing Location header");
        };
        Ok(DriveOutcome::Ok(resolve_location(&url, raw_loc)?))
    }

    async fn upload_resumable_chunks(
        &self,
        session_uri: &str,
        mut file: tokio::fs::File,
        total_len: u64,
    ) -> Result<Option<String>> {
        if total_len == 0 {
            let resp = self
                .send_authed(|token| {
                    irori_core_io::http::download_client()
                        .put(session_uri)
                        .bearer_auth(token)
                        .header(reqwest::header::CONTENT_LENGTH, "0")
                        .header(reqwest::header::CONTENT_RANGE, "bytes */0")
                        .body(Vec::<u8>::new())
                })
                .await?;
            let status = resp.status();
            if !status.is_success() {
                bail!("Google Drive empty upload failed with HTTP {status}");
            }
            return Ok(parse_optional_id(resp).await);
        }

        let buf_len = usize::try_from(total_len)
            .unwrap_or(RESUMABLE_CHUNK_BYTES)
            .min(RESUMABLE_CHUNK_BYTES);
        let mut buf = vec![0u8; buf_len];
        let mut offset: u64 = 0;

        while offset < total_len {
            let remaining = total_len - offset;
            let to_read = usize::try_from(remaining)
                .unwrap_or(buf.len())
                .min(buf.len());
            let Some(read_slice) = buf.get_mut(..to_read) else {
                bail!("Google Drive upload chunk buffer out of bounds");
            };
            let read = read_full_chunk(&mut file, read_slice).await?;
            if read < to_read {
                bail!(
                    "Local file shrank during Google Drive upload (expected {to_read} bytes, read {read})"
                );
            }
            let chunk = buf.get(..read).unwrap_or_default();
            let sent_end_exclusive = offset + (read as u64);
            let content_range = format!("bytes {offset}-{}/{total_len}", sent_end_exclusive - 1);
            let is_final = sent_end_exclusive >= total_len;

            let resp = self
                .send_authed(|token| {
                    irori_core_io::http::download_client()
                        .put(session_uri)
                        .bearer_auth(token)
                        .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                        .header(reqwest::header::CONTENT_RANGE, &content_range)
                        .body(chunk.to_vec())
                })
                .await?;
            let status = resp.status();
            if status.is_success() {
                return Ok(parse_optional_id(resp).await);
            }
            if status.as_u16() == 308 && !is_final {
                let next_offset = resp
                    .headers()
                    .get(reqwest::header::RANGE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_range_next_offset)
                    .unwrap_or(sent_end_exclusive);
                if next_offset <= offset || next_offset > sent_end_exclusive {
                    bail!("Google Drive returned invalid resumable upload Range offset");
                }
                if next_offset != sent_end_exclusive {
                    file.seek(SeekFrom::Start(next_offset))
                        .await
                        .context("Cannot seek local file after partial Google Drive chunk")?;
                }
                offset = next_offset;
                continue;
            }
            bail!("Google Drive resumable chunk upload failed with HTTP {status}");
        }
        Ok(None)
    }
}
