//! Tab 3 (`Backdrop`) for Irori's Display studio popover: ambient library art,
//! intensity, darkening, and window glass.

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyElement, App, Hsla};
use irori_settings_schema::settings::{
    LibraryBackground, LibraryBackgroundBlur, LibraryLayout, Translucency, UiPrefs,
};
use irori_ui::i18n::t;

use super::card_preview::{glass_swatch, panel_surface_swatch};
use super::controls::{labeled_bar, labeled_tiles};
use super::previews::{backdrop_glyph, visual_tile};
use super::{Segment, control_label_with_icon, offers_background, surface_card};
use crate::view::persist_ui;

fn pct_bar(
    icon: IconName,
    tint: Hsla,
    label_key: &'static str,
    current: u32,
    steps: [(u32, &'static str, &'static str); 4],
    apply: fn(&mut UiPrefs, u32),
    cx: &App,
) -> AnyElement {
    labeled_bar(
        None,
        control_label_with_icon(icon, tint, t(label_key), cx),
        steps.into_iter().map(move |(val, id, lbl)| {
            Segment::new(
                id,
                lbl.into(),
                (current as i32 - val as i32).abs() <= 10,
                move |cx| {
                    persist_ui(cx, move |u| apply(u, val));
                },
            )
        }),
        cx,
    )
}

const BACKGROUND_OPTIONS: [(LibraryBackground, &str, &str); 3] = [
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

/// Tab 3 (`Backdrop`): ambient library art, intensity, darkening, info panel
/// surface (in Grid and Focus), and window glass.
pub(super) fn build_backdrop_tab(
    layout: LibraryLayout,
    ui: &UiPrefs,
    state: &super::TabLookState,
    cx: &App,
) -> Vec<AnyElement> {
    let theme = cx.theme();
    let mut bg_card = vec![labeled_tiles(
        Some("look-section-background"),
        t("library.look.background"),
        BACKGROUND_OPTIONS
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
                        persist_ui(cx, move |u| {
                            u.pack_layout.wallpaper = false;
                            u.library_background = value;
                        })
                    },
                    cx,
                )
            }),
        cx,
    )];
    if ui.library_background != LibraryBackground::None {
        if ui.library_background == LibraryBackground::GameArt
            && let Some(game) = state.sample.as_ref()
        {
            use gpui_kit::{IntoElement as _, Styled as _, div, px, rems};
            bg_card.push(labeled_tiles(
                None,
                t("library.look.bg_strength"),
                [(35, "bg-soft"), (70, "bg-mid"), (100, "bg-vivid")]
                    .into_iter()
                    .map(|(strength, id)| {
                        let cover = irori_ui::components::GameCover::new(game.clone())
                            .shape(irori_settings_schema::settings::CoverShape::Banner)
                            .width(rems(5.))
                            .height(rems(2.8))
                            .radius(px(6.));
                        use gpui_kit::ParentElement as _;
                        visual_tile(
                            id,
                            t(match strength {
                                35 => "library.look.soft",
                                70 => "library.look.balanced",
                                _ => "library.look.vivid",
                            }),
                            ui.library_background_strength == strength,
                            div()
                                .opacity(strength as f32 / 100.)
                                .child(cover)
                                .into_any_element(),
                            move |_, cx| {
                                persist_ui(cx, move |u| {
                                    u.pack_layout.wallpaper = false;
                                    u.library_background_strength = strength;
                                })
                            },
                            cx,
                        )
                    }),
                cx,
            ));
        } else {
            bg_card.push(pct_bar(
                IconName::Sparkles,
                theme.warning,
                "library.look.bg_strength",
                ui.library_background_strength,
                [
                    (35, "look-bg-str-35", "35%"),
                    (55, "look-bg-str-55", "55%"),
                    (70, "look-bg-str-70", "70%"),
                    (100, "look-bg-str-100", "100%"),
                ],
                |u, v| {
                    u.pack_layout.wallpaper = false;
                    u.library_background_strength = v;
                },
                cx,
            ));
        }
        bg_card.push(pct_bar(
            IconName::MoonStar,
            theme.info,
            "library.look.bg_dim",
            ui.library_background_dim,
            [
                (0, "look-bg-dim-0", "0%"),
                (20, "look-bg-dim-20", "20%"),
                (40, "look-bg-dim-40", "40%"),
                (65, "look-bg-dim-65", "65%"),
            ],
            |u, v| {
                u.pack_layout.wallpaper = false;
                u.library_background_dim = v;
            },
            cx,
        ));
        bg_card.push(blur_choices(ui, cx));
    }
    let mut sections = vec![surface_card(bg_card, cx)];
    if layout != LibraryLayout::List {
        sections.push(labeled_bar(
            Some("look-section-info-panel"),
            control_label_with_icon(
                IconName::PanelRightOpen,
                theme.chart_2,
                t("library.look.info_panel"),
                cx,
            ),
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
        ));
    }
    sections.push(labeled_bar(
        None,
        control_label_with_icon(
            IconName::Layers,
            theme.chart_5,
            t("library.look.window_glass"),
            cx,
        ),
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
    ));
    sections
}

fn blur_choices(ui: &UiPrefs, cx: &App) -> AnyElement {
    labeled_bar(
        Some("look-section-bg-blur"),
        control_label_with_icon(
            IconName::Eye,
            cx.theme().chart_3,
            t("library.look.bg_blur"),
            cx,
        ),
        [
            (
                LibraryBackgroundBlur::Soft,
                "look-bg-blur-soft",
                "library.look.bg_blur_soft",
            ),
            (
                LibraryBackgroundBlur::Standard,
                "look-bg-blur-standard",
                "library.look.bg_blur_standard",
            ),
            (
                LibraryBackgroundBlur::Sharp,
                "look-bg-blur-sharp",
                "library.look.bg_blur_sharp",
            ),
        ]
        .into_iter()
        .map(|(value, id, key)| {
            Segment::new(id, t(key), ui.library_background_blur == value, move |cx| {
                persist_ui(cx, move |u| {
                    u.pack_layout.wallpaper = false;
                    u.library_background_blur = value;
                });
            })
        }),
        cx,
    )
}
