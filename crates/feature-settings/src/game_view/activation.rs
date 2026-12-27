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

    pub(crate) fn open(
        &mut self,
        section: GameSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_with_subtab(section, None, window, cx);
    }

    pub(crate) fn open_with_subtab(
        &mut self,
        section: GameSection,
        subtab: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.section != section
            && self.confirm_opti_exit(window, cx, move |this, w, cx| {
                this.open_with_subtab(section, subtab, w, cx);
            })
        {
            return;
        }
        let legacy_perf = subtab == Some("frame-rate");
        let subtab = match subtab {
            Some("frame-rate" | "performance") => Some("display-gpu"),
            other => other,
        };
        let valid = self.sections(cx);
        let (section, subtab) = if valid.contains(&section) {
            (section, subtab)
        } else if section == GameSection::Upscaling
            && valid.contains(&GameSection::DisplayPerformance)
        {
            (GameSection::DisplayPerformance, Some("display-gpu"))
        } else if section == GameSection::DisplayPerformance
            && legacy_perf
            && valid.contains(&GameSection::PerformanceHud)
        {
            (GameSection::PerformanceHud, subtab)
        } else {
            (self.default_section(cx), subtab)
        };
        if self.section == GameSection::Log && section != GameSection::Log {
            self.log.update(cx, |l, _| l.stop());
        }
        if matches!(
            section,
            GameSection::OptiScaler
                | GameSection::FrameGen
                | GameSection::Upscaling
                | GameSection::ShadersHdr
        ) {
            self.graphics_open = true;
        }
        self.section = section;
        match section {
            GameSection::Wine => {
                let tabs = self.wine_tabs(cx);
                if let Some(req) = subtab
                    && tabs.iter().any(|t| t.id == req)
                {
                    self.wine_tab = req;
                } else if !tabs.iter().any(|t| t.id == self.wine_tab)
                    && let Some(first) = tabs.first()
                {
                    self.wine_tab = first.id;
                }
            }
            GameSection::DisplayPerformance => {
                let tabs = self.display_perf_tabs(cx);
                if let Some(req) = subtab
                    && tabs.iter().any(|t| t.id == req)
                {
                    self.display_perf_tab = req;
                } else if !tabs.iter().any(|t| t.id == self.display_perf_tab)
                    && let Some(first) = tabs.first()
                {
                    self.display_perf_tab = first.id;
                }
            }
            _ => {}
        }
        if !self.query.is_empty() {
            self.query.clear();
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.activate_section(window, cx);
        self.apply_filter(window, cx);
        if legacy_perf
            && self.section == GameSection::DisplayPerformance
            && let Some(spec) = crate::registry::find("enableDXVKFpsLimit")
        {
            self.form
                .update(cx, |f, cx| f.reveal_field(spec, window, cx));
        }
    }

    pub(crate) fn set_active_subtab(
        &mut self,
        tab_id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.section {
            GameSection::Wine => self.wine_tab = tab_id,
            GameSection::DisplayPerformance => self.display_perf_tab = tab_id,
            GameSection::OptiScaler | GameSection::Upscaling => {
                let section = if tab_id == "optiscaler" {
                    GameSection::OptiScaler
                } else {
                    GameSection::Upscaling
                };
                self.open(section, window, cx);
                return;
            }
            _ => return,
        }
        self.activate_section(window, cx);
        self.apply_filter(window, cx);
    }

    pub(super) fn apply_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let q = self.query.trim().to_string();
        let changed = self.section == GameSection::Changed;
        let filter = self.resolved_form_filter();
        let tools =
            self.section == GameSection::Wine && self.wine_tabs(cx).iter().any(|t| t.id == "tools");
        let shaders = tools && self.sections(cx).contains(&GameSection::ShadersHdr);
        self.form.update(cx, |f, cx| {
            if !q.is_empty() || !matches!(&filter, Some((_, Some("gamescope")))) {
                f.end_gamescope_draft(false, window, cx);
            }
            f.prefix_actions = tools && self.id.runner != Runner::Steam;
            f.prefix_shaders = shaders;
            if !q.is_empty() {
                f.set_query(&q, cx);
                f.set_subtab(None, cx);
            } else if changed {
                f.set_changed_only(cx);
                f.set_subtab(None, cx);
            } else if let Some((sections, subtab)) = filter {
                f.set_sections(sections, cx);
                f.set_subtab(subtab, cx);
            }
        });
        if !q.is_empty() {
            self.activate_optiscaler(window, cx);
        }
        cx.notify();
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
