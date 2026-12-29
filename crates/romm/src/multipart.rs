//! Minimal pure-Rust RFC 7578 `multipart/form-data` builder for RomM save
//! and save-state uploads without enabling extra `reqwest` feature flags.

/// Pure-Rust `multipart/form-data` payload builder.
pub(crate) struct MultipartBuilder {
    boundary: String,
    body: Vec<u8>,
}

impl MultipartBuilder {
    pub(crate) fn new() -> Self {
        Self {
            boundary: format!("irori-romm-{}", uuid::Uuid::new_v4().simple()),
            body: Vec::new(),
        }
    }

    pub(crate) fn add_file(
        &mut self,
        field_name: &str,
        filename: &str,
        content_type: &str,
        bytes: &[u8],
    ) {
        let safe_name = sanitize_upload_filename(filename);
        self.body.reserve(bytes.len().saturating_add(256));
        self.body.extend_from_slice(b"--");
        self.body.extend_from_slice(self.boundary.as_bytes());
        self.body
            .extend_from_slice(b"\r\nContent-Disposition: form-data; name=\"");
        self.body.extend_from_slice(field_name.as_bytes());
        self.body.extend_from_slice(b"\"; filename=\"");
        self.body.extend_from_slice(safe_name.as_bytes());
        self.body.extend_from_slice(b"\"\r\nContent-Type: ");
        self.body.extend_from_slice(content_type.as_bytes());
        self.body.extend_from_slice(b"\r\n\r\n");
        self.body.extend_from_slice(bytes);
        self.body.extend_from_slice(b"\r\n");
    }

    pub(crate) fn finish(mut self) -> (String, Vec<u8>) {
        self.body.extend_from_slice(b"--");
        self.body.extend_from_slice(self.boundary.as_bytes());
        self.body.extend_from_slice(b"--\r\n");
        let content_type = format!("multipart/form-data; boundary={}", self.boundary);
        (content_type, self.body)
    }
}

/// Strip directory segments, control characters, and header-breaking quotes
/// from an upload filename before embedding it in `Content-Disposition`.
pub(crate) fn sanitize_upload_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && *c != '"' && *c != '\\')
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        "save.bin".to_string()
    } else {
        trimmed.to_string()
    }
}
