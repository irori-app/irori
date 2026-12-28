//! Cards for the library.
use super::*;

/// Tab 2 (`Cards`): live mini-card preview, cover shape, fit, corners, hover
/// feel, and cover overlay badges.
pub(in super::super) fn build_cards_tab(
    layout: LibraryLayout,
    tab_state: &TabLookState,
    ui: &UiPrefs,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> Vec<AnyElement> {
    let mut preview = tab_state.clone();
    if let Some(shape) = view.upgrade().and_then(|v| v.read(cx).shape_preview) {
        preview.cover_shape = shape;
    }
    let mut style_card = vec![live_cover_preview(layout, &preview, ui, cx)];
    if layout == LibraryLayout::Grid {
        let view = view.clone();
        use gpui_kit::StatefulInteractiveElement as _;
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
                let selected = tab_state.cover_shape == value;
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
                                this.shape_timer = over.then(|| {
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
            }),
            cx,
        ));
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
        |value, cx| {
            persist_ui(cx, move |u| {
                u.cover_hover = value;
                u.pack_layout.lift = false;
            })
        },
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
    vec![
        surface_card(style_card, cx),
        v_flex()
            .w_full()
            .gap_1p5()
            .child(control_label(t("library.look.on_covers"), cx))
            .child(on_covers_pills(ui, layout == LibraryLayout::Grid, cx))
            .into_any_element(),
    ]
}
