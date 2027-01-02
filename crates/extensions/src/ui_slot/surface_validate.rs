//! Strict off-UI-thread parser and validator for unified declarative surfaces.

use std::collections::HashSet;

use anyhow::{Result, bail, ensure};
use serde_json::{Map, Value};

use super::{
    BackgroundImage, ExtSurface, LayoutDirection, LayoutStyle, MAX_RICH_CHARS, MAX_SURFACE_DEPTH,
    MAX_SURFACE_NODES, MAX_SURFACE_STATE_BYTES, MAX_SURFACE_TEXT_CHARS, MAX_TITLE_CHARS,
    MAX_WIDGET_ACTIONS, MAX_WIZARD_STEPS, SURFACE_VERSION, SelectOption, SurfaceEffect,
    SurfaceFrame, SurfaceNode, is_allowed_surface_icon, normalize_json, validate_effects,
};
use crate::ui_slot::{image_url_allowed, validate_https_href};

/// Returns `true` for invisible Unicode format/bidi control characters.
pub(crate) fn has_forbidden_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{FEFF}'
    )
}

/// Validate a declarative text string against length, control-char, and bidi rules.
pub fn sanitize_clean_text(field: &str, raw: &str, max: usize, nl: bool) -> Result<String> {
    ensure!(
        raw.chars().count() <= max,
        "surface `{field}` exceeds {max} chars"
    );
    for c in raw.chars() {
        if has_forbidden_format_char(c) {
            bail!("surface `{field}` contains forbidden invisible/bidi Unicode character");
        }
        if c.is_control() && !(nl && matches!(c, '\n' | '\r' | '\t')) {
            bail!("surface `{field}` contains forbidden control character");
        }
    }
    Ok(raw.to_owned())
}

/// Validate that serialized surface `state` stays within [`MAX_SURFACE_STATE_BYTES`].
pub(crate) fn validate_state_size(state: &Value) -> Result<()> {
    ensure!(
        serde_json::to_vec(state)?.len() <= MAX_SURFACE_STATE_BYTES,
        "surface state exceeds limit"
    );
    Ok(())
}

fn safe_rel(rel: &str) -> bool {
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
pub(crate) fn is_valid_image_src(src: &str, hosts: &[String]) -> bool {
    if src.is_empty()
        || src.chars().count() > 2048
        || src
            .chars()
            .any(|c| c.is_control() || has_forbidden_format_char(c))
    {
        return false;
    }
    if let Some(k) = src
        .strip_prefix("game-art:")
        .or_else(|| src.strip_prefix("game-hero:"))
    {
        return !k.trim().is_empty() && k.len() <= 256 && !k.chars().any(char::is_whitespace);
    }
    if let Some(rel) = src.strip_prefix("ext-asset:") {
        let low = rel.to_ascii_lowercase();
        return safe_rel(rel)
            && [".png", ".jpg", ".jpeg", ".webp", ".gif", ".avif"]
                .iter()
                .any(|e| low.ends_with(e));
    }
    src.starts_with("https://")
        && if hosts.is_empty() {
            validate_https_href(src).is_ok()
        } else {
            image_url_allowed(src, hosts).is_ok()
        }
}

/// Check whether `src` is permitted for a `video` node (`ext-asset:` or `handle:` only).
pub(crate) fn is_valid_video_src(src: &str) -> bool {
    if let Some(rel) = src.strip_prefix("ext-asset:") {
        let low = rel.to_ascii_lowercase();
        return safe_rel(rel) && [".mp4", ".webm", ".mkv"].iter().any(|e| low.ends_with(e));
    }
    src.strip_prefix("handle:").is_some_and(|h| {
        (1..=128).contains(&h.len())
            && h.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    })
}

fn id_ok(f: &str, v: &str) -> Result<()> {
    ensure!(
        !v.is_empty()
            && v.len() <= 128
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':')),
        "surface `{f}` is not a valid identifier"
    );
    Ok(())
}
fn oid(f: &str, v: &Option<String>) -> Result<()> {
    v.as_deref().map_or(Ok(()), |s| id_ok(f, s))
}
fn icon_ok(v: &Option<String>) -> Result<()> {
    v.as_deref().map_or(Ok(()), |ic| {
        ensure!(
            is_allowed_surface_icon(ic),
            "unsupported surface icon `{ic}`"
        );
        Ok(())
    })
}
fn txt(f: &str, s: &str, max: usize, nl: bool, req: bool) -> Result<()> {
    ensure!(
        !req || !s.trim().is_empty(),
        "surface `{f}` must not be empty"
    );
    sanitize_clean_text(f, s, max, nl)?;
    Ok(())
}
fn otxt(f: &str, s: &Option<String>, max: usize, nl: bool) -> Result<()> {
    s.as_deref().map_or(Ok(()), |v| txt(f, v, max, nl, false))
}
fn rt(f: &str, s: &str) -> Result<()> {
    txt(f, s, MAX_TITLE_CHARS, false, true)
}
fn ot(f: &str, s: &Option<String>) -> Result<()> {
    otxt(f, s, MAX_TITLE_CHARS, false)
}

/// Parse and strictly validate a complete `ui.surface` response frame off the UI thread.
pub fn parse_surface_frame(
    ext_id: &str,
    surface_id: &str,
    value: Value,
    hosts: &[String],
) -> Result<SurfaceFrame> {
    let obj = value
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("surface frame must be a JSON object"))?;
    if let Some(v) = obj.get("version").filter(|v| !v.is_null()) {
        ensure!(
            v.as_u64() == Some(u64::from(SURFACE_VERSION)),
            "unsupported surface version"
        );
    }
    let state = obj.get("state").cloned().unwrap_or(Value::Null);
    validate_state_size(&state)?;
    let surface_val = obj
        .get("surface")
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("missing `surface`"))?;
    let surface = parse_surface(ext_id, surface_id, surface_val, hosts)?;
    let mut eff_val = obj
        .get("effects")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    normalize_json(&mut eff_val, 0);
    let effects: Vec<SurfaceEffect> = if eff_val.is_null() {
        Vec::new()
    } else {
        serde_json::from_value(eff_val)?
    };
    validate_effects(&effects)?;
    Ok(SurfaceFrame {
        version: SURFACE_VERSION,
        surface,
        state,
        effects,
    })
}

/// Parse and strictly validate an [`ExtSurface`] JSON object off the UI thread.
pub(crate) fn parse_surface(
    ext_id: &str,
    surface_id: &str,
    mut value: Value,
    hosts: &[String],
) -> Result<ExtSurface> {
    let obj: &mut Map<String, Value> = value
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("surface must be an object"))?;
    if let Some(state) = obj.get("state") {
        validate_state_size(state)?;
    }
    if !obj.contains_key("kind")
        && let Some(s) = obj.get("surface").cloned()
    {
        obj.insert("kind".into(), s);
    }
    normalize_json(&mut value, 0);
    let mut surface: ExtSurface =
        serde_json::from_value(value).map_err(|e| anyhow::anyhow!("invalid surface: {e}"))?;
    Validator {
        ext_id,
        surface_id,
        hosts,
        nodes: 0,
        seq: 0,
        seen: HashSet::new(),
    }
    .check_surface(&mut surface)?;
    Ok(surface)
}

struct Validator<'a> {
    ext_id: &'a str,
    surface_id: &'a str,
    hosts: &'a [String],
    nodes: usize,
    seq: usize,
    seen: HashSet<String>,
}

impl Validator<'_> {
    fn assign_id(&mut self, id: &mut String) -> Result<()> {
        let local = if id.is_empty() {
            self.seq += 1;
            format!("n{}", self.seq)
        } else {
            id_ok("id", id)?;
            ensure!(
                self.seen.insert(id.clone()),
                "duplicate surface node id `{id}`"
            );
            id.clone()
        };
        *id = format!("ext:{}:{}:{local}", self.ext_id, self.surface_id);
        Ok(())
    }

    fn check_bg(&self, bg: Option<&BackgroundImage>) -> Result<()> {
        let Some(bg) = bg else { return Ok(()) };
        sanitize_clean_text("backgroundImage.src", &bg.src, 2048, false)?;
        ensure!(
            is_valid_image_src(&bg.src, self.hosts),
            "backgroundImage src not allowed"
        );
        ensure!(
            [bg.opacity, bg.position_x, bg.position_y]
                .into_iter()
                .all(|x| x.is_finite() && (0.0..=1.0).contains(&x)),
            "backgroundImage coordinates/opacity out of 0..=1"
        );
        Ok(())
    }

    fn check_layout(s: &LayoutStyle) -> Result<()> {
        ensure!(
            s.gap <= 64
                && s.padding <= 96
                && s.grow <= 12
                && s.radius.is_none_or(|r| r <= 64)
                && s.min_item_width.is_none_or(|w| (32..=2048).contains(&w))
                && s.max_width.is_none_or(|w| (32..=4096).contains(&w))
                && s.min_height.is_none_or(|h| h <= 1024)
                && s.basis.is_none_or(|b| b <= 2048)
                && (s.min_item_width.is_none() || s.wrap)
                && (!s.wrap || s.direction == LayoutDirection::Row),
            "invalid layout style bounds or wrap/direction"
        );
        Ok(())
    }

    fn check_surface(&mut self, surface: &mut ExtSurface) -> Result<()> {
        match surface {
            ExtSurface::Overlay {
                body, on_dismiss, ..
            } => {
                oid("onDismiss", on_dismiss)?;
                self.list(body, 0)
            }
            ExtSurface::Dialog {
                title,
                body,
                footer,
                ..
            } => {
                rt("title", title)?;
                self.list(body, 0)?;
                self.list(footer, 0)
            }
            ExtSurface::Wizard {
                title,
                steps,
                current_step,
            } => {
                rt("title", title)?;
                ensure!(
                    !steps.is_empty()
                        && steps.len() <= MAX_WIZARD_STEPS
                        && *current_step < steps.len(),
                    "invalid wizard steps"
                );
                for step in steps {
                    id_ok("step.id", &step.id)?;
                    rt("step.title", &step.title)?;
                    self.list(&mut step.body, 0)?;
                    self.list(&mut step.footer, 0)?;
                }
                Ok(())
            }
            ExtSurface::Page {
                title,
                max_width,
                body,
            } => {
                rt("title", title)?;
                ensure!(
                    max_width.is_none_or(|w| (320..=2560).contains(&w)),
                    "page maxWidth out of range"
                );
                self.list(body, 0)
            }
            ExtSurface::Sheet { title, body } => {
                rt("title", title)?;
                self.list(body, 0)
            }
            ExtSurface::Widget { body, actions } => {
                ensure!(
                    actions.len() <= MAX_WIDGET_ACTIONS,
                    "widget allows at most {MAX_WIDGET_ACTIONS} actions"
                );
                self.list(body, 0)?;
                self.list(actions, 0)
            }
        }
    }

    fn list(&mut self, nodes: &mut [SurfaceNode], depth: usize) -> Result<()> {
        for n in nodes {
            self.node(n, depth)?;
        }
        Ok(())
    }

    fn node(&mut self, node: &mut SurfaceNode, depth: usize) -> Result<()> {
        ensure!(
            depth < MAX_SURFACE_DEPTH,
            "surface nesting exceeds max depth {MAX_SURFACE_DEPTH}"
        );
        self.nodes += 1;
        ensure!(
            self.nodes <= MAX_SURFACE_NODES,
            "surface exceeds max node count {MAX_SURFACE_NODES}"
        );
        self.assign_id(node.id_mut())?;
        match node {
            SurfaceNode::Layout {
                style,
                background_image,
                children,
                ..
            } => {
                Self::check_layout(style)?;
                self.check_bg(background_image.as_ref())?;
                self.list(children, depth + 1)
            }
            SurfaceNode::Disclosure {
                title, children, ..
            } => {
                rt("disclosure.title", title)?;
                self.list(children, depth + 1)
            }
            SurfaceNode::Stack { children, .. } | SurfaceNode::Row { children, .. } => {
                self.list(children, depth + 1)
            }
            SurfaceNode::Section {
                title,
                description,
                children,
                ..
            } => {
                rt("section.title", title)?;
                otxt(
                    "section.description",
                    description,
                    MAX_SURFACE_TEXT_CHARS,
                    true,
                )?;
                self.list(children, depth + 1)
            }
            SurfaceNode::Card {
                title,
                background_image,
                children,
                ..
            } => {
                ot("card.title", title)?;
                self.check_bg(background_image.as_ref())?;
                self.list(children, depth + 1)
            }
            SurfaceNode::Tabs { active, tabs, .. } => {
                oid("tabs.active", active)?;
                ensure!((1..=16).contains(&tabs.len()), "tabs requires 1..=16 tabs");
                for t in tabs {
                    id_ok("tab.id", &t.id)?;
                    rt("tab.label", &t.label)?;
                    icon_ok(&t.icon)?;
                    self.list(&mut t.body, depth + 1)?;
                }
                Ok(())
            }
            _ => self.leaf(node),
        }
    }

    fn leaf(&self, node: &SurfaceNode) -> Result<()> {
        match node {
            SurfaceNode::Divider { .. } | SurfaceNode::Spacer { .. } => Ok(()),
            SurfaceNode::Text { text, .. } => {
                txt("text", text, MAX_SURFACE_TEXT_CHARS, true, false)
            }
            SurfaceNode::Rich { markdown, .. } => {
                txt("rich.markdown", markdown, MAX_RICH_CHARS, true, false)
            }
            SurfaceNode::Image { src, alt, .. } => {
                ensure!(
                    is_valid_image_src(src, self.hosts),
                    "image src `{src}` is not allowed"
                );
                ot("image.alt", alt)
            }
            SurfaceNode::Video {
                src,
                volume,
                on_end,
                ..
            } => {
                ensure!(
                    is_valid_video_src(src),
                    "video src must use ext-asset: or handle:"
                );
                ensure!(
                    volume.is_finite() && (0.0..=1.0).contains(volume),
                    "video volume out of 0..=1"
                );
                oid("video.onEnd", on_end)
            }
            SurfaceNode::Icon { name, .. } => icon_ok(&Some(name.clone())),
            SurfaceNode::Badge {
                text,
                icon,
                preview_for,
                ..
            } => {
                txt("badge.text", text, 64, false, true)?;
                icon_ok(icon)?;
                oid("badge.previewFor", preview_for)
            }
            SurfaceNode::Stat {
                label,
                value,
                detail,
                ..
            } => {
                rt("stat.label", label)?;
                rt("stat.value", value)?;
                ot("stat.detail", detail)
            }
            SurfaceNode::Banner {
                title, text, icon, ..
            } => {
                ot("banner.title", title)?;
                txt("banner.text", text, MAX_SURFACE_TEXT_CHARS, true, true)?;
                icon_ok(icon)
            }
            SurfaceNode::Empty {
                title,
                detail,
                icon,
                action_label,
                action,
                ..
            } => {
                rt("empty.title", title)?;
                otxt("empty.detail", detail, MAX_SURFACE_TEXT_CHARS, true)?;
                icon_ok(icon)?;
                ot("empty.actionLabel", action_label)?;
                oid("empty.action", action)
            }
            SurfaceNode::Progress { label, value, .. } => {
                ot("progress.label", label)?;
                ensure!(
                    value.is_none_or(|v| v.is_finite() && (0.0..=1.0).contains(&v)),
                    "progress out of 0..=1"
                );
                Ok(())
            }
            _ => self.data_or_control(node),
        }
    }

    fn data_or_control(&self, node: &SurfaceNode) -> Result<()> {
        match node {
            SurfaceNode::Kv { items, .. } => {
                ensure!(items.len() <= 64, "kv allows <= 64 items");
                for p in items {
                    rt("kv.label", &p.label)?;
                    txt("kv.value", &p.value, MAX_SURFACE_TEXT_CHARS, false, false)?;
                }
                Ok(())
            }
            SurfaceNode::List { items, .. } => {
                ensure!(items.len() <= 200, "list allows <= 200 items");
                for it in items {
                    id_ok("list.id", &it.id)?;
                    rt("list.title", &it.title)?;
                    ot("list.subtitle", &it.subtitle)?;
                    otxt("list.badge", &it.badge, 48, false)?;
                    icon_ok(&it.icon)?;
                    oid("list.action", &it.action)?;
                }
                Ok(())
            }
            SurfaceNode::Table { columns, rows, .. } => {
                ensure!(
                    (1..=12).contains(&columns.len()) && rows.len() <= 200,
                    "table exceeds caps"
                );
                for c in columns {
                    id_ok("table.key", &c.key)?;
                    rt("table.label", &c.label)?;
                }
                for r in rows {
                    id_ok("table.row.id", &r.id)?;
                    oid("table.row.action", &r.action)?;
                    for cell in &r.cells {
                        txt("table.cell", cell, MAX_TITLE_CHARS, false, false)?;
                    }
                }
                Ok(())
            }
            SurfaceNode::GameGrid {
                game_keys,
                on_select,
                ..
            } => {
                ensure!(game_keys.len() <= 100, "gameGrid allows <= 100 games");
                for k in game_keys {
                    txt("gameGrid.key", k, 256, false, true)?;
                }
                oid("gameGrid.onSelect", on_select)
            }
            SurfaceNode::ExternalGrid {
                items, on_select, ..
            } => {
                ensure!(items.len() <= 100, "externalGrid allows <= 100 items");
                for it in items {
                    id_ok("externalGrid.id", &it.id)?;
                    rt("externalGrid.title", &it.title)?;
                    ot("externalGrid.subtitle", &it.subtitle)?;
                    otxt("externalGrid.badge", &it.badge, 48, false)?;
                    if let Some(img) = &it.image {
                        ensure!(
                            is_valid_image_src(img, self.hosts),
                            "externalGrid image not allowed"
                        );
                    }
                }
                oid("externalGrid.onSelect", on_select)
            }
            SurfaceNode::Chart { title, series, .. } => {
                ot("chart.title", title)?;
                ensure!(
                    (1..=8).contains(&series.len()),
                    "chart requires 1..=8 series"
                );
                for s in series {
                    rt("chart.label", &s.label)?;
                    ensure!(s.points.len() <= 120, "chart series exceeds 120 points");
                    for (lbl, val) in &s.points {
                        txt("chart.point", lbl, 64, false, false)?;
                        ensure!(val.is_finite(), "chart value non-finite");
                    }
                }
                Ok(())
            }
            SurfaceNode::Diff { items, .. } => {
                ensure!(items.len() <= 100, "diff allows <= 100 items");
                for d in items {
                    rt("diff.label", &d.label)?;
                    txt(
                        "diff.before",
                        &d.before,
                        MAX_SURFACE_TEXT_CHARS,
                        false,
                        false,
                    )?;
                    txt("diff.after", &d.after, MAX_SURFACE_TEXT_CHARS, false, false)?;
                }
                Ok(())
            }
            _ => self.control(node),
        }
    }

    fn control(&self, node: &SurfaceNode) -> Result<()> {
        let opts_ok = |opts: &[SelectOption]| -> Result<()> {
            ensure!(
                (1..=64).contains(&opts.len()),
                "options requires 1..=64 items"
            );
            for o in opts {
                rt("option.value", &o.value)?;
                rt("option.label", &o.label)?;
                icon_ok(&o.icon)?;
            }
            Ok(())
        };
        match node {
            SurfaceNode::TextInput {
                name,
                label,
                value,
                placeholder,
                on_change,
                ..
            } => {
                id_ok("name", name)?;
                ot("label", label)?;
                txt("value", value, MAX_SURFACE_TEXT_CHARS, false, false)?;
                ot("placeholder", placeholder)?;
                oid("onChange", on_change)
            }
            SurfaceNode::Search {
                name,
                value,
                placeholder,
                on_change,
                on_submit,
                ..
            } => {
                id_ok("name", name)?;
                txt("value", value, 256, false, false)?;
                ot("placeholder", placeholder)?;
                oid("onChange", on_change)?;
                oid("onSubmit", on_submit)
            }
            SurfaceNode::Number {
                name,
                label,
                value,
                min,
                max,
                step,
                on_change,
                ..
            } => {
                id_ok("name", name)?;
                ensure!(
                    value.is_finite()
                        && min.is_none_or(f64::is_finite)
                        && max.is_none_or(f64::is_finite)
                        && step.is_none_or(|s| s.is_finite() && s > 0.0),
                    "invalid number bounds"
                );
                ot("label", label)?;
                oid("onChange", on_change)
            }
            SurfaceNode::Switch {
                name,
                label,
                on_change,
                ..
            }
            | SurfaceNode::Checkbox {
                name,
                label,
                on_change,
                ..
            } => {
                id_ok("name", name)?;
                rt("label", label)?;
                oid("onChange", on_change)
            }
            SurfaceNode::Select {
                name,
                label,
                value,
                options,
                on_change,
                ..
            }
            | SurfaceNode::Segmented {
                name,
                label,
                value,
                options,
                on_change,
                ..
            } => {
                id_ok("name", name)?;
                ot("label", label)?;
                ot("value", value)?;
                opts_ok(options)?;
                oid("onChange", on_change)
            }
            SurfaceNode::FolderPicker {
                name,
                label,
                pick_id,
                handle_id,
                display,
                on_pick,
                ..
            }
            | SurfaceNode::FilePicker {
                name,
                label,
                pick_id,
                handle_id,
                display,
                on_pick,
                ..
            } => {
                id_ok("name", name)?;
                id_ok("pickId", pick_id)?;
                oid("handleId", handle_id)?;
                ot("label", label)?;
                ot("display", display)?;
                if let SurfaceNode::FilePicker { filters, .. } = node {
                    ensure!(
                        filters.len() <= 16
                            && filters.iter().all(|f| (1..=10).contains(&f.len())
                                && f.bytes().all(|b| b.is_ascii_alphanumeric())),
                        "invalid filePicker filters"
                    );
                }
                oid("onPick", on_pick)
            }
            SurfaceNode::Button {
                label,
                icon,
                action,
                confirm,
                ..
            } => {
                rt("button.label", label)?;
                icon_ok(icon)?;
                id_ok("button.action", action)?;
                otxt("button.confirm", confirm, 240, false)
            }
            SurfaceNode::Link {
                label, url, icon, ..
            } => {
                rt("link.label", label)?;
                validate_https_href(url)?;
                icon_ok(icon)
            }
            SurfaceNode::Unsupported { raw_type, .. } => {
                txt("unsupported.rawType", raw_type, 64, false, false)
            }
            _ => Ok(()),
        }
    }
}
