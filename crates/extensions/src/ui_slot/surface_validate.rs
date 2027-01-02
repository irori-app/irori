//! Strict off-UI-thread parser and validator for unified declarative surfaces.

#[path = "surface_validate_nodes.rs"]
mod items;

use std::collections::HashSet;

use anyhow::{Result, bail, ensure};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::{
    ALLOWED_SURFACE_ICONS, ExtSurface, MAX_RICH_CHARS, MAX_SURFACE_DEPTH, MAX_SURFACE_NODES,
    MAX_SURFACE_STATE_BYTES, MAX_SURFACE_TEXT_CHARS, MAX_TITLE_CHARS, MAX_WIDGET_ACTIONS,
    MAX_WIZARD_STEPS, SURFACE_VERSION, SurfaceEffect, SurfaceFrame, SurfaceNode, TabItem,
    WizardStep, validate_effects,
};
use crate::ui_slot::image_url_allowed;

pub(super) const MAX_URL_CHARS: usize = 2048;

/// Returns `true` for invisible Unicode format/bidi control characters that
/// must never appear in extension UI text, notifications, or manifests.
pub fn has_forbidden_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}'
    )
}

/// Validate a declarative text string against length, control-char, and
/// invisible/bidi Unicode format-character rules.
pub fn sanitize_clean_text(
    field: &str,
    raw: &str,
    max_chars: usize,
    allow_newlines: bool,
) -> Result<String> {
    ensure!(
        raw.chars().count() <= max_chars,
        "surface field `{field}` exceeds {max_chars} characters"
    );
    for c in raw.chars() {
        if has_forbidden_format_char(c) {
            bail!("surface field `{field}` contains forbidden invisible/bidi Unicode character");
        }
        if c.is_control() && !(allow_newlines && matches!(c, '\n' | '\r' | '\t')) {
            bail!("surface field `{field}` contains forbidden control character");
        }
    }
    Ok(raw.to_owned())
}

/// Validate that a serialized surface `state` stays within [`MAX_SURFACE_STATE_BYTES`].
pub fn validate_state_size(state: &Value) -> Result<()> {
    let bytes = serde_json::to_vec(state)?;
    ensure!(
        bytes.len() <= MAX_SURFACE_STATE_BYTES,
        "surface state exceeds {MAX_SURFACE_STATE_BYTES} bytes"
    );
    Ok(())
}

fn valid_safe_asset_path(rel: &str) -> bool {
    !rel.is_empty()
        && rel.len() <= 256
        && !rel.starts_with('/')
        && !rel.contains('\\')
        && !rel.contains("..")
        && !rel
            .chars()
            .any(|c| c.is_control() || has_forbidden_format_char(c))
}

/// Check whether `src` is permitted for an `image` node or `backgroundImage`.
pub fn is_valid_image_src(src: &str, allowed_hosts: &[String]) -> bool {
    if src.is_empty() || src.chars().count() > MAX_URL_CHARS {
        return false;
    }
    if src
        .chars()
        .any(|c| c.is_control() || has_forbidden_format_char(c))
    {
        return false;
    }
    if let Some(key) = src
        .strip_prefix("game-art:")
        .or_else(|| src.strip_prefix("game-hero:"))
    {
        return !key.trim().is_empty() && key.len() <= 256 && !key.chars().any(char::is_whitespace);
    }
    if let Some(rel) = src.strip_prefix("ext-asset:") {
        let lower = rel.to_ascii_lowercase();
        let raster = lower.ends_with(".png")
            || lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".webp")
            || lower.ends_with(".gif")
            || lower.ends_with(".avif");
        return valid_safe_asset_path(rel) && raster;
    }
    if src.starts_with("https://") {
        if allowed_hosts.is_empty() {
            return crate::ui_slot::validate_https_href(src).is_ok();
        }
        return image_url_allowed(src, allowed_hosts).is_ok();
    }
    false
}

/// Check whether `src` is permitted for a `video` node (`ext-asset:` or `handle:` only).
pub fn is_valid_video_src(src: &str) -> bool {
    if let Some(rel) = src.strip_prefix("ext-asset:") {
        let lower = rel.to_ascii_lowercase();
        let vid = lower.ends_with(".mp4") || lower.ends_with(".webm") || lower.ends_with(".mkv");
        return valid_safe_asset_path(rel) && vid;
    }
    if let Some(handle) = src.strip_prefix("handle:") {
        return (1..=128).contains(&handle.len())
            && handle
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    }
    false
}

/// Parse and strictly validate a complete `ui.surface` response frame off the UI thread.
pub fn parse_surface_frame(
    ext_id: &str,
    surface_id: &str,
    value: Value,
    allowed_hosts: &[String],
) -> Result<SurfaceFrame> {
    let obj = value
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("surface frame must be a JSON object"))?;
    let version = match obj.get("version") {
        None | Some(Value::Null) => SURFACE_VERSION,
        Some(v) => {
            let n = v
                .as_u64()
                .ok_or_else(|| anyhow::anyhow!("surface version must be an integer"))?;
            ensure!(
                n == u64::from(SURFACE_VERSION),
                "unsupported surface version {n} (expected {SURFACE_VERSION})"
            );
            SURFACE_VERSION
        }
    };
    let state = obj.get("state").cloned().unwrap_or(Value::Null);
    validate_state_size(&state)?;
    let surface_val = obj
        .get("surface")
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("surface frame is missing `surface`"))?;
    let surface = parse_surface(ext_id, surface_id, surface_val, allowed_hosts)?;
    let effects: Vec<SurfaceEffect> = match obj.get("effects") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| anyhow::anyhow!("invalid surface effects: {e}"))?,
    };
    validate_effects(&effects)?;
    Ok(SurfaceFrame {
        version,
        surface,
        state,
        effects,
    })
}

/// Parse and strictly validate an [`ExtSurface`] JSON object off the UI thread.
pub fn parse_surface(
    ext_id: &str,
    surface_id: &str,
    value: Value,
    allowed_hosts: &[String],
) -> Result<ExtSurface> {
    let obj = value
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("surface must be a JSON object"))?;
    if let Some(state) = obj.get("state") {
        validate_state_size(state)?;
    }
    let kind = obj
        .get("kind")
        .or_else(|| obj.get("surface"))
        .and_then(Value::as_str)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "surface is missing `kind` (dialog, wizard, page, sheet, widget, overlay)"
            )
        })?;
    let mut v = Validator::new(ext_id, surface_id, allowed_hosts);
    match kind {
        "dialog" => Ok(ExtSurface::Dialog {
            title: req_text(obj, "title", MAX_TITLE_CHARS, false)?,
            width: opt_choice(obj, "width")?,
            body: v.parse_nodes(obj.get("body"), 1)?,
            footer: v.parse_nodes(obj.get("footer"), 1)?,
        }),
        "wizard" => {
            let raw_steps = obj
                .get("steps")
                .and_then(Value::as_array)
                .ok_or_else(|| anyhow::anyhow!("wizard requires a non-empty `steps` array"))?;
            ensure!(
                !raw_steps.is_empty() && raw_steps.len() <= MAX_WIZARD_STEPS,
                "wizard must have 1..={MAX_WIZARD_STEPS} steps"
            );
            let mut steps = Vec::with_capacity(raw_steps.len());
            let mut step_ids = HashSet::new();
            for s in raw_steps {
                let so = s
                    .as_object()
                    .ok_or_else(|| anyhow::anyhow!("wizard step must be an object"))?;
                let sid = req_ident(so, "id")?;
                ensure!(
                    step_ids.insert(sid.clone()),
                    "duplicate wizard step id `{sid}`"
                );
                steps.push(WizardStep {
                    id: sid,
                    title: req_text(so, "title", MAX_TITLE_CHARS, false)?,
                    body: v.parse_nodes(so.get("body"), 1)?,
                    footer: v.parse_nodes(so.get("footer"), 1)?,
                });
            }
            let current_step = field_any(obj, "currentStep", "current_step")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            ensure!(
                current_step < steps.len(),
                "wizard currentStep {current_step} is out of range"
            );
            Ok(ExtSurface::Wizard {
                title: req_text(obj, "title", MAX_TITLE_CHARS, false)?,
                steps,
                current_step,
            })
        }
        "page" => Ok(ExtSurface::Page {
            title: req_text(obj, "title", MAX_TITLE_CHARS, false)?,
            max_width: bounded_u16(obj, "maxWidth", "max_width", 320, 4096)?,
            body: v.parse_nodes(obj.get("body"), 1)?,
        }),
        "sheet" => Ok(ExtSurface::Sheet {
            title: req_text(obj, "title", MAX_TITLE_CHARS, false)?,
            body: v.parse_nodes(obj.get("body"), 1)?,
        }),
        "widget" => {
            let body = v.parse_nodes(obj.get("body"), 1)?;
            let actions = v.parse_nodes(obj.get("actions"), 1)?;
            ensure!(
                actions.len() <= MAX_WIDGET_ACTIONS,
                "widget allows at most {MAX_WIDGET_ACTIONS} actions"
            );
            ensure!(
                actions.iter().all(|a| matches!(
                    a,
                    SurfaceNode::Button {
                        icon: Some(_),
                        confirm: None,
                        ..
                    }
                )),
                "widget actions must be icon buttons without confirm"
            );
            Ok(ExtSurface::Widget { body, actions })
        }
        "overlay" => Ok(ExtSurface::Overlay {
            body: v.parse_nodes(obj.get("body"), 1)?,
            dismissible: opt_flag(obj, "dismissible", true)?,
            on_dismiss: opt_ident_any(obj, "onDismiss", "on_dismiss")?,
        }),
        other => bail!("unknown surface kind `{other}`"),
    }
}

pub(super) fn field_any<'a>(
    obj: &'a Map<String, Value>,
    camel: &str,
    snake: &str,
) -> Option<&'a Value> {
    obj.get(camel).or_else(|| obj.get(snake))
}

pub(super) fn opt_flag(obj: &Map<String, Value>, name: &str, default: bool) -> Result<bool> {
    match obj.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => bail!("surface field `{name}` must be a boolean"),
    }
}

pub(super) fn opt_choice<T: DeserializeOwned + Default>(
    obj: &Map<String, Value>,
    name: &str,
) -> Result<T> {
    match obj.get(name) {
        None | Some(Value::Null) => Ok(T::default()),
        Some(v @ Value::String(_)) => {
            T::deserialize(v).map_err(|e| anyhow::anyhow!("invalid `{name}`: {e}"))
        }
        Some(_) => bail!("surface field `{name}` must be a string"),
    }
}

pub(super) fn bounded_u16(
    obj: &Map<String, Value>,
    camel: &str,
    snake: &str,
    min: u16,
    max: u16,
) -> Result<Option<u16>> {
    match field_any(obj, camel, snake) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| (min..=max).contains(n))
            .map(Some)
            .ok_or_else(|| anyhow::anyhow!("{camel} must be a whole number in {min}..={max}")),
    }
}

pub(super) fn req_text(
    obj: &Map<String, Value>,
    name: &str,
    max_chars: usize,
    allow_newlines: bool,
) -> Result<String> {
    let raw = obj
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("surface field `{name}` must be a string"))?;
    ensure!(
        !raw.trim().is_empty(),
        "surface field `{name}` must not be empty"
    );
    sanitize_clean_text(name, raw, max_chars, allow_newlines)
}

pub(super) fn opt_text(
    obj: &Map<String, Value>,
    camel: &str,
    snake: &str,
    max_chars: usize,
    allow_newlines: bool,
) -> Result<Option<String>> {
    match field_any(obj, camel, snake) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(sanitize_clean_text(
            camel,
            s,
            max_chars,
            allow_newlines,
        )?)),
        Some(_) => bail!("surface field `{camel}` must be a string"),
    }
}

fn valid_ident_str(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

pub(super) fn req_ident(obj: &Map<String, Value>, name: &str) -> Result<String> {
    let raw = obj
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("surface field `{name}` must be a string identifier"))?;
    ensure!(valid_ident_str(raw), "invalid identifier `{name}`");
    Ok(raw.to_owned())
}

pub(super) fn opt_ident_any(
    obj: &Map<String, Value>,
    camel: &str,
    snake: &str,
) -> Result<Option<String>> {
    match field_any(obj, camel, snake) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            ensure!(valid_ident_str(s), "invalid identifier `{camel}`");
            Ok(Some(s.clone()))
        }
        Some(_) => bail!("surface field `{camel}` must be a string identifier"),
    }
}

pub(super) fn opt_icon(obj: &Map<String, Value>) -> Result<Option<String>> {
    match obj.get("icon") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            ensure!(
                ALLOWED_SURFACE_ICONS.contains(&s.as_str()),
                "unknown surface icon `{s}`"
            );
            Ok(Some(s.clone()))
        }
        Some(_) => bail!("icon must be a string"),
    }
}

struct Validator<'a> {
    prefix: String,
    allowed_hosts: &'a [String],
    nodes: usize,
    auto_id: usize,
    seen_ids: HashSet<String>,
}

impl<'a> Validator<'a> {
    fn new(ext_id: &str, surface_id: &str, allowed_hosts: &'a [String]) -> Self {
        Self {
            prefix: format!("ext:{ext_id}:{surface_id}:"),
            allowed_hosts,
            nodes: 0,
            auto_id: 0,
            seen_ids: HashSet::new(),
        }
    }

    fn alloc_id(&mut self, obj: &Map<String, Value>) -> Result<String> {
        let local = match obj.get("id") {
            Some(Value::String(s)) if !s.is_empty() => {
                ensure!(valid_ident_str(s), "invalid node id `{s}`");
                s.clone()
            }
            None | Some(Value::Null) => {
                self.auto_id += 1;
                format!("n{}", self.auto_id)
            }
            Some(_) => bail!("node `id` must be a string"),
        };
        let full = format!("{}{local}", self.prefix);
        ensure!(
            self.seen_ids.insert(full.clone()),
            "duplicate node id `{full}`"
        );
        Ok(full)
    }

    fn parse_nodes(&mut self, raw: Option<&Value>, depth: usize) -> Result<Vec<SurfaceNode>> {
        let Some(val) = raw else {
            return Ok(Vec::new());
        };
        if val.is_null() {
            return Ok(Vec::new());
        }
        let arr = val
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("surface children/body must be an array"))?;
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            out.push(self.parse_node(item, depth)?);
        }
        Ok(out)
    }

    fn parse_node(&mut self, val: &Value, depth: usize) -> Result<SurfaceNode> {
        ensure!(
            depth <= MAX_SURFACE_DEPTH,
            "surface exceeds maximum depth of {MAX_SURFACE_DEPTH}"
        );
        self.nodes += 1;
        ensure!(
            self.nodes <= MAX_SURFACE_NODES,
            "surface exceeds maximum of {MAX_SURFACE_NODES} nodes"
        );
        let obj = val
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("surface node must be an object"))?;
        let ty = obj
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("surface node is missing `type`"))?;
        let id = self.alloc_id(obj)?;
        if let Some(node) = self.parse_container_node(ty, id.clone(), obj, depth)? {
            return Ok(node);
        }
        if let Some(node) = self.parse_content_node(ty, id.clone(), obj)? {
            return Ok(node);
        }
        items::parse_input_or_action_node(ty, id, obj)
    }

    fn parse_container_node(
        &mut self,
        ty: &str,
        id: String,
        obj: &Map<String, Value>,
        depth: usize,
    ) -> Result<Option<SurfaceNode>> {
        let node = match ty {
            "layout" => SurfaceNode::Layout {
                id,
                style: items::parse_layout_style(obj)?,
                background_image: items::parse_background_image(obj, self.allowed_hosts)?,
                children: self.parse_nodes(obj.get("children"), depth + 1)?,
            },
            "disclosure" => SurfaceNode::Disclosure {
                id,
                title: req_text(obj, "title", MAX_TITLE_CHARS, false)?,
                open: opt_flag(obj, "open", false)?,
                children: self.parse_nodes(obj.get("children"), depth + 1)?,
            },
            "stack" | "column" => SurfaceNode::Stack {
                id,
                gap: opt_choice(obj, "gap")?,
                children: self.parse_nodes(obj.get("children"), depth + 1)?,
            },
            "row" => SurfaceNode::Row {
                id,
                gap: opt_choice(obj, "gap")?,
                wrap: opt_flag(obj, "wrap", false)?,
                children: self.parse_nodes(obj.get("children"), depth + 1)?,
            },
            "section" => SurfaceNode::Section {
                id,
                title: req_text(obj, "title", MAX_TITLE_CHARS, false)?,
                description: opt_text(
                    obj,
                    "description",
                    "description",
                    MAX_SURFACE_TEXT_CHARS,
                    false,
                )?,
                children: self.parse_nodes(obj.get("children"), depth + 1)?,
            },
            "card" => SurfaceNode::Card {
                id,
                title: opt_text(obj, "title", "title", MAX_TITLE_CHARS, false)?,
                tone: opt_choice(obj, "tone")?,
                background_image: items::parse_background_image(obj, self.allowed_hosts)?,
                children: self.parse_nodes(obj.get("children"), depth + 1)?,
            },
            "tabs" => {
                let raw_tabs = obj
                    .get("tabs")
                    .and_then(Value::as_array)
                    .ok_or_else(|| anyhow::anyhow!("tabs node requires `tabs` array"))?;
                ensure!(
                    !raw_tabs.is_empty() && raw_tabs.len() <= 16,
                    "tabs must have 1..=16 items"
                );
                let mut tabs = Vec::with_capacity(raw_tabs.len());
                let mut tab_ids = HashSet::new();
                for t in raw_tabs {
                    let to = t
                        .as_object()
                        .ok_or_else(|| anyhow::anyhow!("tab item must be an object"))?;
                    let tid = req_ident(to, "id")?;
                    ensure!(tab_ids.insert(tid.clone()), "duplicate tab id `{tid}`");
                    tabs.push(TabItem {
                        id: tid,
                        label: req_text(to, "label", MAX_TITLE_CHARS, false)?,
                        icon: opt_icon(to)?,
                        body: self.parse_nodes(to.get("body"), depth + 1)?,
                    });
                }
                SurfaceNode::Tabs {
                    id,
                    active: opt_ident_any(obj, "active", "active")?,
                    tabs,
                }
            }
            "divider" => SurfaceNode::Divider { id },
            "spacer" => SurfaceNode::Spacer {
                id,
                size: opt_choice(obj, "size")?,
            },
            _ => return Ok(None),
        };
        Ok(Some(node))
    }

    fn parse_content_node(
        &mut self,
        ty: &str,
        id: String,
        obj: &Map<String, Value>,
    ) -> Result<Option<SurfaceNode>> {
        let node = match ty {
            "text" => SurfaceNode::Text {
                id,
                text: sanitize_clean_text(
                    "text",
                    obj.get("text").and_then(Value::as_str).unwrap_or_default(),
                    MAX_SURFACE_TEXT_CHARS,
                    true,
                )?,
                tone: opt_choice(obj, "tone")?,
                size: opt_choice(obj, "size")?,
                bold: opt_flag(obj, "bold", false)?,
            },
            "rich" => SurfaceNode::Rich {
                id,
                markdown: sanitize_clean_text(
                    "rich.markdown",
                    obj.get("markdown")
                        .and_then(Value::as_str)
                        .ok_or_else(|| anyhow::anyhow!("rich node requires `markdown`"))?,
                    MAX_RICH_CHARS,
                    true,
                )?,
            },
            "image" => {
                let src = req_text(obj, "src", MAX_URL_CHARS, false)?;
                ensure!(
                    is_valid_image_src(&src, self.allowed_hosts),
                    "image src `{src}` is not allowed"
                );
                SurfaceNode::Image {
                    id,
                    src,
                    alt: opt_text(obj, "alt", "alt", MAX_TITLE_CHARS, false)?,
                    size: opt_choice(obj, "size")?,
                }
            }
            "video" => {
                let src = req_text(obj, "src", MAX_URL_CHARS, false)?;
                ensure!(
                    is_valid_video_src(&src),
                    "video src `{src}` must be ext-asset: or handle:"
                );
                let volume = obj
                    .get("volume")
                    .and_then(Value::as_f64)
                    .map(|n| n.clamp(0.0, 1.0) as f32)
                    .unwrap_or(1.0);
                SurfaceNode::Video {
                    id,
                    src,
                    size: opt_choice(obj, "size")?,
                    autoplay: opt_flag(obj, "autoplay", false)?,
                    looped: opt_flag(obj, "loop", false)? || opt_flag(obj, "looped", false)?,
                    muted: opt_flag(obj, "muted", true)?,
                    volume,
                    fit: opt_choice(obj, "fit")?,
                    on_end: opt_ident_any(obj, "onEnd", "on_end")?,
                }
            }
            "icon" => {
                let name = req_text(obj, "name", 64, false)?;
                ensure!(
                    ALLOWED_SURFACE_ICONS.contains(&name.as_str()),
                    "unknown icon `{name}`"
                );
                SurfaceNode::Icon {
                    id,
                    name,
                    tone: opt_choice(obj, "tone")?,
                    size: opt_choice(obj, "size")?,
                }
            }
            "badge" => SurfaceNode::Badge {
                id,
                size: opt_choice(obj, "size")?,
                preview_for: opt_ident_any(obj, "previewFor", "preview_for")?,
                text: req_text(
                    obj,
                    if obj.contains_key("text") {
                        "text"
                    } else {
                        "label"
                    },
                    MAX_TITLE_CHARS,
                    false,
                )?,
                tone: opt_choice(obj, "tone")?,
                icon: opt_icon(obj)?,
            },
            "kv" => SurfaceNode::Kv {
                id,
                items: items::parse_kv_items(obj)?,
            },
            "stat" => SurfaceNode::Stat {
                id,
                label: req_text(obj, "label", MAX_TITLE_CHARS, false)?,
                value: req_text(obj, "value", MAX_TITLE_CHARS, false)?,
                detail: opt_text(obj, "detail", "detail", MAX_TITLE_CHARS, false)?,
                tone: opt_choice(obj, "tone")?,
            },
            "banner" => SurfaceNode::Banner {
                id,
                title: opt_text(obj, "title", "title", MAX_TITLE_CHARS, false)?,
                text: req_text(obj, "text", MAX_SURFACE_TEXT_CHARS, true)?,
                tone: opt_choice(obj, "tone")?,
                icon: opt_icon(obj)?,
            },
            "empty" => SurfaceNode::Empty {
                id,
                title: req_text(obj, "title", MAX_TITLE_CHARS, false)?,
                detail: opt_text(obj, "detail", "detail", MAX_SURFACE_TEXT_CHARS, false)?,
                icon: opt_icon(obj)?,
                action_label: opt_text(obj, "actionLabel", "action_label", MAX_TITLE_CHARS, false)?,
                action: opt_ident_any(obj, "action", "action")?,
            },
            "progress" => {
                let value = match obj.get("value") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let n = v
                            .as_f64()
                            .filter(|n| n.is_finite() && (0.0..=1.0).contains(n))
                            .ok_or_else(|| {
                                anyhow::anyhow!("progress value must be in 0.0..=1.0")
                            })?;
                        Some(n)
                    }
                };
                SurfaceNode::Progress {
                    id,
                    label: opt_text(obj, "label", "label", MAX_TITLE_CHARS, false)?,
                    value,
                    indeterminate: opt_flag(obj, "indeterminate", value.is_none())?,
                }
            }
            "list" => SurfaceNode::List {
                id,
                items: items::parse_list_items(obj)?,
            },
            "table" => {
                let (columns, rows) = items::parse_table(obj)?;
                SurfaceNode::Table { id, columns, rows }
            }
            "gameGrid" | "game_grid" => {
                let keys = field_any(obj, "gameKeys", "game_keys")
                    .and_then(Value::as_array)
                    .ok_or_else(|| anyhow::anyhow!("gameGrid requires `gameKeys` array"))?;
                ensure!(keys.len() <= 500, "gameGrid exceeds 500 keys");
                let mut game_keys = Vec::with_capacity(keys.len());
                for k in keys {
                    let s = k
                        .as_str()
                        .ok_or_else(|| anyhow::anyhow!("gameKey must be a string"))?;
                    game_keys.push(sanitize_clean_text("gameKey", s, 256, false)?);
                }
                SurfaceNode::GameGrid {
                    id,
                    game_keys,
                    on_select: opt_ident_any(obj, "onSelect", "on_select")?,
                }
            }
            "externalGrid" | "external_grid" => SurfaceNode::ExternalGrid {
                id,
                items: items::parse_external_grid(obj, self.allowed_hosts)?,
                on_select: opt_ident_any(obj, "onSelect", "on_select")?,
            },
            "chart" => SurfaceNode::Chart {
                id,
                kind: opt_choice(obj, "kind")?,
                title: opt_text(obj, "title", "title", MAX_TITLE_CHARS, false)?,
                series: items::parse_chart_series(obj)?,
            },
            "diff" => SurfaceNode::Diff {
                id,
                items: items::parse_diff_items(obj)?,
            },
            _ => return Ok(None),
        };
        Ok(Some(node))
    }
}
