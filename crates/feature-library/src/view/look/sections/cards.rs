//! Cards for the library.
use super::*;

/// Tab 2 (`Cards`): live mini-card preview, cover shape, fit, corners, hover
/// feel, and cover overlay badges.
pub(in super::super) fn build_cards_tab(
    layout: LibraryLayout,
    tab_state: &TabLookState,
    ui: &UiPrefs,
    view: &WeakEntity<LibraryView>,
    window: &gpui_kit::Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let mut preview = tab_state.clone();
    if let Some(shape) = view.upgrade().and_then(|v| v.read(cx).shape_preview) {
        preview.cover_shape = shape;
    }
    let icons = layout == LibraryLayout::Grid && tab_state.icons.grid_icons;
    let mut style_card = Vec::new();
    if !icons {
        style_card.push(live_cover_preview(layout, &preview, ui, window, cx));
    }
    if layout == LibraryLayout::Grid {
        let view = view.clone();
        use gpui_kit::StatefulInteractiveElement as _;
        let glyph = match &tab_state.sample {
            Some(game) => crate::view::icons::card_artwork(
                game,
                rems(1.55),
                irori_ui::components::cover_radius(ui.cover_corners, cx),
                window,
                cx,
            ),
            None => Icon::new(IconName::Grid2x2).into_any_element(),
        };
        let pick = view.clone();
        let icon_tile = visual_tile(
            "look-shape-icon",
            t("library.edit.slot.icon"),
            icons,
            glyph,
            move |_, cx| {
                pick.update(cx, |this, cx| this.enable_grid_icons(cx)).ok();
            },
            cx,
        );
        style_card.push(labeled_tiles(
            None,
            t("library.look.shape"),
            [
                (
                    CoverShape::Portrait,
                    "look-shape-portrait",
                    "library.look.shape_ratio_portrait",
                ),
                (
                    CoverShape::Square,
                    "look-shape-square",
                    "library.look.shape_ratio_square",
                ),
                (
                    CoverShape::Banner,
                    "look-shape-banner",
                    "library.look.shape_ratio_banner",
                ),
            ]
            .into_iter()
            .map(|(value, id, key)| {
                let selected = !icons && tab_state.cover_shape == value;
                let glyph = if let Some(game) = &tab_state.sample {
                    let w = match value {
                        CoverShape::Banner => 2.7,
                        CoverShape::Square => 1.55,
                        CoverShape::Portrait => 1.05,
                    };
                    irori_ui::components::GameCover::new(game.clone())
                        .shape(value)
                        .width(rems(w))
                        .height(rems(1.55))
                        .radius(gpui_kit::px(3.))
                        .into_any_element()
                } else {
                    shape_glyph(value, selected, cx)
                };
                let click = view.clone();
                let hover = view.clone();
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .id(SharedString::from(format!("preview-{id}")))
                    .on_hover(move |over, _, cx| {
                        hover
                            .update(cx, |this, cx| {
                                this.shape_preview = None;
                                this.shape_timer = (*over && !icons).then(|| {
                                    cx.spawn(async move |weak, cx| {
                                        cx.background_executor()
                                            .timer(std::time::Duration::from_millis(300))
                                            .await;
                                        weak.update(cx, |this, cx| {
                                            if this.look_open {
                                                this.shape_preview = Some(value);
                                                cx.notify();
                                            }
                                        })
                                        .ok();
                                    })
                                });
                                cx.notify();
                            })
                            .ok();
                    })
                    .child(visual_tile(
                        id,
                        t(key),
                        selected,
                        glyph,
                        move |_, cx| {
                            click
                                .update(cx, |this, cx| {
                                    this.shape_timer = None;
                                    this.shape_preview = None;
                                    this.set_cover_shape(value, cx)
                                })
                                .ok();
                        },
                        cx,
                    ))
                    .into_any_element()
            })
            .chain([icon_tile]),
            cx,
        ));
    }
    if icons {
        style_card.extend(super::icon_controls(
            tab_state.icons.grid_icon_style,
            false,
            view,
            cx,
        ));
        style_card.push(corners_control(ui, cx));
        return vec![surface_card(style_card, cx)];
    }
    let hover_picker = div().w(rems(8.2)).flex_shrink_0().child(tile_picker(
        "library.look.hover",
        ui.cover_hover,
        [
            (
                CoverHover::Lift,
                "look-hover-lift",
                "library.look.hover_lift",
            ),
            (
                CoverHover::Outline,
                "look-hover-outline",
                "library.look.hover_outline",
            ),
        ],
        hover_glyph,
        |value, cx| persist_ui(cx, move |u| u.cover_hover = value),
        cx,
    ));
    style_card.push(
        h_flex()
            .w_full()
            .items_start()
            .gap_2()
            .child(div().flex_1().min_w_0().child(corners_control(ui, cx)))
            .child(hover_picker)
            .into_any_element(),
    );
    let mut items = vec![surface_card(style_card, cx)];
    if layout == LibraryLayout::Grid && tab_state.show_physical_media_toggle {
        let toggle_view = view.clone();
        items.push(physical_media_switch(
            tab_state.emulated_physical_media,
            move |next, cx| {
                toggle_view
                    .update(cx, |this, cx| this.set_emulated_physical_media(next, cx))
                    .ok();
            },
            cx,
        ));
    }
    items.push(
        v_flex()
            .w_full()
            .gap_1p5()
            .child(control_label(t("library.look.on_covers"), cx))
            .child(on_covers_pills(ui, layout == LibraryLayout::Grid, cx))
            .into_any_element(),
    );
    items
}

fn physical_media_switch(
    checked: bool,
    on_toggle: impl Fn(bool, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let row_bg = c.secondary.opacity(if cx.theme().mode.is_dark() {
        0.36
    } else {
        0.52
    });
    h_flex()
        .debug_selector(|| "look-physical-media-row".into())
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2()
        .py_1p5()
        .rounded(rems(0.65))
        .bg(row_bg)
        .border_1()
        .border_color(c.hairline)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(irori_ui::surface::icon_halo(
                    IconName::Disc,
                    c.info,
                    rems(1.375),
                    cx,
                ))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(c.fg)
                                .min_w_0()
                                .truncate()
                                .child(t("library.look.physical_media")),
                        )
                        .child(irori_ui::tooltip::info_tip(
                            "look-physical-media",
                            t("library.look.physical_media_tip"),
                            cx,
                        )),
                ),
        )
        .child(
            div().debug_selector(|| "look-physical-media".into()).child(
                Switch::new("look-physical-media")
                    .small()
                    .checked(checked)
                    .on_click(move |next: &bool, _, cx| on_toggle(*next, cx)),
            ),
        )
        .into_any_element()
}
