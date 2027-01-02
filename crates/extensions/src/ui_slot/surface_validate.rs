//! Strict off-UI-thread parser and validator for unified declarative surfaces.

use std::collections::HashSet;

use anyhow::{Result, bail, ensure};
use serde_json::Value;

use super::{
    BackgroundImage, ExtSurface, LayoutDirection, LayoutStyle, MAX_RICH_CHARS, MAX_SURFACE_DEPTH,
    MAX_SURFACE_NODES, MAX_SURFACE_STATE_BYTES, MAX_SURFACE_TEXT_CHARS, MAX_TITLE_CHARS,
    MAX_WIDGET_ACTIONS, MAX_WIZARD_STEPS, SURFACE_VERSION, SurfaceEffect, SurfaceFrame,
    SurfaceNode, SurfaceNodeKind as K, is_allowed_surface_icon, normalize_json, validate_effects,
};
use crate::ui_slot::{image_url_allowed, validate_https_href};

pub(crate) fn bad_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}'
        )
}

pub(crate) fn check_filters(fs: &[String]) -> bool {
    fs.len() <= 16
        && fs
            .iter()
            .all(|f| (1..=10).contains(&f.len()) && f.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub fn sanitize_clean_text(field: &str, raw: &str, max: usize, nl: bool) -> Result<String> {
    ensure!(
        raw.chars().count() <= max
            && raw
                .chars()
                .all(|c| !bad_char(c) || (nl && matches!(c, '\n' | '\r' | '\t'))),
        "surface `{field}` exceeds {max} chars or contains control/bidi char"
    );
    Ok(raw.to_owned())
}

pub(crate) fn validate_state_size(state: &Value) -> Result<()> {
    ensure!(
        serde_json::to_vec(state)?.len() <= MAX_SURFACE_STATE_BYTES,
        "surface state exceeds limit"
    );
    Ok(())
}

fn valid_ext_asset(rel: &str, exts: &[&str]) -> bool {
    !rel.is_empty()
        && rel.len() <= 256
        && !rel.starts_with('/')
        && !rel.contains(['\\'])
        && !rel.contains("..")
        && !rel.chars().any(bad_char)
        && exts.iter().any(|e| rel.to_ascii_lowercase().ends_with(e))
}

pub(crate) fn is_valid_image_src(src: &str, hosts: &[String]) -> bool {
    if src.is_empty() || src.chars().count() > 2048 || src.chars().any(bad_char) {
        return false;
    }
    if let Some(k) = src
        .strip_prefix("game-art:")
        .or_else(|| src.strip_prefix("game-hero:"))
    {
        return !k.trim().is_empty() && k.len() <= 256 && !k.chars().any(char::is_whitespace);
    }
    if let Some(rel) = src.strip_prefix("ext-asset:") {
        return valid_ext_asset(rel, &[".png", ".jpg", ".jpeg", ".webp", ".gif", ".avif"]);
    }
    src.starts_with("https://")
        && if hosts.is_empty() {
            validate_https_href(src).is_ok()
        } else {
            image_url_allowed(src, hosts).is_ok()
        }
}

pub(crate) fn is_valid_video_src(src: &str) -> bool {
    src.strip_prefix("ext-asset:")
        .is_some_and(|r| valid_ext_asset(r, &[".mp4", ".webm", ".mkv"]))
        || src.strip_prefix("handle:").is_some_and(|h| {
            (1..=128).contains(&h.len())
                && h.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        })
}

pub(crate) fn id_ok(f: &str, v: &str) -> Result<()> {
    let ok = (1..=128).contains(&v.len())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'));
    ensure!(ok, "surface `{f}` invalid id");
    Ok(())
}

fn oid(f: &str, v: &Option<String>) -> Result<()> {
    v.as_deref().map_or(Ok(()), |s| id_ok(f, s))
}
fn icon_ok(v: &Option<String>) -> Result<()> {
    match v.as_deref() {
        Some(ic) if !is_allowed_surface_icon(ic) => bail!("unsupported icon `{ic}`"),
        _ => Ok(()),
    }
}
fn txt(f: &str, s: &str, max: usize, nl: bool, req: bool) -> Result<()> {
    ensure!(!req || !s.trim().is_empty(), "surface `{f}` empty");
    sanitize_clean_text(f, s, max, nl).map(|_| ())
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
fn unit(v: f64) -> bool {
    v.is_finite() && (0.0..=1.0).contains(&v)
}

macro_rules! vchk {
    ($($kind:ident($($a:expr),+));* $(;)?) => {{ $(vchk!(@one $kind($($a),+))?;)* anyhow::Ok(()) }};
    (@one id($f:expr, $v:expr)) => { id_ok($f, $v) };
    (@one oid($f:expr, $v:expr)) => { oid($f, $v) };
    (@one ic($v:expr)) => { icon_ok($v) };
    (@one rt($f:expr, $v:expr)) => { rt($f, $v) };
    (@one ot($f:expr, $v:expr)) => { ot($f, $v) };
    (@one txt($f:expr, $v:expr, $m:expr, $n:expr, $r:expr)) => { txt($f, $v, $m, $n, $r) };
    (@one otxt($f:expr, $v:expr, $m:expr, $n:expr)) => { otxt($f, $v, $m, $n) };
    (@one cond($c:expr, $m:expr)) => { if $c { Ok(()) } else { Err(anyhow::anyhow!($m)) } };
}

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
    let raw_s = obj
        .get("surface")
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("missing `surface`"))?;
    let surface = parse_surface(ext_id, surface_id, raw_s, hosts)?;
    let mut eff_val = obj.get("effects").cloned().unwrap_or(Value::Array(vec![]));
    normalize_json(&mut eff_val, 0);
    let effects: Vec<SurfaceEffect> = if eff_val.is_null() {
        vec![]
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

pub(crate) fn parse_surface(
    ext_id: &str,
    surface_id: &str,
    mut value: Value,
    hosts: &[String],
) -> Result<ExtSurface> {
    let obj = value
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
            ensure!(self.seen.insert(id.clone()), "duplicate node id `{id}`");
            id.clone()
        };
        *id = format!("ext:{}:{}:{local}", self.ext_id, self.surface_id);
        Ok(())
    }

    fn check_bg(&self, bg: Option<&BackgroundImage>) -> Result<()> {
        let Some(bg) = bg else { return Ok(()) };
        sanitize_clean_text("backgroundImage.src", &bg.src, 2048, false)?;
        let ok = is_valid_image_src(&bg.src, self.hosts)
            && [bg.opacity, bg.position_x, bg.position_y]
                .into_iter()
                .all(|x| unit(f64::from(x)));
        ensure!(ok, "invalid backgroundImage");
        Ok(())
    }

    fn check_layout(s: &LayoutStyle) -> Result<()> {
        let ok = s.gap <= 64
            && s.padding <= 96
            && s.grow <= 12
            && s.radius.is_none_or(|r| r <= 64)
            && s.min_item_width.is_none_or(|w| (32..=2048).contains(&w))
            && s.max_width.is_none_or(|w| (32..=4096).contains(&w))
            && s.min_height.is_none_or(|h| h <= 1024)
            && s.basis.is_none_or(|b| b <= 2048)
            && (s.min_item_width.is_none() || s.wrap)
            && (!s.wrap || s.direction == LayoutDirection::Row);
        ensure!(ok, "invalid layout style");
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
                vchk!(rt("title", title); cond(!steps.is_empty() && steps.len() <= MAX_WIZARD_STEPS && *current_step < steps.len(), "invalid wizard steps"))?;
                steps.iter_mut().try_for_each(|s| {
                    vchk!(id("step.id", &s.id); rt("step.title", &s.title))?;
                    self.list(&mut s.body, 0)?;
                    self.list(&mut s.footer, 0)
                })
            }
            ExtSurface::Page {
                title,
                max_width,
                body,
            } => {
                vchk!(rt("title", title); cond(max_width.is_none_or(|w| (320..=2560).contains(&w)), "page maxWidth"))?;
                self.list(body, 0)
            }
            ExtSurface::Sheet { title, body } => {
                rt("title", title)?;
                self.list(body, 0)
            }
            ExtSurface::Widget { body, actions } => {
                ensure!(actions.len() <= MAX_WIDGET_ACTIONS, "widget actions cap");
                self.list(body, 0)?;
                self.list(actions, 0)
            }
        }
    }

    fn list(&mut self, nodes: &mut [SurfaceNode], depth: usize) -> Result<()> {
        nodes.iter_mut().try_for_each(|n| self.node(n, depth))
    }

    fn node(&mut self, node: &mut SurfaceNode, depth: usize) -> Result<()> {
        self.nodes += 1;
        ensure!(
            depth < MAX_SURFACE_DEPTH && self.nodes <= MAX_SURFACE_NODES,
            "surface limits"
        );
        self.assign_id(&mut node.id)?;
        match &mut node.kind {
            K::Layout {
                style,
                background_image,
                children,
            } => {
                Self::check_layout(style)?;
                self.check_bg(background_image.as_ref())?;
                self.list(children, depth + 1)
            }
            K::Disclosure(d) => {
                rt("disclosure.title", &d.title)?;
                self.list(&mut d.children, depth + 1)
            }
            K::Stack(b) | K::Row(b) => self.list(&mut b.children, depth + 1),
            K::Section(s) => {
                vchk!(rt("section.title", &s.title); otxt("section.desc", &s.description, MAX_SURFACE_TEXT_CHARS, true))?;
                self.list(&mut s.children, depth + 1)
            }
            K::Card {
                title,
                background_image,
                children,
                ..
            } => {
                ot("card.title", title)?;
                self.check_bg(background_image.as_ref())?;
                self.list(children, depth + 1)
            }
            K::Tabs { active, tabs } => {
                vchk!(oid("tabs.active", active); cond((1..=16).contains(&tabs.len()), "tabs cap"))?;
                tabs.iter_mut().try_for_each(|t| {
                    vchk!(id("tab.id", &t.id); rt("tab.label", &t.label); ic(&t.icon))?;
                    self.list(&mut t.body, depth + 1)
                })
            }
            k => self.leaf(k),
        }
    }

    fn leaf(&self, kind: &K) -> Result<()> {
        match kind {
            K::Divider | K::Spacer { .. } => Ok(()),
            K::Text(t) => txt("text", &t.text, MAX_SURFACE_TEXT_CHARS, true, false),
            K::Rich { markdown } => txt("rich.markdown", markdown, MAX_RICH_CHARS, true, false),
            K::Image(m) => {
                vchk!(cond(is_valid_image_src(&m.src, self.hosts), "image src"); ot("image.alt", &m.alt))
            }
            K::Video(m) => {
                vchk!(cond(is_valid_video_src(&m.src) && unit(f64::from(m.volume)), "video"); oid("video.onEnd", &m.on_end))
            }
            K::Icon(ic) => icon_ok(&Some(ic.name.clone())),
            K::Badge(b) => {
                vchk!(txt("badge.text", &b.text, 64, false, true); ic(&b.icon); oid("badge.previewFor", &b.preview_for))
            }
            K::Stat(s) => {
                vchk!(rt("stat.label", &s.label); rt("stat.value", &s.value); ot("stat.detail", &s.detail))
            }
            K::Banner(c) => {
                vchk!(ot("banner.title", &c.title); txt("banner.text", &c.text, MAX_SURFACE_TEXT_CHARS, true, true); ic(&c.icon))
            }
            K::Empty(c) => {
                vchk!(rt("empty.title", c.title.as_deref().unwrap_or("")); otxt("empty.detail", &c.detail, MAX_SURFACE_TEXT_CHARS, true); ic(&c.icon); ot("empty.actionLabel", &c.action_label); oid("empty.action", &c.action))
            }
            K::Progress(p) => {
                vchk!(ot("progress.label", &p.label); cond(p.value.is_none_or(unit), "progress"))
            }
            K::Kv { items } => {
                ensure!(items.len() <= 64, "kv cap");
                items.iter().try_for_each(|p| vchk!(rt("kv.label", &p.label); txt("kv.value", &p.value, MAX_SURFACE_TEXT_CHARS, false, false)))
            }
            K::List { items } => {
                ensure!(items.len() <= 200, "list cap");
                items.iter().try_for_each(|it| vchk!(id("list.id", &it.id); rt("list.title", &it.title); ot("list.subtitle", &it.subtitle); otxt("list.badge", &it.badge, 48, false); ic(&it.icon); oid("list.action", &it.action)))
            }
            K::Table { columns, rows } => {
                vchk!(cond(
                    (1..=12).contains(&columns.len()) && rows.len() <= 200,
                    "table cap"
                ))?;
                columns.iter().try_for_each(
                    |c| vchk!(id("table.key", &c.key); rt("table.label", &c.label)),
                )?;
                rows.iter().try_for_each(|r| {
                    vchk!(id("table.row.id", &r.id); oid("table.row.action", &r.action))?;
                    r.cells
                        .iter()
                        .try_for_each(|c| txt("table.cell", c, MAX_TITLE_CHARS, false, false))
                })
            }
            K::GameGrid {
                game_keys,
                on_select,
            } => {
                vchk!(cond(game_keys.len() <= 100, "gameGrid cap"); oid("gameGrid.onSelect", on_select))?;
                game_keys
                    .iter()
                    .try_for_each(|k| txt("gameGrid.key", k, 256, false, true))
            }
            K::ExternalGrid { items, on_select } => {
                vchk!(cond(items.len() <= 100, "eg cap"); oid("eg.onSelect", on_select))?;
                items.iter().try_for_each(|it| vchk!(id("eg.id", &it.id); rt("eg.title", &it.title); ot("eg.sub", &it.subtitle); otxt("eg.badge", &it.badge, 48, false); cond(it.image.as_deref().is_none_or(|i| is_valid_image_src(i, self.hosts)), "eg image")))
            }
            K::Chart { title, series, .. } => {
                vchk!(ot("chart.title", title); cond((1..=8).contains(&series.len()), "chart cap"))?;
                series.iter().try_for_each(|s| {
                    vchk!(rt("chart.label", &s.label); cond(s.points.len() <= 120, "chart pts"))?;
                    s.points.iter().try_for_each(|(l, v)| vchk!(txt("chart.pt", l, 64, false, false); cond(v.is_finite(), "non-finite")))
                })
            }
            K::Diff { items } => {
                ensure!(items.len() <= 100, "diff cap");
                items.iter().try_for_each(|d| vchk!(rt("diff.label", &d.label); txt("diff.b", &d.before, MAX_SURFACE_TEXT_CHARS, false, false); txt("diff.a", &d.after, MAX_SURFACE_TEXT_CHARS, false, false)))
            }
            K::TextInput(f) | K::Search(f) => {
                let m = if matches!(kind, K::Search(_)) {
                    256
                } else {
                    MAX_SURFACE_TEXT_CHARS
                };
                vchk!(id("name", &f.name); ot("label", &f.label); txt("value", &f.value, m, false, false); ot("placeholder", &f.placeholder); oid("onChange", &f.on_change); oid("onSubmit", &f.on_submit))
            }
            K::Number(n) => {
                let ok = n.value.is_finite()
                    && n.min.is_none_or(f64::is_finite)
                    && n.max.is_none_or(f64::is_finite)
                    && n.step.is_none_or(|s| s.is_finite() && s > 0.0);
                vchk!(id("name", &n.name); cond(ok, "number bounds"); ot("label", &n.label); oid("onChange", &n.on_change))
            }
            K::Switch(t) | K::Checkbox(t) => {
                vchk!(id("name", &t.name); rt("label", &t.label); oid("onChange", &t.on_change))
            }
            K::Select(c) | K::Segmented(c) => {
                vchk!(id("name", &c.name); ot("label", &c.label); ot("value", &c.value); cond((1..=64).contains(&c.options.len()), "opts cap"); oid("onChange", &c.on_change))?;
                c.options.iter().try_for_each(
                    |o| vchk!(rt("opt.v", &o.value); rt("opt.l", &o.label); ic(&o.icon)),
                )
            }
            K::FolderPicker(p) | K::FilePicker(p) => {
                vchk!(id("name", &p.name); id("pickId", &p.pick_id); oid("handleId", &p.handle_id); ot("label", &p.label); ot("display", &p.display); cond(!matches!(kind, K::FilePicker(_)) || check_filters(&p.filters), "filters"); oid("onPick", &p.on_pick))
            }
            K::Button(b) => {
                vchk!(rt("btn.label", &b.label); ic(&b.icon); id("btn.action", &b.action); otxt("btn.confirm", &b.confirm, 240, false))
            }
            K::Link(l) => {
                validate_https_href(&l.url)?;
                vchk!(rt("link.label", &l.label); ic(&l.icon))
            }
            K::Unsupported { raw_type } => txt("unsupported.rawType", raw_type, 64, false, false),
            _ => Ok(()),
        }
    }
}
