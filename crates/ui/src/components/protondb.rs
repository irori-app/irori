//! Canonical ProtonDB tier colours, labels, and badge pill shared across all
//! Irori surfaces (Game Page, Install Modal, Library, Deals, and Big Picture).

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::{App, Div, Hsla, ParentElement as _, SharedString, Styled as _, rems, rgb};
use irori_ui_kit::style::{TEXT_CONTRAST, legible};

use super::brand::protondb_icon;

/// Official ProtonDB tier accent colours (hex values from ProtonDB's tier
/// palette). Pass through [`protondb_tier_fg`] before using as text or icon
/// foreground so WCAG contrast holds across both dark and light themes.
pub fn protondb_tier_accent(tier: &str, cx: &App) -> Hsla {
    match tier.trim().to_ascii_lowercase().as_str() {
        "native" => rgb(0x34c77b).into(),
        "platinum" => rgb(0x5cc8ff).into(),
        "gold" => rgb(0xcfb53b).into(),
        "silver" => rgb(0x949ba7).into(),
        "bronze" => rgb(0xcd7f32).into(),
        "borked" => rgb(0xf2555a).into(),
        _ => cx.theme().muted_foreground,
    }
}

/// Contrast-checked text/icon colour for a ProtonDB tier over `surfaces`.
pub fn protondb_tier_fg(tier: &str, surfaces: &[Hsla], cx: &App) -> Hsla {
    legible(protondb_tier_accent(tier, cx), surfaces, TEXT_CONTRAST, cx)
}

/// Canonical display label for a ProtonDB tier string ("gold" -> "Gold").
pub fn protondb_tier_label(tier: &str) -> String {
    let mut chars = tier.trim().chars();
    match chars.next() {
        Some(first) => first
            .to_uppercase()
            .chain(chars.flat_map(|c| c.to_lowercase()))
            .collect(),
        None => String::new(),
    }
}

/// Translucent ProtonDB tier capsule pill rendered with the monochrome atom
/// SVG mark (`protondb_icon()`), tier-coloured border, and contrast-checked
/// foreground. Pass `surface_bg` to use a custom surface (e.g., cover scrim or
/// Hero panel tint); pass `None` for the default tonal fill.
pub fn protondb_badge_pill(
    tier: &str,
    label: Option<SharedString>,
    surface_bg: Option<Hsla>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let accent = protondb_tier_accent(tier, cx);
    let subtle = tier.trim().eq_ignore_ascii_case("silver");
    let bg = surface_bg.unwrap_or_else(|| accent.opacity(if subtle { 0.09 } else { 0.16 }));
    let border_alpha = if subtle { 0.32 } else { 0.48 };
    let fg = match surface_bg {
        Some(s) => legible(accent, &[s], TEXT_CONTRAST, cx),
        None => legible(
            accent,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        ),
    };
    let text = label.unwrap_or_else(|| protondb_tier_label(tier).into());
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(accent.opacity(border_alpha))
        .text_xs()
        .font_semibold()
        .whitespace_nowrap()
        .text_color(fg)
        .child(
            protondb_icon()
                .size(rems(0.75))
                .flex_shrink_0()
                .text_color(fg),
        )
        .child(text)
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;

    #[test]
    fn label_normalises_case_and_whitespace() {
        assert_eq!(protondb_tier_label("platinum"), "Platinum");
        assert_eq!(protondb_tier_label("GOLD"), "Gold");
        assert_eq!(protondb_tier_label("  borked "), "Borked");
        assert_eq!(protondb_tier_label(""), "");
    }

    #[gpui_kit::test]
    fn each_known_tier_gets_its_distinct_official_colour(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        cx.read(|cx| {
            let native = protondb_tier_accent("Native", cx);
            let platinum = protondb_tier_accent("platinum", cx);
            let gold = protondb_tier_accent("GOLD", cx);
            let silver = protondb_tier_accent("Silver", cx);
            let bronze = protondb_tier_accent("bronze", cx);
            let borked = protondb_tier_accent("Borked", cx);
            let unknown = protondb_tier_accent("pending", cx);

            assert_eq!(native, rgb(0x34c77b).into());
            assert_eq!(platinum, rgb(0x5cc8ff).into());
            assert_eq!(gold, rgb(0xcfb53b).into());
            assert_eq!(silver, rgb(0x949ba7).into());
            assert_eq!(bronze, rgb(0xcd7f32).into());
            assert_eq!(borked, rgb(0xf2555a).into());
            assert_eq!(unknown, cx.theme().muted_foreground);

            let distinct = [native, platinum, gold, silver, bronze, borked];
            for (i, a) in distinct.iter().enumerate() {
                for b in distinct.iter().skip(i + 1) {
                    assert_ne!(a, b);
                }
            }
        });
    }
}
