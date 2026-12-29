//! RomM Device Sync Protocol client endpoints: device registration, sync
//! negotiation, save upload/download confirmation, session completion, and
//! save-state listing/upload/download.

use reqwest::header::{ACCEPT_ENCODING, AUTHORIZATION, CONTENT_TYPE};
use url::form_urlencoded;

use crate::client::Client;
use crate::error::RommError;
use crate::multipart::MultipartBuilder;
use crate::sync_types::{
    DeviceCreateRequest, DeviceResponse, DownloadedAsset, MAX_SAVE_BYTES, SaveDownloadParams,
    SaveDownloadedRequest, SaveRecord, SaveUploadParams, StateRecord, StateUploadParams,
    SyncCompleteRequest, SyncCompleteResponse, SyncNegotiateRequest, SyncNegotiateResponse,
};
use crate::transfer::content_disposition_file_name;

fn append_opt(ser: &mut form_urlencoded::Serializer<'_, String>, key: &str, value: Option<&str>) {
    if let Some(val) = value.map(str::trim).filter(|s| !s.is_empty()) {
        ser.append_pair(key, val);
    }
}

impl Client {
    /// Register (or idempotently match) this device with RomM via
    /// `POST /api/devices`.
    pub async fn register_device(
        &self,
        request: &DeviceCreateRequest,
    ) -> Result<DeviceResponse, RommError> {
        self.post_json("/api/devices", request).await
    }

    /// Negotiate save sync operations via `POST /api/sync/negotiate`.
    pub async fn negotiate_sync(
        &self,
        request: &SyncNegotiateRequest,
    ) -> Result<SyncNegotiateResponse, RommError> {
        self.post_json("/api/sync/negotiate", request).await
    }

    /// Upload a save file via `POST /api/saves` (`multipart/form-data`,
    /// `saveFile` part).
    pub async fn upload_save(
        &self,
        params: &SaveUploadParams,
        bytes: &[u8],
    ) -> Result<SaveRecord, RommError> {
        if bytes.len() > MAX_SAVE_BYTES {
            return Err(RommError::SaveTooLarge {
                limit: MAX_SAVE_BYTES,
            });
        }
        let query = {
            let mut ser = form_urlencoded::Serializer::new(String::new());
            ser.append_pair("rom_id", &params.rom_id.to_string());
            append_opt(&mut ser, "slot", params.slot.as_deref());
            append_opt(&mut ser, "emulator", params.emulator.as_deref());
            append_opt(
                &mut ser,
                "emulator_version",
                params.emulator_version.as_deref(),
            );
            append_opt(&mut ser, "core", params.core.as_deref());
            append_opt(&mut ser, "core_version", params.core_version.as_deref());
            append_opt(&mut ser, "device_id", params.device_id.as_deref());
            append_opt(&mut ser, "content_hash", params.content_hash.as_deref());
            if let Some(session_id) = params.session_id {
                ser.append_pair("session_id", &session_id.to_string());
            }
            ser.append_pair("overwrite", if params.overwrite { "true" } else { "false" });
            ser.append_pair(
                "autocleanup",
                if params.autocleanup { "true" } else { "false" },
            );
            if params.autocleanup && params.autocleanup_limit > 0 {
                ser.append_pair("autocleanup_limit", &params.autocleanup_limit.to_string());
            }
            ser.finish()
        };
        let api_path = format!("/api/saves?{query}");

        let mut form = MultipartBuilder::new();
        form.add_file(
            "saveFile",
            &params.file_name,
            "application/octet-stream",
            bytes,
        );
        let (content_type, body) = form.finish();
        self.post_multipart(&api_path, content_type, body).await
    }

    /// Download save bytes via `GET /api/saves/{save_id}/content`.
    pub async fn download_save_content(
        &self,
        params: &SaveDownloadParams,
    ) -> Result<DownloadedAsset, RommError> {
        let query = {
            let mut ser = form_urlencoded::Serializer::new(String::new());
            append_opt(&mut ser, "device_id", params.device_id.as_deref());
            if let Some(session_id) = params.session_id {
                ser.append_pair("session_id", &session_id.to_string());
            }
            ser.append_pair(
                "optimistic",
                if params.optimistic { "true" } else { "false" },
            );
            ser.finish()
        };
        let api_path = format!("/api/saves/{}/content?{query}", params.save_id);
        self.download_asset_bytes(&api_path).await
    }

    /// Confirm that a downloaded save was written to disk via
    /// `POST /api/saves/{save_id}/downloaded`.
    pub async fn confirm_save_downloaded(
        &self,
        save_id: u64,
        request: &SaveDownloadedRequest,
    ) -> Result<(), RommError> {
        let api_path = format!("/api/saves/{save_id}/downloaded");
        self.post_json_empty(&api_path, request).await
    }

    /// Complete a sync session via `POST /api/sync/sessions/{session_id}/complete`.
    pub async fn complete_sync_session(
        &self,
        session_id: u64,
        request: &SyncCompleteRequest,
    ) -> Result<SyncCompleteResponse, RommError> {
        let api_path = format!("/api/sync/sessions/{session_id}/complete");
        self.post_json(&api_path, request).await
    }

    /// List save states for a ROM via `GET /api/states?rom_id={rom_id}`.
    pub async fn list_states(&self, rom_id: u64) -> Result<Vec<StateRecord>, RommError> {
        let api_path = format!("/api/states?rom_id={rom_id}");
        self.get_json(&api_path).await
    }

    /// Upload a save state via `POST /api/states` (`multipart/form-data`,
    /// `stateFile` part).
    pub async fn upload_state(
        &self,
        params: &StateUploadParams,
        bytes: &[u8],
    ) -> Result<StateRecord, RommError> {
        if bytes.len() > MAX_SAVE_BYTES {
            return Err(RommError::SaveTooLarge {
                limit: MAX_SAVE_BYTES,
            });
        }
        let query = {
            let mut ser = form_urlencoded::Serializer::new(String::new());
            ser.append_pair("rom_id", &params.rom_id.to_string());
            append_opt(&mut ser, "emulator", params.emulator.as_deref());
            append_opt(
                &mut ser,
                "emulator_version",
                params.emulator_version.as_deref(),
            );
            append_opt(&mut ser, "core", params.core.as_deref());
            append_opt(&mut ser, "core_version", params.core_version.as_deref());
            append_opt(&mut ser, "device_id", params.device_id.as_deref());
            ser.finish()
        };
        let api_path = format!("/api/states?{query}");

        let mut form = MultipartBuilder::new();
        form.add_file(
            "stateFile",
            &params.file_name,
            "application/octet-stream",
            bytes,
        );
        let (content_type, body) = form.finish();
        self.post_multipart(&api_path, content_type, body).await
    }

    /// Download save-state bytes via `GET /api/states/{state_id}/content`.
    pub async fn download_state_content(
        &self,
        state_id: u64,
    ) -> Result<DownloadedAsset, RommError> {
        let api_path = format!("/api/states/{state_id}/content");
        self.download_asset_bytes(&api_path).await
    }

    async fn download_asset_bytes(&self, api_path: &str) -> Result<DownloadedAsset, RommError> {
        let url = self.server_url().api_url(api_path)?;
        let mut req = self
            .download_http_client()
            .get(url)
            .header(ACCEPT_ENCODING, "identity");
        if let Some(auth) = self.auth_header() {
            req = req.header(AUTHORIZATION, auth.clone());
        }
        let response = req
            .send()
            .await
            .map_err(|err| self.map_reqwest_error(err))?;
        let response = self.check_status(response).await?;

        let file_name = content_disposition_file_name(response.headers());
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let save_path_header = response
            .headers()
            .get("x-save-path")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);

        let bytes = self
            .read_bounded_bytes(response, MAX_SAVE_BYTES, true, |limit| {
                RommError::SaveTooLarge { limit }
            })
            .await?;

        Ok(DownloadedAsset {
            bytes,
            file_name,
            content_type,
            save_path_header,
        })
    }
}
