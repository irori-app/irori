//! Tab 3 (`Backdrop`) for Irori's Display studio popover: ambient library art,
//! intensity, darkening, and window glass.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
};
use irori_core::settings::{LibraryBackground, LibraryLayout, Translucency, UiPrefs};
use irori_ui::i18n::t;

use super::card_preview::{glass_swatch, panel_surface_swatch};
use super::previews::{backdrop_glyph, visual_tile};
use super::{
    Segment, control_label, control_label_with_icon, offers_background, segmented_bar, surface_card,
};
use crate::view::persist_ui;

/// Tab 3 (`Backdrop`): ambient library art, intensity, darkening, info panel
/// surface (in Grid and Focus), and window glass.
pub(super) fn build_backdrop_tab(layout: LibraryLayout, ui: &UiPrefs, cx: &App) -> Vec<AnyElement> {
    let theme = cx.theme();
    let bg_items: [(LibraryBackground, &'static str, &'static str); 3] = [
        (
            LibraryBackground::None,
            "look-bg-none",
            "library.look.background_none",
        ),
        (
            LibraryBackground::GameArt,
            "look-bg-art",
            "library.look.background_art",
        ),
        (
            LibraryBackground::Picture,
            "look-bg-picture",
            "library.look.background_picture",
        ),
    ];
    let mut bg_card = vec![
        v_flex()
            .debug_selector(|| "look-section-background".into())
            .gap_1p5()
            .child(control_label(t("library.look.background"), cx))
            .child(
                h_flex().w_full().gap_1p5().children(
                    bg_items
                        .into_iter()
                        .filter(|&(value, _, _)| offers_background(ui, value))
                        .map(|(value, id, key)| {
                            let selected = ui.library_background == value;
                            visual_tile(
                                id,
                                t(key),
                                selected,
                                backdrop_glyph(value, selected, cx),
                                move |_, cx| {
                                    persist_ui(cx, move |u| u.library_background = value);
                                },
                                cx,
                            )
                        }),
                ),
            )
            .into_any_element(),
    ];
    if ui.library_background != LibraryBackground::None {
        let strength = ui.library_background_strength;
        let dim = ui.library_background_dim;
        bg_card.push(
            v_flex()
                .gap_1()
                .child(control_label_with_icon(
                    IconName::Sparkles,
                    theme.warning,
                    t("library.look.bg_strength"),
                    cx,
                ))
                .child(segmented_bar(
                    [
                        (35u32, "look-bg-str-35", "35%"),
                        (55, "look-bg-str-55", "55%"),
                        (70, "look-bg-str-70", "70%"),
                        (100, "look-bg-str-100", "100%"),
                    ]
                    .into_iter()
                    .map(|(val, id, lbl)| {
                        let active = (strength as i32 - val as i32).abs() <= 10;
                        Segment::new(id, lbl.into(), active, move |cx| {
                            persist_ui(cx, move |u| u.library_background_strength = val);
                        })
                    }),
                    cx,
                ))
                .into_any_element(),
        );
        bg_card.push(
            v_flex()
                .gap_1()
                .child(control_label_with_icon(
                    IconName::MoonStar,
                    theme.info,
                    t("library.look.bg_dim"),
                    cx,
                ))
                .child(segmented_bar(
                    [
                        (0u32, "look-bg-dim-0", "0%"),
                        (20, "look-bg-dim-20", "20%"),
                        (40, "look-bg-dim-40", "40%"),
                        (65, "look-bg-dim-65", "65%"),
                    ]
                    .into_iter()
                    .map(|(val, id, lbl)| {
                        let active = (dim as i32 - val as i32).abs() <= 10;
                        Segment::new(id, lbl.into(), active, move |cx| {
                            persist_ui(cx, move |u| u.library_background_dim = val);
                        })
                    }),
                    cx,
                ))
                .into_any_element(),
        );
    }
    let mut sections = vec![surface_card(bg_card, cx)];
    if layout != LibraryLayout::List {
        sections.push(
            v_flex()
                .debug_selector(|| "look-section-info-panel".into())
                .w_full()
                .gap_1()
                .child(control_label_with_icon(
                    IconName::PanelRightOpen,
                    theme.chart_2,
                    t("library.look.info_panel"),
                    cx,
                ))
                .child(segmented_bar(
                    [
                        (
                            false,
                            "look-info-panel-translucent",
                            "library.look.info_panel_translucent",
                        ),
                        (
                            true,
                            "look-info-panel-solid",
                            "library.look.info_panel_solid",
                        ),
                    ]
                    .into_iter()
                    .map(|(solid, id, key)| {
                        let selected = ui.library_info_panel_solid == solid;
                        Segment::new(id, t(key), selected, move |cx| {
                            persist_ui(cx, move |u| u.library_info_panel_solid = solid);
                        })
                        .with_leading(panel_surface_swatch(solid, selected, cx))
                    }),
                    cx,
                ))
                .into_any_element(),
        );
    }
    sections.push(
        v_flex()
            .w_full()
            .gap_1()
            .child(control_label_with_icon(
                IconName::Layers,
                theme.chart_5,
                t("library.look.window_glass"),
                cx,
            ))
            .child(segmented_bar(
                [
                    (
                        Translucency::Auto,
                        "look-panel-auto",
                        "library.look.panels_auto",
                    ),
                    (
                        Translucency::Off,
                        "look-panel-solid",
                        "library.look.panels_solid",
                    ),
                    (
                        Translucency::Subtle,
                        "look-panel-subtle",
                        "library.look.panels_subtle",
                    ),
                    (
                        Translucency::Strong,
                        "look-panel-strong",
                        "library.look.panels_strong",
                    ),
                ]
                .into_iter()
                .map(|(value, id, key)| {
                    let selected = ui.translucency == value;
                    Segment::new(id, t(key), selected, move |cx| {
                        persist_ui(cx, move |u| u.translucency = value);
                    })
                    .with_leading(glass_swatch(value, selected, cx))
                }),
                cx,
            ))
            .into_any_element(),
    );
    sections
}
