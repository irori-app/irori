//! Tab 3 (`Backdrop`) for Irori's Display studio popover: ambient library art,
//! intensity, darkening, and window glass.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
};
use irori_core::settings::{LibraryBackground, Translucency, UiPrefs};
use irori_ui::i18n::t;

use super::previews::{backdrop_glyph, inline_segmented_row, visual_tile};
use super::{Segment, control_label, offers_background, segmented_bar, surface_card};
use crate::view::persist_ui;

/// Tab 3 (`Backdrop`): ambient library art, intensity, darkening, and window glass.
pub(super) fn build_backdrop_tab(ui: &UiPrefs, cx: &App) -> Vec<AnyElement> {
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
        bg_card.push(inline_segmented_row(
            t("library.look.bg_strength"),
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
        ));
        bg_card.push(inline_segmented_row(
            t("library.look.bg_dim"),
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
        ));
    }
    vec![
        surface_card(bg_card, cx),
        surface_card(
            [v_flex()
                .gap_1()
                .child(control_label(t("library.look.window_glass"), cx))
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
                        Segment::new(id, t(key), ui.translucency == value, move |cx| {
                            persist_ui(cx, move |u| u.translucency = value);
                        })
                    }),
                    cx,
                ))
                .into_any_element()],
            cx,
        ),
    ]
}
