//! Year in review shareable summary card rendered off-thread from SVG to PNG via resvg.
//! Supports both 4:5 portrait (1080x1350) and 9:16 vertical story (1080x1920).

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use base64::Engine as _;
use resvg::{tiny_skia, usvg};

pub const WIDTH: u32 = 1080;
pub const HEIGHT: u32 = 1350;
pub const STORY_HEIGHT: u32 = 1920;

const TITLE_CHARS: usize = 30;
const COVER_W_4X5: f32 = 66.;
const COVER_H_4X5: f32 = 88.;
const COVER_W_9X16: f32 = 84.;
const COVER_H_9X16: f32 = 112.;

pub type Rgb = [u8; 3];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardLayout {
    #[default]
    Portrait4x5,
    Story9x16,
}

impl CardLayout {
    #[cfg(test)]
    pub const ALL: [Self; 2] = [Self::Portrait4x5, Self::Story9x16];

    pub fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Portrait4x5 => (WIDTH, HEIGHT),
            Self::Story9x16 => (WIDTH, STORY_HEIGHT),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardColors {
    pub background: Rgb,
    pub foreground: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
    pub surface: Rgb,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CardGame {
    pub title: String,
    pub detail: String,
    pub share: f32,
    pub cover: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CardInput {
    pub layout: CardLayout,
    pub colors: CardColors,
    pub eyebrow: String,
    pub year: String,
    pub headline: String,
    pub profile: Option<String>,
    pub badges: Vec<String>,
    pub facts: Vec<(String, String)>,
    pub games_title: String,
    pub games: Vec<CardGame>,
    pub backdrop: Option<PathBuf>,
    pub brand: String,
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}

fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn data_url(bytes: &[u8]) -> Option<String> {
    let mime = if bytes.starts_with(&[0xff, 0xd8]) {
        "image/jpeg"
    } else if bytes.starts_with(b"\x89PNG") {
        "image/png"
    } else if bytes.len() > 12
        && bytes.get(..4) == Some(b"RIFF")
        && bytes.get(8..12) == Some(b"WEBP")
    {
        "image/webp"
    } else {
        return None;
    };
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// Read backdrop and cover artwork files off the UI thread and encode them as
/// inline `data:` URLs for [`render_png`].
pub async fn load_images(input: &CardInput) -> (Option<String>, Vec<Option<String>>) {
    let backdrop = match &input.backdrop {
        Some(p) => tokio::fs::read(p).await.ok().and_then(|b| data_url(&b)),
        None => None,
    };
    let mut covers = Vec::with_capacity(input.games.len());
    for g in &input.games {
        let cover = match &g.cover {
            Some(p) => tokio::fs::read(p).await.ok().and_then(|b| data_url(&b)),
            None => None,
        };
        covers.push(cover);
    }
    (backdrop, covers)
}

struct SvgPalette {
    fg: String,
    muted: String,
    accent: String,
    surface: String,
}

pub fn svg(input: &CardInput, backdrop: Option<&str>, covers: &[Option<String>]) -> String {
    let (cw, ch) = input.layout.dimensions();
    let (w, h) = (cw as f32, ch as f32);
    let is_story = input.layout == CardLayout::Story9x16;
    let c = input.colors;
    let bg = hex(c.background);
    let pal = SvgPalette {
        fg: hex(c.foreground),
        muted: hex(c.muted),
        accent: hex(c.accent),
        surface: hex(c.surface),
    };
    let fade_h = if is_story { 1080. } else { 760. };
    let top_y = if is_story { 170. } else { 88. };
    let mut s = String::new();
    s.push_str(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="Manrope, sans-serif"><defs><filter id="blur" x="-10%" y="-10%" width="120%" height="120%"><feGaussianBlur stdDeviation="28"/></filter><linearGradient id="fade" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{bg}" stop-opacity="0.35"/><stop offset="0.75" stop-color="{bg}" stop-opacity="1"/></linearGradient><clipPath id="top"><rect width="{w}" height="{fade_h}"/></clipPath></defs><rect width="{w}" height="{h}" fill="{bg}"/>"#
    ));
    if let Some(url) = backdrop {
        s.push_str(&format!(
            r#"<g clip-path="url(#top)"><image href="{url}" x="-60" y="-60" width="{}" height="{}" preserveAspectRatio="xMidYMid slice" filter="url(#blur)" opacity="0.8"/></g>"#,
            w + 120.,
            fade_h + 120.
        ));
    }
    let year_size = if is_story { 230 } else { 206 };
    let year_y = top_y + if is_story { 227. } else { 204. };
    let headline_y = year_y + if is_story { 92. } else { 80. };
    s.push_str(&format!(
        r#"<rect width="{w}" height="{fade_h}" fill="url(#fade)"/><rect x="80" y="{top_y}" width="44" height="3" rx="1.5" fill="{accent}"/><text x="140" y="{}" font-size="30" font-weight="700" letter-spacing="4" fill="{muted}">{}</text><text x="72" y="{year_y}" font-size="{year_size}" font-weight="800" letter-spacing="-6" fill="{fg}">{}</text><text x="80" y="{headline_y}" font-size="60" font-weight="700" fill="{accent}">{}</text>"#,
        top_y + 11.,
        escape(&input.eyebrow.to_uppercase()),
        escape(&input.year),
        escape(&input.headline),
        accent = pal.accent,
        muted = pal.muted,
        fg = pal.fg,
    ));

    let mut cursor_y = headline_y + if is_story { 60. } else { 44. };
    if is_story {
        cursor_y = write_story_pills(&mut s, input, cursor_y, &pal);
    }
    cursor_y = write_facts(&mut s, &input.facts, cursor_y, w, is_story, &pal);

    let games_title_y = cursor_y + if is_story { 72. } else { 66. };
    s.push_str(&format!(
        r#"<text x="80" y="{games_title_y}" font-size="30" font-weight="700" letter-spacing="3" fill="{}">{}</text>"#,
        pal.muted,
        escape(&input.games_title.to_uppercase())
    ));
    write_games(
        &mut s,
        &input.games,
        covers,
        games_title_y + if is_story { 40. } else { 32. },
        w,
        is_story,
        &pal,
    );
    let brand_y = h - if is_story { 88. } else { 56. };
    s.push_str(&format!(
        r#"<text x="{}" y="{brand_y}" font-size="28" font-weight="800" letter-spacing="2" text-anchor="end" fill="{muted}">{}</text><g transform="translate({}, {}) scale(1.15)"><path d="M12 2.5C12 2.5 18 7.6 18 13.5C18 17.4 15.3 20.5 12 20.5C8.7 20.5 6 17.4 6 13.5C6 11.4 6.9 9.5 8.1 8C8.1 9.8 9.2 10.9 10.4 10.9C9.8 8.3 10.6 5.2 12 2.5Z" fill="{accent}"/><path d="M12 11.8C13.6 13.3 14.4 15 14.4 16.5C14.4 18.2 13.3 19.4 12 19.4C10.7 19.4 9.6 18.2 9.6 16.5C9.6 15 10.4 13.3 12 11.8Z" fill="{bg}" fill-opacity="0.35"/></g></svg>"#,
        w - 114.,
        escape(&input.brand),
        w - 106.,
        brand_y - 26.,
        muted = pal.muted,
        accent = pal.accent,
    ));
    s
}

fn write_story_pills(s: &mut String, input: &CardInput, y: f32, pal: &SvgPalette) -> f32 {
    let mut tags: Vec<String> = Vec::new();
    if let Some(p) = &input.profile {
        tags.push(p.clone());
    }
    for b in input.badges.iter().take(2) {
        tags.push(b.clone());
    }
    if tags.is_empty() {
        return y;
    }
    let mut x = 80.;
    for (ix, tag) in tags.iter().enumerate() {
        let label = clip(tag, 18);
        let pill_w = (label.chars().count() as f32 * 16.5 + 52.).min(320.);
        if x + pill_w > 1000. {
            break;
        }
        let stroke = if ix == 0 { &pal.accent } else { &pal.fg };
        let text_col = if ix == 0 { &pal.accent } else { &pal.fg };
        s.push_str(&format!(
            r#"<rect x="{x}" y="{y}" width="{pill_w}" height="52" rx="26" fill="{}" fill-opacity="0.88" stroke="{stroke}" stroke-opacity="0.45" stroke-width="2"/><text x="{}" y="{}" font-size="25" font-weight="700" fill="{text_col}">{}</text>"#,
            pal.surface,
            x + 26.,
            y + 35.,
            escape(&label),
        ));
        x += pill_w + 16.;
    }
    y + 88.
}

fn write_facts(
    s: &mut String,
    all_facts: &[(String, String)],
    y: f32,
    w: f32,
    is_story: bool,
    pal: &SvgPalette,
) -> f32 {
    let facts = all_facts.get(..all_facts.len().min(4)).unwrap_or_default();
    if facts.is_empty() {
        return y;
    }
    let gap = 20.;
    if is_story && facts.len() >= 3 {
        let cols = 2usize;
        let tile_w = (w - 160. - gap) / 2.;
        let tile_h = 152.;
        for (ix, (value, label)) in facts.iter().enumerate() {
            let col = ix % cols;
            let row = ix / cols;
            let x = 80. + col as f32 * (tile_w + gap);
            let ty = y + row as f32 * (tile_h + gap);
            s.push_str(&format!(
                r#"<rect x="{x}" y="{ty}" width="{tile_w}" height="{tile_h}" rx="28" fill="{surface}" fill-opacity="0.85" stroke="{fg}" stroke-opacity="0.12" stroke-width="2"/><text x="{tx}" y="{vy}" font-size="56" font-weight="800" fill="{fg}">{v}</text><text x="{tx}" y="{ly}" font-size="26" font-weight="500" fill="{muted}">{l}</text>"#,
                surface = pal.surface,
                fg = pal.fg,
                muted = pal.muted,
                tx = x + 32.,
                vy = ty + 74.,
                ly = ty + 120.,
                v = escape(&clip(value, 10)),
                l = escape(&clip(label, 18)),
            ));
        }
        let rows = facts.len().div_ceil(cols) as f32;
        y + rows * tile_h + (rows - 1.).max(0.) * gap
    } else {
        let tile_w = (w - 160. - gap * (facts.len() as f32 - 1.)) / facts.len() as f32;
        let tile_h = 138.;
        let (val_fs, lbl_fs, pad_x, max_lbl) = if facts.len() >= 4 {
            (48, 21, 22., 13)
        } else {
            (54, 25, 28., 15)
        };
        for (ix, (value, label)) in facts.iter().enumerate() {
            let x = 80. + ix as f32 * (tile_w + gap);
            s.push_str(&format!(
                r#"<rect x="{x}" y="{y}" width="{tile_w}" height="{tile_h}" rx="26" fill="{surface}" fill-opacity="0.85" stroke="{fg}" stroke-opacity="0.12" stroke-width="2"/><text x="{tx}" y="{vy}" font-size="{val_fs}" font-weight="800" fill="{fg}">{v}</text><text x="{tx}" y="{ly}" font-size="{lbl_fs}" font-weight="500" fill="{muted}">{l}</text>"#,
                surface = pal.surface,
                fg = pal.fg,
                muted = pal.muted,
                tx = x + pad_x,
                vy = y + 66.,
                ly = y + 108.,
                v = escape(&clip(value, 8)),
                l = escape(&clip(label, max_lbl)),
            ));
        }
        y + tile_h
    }
}

fn write_games(
    s: &mut String,
    games: &[CardGame],
    covers: &[Option<String>],
    start_y: f32,
    w: f32,
    is_story: bool,
    pal: &SvgPalette,
) {
    let (cw, ch, step) = if is_story {
        (COVER_W_9X16, COVER_H_9X16, 134.)
    } else {
        (COVER_W_4X5, COVER_H_4X5, 104.)
    };
    let top = games.iter().map(|g| g.share).fold(0f32, f32::max);
    let text_x = 80. + cw + 28.;
    let bar_w = w - 80. - text_x;
    for (ix, game) in games.iter().take(5).enumerate() {
        let y = start_y + ix as f32 * step;
        s.push_str(&format!(
            r#"<clipPath id="cover{ix}"><rect x="80" y="{y}" width="{cw}" height="{ch}" rx="12"/></clipPath><rect x="80" y="{y}" width="{cw}" height="{ch}" rx="12" fill="{}"/>"#,
            pal.surface
        ));
        if let Some(Some(url)) = covers.get(ix) {
            s.push_str(&format!(
                r#"<image href="{url}" x="80" y="{y}" width="{cw}" height="{ch}" preserveAspectRatio="xMidYMid slice" clip-path="url(#cover{ix})"/>"#
            ));
        }
        let filled = if top > 0. {
            (game.share / top).clamp(0.02, 1.) * bar_w
        } else {
            0.
        };
        let rank_color = if ix == 0 { &pal.accent } else { &pal.muted };
        let y1 = y + if is_story { 40. } else { 30. };
        let y2 = y + if is_story { 78. } else { 62. };
        let y3 = y + if is_story { 96. } else { 78. };
        s.push_str(&format!(
            r#"<rect x="80" y="{y}" width="{cw}" height="{ch}" rx="12" fill="none" stroke="{fg}" stroke-opacity="0.14" stroke-width="1.5"/><text x="{text_x}" y="{y1}" font-size="30" font-weight="800" fill="{rank_color}">#{rank}</text><text x="{tx2}" y="{y1}" font-size="34" font-weight="700" fill="{fg}">{title}</text><text x="{text_x}" y="{y2}" font-size="26" font-weight="500" fill="{muted}">{detail}</text><rect x="{text_x}" y="{y3}" width="{bar_w}" height="8" rx="4" fill="{surface}"/><rect x="{text_x}" y="{y3}" width="{filled}" height="8" rx="4" fill="{accent}"/>"#,
            fg = pal.fg,
            muted = pal.muted,
            surface = pal.surface,
            accent = pal.accent,
            rank = ix + 1,
            tx2 = text_x + 52.,
            title = escape(&clip(&game.title, TITLE_CHARS)),
            detail = escape(&game.detail),
        ));
    }
}

pub fn render_png(
    input: &CardInput,
    backdrop: Option<&str>,
    covers: &[Option<String>],
    fonts: &[&[u8]],
) -> Result<Vec<u8>> {
    let text = svg(input, backdrop, covers);
    let mut options = usvg::Options {
        font_family: "Manrope".into(),
        ..Default::default()
    };
    let db = options.fontdb_mut();
    db.load_system_fonts();
    for font in fonts {
        db.load_font_data(font.to_vec());
    }
    db.set_sans_serif_family("Manrope");
    let tree = usvg::Tree::from_str(&text, &options).context("Cannot draw the card")?;
    let (w, h) = input.layout.dimensions();
    let mut pixmap = tiny_skia::Pixmap::new(w, h).context("Cannot make room for the card")?;
    resvg::render(&tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
    pixmap.encode_png().context("Cannot encode the card")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(layout: CardLayout) -> CardInput {
        CardInput {
            layout,
            colors: CardColors {
                background: [16, 14, 12],
                foreground: [240, 236, 230],
                muted: [160, 150, 140],
                accent: [240, 140, 60],
                surface: [40, 36, 32],
            },
            eyebrow: "Year in review".into(),
            year: "2026".into(),
            headline: "412 h played".into(),
            profile: Some("Roleplayer".into()),
            badges: vec!["Night Owl".into(), "Marathoner".into()],
            facts: vec![
                ("214".into(), "days played".into()),
                ("38".into(), "games".into()),
                ("180".into(), "sessions".into()),
                ("14".into(), "day streak".into()),
            ],
            games_title: "Most played".into(),
            games: (1..=5)
                .map(|i| CardGame {
                    title: if i == 1 {
                        "Knights & <Dragons> \"Remastered\" - The Very Long Edition".into()
                    } else {
                        format!("Sample Game {i}")
                    },
                    detail: format!("{} h · {}%", 120 - i * 15, 29 - i * 4),
                    share: (0.29 - i as f32 * 0.04).max(0.05),
                    cover: None,
                })
                .collect(),
            backdrop: None,
            brand: "Irori".into(),
        }
    }

    #[test]
    fn text_is_escaped_and_long_titles_cut_short() {
        let out = svg(&sample(CardLayout::Portrait4x5), None, &[None]);
        assert!(out.contains("Knights &amp; &lt;Dragons&gt; &quot;Remaster"));
        assert!(!out.contains("Very Long Edition"));
        assert!(out.contains('…'));
        assert!(usvg::Tree::from_str(&out, &usvg::Options::default()).is_ok());
        assert_eq!(clip("Hades", 30), "Hades");
        assert_eq!(escape("a\u{7}b"), "ab");
    }

    #[test]
    fn only_images_resvg_reads_are_embedded() {
        assert!(
            data_url(b"\xff\xd8\xff\xe0rest")
                .unwrap()
                .starts_with("data:image/jpeg;base64,")
        );
        assert!(
            data_url(b"\x89PNG\r\n")
                .unwrap()
                .starts_with("data:image/png;")
        );
        assert!(
            data_url(b"RIFF\0\0\0\0WEBPVP8 ")
                .unwrap()
                .starts_with("data:image/webp;")
        );
        assert!(data_url(b"<svg/>").is_none());
    }

    #[test]
    fn renders_both_4x5_and_9x16_png_cards() {
        let fonts = irori_ui::theme::bundled_fonts();
        let font_refs: Vec<&[u8]> = fonts.iter().map(Vec::as_slice).collect();
        for layout in CardLayout::ALL {
            let input = sample(layout);
            let markup = svg(&input, None, &[None, None, None, None, None]);
            // Game #5 must sit cleanly above the brand footer on both 4:5 and 9:16.
            let (_, h) = layout.dimensions();
            let brand_y = h as f32
                - if layout == CardLayout::Story9x16 {
                    88.
                } else {
                    56.
                };
            assert!(
                markup.contains("#5"),
                "expected all 5 games rendered in {layout:?}"
            );
            let last_cover_marker = "clipPath id=\"cover4\"><rect x=\"80\" y=\"";
            let (_, after) = markup
                .split_once(last_cover_marker)
                .expect("cover4 clipPath present");
            let (raw_y, _) = after.split_once('"').expect("closing quote after cover4 y");
            let cover4_y: f32 = raw_y.parse().expect("numeric cover4 y");
            let cover_h = if layout == CardLayout::Story9x16 {
                COVER_H_9X16
            } else {
                COVER_H_4X5
            };
            assert!(
                cover4_y + cover_h < brand_y - 40.,
                "5th game ({cover4_y} + {cover_h}) collides with brand footer ({brand_y}) on {layout:?}"
            );

            let png =
                render_png(&input, None, &[None, None, None, None, None], &font_refs).unwrap();
            assert!(png.starts_with(b"\x89PNG"));
            let pixmap = tiny_skia::Pixmap::decode_png(&png).unwrap();
            assert_eq!((pixmap.width(), pixmap.height()), layout.dimensions());
            let accent = pixmap
                .pixels()
                .iter()
                .any(|p| p.red() > 200 && p.green() > 110 && p.green() < 170 && p.blue() < 90);
            assert!(accent, "expected accent pixels on {layout:?}");
        }
    }
}
