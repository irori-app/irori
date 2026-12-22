//! Top-level Render implementation for HudPanel.

use gpui_kit::{AnyElement, Div};

use super::*;

impl HudPanel {
    fn render_notices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        [
            self.render_missing_mangohud(cx),
            self.render_rtss_banner(cx),
            self.render_scope_notice(cx),
            self.render_steam_empty_notice(cx),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn render_mangohud_tab_body(&self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        match self.active_tab {
            HudTab::Metrics => self.render_metrics_tab(wide, cx),
            HudTab::Layout => self.render_layout_tab(cx),
            HudTab::Appearance => v_flex()
                .w_full()
                .gap_2()
                .child(self.render_colors_section(cx))
                .child(self.render_hardware_section(cx))
                .children(self.render_opengl_section(cx))
                .into_any_element(),
            HudTab::Rtss => self.render_rtss_tab(cx),
        }
    }

    fn render_studio_left(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .w_full()
            .gap_2p5()
            .child(self.preview.clone())
            .child(self.render_top_quick_card(cx))
            .children(self.render_rtss_fps_cap_card(cx))
            .children(self.render_steam_launch_bar(cx))
    }

    fn render_single_column_scroll(&self, body: Div, max_w: Option<gpui_kit::Rems>) -> AnyElement {
        if self.pinned_preview {
            div()
                .id("hud-panel-scroll")
                .size_full()
                .when_some(max_w, |d, w| d.max_w(w))
                .min_h_0()
                .overflow_y_scrollbar()
                .child(body.pb_8())
                .into_any_element()
        } else {
            body.into_any_element()
        }
    }
}

impl Render for HudPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, window, cx| this.retranslate(window, cx));
        }
        let theme = cx.theme();
        if (theme.background, theme.foreground, theme.primary) != self.theme_stamp {
            self.rebuild_display(cx);
        }
        if self.backend == HudBackend::Unsupported {
            return div()
                .py_3()
                .child(muted(t("settings.hud.unsupported"), cx))
                .into_any_element();
        }

        let editing = self.is_editing_profile();
        let using_user_config = self.effective_global_mode() == GlobalHudMode::MangoHudUserConfig
            && (matches!(self.scope, HudPanelScope::Global)
                || self.game.mode == GameHudMode::InheritGlobal);
        let steam_preview = self.is_steam()
            && self.display.steam_snippet.is_some()
            && self.game.mode != GameHudMode::Disabled
            && !using_user_config;

        let viewport_rem = irori_ui::style::visible_size(window).width / window.rem_size();
        let split_studio = viewport_rem >= 84.0;
        let bento_wide = viewport_rem >= 104.0;
        let left_studio_w = rems(if viewport_rem >= 120.0 { 26.5 } else { 25.0 });
        let notices = self.render_notices(cx);

        match self.backend {
            HudBackend::MangoHud | HudBackend::Rtss if editing && split_studio => {
                let left = self.render_studio_left(cx);
                let right = v_flex()
                    .w_full()
                    .gap_2p5()
                    .child(self.render_tab_bar(cx))
                    .child(self.render_mangohud_tab_body(bento_wide, cx));
                if self.pinned_preview {
                    v_flex()
                        .size_full()
                        .max_w(rems(84.))
                        .min_h_0()
                        .gap_2()
                        .children(notices)
                        .child(
                            h_flex()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .items_stretch()
                                .gap_4()
                                .child(
                                    div()
                                        .id("hud-studio-left")
                                        .w(left_studio_w)
                                        .flex_shrink_0()
                                        .h_full()
                                        .min_h_0()
                                        .overflow_y_scrollbar()
                                        .child(left.pb_8()),
                                )
                                .child(
                                    div()
                                        .id("hud-panel-scroll")
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .min_h_0()
                                        .overflow_y_scrollbar()
                                        .child(right.pb_8()),
                                ),
                        )
                        .into_any_element()
                } else {
                    v_flex()
                        .w_full()
                        .gap_2()
                        .children(notices)
                        .child(
                            h_flex()
                                .w_full()
                                .max_w(rems(84.))
                                .items_start()
                                .gap_4()
                                .child(left.w(left_studio_w).flex_shrink_0())
                                .child(right.flex_1().min_w_0()),
                        )
                        .into_any_element()
                }
            }
            HudBackend::MangoHud | HudBackend::Rtss if editing => {
                let body = v_flex()
                    .w_full()
                    .gap_2p5()
                    .children(notices)
                    .child(self.preview.clone())
                    .child(self.render_top_quick_card(cx))
                    .children(self.render_rtss_fps_cap_card(cx))
                    .children(self.render_steam_launch_bar(cx))
                    .child(self.render_tab_bar(cx))
                    .child(self.render_mangohud_tab_body(false, cx));
                self.render_single_column_scroll(body, Some(rems(84.)))
            }
            HudBackend::MangoHud | HudBackend::Rtss | HudBackend::MetalHud => {
                let is_metal = self.backend == HudBackend::MetalHud;
                let extra = if is_metal {
                    Some(self.render_metal_section(cx))
                } else {
                    self.render_opengl_section(cx)
                };
                let body = v_flex()
                    .w_full()
                    .max_w(rems(60.))
                    .gap_2()
                    .children(notices)
                    .when((is_metal && editing) || steam_preview, |v| {
                        v.child(self.preview.clone())
                    })
                    .children(self.render_steam_launch_bar(cx))
                    .child(self.render_mode_section(cx))
                    .children(self.render_rtss_fps_cap_card(cx))
                    .children(self.render_rtss_collapsed_card(cx))
                    .children(extra);
                self.render_single_column_scroll(body, None)
            }
            HudBackend::Unsupported => div().into_any_element(),
        }
    }
}
