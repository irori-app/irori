//! Activate the selected page and present the emulator in Launch.
use super::*;
impl GameSettingsView {
    pub(super) fn emulator_card(&self, cx: &Context<Self>) -> AnyElement {
        use gpui_kit::component::button::Button;
        let b = backend(cx);
        let game = b.game(&self.id);
        let settings = b.settings.game(&self.id);
        let engine = if settings.engine.is_empty() {
            t("settings.preview.default").to_string()
        } else {
            settings.engine.clone()
        };
        let mut detail = vec![engine];
        if !settings.engine_version.is_empty() {
            detail.push(settings.engine_version.clone());
        }
        if let Some(path) = game.as_ref().and_then(|g| g.install_path()) {
            detail.push(path.display().to_string());
        }
        let system = game
            .as_ref()
            .and_then(|g| g.system.as_ref())
            .map(|s| s.to_uppercase());
        let title = t("settings.game.changed.emulator");
        h_flex()
            .gap_3()
            .p_3()
            .rounded_xl()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(system.map_or_else(|| title.to_string(), |s| format!("{title} · {s}")))
                    .child(muted(detail.join(" · "), cx).truncate()),
            )
            .child(
                Button::new("rom-emulator")
                    .outline()
                    .rounded_full()
                    .icon(IconName::Gamepad2)
                    .label(t("settings.common.edit"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        irori_ui::hooks::open_play_with(this.id.clone(), window, cx)
                    })),
            )
            .into_any_element()
    }

    pub(super) fn activate_section(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.section {
            GameSection::Log => {
                self.log.update(cx, |l, cx| l.start(window, cx));
            }
            GameSection::Wine => {
                if self.official_proton(cx) {
                    self.refresh_proton(false, false, window, cx);
                }
                if self.wine_tabs(cx).iter().any(|tab| tab.id == "tools") {
                    self.refresh_destination(window, cx);
                    if self.wine_tab == "tools" {
                        self.winetricks.update(cx, |w, cx| w.activate(window, cx));
                    }
                }
            }
            GameSection::ShadersHdr => {
                if self.supports_graphics_mods(cx) {
                    if let Some(rs) = &self.reshade {
                        (rs.activate)(window, cx);
                    }
                    if let Some(rn) = &self.renodx {
                        (rn.activate)(window, cx);
                    }
                }
                if self.supports_vkbasalt(cx)
                    && let Some(vk) = &self.vkbasalt
                {
                    (vk.activate)(window, cx);
                }
            }
            GameSection::Mods => {
                if let Some(mq) = &self.mods_quick {
                    (mq.activate)(window, cx);
                }
            }
            GameSection::HexPatches => {
                if let Some(hp) = &self.hex_patches {
                    (hp.activate)(window, cx);
                }
            }
            GameSection::Cheats => {
                if let Some(c) = &self.emu_cheats {
                    (c.activate)(window, cx);
                }
            }
            GameSection::Textures => {
                if let Some(t) = &self.emu_textures {
                    (t.activate)(window, cx);
                }
            }
            GameSection::OptiScaler => {
                self.activate_optiscaler(window, cx);
            }
            GameSection::FrameGen => {
                if self
                    .form
                    .read(cx)
                    .optiscaler_panel()
                    .is_some_and(|o| (o.is_installed_and_enabled)(cx))
                {
                    self.activate_optiscaler(window, cx);
                }
                if let Some(fg) = &self.frame_gen {
                    (fg.activate)(window, cx);
                }
            }
            _ => {}
        }
    }
}

impl GameSettingsView {
    pub(super) fn resolved_form_filter(&self) -> Option<(Vec<FieldSection>, Option<&'static str>)> {
        match self.section {
            GameSection::Wine if self.wine_tab == "compatibility" => {
                Some((vec![FieldSection::Wine], None))
            }
            GameSection::Launch => Some((vec![FieldSection::Launch], None)),
            GameSection::DisplayPerformance => match self.display_perf_tab {
                "gamescope" => Some((
                    vec![FieldSection::Performance, FieldSection::Gpu],
                    Some("gamescope"),
                )),
                _ => Some((
                    vec![FieldSection::Performance, FieldSection::Gpu],
                    Some("display-perf"),
                )),
            },
            GameSection::PerformanceHud => Some((vec![FieldSection::Performance], Some("hud"))),
            GameSection::Upscaling => Some((vec![FieldSection::Gpu], Some("upscalers"))),
            GameSection::OptiScaler => Some((vec![FieldSection::Performance], Some("optiscaler"))),
            GameSection::Replay => Some((vec![FieldSection::Performance], Some("replay"))),
            GameSection::CloudSaves => Some((vec![FieldSection::CloudSaves], None)),
            GameSection::Artwork => Some((vec![FieldSection::Artwork], None)),
            _ => None,
        }
    }
}
