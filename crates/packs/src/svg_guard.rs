//! Static SVG and raster icon security guard (`roxmltree`-based).
//!
//! Enforces strict declarative vector icon limits before any pack icon or glyph
//! reaches `usvg` / GPUI:
//! - File size `<= 64 KiB`
//! - Rejects `DOCTYPE` / `ENTITY` (XXE)
//! - Rejects `<script>`, `<foreignObject>`, `<image>`, `<text>` (and `<tspan>`,
//!   `<textPath>`, `<tref>`), `<style>`, `<filter>` (and filter primitives)
//! - Rejects `on*` event handlers and external references (`http:`, `https:`,
//!   `data:`, `file:`, `javascript:`, `//`)
//! - Rejects `<use>` cycles and expansion bombs (`> 32` expansions)
//! - Limits element count (`<= 256`), tree depth (`<= 16`), and explicit raster
//!   dimension metadata (`<= 256 px`).

use std::collections::{HashMap, HashSet};
use std::io::Cursor;

use anyhow::{Context as _, Result, bail};
use roxmltree::{Document, Node, NodeId, ParsingOptions};

/// Maximum SVG icon/glyph payload size (64 KiB).
pub const MAX_SVG_BYTES: usize = 64 * 1024;
/// Maximum XML element count in a single SVG.
pub const MAX_SVG_ELEMENTS: usize = 256;
/// Maximum XML element nesting depth in a single SVG.
pub const MAX_SVG_DEPTH: usize = 16;
/// Maximum total `<use>` expansion count across a single SVG.
pub const MAX_SVG_USE_EXPANSIONS: usize = 32;
/// Maximum allowed dimension (in pixels) for icon/glyph SVG metadata or raster icons.
pub const MAX_ICON_DIMENSION_PX: u32 = 256;
/// Maximum single raster glyph/icon payload size (256 KiB).
pub const MAX_RASTER_ICON_BYTES: usize = 256 * 1024;

const FORBIDDEN_ELEMENTS: &[&str] = &[
    "script",
    "foreignobject",
    "image",
    "text",
    "tspan",
    "textpath",
    "tref",
    "style",
    "filter",
    "feimage",
    "feflood",
    "fegaussianblur",
    "fecomponenttransfer",
    "fecomposite",
    "fedisplacementmap",
    "femerge",
    "femergenode",
    "femorphology",
    "feoffset",
    "fespecularlighting",
    "fetile",
    "feturbulence",
    "animate",
    "animatemotion",
    "animatetransform",
    "set",
    "iframe",
    "object",
    "embed",
    "audio",
    "video",
];

/// Summary metrics returned after validating an SVG payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SvgMetrics {
    pub bytes: usize,
    pub elements: usize,
    pub max_depth: usize,
    pub use_expansions: usize,
}

const FORBIDDEN_ATTR_PATTERNS: &[&[u8]] = &[
    b"http://",
    b"https://",
    b"file://",
    b"data:",
    b"javascript:",
    b"@import",
    b"expression(",
];

/// Zero-allocation ASCII case-insensitive substring search (`needle_lower` must
/// already be lowercase ASCII).
fn find_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> Option<usize> {
    if needle_lower.is_empty() {
        return Some(0);
    }
    haystack
        .windows(needle_lower.len())
        .position(|window| window.eq_ignore_ascii_case(needle_lower))
}

fn contains_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    find_ascii_ci(haystack, needle_lower).is_some()
}

/// Validate an untrusted SVG byte slice against all Irori pack security guards.
pub fn validate_svg_bytes(bytes: &[u8]) -> Result<SvgMetrics> {
    if bytes.is_empty() {
        bail!("SVG file is empty");
    }
    if bytes.len() > MAX_SVG_BYTES {
        bail!(
            "SVG size {} bytes exceeds maximum of {MAX_SVG_BYTES} bytes",
            bytes.len()
        );
    }
    let text = std::str::from_utf8(bytes).context("SVG is not valid UTF-8")?;
    if contains_ascii_ci(bytes, b"<!doctype") || contains_ascii_ci(bytes, b"<!entity") {
        bail!("SVG must not contain DOCTYPE or ENTITY declarations");
    }

    let doc = Document::parse_with_options(
        text,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 4096,
            ..ParsingOptions::default()
        },
    )
    .context("parse SVG XML")?;

    let root = doc.root_element();
    if !root.tag_name().name().eq_ignore_ascii_case("svg") {
        bail!(
            "SVG root element must be <svg>, found <{}>",
            root.tag_name().name()
        );
    }

    check_root_dimensions(root)?;

    let mut elements = 0usize;
    let mut max_depth = 0usize;
    let mut ids: HashMap<&str, NodeId> = HashMap::new();
    walk_element(root, 1, &mut elements, &mut max_depth, &mut ids)?;

    let mut use_expansions = 0usize;
    let mut active_stack: HashSet<NodeId> = HashSet::new();
    count_use_expansions(&doc, root, &ids, &mut active_stack, &mut use_expansions, 0)?;

    Ok(SvgMetrics {
        bytes: bytes.len(),
        elements,
        max_depth,
        use_expansions,
    })
}

/// Validate a raster icon or controller glyph (PNG/WebP/JPEG) dimension cap (`<= 256 px`).
pub fn validate_raster_icon_bytes(bytes: &[u8]) -> Result<(u32, u32)> {
    if bytes.is_empty() {
        bail!("raster icon is empty");
    }
    if bytes.len() > MAX_RASTER_ICON_BYTES {
        bail!(
            "raster icon size {} bytes exceeds {MAX_RASTER_ICON_BYTES} byte limit",
            bytes.len()
        );
    }
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .context("identify raster icon format")?;
    match reader.format() {
        Some(image::ImageFormat::Png | image::ImageFormat::WebP | image::ImageFormat::Jpeg) => {}
        other => bail!("unsupported raster icon format: {other:?}"),
    }
    let (w, h) = reader
        .into_dimensions()
        .context("read raster icon dimensions")?;
    if w == 0 || h == 0 {
        bail!("raster icon has zero dimension ({w}x{h})");
    }
    if w > MAX_ICON_DIMENSION_PX || h > MAX_ICON_DIMENSION_PX {
        bail!(
            "raster icon dimensions {w}x{h} exceed maximum {MAX_ICON_DIMENSION_PX}x{MAX_ICON_DIMENSION_PX} px"
        );
    }
    Ok((w, h))
}

fn check_root_dimensions(root: Node<'_, '_>) -> Result<()> {
    for attr_name in ["width", "height"] {
        if let Some(raw) = root.attribute(attr_name) {
            let px = parse_svg_length_px(raw)
                .with_context(|| format!("invalid SVG {attr_name} `{raw}`"))?;
            if px <= 0.0 || px > f64::from(MAX_ICON_DIMENSION_PX) {
                bail!(
                    "SVG {attr_name} `{raw}` ({px:.1} px) exceeds allowed range 1..={MAX_ICON_DIMENSION_PX} px"
                );
            }
        }
    }
    if let Some(vb) = root.attribute("viewBox") {
        let nums: Vec<f64> = vb
            .split(|c: char| c.is_ascii_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<f64>())
            .collect::<std::result::Result<Vec<_>, _>>()
            .with_context(|| format!("invalid SVG viewBox `{vb}`"))?;
        if nums.len() != 4 || nums.iter().any(|v| !v.is_finite()) {
            bail!("invalid SVG viewBox `{vb}` (expected 4 finite numbers)");
        }
        let w = nums.get(2).copied().unwrap_or(0.0);
        let h = nums.get(3).copied().unwrap_or(0.0);
        if w <= 0.0
            || h <= 0.0
            || w > f64::from(MAX_ICON_DIMENSION_PX)
            || h > f64::from(MAX_ICON_DIMENSION_PX)
        {
            bail!(
                "SVG viewBox dimensions {w:.1}x{h:.1} exceed maximum {MAX_ICON_DIMENSION_PX}x{MAX_ICON_DIMENSION_PX} px"
            );
        }
    }
    Ok(())
}

fn parse_svg_length_px(raw: &str) -> Result<f64> {
    let s = raw.trim();
    if s.is_empty() {
        bail!("empty length");
    }
    if s.ends_with('%') {
        bail!("percentage dimensions are not allowed on SVG icons");
    }
    let num_part = s.strip_suffix("px").unwrap_or(s).trim();
    let val: f64 = num_part.parse().context("parse numeric length")?;
    if !val.is_finite() {
        bail!("non-finite SVG length");
    }
    Ok(val)
}

fn walk_element<'a, 'd>(
    node: Node<'a, 'd>,
    depth: usize,
    elements: &mut usize,
    max_depth: &mut usize,
    ids: &mut HashMap<&'a str, NodeId>,
) -> Result<()> {
    if depth > MAX_SVG_DEPTH {
        bail!("SVG element depth {depth} exceeds maximum of {MAX_SVG_DEPTH}");
    }
    *elements = elements.saturating_add(1);
    if *elements > MAX_SVG_ELEMENTS {
        bail!("SVG element count exceeds maximum of {MAX_SVG_ELEMENTS}");
    }
    if depth > *max_depth {
        *max_depth = depth;
    }

    let tag = node.tag_name().name();
    if FORBIDDEN_ELEMENTS
        .iter()
        .any(|forbidden| tag.eq_ignore_ascii_case(forbidden))
    {
        bail!("forbidden SVG element <{tag}>");
    }

    for attr in node.attributes() {
        validate_attribute(tag, attr.name(), attr.value())?;
        if attr.name().eq_ignore_ascii_case("id") {
            let id_val = attr.value().trim();
            if !id_val.is_empty() {
                ids.insert(id_val, node.id());
            }
        }
    }

    for child in node.children() {
        if child.is_element() {
            walk_element(child, depth + 1, elements, max_depth, ids)?;
        }
    }
    Ok(())
}

fn validate_attribute(tag: &str, name: &str, value: &str) -> Result<()> {
    if name
        .as_bytes()
        .get(..2)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"on"))
    {
        bail!("forbidden SVG event handler attribute `{name}`");
    }
    let val_trim = value.trim();

    if name.eq_ignore_ascii_case("href") || name.eq_ignore_ascii_case("src") {
        if !tag.eq_ignore_ascii_case("use") {
            bail!("forbidden `{name}` reference on <{tag}>");
        }
        if !is_safe_local_fragment(val_trim) {
            bail!("SVG <use> `{name}` must reference a local #id, got `{val_trim}`");
        }
        return Ok(());
    }

    let val_bytes = val_trim.as_bytes();
    if FORBIDDEN_ATTR_PATTERNS
        .iter()
        .any(|pat| contains_ascii_ci(val_bytes, pat))
    {
        bail!("forbidden external or scripted reference in attribute `{name}`");
    }

    // Check any `url(...)` references: only local `#id` fragments are permitted.
    let mut scan = val_trim;
    while let Some(pos) = find_ascii_ci(scan.as_bytes(), b"url(") {
        let after = scan.get(pos + 4..).unwrap_or("");
        let inner = after
            .split(')')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches(['"', '\''])
            .trim();
        if !is_safe_local_fragment(inner) {
            bail!("forbidden external url(...) reference in attribute `{name}`");
        }
        scan = after;
    }

    Ok(())
}

fn is_safe_local_fragment(raw: &str) -> bool {
    let Some(id) = raw.strip_prefix('#') else {
        return false;
    };
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn count_use_expansions<'a, 'd>(
    doc: &'d Document<'a>,
    node: Node<'a, 'd>,
    ids: &HashMap<&'a str, NodeId>,
    active_stack: &mut HashSet<NodeId>,
    total_expansions: &mut usize,
    use_depth: usize,
) -> Result<()> {
    if use_depth > MAX_SVG_DEPTH {
        bail!("SVG <use> nesting exceeds maximum depth of {MAX_SVG_DEPTH}");
    }
    if node.tag_name().name().eq_ignore_ascii_case("use") {
        let href = node
            .attributes()
            .find(|a| a.name().eq_ignore_ascii_case("href"))
            .map(|a| a.value().trim());
        if let Some(target_ref) = href
            && let Some(target_id) = target_ref.strip_prefix('#')
            && let Some(&target_node_id) = ids.get(target_id)
        {
            if !active_stack.insert(target_node_id) {
                bail!("cyclic SVG <use> reference to `#{target_id}`");
            }
            *total_expansions = total_expansions.saturating_add(1);
            if *total_expansions > MAX_SVG_USE_EXPANSIONS {
                bail!("SVG <use> expansion bomb exceeds limit of {MAX_SVG_USE_EXPANSIONS}");
            }
            let target_node = doc.get_node(target_node_id);
            if let Some(target) = target_node {
                count_use_expansions(
                    doc,
                    target,
                    ids,
                    active_stack,
                    total_expansions,
                    use_depth + 1,
                )?;
            }
            active_stack.remove(&target_node_id);
        }
    }

    for child in node.children() {
        if child.is_element() {
            count_use_expansions(doc, child, ids, active_stack, total_expansions, use_depth)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_clean_lucide_style_svg() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12h14"/><path d="M12 5l7 7-7 7"/></svg>"#;
        let m = validate_svg_bytes(svg).unwrap();
        assert_eq!(m.elements, 3);
        assert_eq!(m.max_depth, 2);
        assert_eq!(m.use_expansions, 0);
    }

    #[test]
    fn rejects_xxe_doctype_and_forbidden_tags() {
        let doctype = br#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY xxe SYSTEM "file:///etc/passwd">]><svg viewBox="0 0 24 24"><path d="M0 0"/></svg>"#;
        assert!(validate_svg_bytes(doctype).is_err());

        for bad in [
            br#"<svg viewBox="0 0 24 24"><script>alert(1)</script></svg>"#.as_slice(),
            br#"<svg viewBox="0 0 24 24"><SCRIPT>alert(1)</SCRIPT></svg>"#,
            br#"<svg viewBox="0 0 24 24"><text x="0" y="10">hi</text></svg>"#,
            br#"<svg viewBox="0 0 24 24"><foreignObject width="10" height="10"><div/></foreignObject></svg>"#,
            br#"<svg viewBox="0 0 24 24"><image href="https://evil.test/x.png"/></svg>"#,
            br#"<svg viewBox="0 0 24 24"><style>path{fill:red}</style></svg>"#,
            br#"<svg viewBox="0 0 24 24"><filter id="f"/></svg>"#,
            br#"<svg viewBox="0 0 24 24"><path d="M0 0" onclick="evil()"/></svg>"#,
            br#"<svg viewBox="0 0 24 24"><path d="M0 0" OnClIcK="evil()"/></svg>"#,
            br#"<svg viewBox="0 0 24 24"><path d="M0 0" fill="url(https://evil.test/x)"/></svg>"#,
            br#"<svg viewBox="0 0 24 24"><path d="M0 0" fill="URL(
  'https://evil.test/x'
)"/></svg>"#,
            br#"<svg viewBox="0 0 24 24"><path d="M0 0" fill="DaTa:image/png;base64,AAAA"/></svg>"#,
            br#"<svg viewBox="0 0 24 24"><path d="M0 0" fill="JaVaScRiPt:alert(1)"/></svg>"#,
            br#"<svg viewBox="0 0 24 24"><path d="M0 0" fill="&#x6a;avascript:alert(1)"/></svg>"#,
            br#"<?xml version="1.0"?><!DoCtYpE svg><svg viewBox="0 0 24 24"><path d="M0 0"/></svg>"#,
            br#"<?xml version="1.0"?><!EnTiTy x "y"><svg viewBox="0 0 24 24"><path d="M0 0"/></svg>"#,
        ] {
            assert!(
                validate_svg_bytes(bad).is_err(),
                "expected rejection for {}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    #[test]
    fn rejects_use_expansion_bomb_and_cycles() {
        // Exponential <use> bomb: g1 -> 2x g0, g2 -> 2x g1, ..., g5 -> 32+ expansions.
        let bomb = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
            <defs>
                <g id="g0"><path d="M0 0h1"/></g>
                <g id="g1"><use href="#g0"/><use href="#g0"/></g>
                <g id="g2"><use href="#g1"/><use href="#g1"/></g>
                <g id="g3"><use href="#g2"/><use href="#g2"/></g>
                <g id="g4"><use href="#g3"/><use href="#g3"/></g>
                <g id="g5"><use href="#g4"/><use href="#g4"/></g>
            </defs>
            <use href="#g5"/>
        </svg>"##;
        let err = validate_svg_bytes(bomb).unwrap_err();
        assert!(format!("{err:#}").contains("expansion bomb"), "{err:#}");

        let cycle = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
            <defs><g id="a"><use href="#b"/></g><g id="b"><use href="#a"/></g></defs>
            <use href="#a"/>
        </svg>"##;
        assert!(validate_svg_bytes(cycle).is_err());
    }

    #[test]
    fn enforces_size_element_depth_and_dimension_limits() {
        // > 64 KiB
        let big = format!(
            r#"<svg viewBox="0 0 24 24"><path d="M0 0 {}"/></svg>"#,
            " ".repeat(MAX_SVG_BYTES)
        );
        assert!(validate_svg_bytes(big.as_bytes()).is_err());

        // > 256 elements
        let mut many = String::from(r#"<svg viewBox="0 0 24 24">"#);
        for _ in 0..260 {
            many.push_str(r#"<path d="M0 0"/>"#);
        }
        many.push_str("</svg>");
        assert!(validate_svg_bytes(many.as_bytes()).is_err());

        // > 16 depth
        let mut deep = String::from(r#"<svg viewBox="0 0 24 24">"#);
        for _ in 0..17 {
            deep.push_str("<g>");
        }
        deep.push_str(r#"<path d="M0 0"/>"#);
        for _ in 0..17 {
            deep.push_str("</g>");
        }
        deep.push_str("</svg>");
        assert!(validate_svg_bytes(deep.as_bytes()).is_err());

        // > 256 px metadata
        let wide = br#"<svg width="512" height="512" viewBox="0 0 512 512"><path d="M0 0"/></svg>"#;
        assert!(validate_svg_bytes(wide).is_err());
    }
}
