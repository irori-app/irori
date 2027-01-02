//! Compact chrome keeps the selected tab and scope readable at high zoom.
use super::super::PerfScope;
use super::super::PerfStudioState;
use super::*;
use irori_ui::components::StoreLogo;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::tab_rail::{TabRailItem, bp_header_pill_btn, render_tab_rail};

pub(super) fn compact(width: f32, height: f32) -> bool {
    width < 64. || height < 39.
}

impl BpTuningView {
    pub(crate) fn toggle_perf_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(st) = self.perf_studio.as_mut() {
            st.preview_only = !st.preview_only;
            st.preview_scroll.set_offset(Default::default());
            if !st.preview_only {
                st.scroll.scroll_to_item(st.ix);
            }
            cx.notify();
        }
    }

    pub(super) fn performance_header(
        &self,
        st: &PerfStudioState,
        snap: &PerfSnapshot,
        m: Metrics,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let kind = active_kind(cx);
        let compact = compact(m.width, m.height);
        let scope_label: SharedString = match &st.scope {
            PerfScope::Global => t("bigpicture.perf.scope_global"),
            PerfScope::Game(_, title) => SharedString::from(title.clone()),
        };
        let scope_icon = match &st.scope {
            PerfScope::Game(id, _) => StoreLogo::of_runner(&id.runner)
                .map(|logo| logo.icon().small().text_color(c.primary).into_any_element())
                .unwrap_or_else(|| {
                    Icon::new(IconName::Gamepad2)
                        .small()
                        .text_color(c.primary)
                        .into_any_element()
                }),
            PerfScope::Global => Icon::new(IconName::Globe)
                .small()
                .text_color(c.primary)
                .into_any_element(),
        };
        let can_switch_scope = st.candidate_game.is_some()
            || irori_ui::models(cx)
                .library
                .read(cx)
                .snapshot
                .games
                .iter()
                .any(|g| g.is_installed && !g.runner().is_read_only());

        let scope_pill = bp_h_box(
            999.0,
            c.primary.opacity(if is_dark { 0.2 } else { 0.14 }),
            c.primary.opacity(0.55),
        )
        .w_auto()
        .id("bp-perf-scope")
        .px_3()
        .h(rems(2.15))
        .gap_2()
        .when(can_switch_scope, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(c.primary.opacity(0.28)))
                .child(glyph(GamepadInput::Search, kind, c, cx))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.perf_studio_toggle_scope(cx);
                    this.refocus(window, cx);
                }))
        })
        .child(scope_icon)
        .child(
            div()
                .max_w(rems(if compact {
                    (m.width - 23.0).clamp(4., 17.)
                } else {
                    17.
                }))
                .truncate()
                .text_sm()
                .font_semibold()
                .child(scope_label),
        )
        .when(can_switch_scope, |d| {
            d.child(
                Icon::new(IconName::ChevronDown)
                    .xsmall()
                    .text_color(c.primary),
            )
        });

        h_flex()
            .w_full()
            .justify_between()
            .items_center()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .min_w_0()
                    .when(!compact, |d| {
                        d.child(Icon::new(IconName::Gauge).text_color(c.primary))
                            .child(
                                div()
                                    .text_2xl()
                                    .font_bold()
                                    .child(t("bigpicture.perf.title")),
                            )
                    })
                    .child(scope_pill),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .flex_shrink_0()
                    .child(bp_header_pill_btn(
                        "bp-perf-preview",
                        Some(if st.preview_only {
                            IconName::ArrowLeft
                        } else {
                            IconName::Monitor
                        }),
                        (!compact).then(|| {
                            t(if st.preview_only {
                                "bigpicture.hint.back"
                            } else if st.tab == PerfTab::FrameGen {
                                if snap.lsfg.enabled || snap.afmf.enabled || snap.smooth_motion {
                                    "bigpicture.perf.other_engines"
                                } else {
                                    "bigpicture.perf.simulate"
                                }
                            } else {
                                "bigpicture.hint.details"
                            })
                        }),
                        Some(glyph(GamepadInput::NextTrigger, kind, c, cx)),
                        c,
                        Box::new(cx.listener(|this, _, window, cx| {
                            this.toggle_perf_preview(cx);
                            this.refocus(window, cx);
                        })),
                    ))
                    .when(!st.preview_only, |d| {
                        d.child(bp_header_pill_btn(
                            "bp-perf-reset",
                            Some(IconName::RotateCcw),
                            (m.width >= 45.).then(|| t("bigpicture.perf.reset")),
                            Some(glyph(GamepadInput::Alt, kind, c, cx)),
                            c,
                            Box::new(cx.listener(|this, _, window, cx| {
                                this.perf_studio_reset_tab(cx);
                                this.refocus(window, cx);
                            })),
                        ))
                    })
                    .child(bp_header_pill_btn(
                        "bp-perf-close",
                        Some(IconName::X),
                        None,
                        None,
                        c,
                        Box::new(cx.listener(|this, _, window, cx| {
                            this.close_perf_studio(cx);
                            this.refocus(window, cx);
                        })),
                    )),
            )
            .into_any_element()
    }
    pub(super) fn performance_tabs(
        &self,
        st: &PerfStudioState,
        has_running: bool,
        compact: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let kind = active_kind(cx);
        if compact || st.preview_only {
            let step = |input: GamepadInput, id, icon| {
                bp_header_pill_btn(
                    id,
                    Some(icon),
                    None,
                    Some(glyph(input, kind, c, cx)),
                    c,
                    Box::new(cx.listener(move |this, _, window, cx| {
                        if let Some(st) = this.perf_studio.as_mut() {
                            st.preview_only = false;
                        }
                        this.perf_studio_input(input, window, cx);
                        this.refocus(window, cx);
                    })),
                )
            };
            return h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .justify_between()
                .child(step(
                    GamepadInput::PrevPage,
                    "bp-perf-prev",
                    IconName::ChevronLeft,
                ))
                .child(
                    div()
                        .text_base()
                        .font_bold()
                        .text_color(c.primary)
                        .child(st.tab.label()),
                )
                .child(step(
                    GamepadInput::NextPage,
                    "bp-perf-next",
                    IconName::ChevronRight,
                ))
                .into_any_element();
        }
        let tab_items: Vec<TabRailItem> = PerfTab::visible(has_running)
            .iter()
            .copied()
            .map(|tab| TabRailItem {
                id: SharedString::from(format!("bp-perf-tab-{tab:?}")),
                label: tab.label(),
                icon: Some(Icon::new(tab.icon())),
                badge: None,
                active: st.tab == tab,
                on_click: Box::new(cx.listener(move |this, _, window, cx| {
                    if let Some(st) = this.perf_studio.as_mut() {
                        st.preview_only = false;
                        st.tab = tab;
                        st.ix = 0;
                        st.scroll.scroll_to_item(0);
                        st.status_msg = None;
                    }
                    this.refocus(window, cx);
                    cx.notify();
                })),
            })
            .collect();
        render_tab_rail(
            "bp-perf-tabs",
            tab_items,
            2.35,
            c.background.opacity(if is_dark { 0.55 } else { 0.65 }),
            kind,
            c,
            cx,
        )
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn portable_breakpoints_follow_logical_size() {
        for scale in [1.0, 1.5, 2.0] {
            let rem = 16. * scale;
            assert_eq!(super::compact(1280. / rem, 800. / rem), scale > 1.);
        }
        assert!(!super::compact(96., 54.));
        assert!(super::compact(100., 32.));
    }
}
