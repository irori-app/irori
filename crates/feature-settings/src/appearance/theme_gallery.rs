//! Visual theme family gallery: one card per theme family with live palette
//! dots, plus a compact sub-variant selector whenever the chosen family offers
//! multiple flavours for the current colour mode (such as Catppuccin Frappe,
//! Macchiato, and Mocha or Tokyo Night, Storm, and Moon).

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, rems,
};
use irori_core::settings::ThemePreference;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::{Desktop, ThemeFamilyPreview, ThemeVariantPreview};

use crate::widgets::{SegmentedOption, capsule_choice};

use super::{
    APPEARANCE_COMPACT_MAX_W_REM, APPEARANCE_PREVIEW_RAIL_REM, APPEARANCE_SPLIT_MAX_W_REM,
    APPEARANCE_SPLIT_REM, set_ui, ui_prefs, viewport_rem,
};

/// Settings sidebar (`15 rem`) + collapsed outer app icon rail (`4.25 rem`).
const SIDEBAR_CHROME_REM: f32 = 15.0 + 4.25;
/// Split gap (`gap_5` = `1.25 rem`) between left controls and right preview rail.
const SPLIT_GAP_REM: f32 = 1.25;
/// Horizontal padding around the Appearance form (`px_5` container + `px_4` card).
const FORM_CHROME_PADDING_REM: f32 = 4.5;

/// Column count for the theme gallery derived from the actual content pane
/// width (subtracting the Settings sidebar, collapsed app icon rail, padding,
/// and the right-hand preview rail whenever the 2-column split is active).
pub(super) fn gallery_columns(window_rem: f32) -> u16 {
    let pane_rem = (window_rem - SIDEBAR_CHROME_REM).max(0.0);
    let form_rem = if window_rem >= APPEARANCE_SPLIT_REM {
        let split_w = pane_rem.min(APPEARANCE_SPLIT_MAX_W_REM);
        (split_w - APPEARANCE_PREVIEW_RAIL_REM - SPLIT_GAP_REM - FORM_CHROME_PADDING_REM).max(0.0)
    } else {
        (pane_rem.min(APPEARANCE_COMPACT_MAX_W_REM) - FORM_CHROME_PADDING_REM).max(0.0)
    };
    if form_rem < 36.0 {
        2
    } else if form_rem < 50.0 {
        3
    } else {
        4
    }
}

fn default_family_title(cx: &App) -> SharedString {
    match irori_ui::theme::followed_desktop(cx) {
        Some(Desktop::Omarchy) => t("settings.theme.omarchy"),
        Some(Desktop::Cosmic) => t("settings.theme.cosmic"),
        Some(Desktop::Kde) => t("settings.theme.kde"),
        Some(Desktop::Wallpaper) => t("settings.theme.wallpaper"),
        None => t("settings.theme.default"),
    }
}

fn pick_theme_name(name: String, window: &mut Window, cx: &mut App) {
    let followed = irori_ui::theme::followed_desktop(cx).is_some();
    let dark_mode = cx.theme().mode.is_dark();
    let target_dark = irori_ui::theme::is_dark_theme(&name, cx);
    set_ui(window, cx, |ui| {
        if name.is_empty() && followed {
            ui.theme = ThemePreference::System;
        } else if let Some(dark) = target_dark
            && dark != dark_mode
        {
            ui.theme = if dark {
                ThemePreference::Dark
            } else {
                ThemePreference::Light
            };
        }
        ui.theme_name = name;
    });
}

fn family_subtitle(fam: &ThemeFamilyPreview) -> SharedString {
    let dark_count = fam.variants.iter().filter(|v| v.dark).count();
    let light_count = fam.variants.len().saturating_sub(dark_count);
    match (dark_count, light_count) {
        (0, 1) => t("settings.option.theme_mode.light"),
        (1, 0) => t("settings.option.theme_mode.dark"),
        (1, 1) => t("settings.theme.pair_label"),
        (d, 0) => t_args(
            "settings.theme.dark_only_count",
            &[("count", &d.to_string())],
        ),
        (d, l) => t_args(
            "settings.theme.multi_count",
            &[("dark", &d.to_string()), ("light", &l.to_string())],
        ),
    }
}

/// Representative variant shown on a family card for `dark` mode.
fn card_swatch<'a>(
    fam: &'a ThemeFamilyPreview,
    active_name: &str,
    dark: bool,
) -> Option<&'a ThemeVariantPreview> {
    if let Some(exact) = fam.variants.iter().find(|v| v.name.as_ref() == active_name) {
        return Some(exact);
    }
    fam.variants
        .iter()
        .rev()
        .find(|v| v.dark == dark)
        .or_else(|| fam.variants.first())
}

/// Mini two-surface window wireframe showing the theme's background,
/// sidebar/card surface, and primary accent bar at a glance.
fn theme_wireframe(swatch: &ThemeVariantPreview) -> impl IntoElement {
    h_flex()
        .w_full()
        .h(rems(2.4))
        .rounded_md()
        .overflow_hidden()
        .bg(swatch.background)
        .border_1()
        .border_color(swatch.border)
        .child(
            // Mini sidebar rail
            v_flex()
                .w(rems(2.1))
                .h_full()
                .p_1()
                .gap_1()
                .bg(swatch.secondary)
                .border_r_1()
                .border_color(swatch.border)
                .child(
                    div()
                        .w_full()
                        .h(rems(0.18))
                        .rounded_full()
                        .bg(swatch.primary),
                )
                .child(
                    div()
                        .w(rems(1.1))
                        .h(rems(0.14))
                        .rounded_full()
                        .bg(swatch.border),
                ),
        )
        .child(
            // Mini content canvas with accent CTA pill
            v_flex()
                .flex_1()
                .h_full()
                .p_1p5()
                .justify_between()
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .h(rems(0.95))
                                .rounded_sm()
                                .bg(swatch.secondary)
                                .border_1()
                                .border_color(swatch.border),
                        )
                        .child(
                            div()
                                .flex_1()
                                .h(rems(0.95))
                                .rounded_sm()
                                .bg(swatch.secondary)
                                .border_1()
                                .border_color(swatch.border),
                        ),
                )
                .child(
                    div()
                        .w(rems(2.2))
                        .h(rems(0.22))
                        .rounded_full()
                        .bg(swatch.primary),
                ),
        )
}

/// Theme family card gallery with automatic sub-variant strip.
pub(crate) struct ThemeGallery {
    _subscriptions: Vec<Subscription>,
}

impl ThemeGallery {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        Self {
            _subscriptions: vec![cx.observe(&settings, |_, _, cx| cx.notify())],
        }
    }

    #[allow(clippy::too_many_arguments)] // Presentational card builder for family swatches.
    fn render_card(
        id: ElementId,
        debug_id: String,
        title: SharedString,
        subtitle: SharedString,
        swatch: &ThemeVariantPreview,
        selected: bool,
        target_name: String,
        cx: &App,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let (bg, primary, muted, hover_border) = (
            theme.background,
            theme.primary,
            theme.muted_foreground,
            theme.foreground.opacity(0.35),
        );
        let hairline = irori_ui::surface::hairline_color(cx);
        v_flex()
            .id(id)
            .debug_selector(move || debug_id.clone())
            .w_full()
            .min_w_0()
            .p_2()
            .gap_1p5()
            .rounded(theme.radius)
            .border_1()
            .cursor_pointer()
            .keyboard_focusable(cx)
            .when(selected, |d| {
                d.bg(primary.opacity(0.14)).border_color(primary)
            })
            .when(!selected, |d| {
                d.bg(bg)
                    .border_color(hairline)
                    .hover(move |s| s.border_color(hover_border))
            })
            .child(theme_wireframe(swatch))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .min_w_0()
                            .truncate()
                            .child(title),
                    )
                    .when(selected, |row| {
                        row.child(div().size_2().flex_shrink_0().rounded_full().bg(primary))
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .min_w_0()
                    .truncate()
                    .child(subtitle),
            )
            .on_click(move |_, window, cx| pick_theme_name(target_name.clone(), window, cx))
    }
}

impl Render for ThemeGallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = ui_prefs(cx);
        let dark = cx.theme().mode.is_dark();
        let active_name = prefs.theme_name.trim().to_string();
        let default_swatch = irori_ui::theme::default_theme_swatch(dark, cx);
        let families = irori_ui::theme::theme_families(cx);

        let mut cards = Vec::with_capacity(families.len() + 1);
        cards.push(Self::render_card(
            ElementId::Name("theme-family-default".into()),
            "theme-family-default".into(),
            default_family_title(cx),
            t("settings.theme.default_subtitle"),
            &default_swatch,
            active_name.is_empty(),
            String::new(),
            cx,
        ));

        let mut active_family_variants: Vec<ThemeVariantPreview> = Vec::new();
        for fam in &families {
            let selected = !active_name.is_empty()
                && fam
                    .variants
                    .iter()
                    .any(|v| v.name.as_ref() == active_name.as_str());
            if selected {
                let mode_variants: Vec<ThemeVariantPreview> = fam
                    .variants
                    .iter()
                    .filter(|v| v.dark == dark)
                    .cloned()
                    .collect();
                if mode_variants.len() > 1 {
                    active_family_variants = mode_variants;
                }
            }
            let Some(swatch) = card_swatch(fam, &active_name, dark) else {
                continue;
            };
            let slug = fam.name.to_ascii_lowercase().replace(' ', "-");
            let id_str = format!("theme-family-{slug}");
            cards.push(Self::render_card(
                ElementId::Name(id_str.clone().into()),
                id_str,
                fam.name.clone(),
                family_subtitle(fam),
                swatch,
                selected,
                swatch.name.to_string(),
                cx,
            ));
        }

        let cols = gallery_columns(viewport_rem(window));
        let hairline = irori_ui::surface::hairline_color(cx);
        let muted = cx.theme().muted_foreground;

        v_flex()
            .w_full()
            .gap_2p5()
            .child(
                div()
                    .w_full()
                    .grid()
                    .grid_cols(cols)
                    .gap_2()
                    .children(cards),
            )
            .when(!active_family_variants.is_empty(), |col| {
                let options = active_family_variants.into_iter().map(|v| {
                    let is_active = v.name.as_ref() == active_name.as_str();
                    let target = v.name.to_string();
                    let slug = v.short_label.to_ascii_lowercase().replace(' ', "-");
                    let seg_id = format!("theme-variant-{slug}");
                    SegmentedOption {
                        id: ElementId::Name(seg_id.clone().into()),
                        debug_id: seg_id,
                        label: v.short_label,
                        tooltip: None,
                        selected: is_active,
                        on_click: Box::new(move |_, window, cx| {
                            pick_theme_name(target.clone(), window, cx)
                        }),
                    }
                });
                col.child(
                    h_flex()
                        .w_full()
                        .pt_2()
                        .border_t_1()
                        .border_color(hairline)
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(t("settings.theme.family_variant")),
                        )
                        .child(capsule_choice(options, false, cx)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::gallery_columns;

    #[test]
    fn gallery_columns_match_real_content_pane_across_viewports() {
        // 960x600 narrow window (~51.1 rem after CSD) -> 2 columns
        assert_eq!(gallery_columns(51.1), 2);
        // Steam Deck 1280x800 (~68.9 rem after CSD, ~71.1 rem without) -> 3 columns
        assert_eq!(gallery_columns(68.9), 3);
        assert_eq!(gallery_columns(71.1), 3);
        // Right at the 80 rem split boundary, left pane is ~31 rem -> 2 columns
        assert_eq!(gallery_columns(80.0), 2);
        // Mid split (~91 rem) -> 3 columns
        assert_eq!(gallery_columns(91.0), 3);
        // 16:9 1920x1080 (~104.4 rem after CSD) -> 4 columns
        assert_eq!(gallery_columns(104.4), 4);
        // 21:9 2560x1080 (~140.0 rem after CSD) -> 4 columns
        assert_eq!(gallery_columns(140.0), 4);
    }
}
