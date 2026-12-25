//! Top-level Render implementation for HudPanel.

use gpui_kit::component::StyledExt as _;
use gpui_kit::{AnyElement, Div};

use super::*;

impl HudPanel {
    fn render_notices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        [
            self.render_missing_mangohud(cx),
            self.env.mangohud_next_bin_path.as_ref().map(|path| {
                div()
                    .text_xs()
                    .text_color(irori_ui::theme::UiColors::of(cx).muted)
                    .child(t("settings.hud.next.detected"))
                    .child(" · ")
                    .child(path.display().to_string())
                    .into_any_element()
            }),
            self.render_rtss_banner(cx),
            self.render_scope_notice(cx),
            self.render_steam_empty_notice(cx),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    pub(super) fn render_mangohud_tab_body(
        &self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.active_tab {
            HudTab::Metrics if self.fps_form.is_some() => self.render_metrics_tab(wide, cx),
            HudTab::Metrics => v_flex()
                .gap_2()
                .child(gpui_kit::component::input::Input::new(&self.metric_search))
                .child(self.render_metrics_tab(wide, cx))
                .into_any_element(),
            HudTab::Layout => self.render_layout_tab(cx),
            HudTab::Appearance => v_flex()
                .w_full()
                .gap_2()
                .child(self.render_colors_section(cx))
                .when(!cfg!(target_os = "linux"), |el| {
                    el.child(self.render_hardware_section(cx))
                })
                .children(self.render_opengl_section(cx))
                .into_any_element(),
            HudTab::Rtss => self.render_rtss_tab(cx),
        }
    }

    fn linux_studio(
        &self,
        editing: bool,
        split: bool,
        notices: Vec<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use irori_ui::components::CapsuleBtn;
        let scope = match &self.scope {
            HudPanelScope::Global => t("settings.hud.scope.all_games"),
            HudPanelScope::PerGame { id, .. } => models(cx)
                .library
                .read(cx)
                .snapshot
                .get(id)
                .map(|g| SharedString::from(g.title.clone()))
                .unwrap_or_else(|| id.key().into()),
        };
        let mut controls = v_flex()
            .min_w_0()
            .gap_3()
            .child(div().text_sm().font_semibold().truncate().child(scope));
        if editing {
            controls = controls
                .child(self.render_top_quick_card(cx))
                .child(CapsuleBtn {
                    icon: Some(gpui_kit::assets::IconName::SlidersHorizontal),
                    on_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                        this.customizing = !this.customizing;
                        this.open_color_slot = None;
                        cx.notify();
                    }))),
                    ..CapsuleBtn::outline(
                        "hud-studio-customize",
                        t(if self.customizing {
                            "ui.settings_transfer.back"
                        } else {
                            "settings.backup.customize"
                        }),
                    )
                });
        } else {
            controls = controls.child(self.render_mode_section(cx));
        }
        if editing && self.customizing {
            controls = controls
                .child(self.render_tab_bar(cx))
                .child(self.render_mangohud_tab_body(false, cx));
        } else if let Some(form) = self.fps_form.clone() {
            let card = form.render(window, cx);
            controls = controls.child(card);
        }
        controls = controls.children(self.render_steam_launch_bar(cx));
        if !editing {
            controls = controls.children(self.render_opengl_section(cx));
        }
        let root = v_flex().w_full().max_w(rems(88.)).gap_3().children(notices);
        let expanded = self.expanded_preview;
        let zoom = CapsuleBtn {
            icon: Some(if expanded {
                gpui_kit::assets::IconName::Minimize
            } else {
                gpui_kit::assets::IconName::Maximize2
            }),
            on_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                this.expanded_preview = !this.expanded_preview;
                cx.notify();
            }))),
            ..CapsuleBtn::outline(
                "hud-expand-preview",
                t(if expanded {
                    "ui.settings_transfer.back"
                } else {
                    "settings.hud.preview.expand"
                }),
            )
        };
        let preview = v_flex()
            .gap_2()
            .min_w_0()
            .when(split, |v| v.child(h_flex().justify_end().child(zoom)))
            .child(self.preview.clone())
            .when(editing && self.customizing, |el| {
                el.child(self.render_preview_scale(cx))
                    .when(
                        self.active_tab != HudTab::Appearance
                            && self.active_mangohud().palette
                                == irori_core::HudColorPalette::Custom,
                        |el| {
                            el.child(
                                h_flex()
                                    .id("preview-hardware-colors")
                                    .flex_wrap()
                                    .gap_2()
                                    .child(self.render_color_tile(ColorSlot::Gpu, cx))
                                    .child(self.render_color_tile(ColorSlot::Cpu, cx)),
                            )
                        },
                    )
                    .child(self.render_hardware_section(cx))
            });
        if split && editing && expanded {
            return self.render_single_column_scroll(
                root.child(preview).child(controls.w_full()),
                Some(rems(88.)),
            );
        }
        if split && editing {
            let left = preview.flex_1();
            if self.pinned_preview {
                return root
                    .size_full()
                    .min_h_0()
                    .child(
                        h_flex()
                            .flex_1()
                            .w_full()
                            .min_h_0()
                            .items_start()
                            .gap_4()
                            .child(left.id("hud-studio-left").h_full().overflow_y_scrollbar())
                            .child(
                                div()
                                    .id("hud-panel-scroll")
                                    .w(gpui_kit::relative(0.40))
                                    .min_w_0()
                                    .h_full()
                                    .overflow_y_scrollbar()
                                    .child(controls.pb_8()),
                            ),
                    )
                    .into_any_element();
            }
            return root
                .child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_4()
                        .child(left)
                        .child(controls.w(gpui_kit::relative(0.40))),
                )
                .into_any_element();
        }
        self.render_single_column_scroll(
            root.when(editing, |el| el.child(preview))
                .child(controls.w_full()),
            Some(rems(64.)),
        )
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

    pub(super) fn render_single_column_scroll(
        &self,
        body: Div,
        max_w: Option<gpui_kit::Rems>,
    ) -> AnyElement {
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

        if self.backend == HudBackend::MangoHud {
            if let Some(form) = self.fps_form.clone() {
                return self.render_bound_studio(form, notices, window, cx);
            }
            return self.linux_studio(editing, split_studio, notices, window, cx);
        }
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
