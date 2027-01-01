//! The only editable request data is a public HTTPS URL and a bounded JSON
//! path. The JSON used during rehearsal is never serialized into a project.
use super::{Layout, PREFIX, Recipe};
use crate::host_api::http::validate_declared_origin;
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

pub const SAMPLE_BODY: &str =
    r#"{"data":{"score":84,"title":"Aurora","studio":"Lumen","trend":[2,8,5,14,9,18]}}"#;
pub const MAX_SAMPLE: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Metric,
    Progress,
    Chart,
    Text,
    Summary,
    Publisher,
    Developer,
    Rating,
}

impl Target {
    pub fn path(self) -> &'static str {
        match self {
            Self::Metric | Self::Progress | Self::Rating => "/data/score",
            Self::Chart => "/data/trend",
            Self::Text | Self::Summary => "/data/title",
            Self::Publisher | Self::Developer => "/data/studio",
        }
    }
    fn import(self) -> bool {
        matches!(
            self,
            Self::Summary | Self::Publisher | Self::Developer | Self::Rating
        )
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub endpoint: String,
    pub pointer: String,
    pub target: Target,
}

impl Source {
    pub fn for_layout(layout: Layout) -> Option<Self> {
        let (endpoint, target) = match layout {
            Layout::Request => ("https://example.org/stats.json", Target::Metric),
            Layout::Import => ("https://example.org/games/{id}.json", Target::Summary),
            _ => return None,
        };
        Some(Self {
            endpoint: endpoint.into(),
            pointer: target.path().into(),
            target,
        })
    }
    pub fn select(&mut self, target: Target) {
        if self.pointer == self.target.path() {
            self.pointer = target.path().into();
        }
        self.target = target;
    }
    pub fn valid_pointer(&self) -> bool {
        let path = &self.pointer;
        (2..=200).contains(&path.len())
            && path.starts_with('/')
            && path.split('/').skip(1).count() <= 8
            && path.split('/').skip(1).all(|s| {
                !s.is_empty()
                    && s.len() <= 64
                    && !matches!(s, "__proto__" | "constructor" | "prototype")
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
            })
    }
    pub fn origin(&self) -> Result<String> {
        let raw = &self.endpoint;
        ensure!(
            raw.len() <= 1024
                && raw.starts_with("https://")
                && !raw.chars().any(|c| c.is_whitespace()
                    || c.is_control()
                    || matches!(c, '\\' | '#' | '?' | '@')),
            "Use a public HTTPS address without credentials, fragments or query strings"
        );
        let url = self.sample_url();
        let parsed = Url::parse(&url).context("Use a complete HTTPS URL")?;
        let name = parsed.domain().context("Use a public DNS name")?;
        let domain = name.trim_end_matches('.');
        ensure!(
            domain.contains('.')
                && !domain.ends_with(".localhost")
                && !domain.ends_with(".local")
                && !domain.ends_with(".internal"),
            "Use a public DNS name"
        );
        ensure!(
            raw.matches("{id}").count() <= 1 && !url.contains(['{', '}']),
            "Only the game ID placeholder is supported"
        );
        if raw.contains("{id}") {
            ensure!(
                self.target.import()
                    && raw
                        .split_once("://")
                        .and_then(|(_, rest)| rest.split_once('/'))
                        .is_some_and(|(_, path)| path.contains("{id}")),
                "The game ID belongs in the importer path"
            );
        }
        let origin = parsed.origin().ascii_serialization();
        validate_declared_origin(std::slice::from_ref(&origin), &url)?;
        Ok(origin)
    }
    pub fn sample_url(&self) -> String {
        self.endpoint.replace("{id}", "42")
    }
    pub(super) fn manifest(&self, layout: Layout) -> Result<(Value, Value)> {
        ensure!(self.valid_pointer(), "Choose a path such as /data/score");
        let origin = self.origin()?;
        let imports = layout == Layout::Import;
        ensure!(
            self.target.import() == imports,
            "Incompatible field mapping"
        );
        if imports {
            Ok((
                json!(["metadata.resolve"]),
                json!({"library_read":true,"hosts":[origin]}),
            ))
        } else {
            Ok((
                json!(["ui.slot", "ui.action"]),
                json!({"ui_slots":["sidebar_page"],"hosts":[origin]}),
            ))
        }
    }
    /// Keep mock data outside the extension tree and delete it after rehearsal.
    pub fn sample_file(&self, body: &str) -> Result<tempfile::NamedTempFile> {
        let file = tempfile::NamedTempFile::new()?;
        serde_json::to_writer(file.as_file(), &self.responses(body)?)?;
        Ok(file)
    }

    /// Used by the Studio to supply only synthetic, local responses.
    pub fn responses(&self, body: &str) -> Result<Value> {
        self.origin()?;
        ensure!(self.valid_pointer(), "Choose a path such as /data/score");
        ensure!(body.len() <= MAX_SAMPLE, "Use a JSON sample up to 16 KiB");
        let value: Value = serde_json::from_str(body).context("Invalid JSON sample")?;
        let candidate = value
            .pointer(&self.pointer)
            .context("Path missing in JSON sample")?;
        let valid = match self.target {
            Target::Progress | Target::Rating => candidate
                .as_f64()
                .is_some_and(|n| (0.0..=100.0).contains(&n)),
            Target::Chart => candidate.as_array().is_some_and(|a| {
                (1..=28).contains(&a.len())
                    && a.iter().all(|x| x.as_u64().is_some_and(|v| v <= 65535))
            }),
            Target::Summary | Target::Developer | Target::Publisher => {
                candidate.as_str().is_some_and(|v| !v.trim().is_empty())
            }
            Target::Metric | Target::Text => {
                candidate.is_number() || candidate.as_str().is_some_and(|v| !v.trim().is_empty())
            }
        };
        ensure!(
            valid,
            "The JSON field does not match the chosen destination"
        );
        Ok(json!({(self.sample_url()):value}))
    }
}

pub(in crate::dx) fn insert_demo_response(bundle: &str, responses: &mut Value) {
    let Some(line) = bundle.lines().next().and_then(|s| s.strip_prefix(PREFIX)) else {
        return;
    };
    let Ok(Recipe {
        source: Some(source),
        ..
    }) = serde_json::from_str::<Recipe>(line)
    else {
        return;
    };
    if let Ok(Value::Object(entries)) = source.responses(SAMPLE_BODY)
        && let Some(output) = responses.as_object_mut()
    {
        output.extend(entries);
    }
}
