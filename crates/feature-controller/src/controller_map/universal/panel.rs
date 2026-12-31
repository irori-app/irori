//! Only one profile owns the main panel. Alternate profiles and device options
//! stay available for game overrides without changing the global system.
use super::super::stage::HeroStageCtx;
use super::*;
use irori_ui::gamepad::ControllerInfo;
use irori_ui::settings_widgets::disclosure_row;

impl ButtonMapPanel {
    fn advanced_row(&self, cx: &mut Context<Self>) -> Div {
        let advanced = self.universal.advanced;
        panel_card(cx)
            .debug_selector(|| "controller-advanced".into())
            .child(disclosure_row(
                "controller-advanced-toggle",
                Some(IconName::SlidersHorizontal),
                t("settings.controller_map.universal.advanced"),
                None,
                advanced,
                cx,
                cx.listener(|this, _, window, cx| {
                    let state = &mut this.universal;
                    state.advanced = !state.advanced;
                    let external = external(&Self::prefs(cx).universal);
                    if state.advanced {
                        if !external {
                            this.discover(cx)
                        }
                    } else {
                        state.edit_fallback = false;
                        // Never apply a hidden local draft with the quick link action.
                        state.setup.reset();
                        if cfg!(windows) {
                            state.input.update(cx, |s, cx| s.set_value("", window, cx));
                        }
                        if !external {
                            state.preview_id = None;
                            state.show_bindings = false;
                        }
                        if external || Self::prefs(cx).universal.mode == "off" {
                            this.stop_editing(cx);
                            this.cancel_profile_name(cx);
                        }
                    }
                    cx.notify();
                }),
            ))
    }

    fn local_row(&self, layout: &Layout, compact: bool, cx: &mut Context<Self>) -> Div {
        let state = &self.universal;
        let label = if cfg!(target_os = "macos") {
            "OpenJoystickDriver (beta)"
        } else {
            engine()
        };
        let mut controls = wrap_row().gap_2().min_w_0();
        if cfg!(target_os = "macos") && compact && state.advanced && !state.setup.local.beta {
            return setting_line(
                label.into(),
                txt_xs(t("settings.preview.off"), UiColors::of(cx).muted),
                cx,
            );
        }
        if cfg!(target_os = "macos") && (!compact || !state.setup.local.beta) {
            controls = controls.child(
                Switch::new("controller-ojd")
                    .checked(state.setup.local.beta)
                    .disabled(state.busy || state.setup.loading)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.local_change(LocalAction::Beta(*on), cx)
                    })),
            );
        }
        if !cfg!(target_os = "macos") || state.setup.local.beta {
            controls = controls.child(self.render_link(layout.clone(), compact, cx));
        }
        setting_line(label.into(), controls, cx)
    }

    pub(in crate::controller_map) fn edit_native_action(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = if self.universal.edit_fallback {
            "settings.media.close"
        } else {
            "settings.common.edit"
        };
        action("controller-edit-fallback", key)
            .tooltip(t("settings.controller_map.scope_games"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.universal.edit_fallback = !this.universal.edit_fallback;
                this.stop_editing(cx);
                cx.notify();
            }))
            .into_any_element()
    }

    fn options(
        &self,
        prefs: &ControllerPrefs,
        pad: &ControllerInfo,
        shown: ControllerKind,
        layout: Option<&Layout>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let state = &self.universal;
        let p = &prefs.universal;
        let portable = external(p);
        let native = !portable && p.mode != "off";
        let mut cards = Vec::new();
        let mut integration = panel_card(cx).px_4().py_3().gap_3();
        if !portable {
            integration = integration.child(self.profile_row(prefs, layout, cx));
            if let Some(preview) = layout.cloned().or_else(|| state.preview_layout(p)) {
                integration = integration.child(bindings::preview(&preview, shown, cx));
            }
        }
        if let Some(selected) = layout {
            integration = integration.child(self.local_row(selected, false, cx));
        }
        if !portable || layout.is_some() {
            cards.push(
                integration
                    .children(self.feedback(p, cx))
                    .into_any_element(),
            );
        }
        let mut options = panel_card(cx)
            .debug_selector(|| "controller-advanced-options".into())
            .px_4()
            .py_3()
            .gap_3()
            .child(self.native_options(prefs, cx));
        if !native {
            options = options.child(self.native_profile(prefs, pad, cx));
        }
        let glyphs = render_glyph_dropdown("controller-glyphs", Size::Small, None, prefs, shown);
        options = options.child(setting_line(
            t("settings.controller_map.shown_as"),
            glyphs,
            cx,
        ));
        cards.push(options.into_any_element());
        cards
    }

    pub(in crate::controller_map) fn render_games_panel(
        &mut self,
        stage: HeroStageCtx<'_>,
        controllers: &[ControllerInfo],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (prefs, pad, shown) = (stage.prefs, stage.pad, stage.shown);
        let p = &prefs.universal;
        let portable = external(p);
        let native = !portable && p.mode != "off";
        let advanced = self.universal.advanced;
        let editing_backup = !native && advanced && self.universal.edit_fallback;
        if advanced {
            self.ensure_profile_usage_loaded(prefs.active_game_profile_id(), cx)
        }
        let strip = render_controller_strip(
            controllers,
            ControllerStripSpec {
                id_prefix: "games-controllers",
                extra_action: None,
                footer: None,
            },
            Some(notify_refresh(cx)),
            cx,
        );
        let layout = if portable || advanced {
            self.universal.layout(p)
        } else {
            None
        };
        let c = UiColors::of(cx);
        let mut main = panel_card(cx)
            .px_4()
            .py_3()
            .gap_2p5()
            .child(self.system_row(p, cx));
        if native {
            main = main.child(self.native_profile(prefs, pad, cx));
            if !prefs.game_remap_enabled && !advanced {
                main = main.child(self.native_options(prefs, cx));
            }
        } else if portable {
            main = main.child(self.profile_row(prefs, layout.as_ref(), cx));
            if let Some(layout) = &layout {
                main = main.child(self.local_row(layout, true, cx));
            } else if p.active.is_empty() && self.universal.preview_id.is_none() {
                main = main.child(txt_xs(
                    t("settings.controller_map.universal.empty"),
                    c.muted,
                ));
            }
            if !advanced || layout.is_none() {
                main = main.children(self.feedback(p, cx));
            }
        }
        let mut page = col().gap_3().child(strip).child(main);
        let mut backup = None;
        if native || editing_backup {
            let editor = div()
                .w_full()
                .debug_selector(|| "controller-native-editor".into())
                .child(self.render_hero_stage(stage, window, cx));
            if native {
                page = page.child(editor)
            } else {
                backup = Some(editor)
            }
        } else {
            let preview = if portable {
                layout.clone().or_else(|| self.universal.preview_layout(p))
            } else {
                None
            };
            page = page.child(self.render_portable_stage(preview.as_ref(), shown, window, cx));
        }
        page = page.child(self.advanced_row(cx));
        if advanced {
            page = page
                .children(self.options(prefs, pad, shown, layout.as_ref(), cx))
                .children(backup)
                .children(self.render_games_extras(prefs, pad, cx));
        }
        page.into_any_element()
    }
}
