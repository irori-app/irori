//! Top-level Render implementation for HudPanel.

use super::*;

impl Render for HudPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, window, cx| this.retranslate(window, cx));
        }
        let theme = cx.theme();
        if (theme.background, theme.foreground, theme.primary) != self.theme_stamp {
            // Palette sample colors follow the theme; rebuild only when it changes.
            self.rebuild_display(cx);
        }
        if self.backend == HudBackend::Unsupported {
            return div()
                .py_3()
                .child(muted(self.labels.unsupported.clone(), cx))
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
        let left_studio_w = if viewport_rem >= 120.0 {
            rems(26.5)
        } else {
            rems(25.0)
        };

        let render_mangohud_tab_body =
            |this: &Self, wide: bool, cx: &mut Context<Self>| match this.active_tab {
                HudTab::Metrics => this.render_metrics_tab(wide, cx),
                HudTab::Layout => this.render_layout_tab(cx),
                HudTab::Appearance => v_flex()
                    .w_full()
                    .gap_2()
                    .child(this.render_colors_section(cx))
                    .child(this.render_hardware_section(cx))
                    .children(this.render_opengl_section(cx))
                    .into_any_element(),
                HudTab::Rtss => this.render_rtss_tab(cx),
            };

        if self.pinned_preview {
            return match self.backend {
                HudBackend::MangoHud | HudBackend::Rtss if editing && split_studio => {
                    let tab_body = render_mangohud_tab_body(self, bento_wide, cx);
                    v_flex()
                        .size_full()
                        .max_w(rems(84.))
                        .min_h_0()
                        .gap_2()
                        .children(self.render_missing_mangohud(cx))
                        .children(self.render_rtss_banner(cx))
                        .children(self.render_scope_notice(cx))
                        .children(self.render_steam_empty_notice(cx))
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
                                        .child(
                                            v_flex()
                                                .w_full()
                                                .pb_8()
                                                .gap_2p5()
                                                .child(self.preview.clone())
                                                .child(self.render_top_quick_card(cx))
                                                .children(self.render_rtss_fps_cap_card(cx))
                                                .children(self.render_steam_launch_bar(cx)),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("hud-panel-scroll")
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .min_h_0()
                                        .overflow_y_scrollbar()
                                        .child(
                                            v_flex()
                                                .w_full()
                                                .pb_8()
                                                .gap_2p5()
                                                .child(self.render_tab_bar(cx))
                                                .child(tab_body),
                                        ),
                                ),
                        )
                        .into_any_element()
                }
                HudBackend::MangoHud | HudBackend::Rtss if editing => {
                    let tab_body = render_mangohud_tab_body(self, false, cx);
                    div()
                        .id("hud-panel-scroll")
                        .size_full()
                        .max_w(rems(84.))
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .child(
                            v_flex()
                                .w_full()
                                .pb_8()
                                .gap_2p5()
                                .children(self.render_missing_mangohud(cx))
                                .children(self.render_rtss_banner(cx))
                                .children(self.render_scope_notice(cx))
                                .children(self.render_steam_empty_notice(cx))
                                .child(self.preview.clone())
                                .child(self.render_top_quick_card(cx))
                                .children(self.render_rtss_fps_cap_card(cx))
                                .children(self.render_steam_launch_bar(cx))
                                .child(self.render_tab_bar(cx))
                                .child(tab_body),
                        )
                        .into_any_element()
                }
                HudBackend::MangoHud | HudBackend::Rtss => div()
                    .id("hud-panel-scroll")
                    .size_full()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(rems(60.))
                            .pb_8()
                            .gap_2()
                            .children(self.render_missing_mangohud(cx))
                            .children(self.render_rtss_banner(cx))
                            .children(self.render_scope_notice(cx))
                            .children(self.render_steam_empty_notice(cx))
                            .when(steam_preview, |v| v.child(self.preview.clone()))
                            .children(self.render_steam_launch_bar(cx))
                            .child(self.render_mode_section(cx))
                            .children(self.render_rtss_fps_cap_card(cx))
                            .children(self.render_rtss_collapsed_card(cx))
                            .children(self.render_opengl_section(cx)),
                    )
                    .into_any_element(),
                HudBackend::MetalHud => div()
                    .id("hud-panel-scroll")
                    .size_full()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(rems(60.))
                            .pb_8()
                            .gap_2()
                            .children(self.render_scope_notice(cx))
                            .children(self.render_steam_empty_notice(cx))
                            .when(editing || steam_preview, |v| v.child(self.preview.clone()))
                            .children(self.render_steam_launch_bar(cx))
                            .child(self.render_mode_section(cx))
                            .child(self.render_metal_section(cx)),
                    )
                    .into_any_element(),
                HudBackend::Unsupported => div().into_any_element(),
            };
        }

        match self.backend {
            HudBackend::MangoHud | HudBackend::Rtss => v_flex()
                .w_full()
                .gap_2()
                .children(self.render_missing_mangohud(cx))
                .children(self.render_rtss_banner(cx))
                .children(self.render_scope_notice(cx))
                .children(self.render_steam_empty_notice(cx))
                .when(!editing, |v| {
                    v.max_w(rems(60.))
                        .when(steam_preview, |v| v.child(self.preview.clone()))
                        .children(self.render_steam_launch_bar(cx))
                        .child(self.render_mode_section(cx))
                        .children(self.render_rtss_fps_cap_card(cx))
                        .children(self.render_rtss_collapsed_card(cx))
                        .children(self.render_opengl_section(cx))
                })
                .when(editing && split_studio, |v| {
                    let tab_body = render_mangohud_tab_body(self, bento_wide, cx);
                    v.child(
                        h_flex()
                            .w_full()
                            .max_w(rems(84.))
                            .items_start()
                            .gap_4()
                            .child(
                                v_flex()
                                    .w(left_studio_w)
                                    .flex_shrink_0()
                                    .gap_2p5()
                                    .child(self.preview.clone())
                                    .child(self.render_top_quick_card(cx))
                                    .children(self.render_rtss_fps_cap_card(cx))
                                    .children(self.render_steam_launch_bar(cx)),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2p5()
                                    .child(self.render_tab_bar(cx))
                                    .child(tab_body),
                            ),
                    )
                })
                .when(editing && !split_studio, |v| {
                    let tab_body = render_mangohud_tab_body(self, false, cx);
                    v.child(self.preview.clone())
                        .child(self.render_top_quick_card(cx))
                        .children(self.render_rtss_fps_cap_card(cx))
                        .children(self.render_steam_launch_bar(cx))
                        .child(self.render_tab_bar(cx))
                        .child(tab_body)
                })
                .into_any_element(),
            HudBackend::MetalHud => v_flex()
                .w_full()
                .max_w(rems(60.))
                .gap_2()
                .children(self.render_scope_notice(cx))
                .children(self.render_steam_empty_notice(cx))
                .when(editing || steam_preview, |v| v.child(self.preview.clone()))
                .children(self.render_steam_launch_bar(cx))
                .child(self.render_mode_section(cx))
                .child(self.render_metal_section(cx))
                .into_any_element(),
            HudBackend::Unsupported => div().into_any_element(),
        }
    }
}
