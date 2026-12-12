//! Section applicability, dynamic sub-tab resolution, `LB`/`RB` stepping, and
//! page-level search matching for `GameSettingsView`.

use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window,
};
use irori_core::{InstallPlatform, Runner};
use irori_ui::backend;
use irori_ui::i18n::t;

use crate::i18n::english;
use crate::layout::{GAME_DISPLAY_PERF_TABS, GAME_UPSCALING_FG_TABS, GAME_WINE_TABS, SubTab};
use crate::registry::FieldSection;
use crate::widgets::{CAPSULE_RADIUS, group_heading};

use super::sections::PageMatch;
use super::{GameSection, GameSettingsView};

impl GameSettingsView {
    pub(super) fn step_navigation(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.query.trim().is_empty() {
            return;
        }
        let subtabs = self.active_subtabs(cx);
        if subtabs.len() >= 2 {
            let current = match self.section {
                GameSection::Wine => self.wine_tab,
                GameSection::DisplayPerformance => self.display_perf_tab,
                GameSection::UpscalingFrameGen => self.upscaling_tab,
                _ => "",
            };
            let idx = subtabs.iter().position(|t| t.id == current).unwrap_or(0);
            let len = subtabs.len();
            let next = if delta >= 0 {
                (idx + 1) % len
            } else {
                (idx + len - 1) % len
            };
            if let Some(tab) = subtabs.get(next) {
                self.set_active_subtab(tab.id, window, cx);
            }
            return;
        }
        self.step_section(delta, window, cx);
    }

    fn step_section(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let overridden = self.form.read(cx).overridden_count();
        let sections: Vec<GameSection> = self
            .sections(cx)
            .into_iter()
            .filter(|&s| {
                s != GameSection::Changed || overridden > 0 || self.section == GameSection::Changed
            })
            .collect();
        if sections.len() <= 1 {
            return;
        }
        let idx = sections
            .iter()
            .position(|&s| s == self.section)
            .unwrap_or(0);
        let len = sections.len();
        let next = if delta >= 0 {
            (idx + 1) % len
        } else {
            (idx + len - 1) % len
        };
        if let Some(&section) = sections.get(next) {
            self.open(section, window, cx);
        }
    }

    fn platform(&self, cx: &Context<Self>) -> Option<InstallPlatform> {
        backend(cx)
            .game(&self.id)
            .and_then(|g| g.installed_platform())
    }

    pub(super) fn uses_wine(&self, cx: &Context<Self>) -> bool {
        !cfg!(windows)
            && self.id.runner != Runner::Emulation
            && self.platform(cx).is_none_or(InstallPlatform::needs_wine)
    }

    fn has_wine_override(&self, cx: &Context<Self>) -> bool {
        let overrides = backend(cx).settings.overrides(&self.id);
        crate::registry::FIELDS
            .iter()
            .any(|f| f.section == FieldSection::Wine && overrides.is_overridden(f.override_key()))
    }

    pub(super) fn supports_graphics_mods(&self, cx: &Context<Self>) -> bool {
        backend(cx)
            .game(&self.id)
            .is_some_and(|g| irori_services::supports_reshade(&g))
    }

    fn linux_graphics(&self, cx: &Context<Self>) -> bool {
        self.supports_graphics_mods(cx)
            || (cfg!(target_os = "linux")
                && backend(cx).game(&self.id).is_some_and(|g| g.is_installed))
    }

    fn supports_frame_gen(&self, cx: &Context<Self>) -> bool {
        self.frame_gen.is_some() && self.linux_graphics(cx)
    }

    fn steam_aurelia_launch(&self, cx: &Context<Self>) -> bool {
        if self.id.runner != Runner::Steam {
            return false;
        }
        let app = backend(cx).settings.app();
        app.steam_use_aurelia && app.steam_aurelia_launch
    }

    fn has_section_fields(&self, section: FieldSection, cx: &Context<Self>) -> bool {
        let is_steam = self.id.runner == Runner::Steam;
        let aurelia = self.steam_aurelia_launch(cx);
        crate::registry::FIELDS.iter().any(|f| {
            f.section == section
                && f.applies_to_game(true)
                && f.supported_on_host()
                && f.group != "settings.group.frame_generation"
                && (!is_steam || f.applies_to_steam_for(aurelia))
        })
    }

    fn has_subtab_fields(&self, subtab: &'static str, cx: &Context<Self>) -> bool {
        let is_steam = self.id.runner == Runner::Steam;
        let aurelia = self.steam_aurelia_launch(cx);
        crate::registry::FIELDS.iter().any(|f| {
            f.section == FieldSection::Performance
                && f.supported_on_host()
                && (!is_steam || f.applies_to_steam_for(aurelia))
                && crate::layout::game_subtab_of(f) == Some(subtab)
        })
    }

    pub(super) fn wine_tabs(&self, cx: &Context<Self>) -> Vec<SubTab> {
        let is_steam = self.id.runner == Runner::Steam;
        let is_emulation = self.id.runner == Runner::Emulation;
        if cfg!(windows) || is_steam || is_emulation {
            return Vec::new();
        }
        let uses_wine = self.uses_wine(cx);
        let show_compat = uses_wine || self.has_wine_override(cx);
        GAME_WINE_TABS
            .iter()
            .copied()
            .filter(|tab| match tab.id {
                "compatibility" => show_compat,
                "tools" => uses_wine,
                _ => false,
            })
            .collect()
    }

    pub(super) fn display_perf_tabs(&self, cx: &Context<Self>) -> Vec<SubTab> {
        GAME_DISPLAY_PERF_TABS
            .iter()
            .copied()
            .filter(|tab| match tab.id {
                "display-gpu" => {
                    self.has_section_fields(FieldSection::Gpu, cx)
                        || self.has_subtab_fields("display-perf", cx)
                }
                "gamescope" => self.has_subtab_fields("gamescope", cx),
                _ => false,
            })
            .collect()
    }

    pub(super) fn upscaling_tabs(&self, cx: &Context<Self>) -> Vec<SubTab> {
        let has_opti = self.supports_graphics_mods(cx);
        let has_fg = self.supports_frame_gen(cx);
        GAME_UPSCALING_FG_TABS
            .iter()
            .copied()
            .filter(|tab| match tab.id {
                "optiscaler" => has_opti,
                "frame-gen" => has_fg,
                _ => false,
            })
            .collect()
    }

    pub(super) fn supports_vkbasalt(&self, cx: &Context<Self>) -> bool {
        self.vkbasalt.is_some() && self.linux_graphics(cx)
    }

    pub(super) fn active_subtabs(&self, cx: &Context<Self>) -> Vec<SubTab> {
        match self.section {
            GameSection::Wine => self.wine_tabs(cx),
            GameSection::DisplayPerformance => self.display_perf_tabs(cx),
            GameSection::UpscalingFrameGen => self.upscaling_tabs(cx),
            _ => Vec::new(),
        }
    }

    pub(super) fn section_label(&self, section: GameSection, cx: &Context<Self>) -> SharedString {
        match section {
            GameSection::DisplayPerformance => {
                let tabs = self.display_perf_tabs(cx);
                if cfg!(windows) || (tabs.len() == 1 && tabs[0].id == "display-gpu") {
                    t("settings.game.section.display_gpu")
                } else {
                    t("settings.game.section.display_perf")
                }
            }
            GameSection::UpscalingFrameGen => {
                let tabs = self.upscaling_tabs(cx);
                match tabs.as_slice() {
                    [only] if only.id == "optiscaler" => t("settings.game.section.upscaling"),
                    [only] if only.id == "frame-gen" => t("settings.upscaling.tab.frame_gen"),
                    _ => t("settings.game.section.upscaling_fg"),
                }
            }
            GameSection::ShadersHdr
                if !self.supports_graphics_mods(cx) && self.supports_vkbasalt(cx) =>
            {
                SharedString::new_static("vkBasalt")
            }
            other => other.label(),
        }
    }

    /// Sections that apply to this game.
    pub(super) fn sections(&self, cx: &Context<Self>) -> Vec<GameSection> {
        if self.id.runner.is_read_only() {
            return vec![GameSection::Changed, GameSection::Artwork];
        }
        let supports_mods = backend(cx)
            .game(&self.id)
            .is_some_and(|g| irori_services::supports_mods(&g));
        let supports_hex = backend(cx)
            .game(&self.id)
            .is_some_and(|g| irori_services::hex_patch::supports_hex_patches(&g));
        let has_display_perf = !self.display_perf_tabs(cx).is_empty();
        let has_hud = self.has_subtab_fields("hud", cx);
        let has_upscaling = !self.upscaling_tabs(cx).is_empty();
        let has_shaders = self.supports_graphics_mods(cx) || self.supports_vkbasalt(cx);
        let has_replay = self.has_subtab_fields("replay", cx);
        let is_steam = self.id.runner == Runner::Steam;
        let show_wine = !self.wine_tabs(cx).is_empty();
        let show_saves = {
            let b = backend(cx);
            let game = b.game(&self.id);
            let offers_backups = game
                .as_deref()
                .is_none_or(irori_ui::save_backups::offers_backups);
            let store_cloud = b
                .store(self.id.runner)
                .is_some_and(|s| s.supports_cloud_saves());
            let has_cloud = game
                .as_deref()
                .is_some_and(|g| store_cloud && g.cloud_save_enabled);
            offers_backups || has_cloud
        };

        GameSection::ALL
            .into_iter()
            .filter(|s| match s {
                GameSection::Changed | GameSection::Launch | GameSection::Artwork => true,
                GameSection::CloudSaves => show_saves,
                GameSection::Wine => show_wine,
                GameSection::DisplayPerformance => has_display_perf,
                GameSection::PerformanceHud => has_hud,
                GameSection::UpscalingFrameGen => has_upscaling,
                GameSection::ShadersHdr => has_shaders,
                GameSection::Replay => has_replay,
                GameSection::Mods => supports_mods,
                GameSection::HexPatches => supports_hex,
                GameSection::Log => !is_steam,
            })
            .collect()
    }

    pub(super) fn matching_pages(&self, cx: &Context<Self>) -> Vec<PageMatch> {
        let q = irori_services::search::fold(&self.query);
        if q.is_empty() {
            return Vec::new();
        }
        let tokens: Vec<&str> = q.split(' ').filter(|t| !t.is_empty()).collect();
        let matches_kw = |label: &SharedString, en_key: &str, keywords: &str| {
            let hay = irori_services::search::fold(&format!(
                "{} {} {}",
                label,
                english(en_key),
                keywords
            ));
            tokens.iter().all(|tok| hay.contains(tok))
        };
        let applicable = self.sections(cx);
        let mut out = Vec::new();
        let mut push_if = |m: PageMatch, en_key: &str, keywords: &str| {
            if applicable.contains(&m.section) && matches_kw(&m.label, en_key, keywords) {
                out.push(m);
            }
        };

        if self.form.read(cx).overridden_count() > 0 {
            push_if(
                PageMatch {
                    id: "changed",
                    section: GameSection::Changed,
                    subtab: None,
                    highlight: None,
                    icon: GameSection::Changed.icon(),
                    label: GameSection::Changed.label(),
                },
                GameSection::Changed.label_key(),
                "changed overrides modified custom reset default",
            );
        }
        if self
            .wine_tabs(cx)
            .iter()
            .any(|tab| tab.id == "compatibility")
        {
            push_if(
                PageMatch {
                    id: "compatibility",
                    section: GameSection::Wine,
                    subtab: Some("compatibility"),
                    highlight: None,
                    icon: GameSection::Wine.icon(),
                    label: GameSection::Wine.label(),
                },
                GameSection::Wine.label_key(),
                "compatibility wine proton runner prefix umu dxvk vkd3d esync fsync ntsync wow64 nvapi sdl dll overrides environment sandbox",
            );
        }
        push_if(
            PageMatch {
                id: "launch",
                section: GameSection::Launch,
                subtab: None,
                highlight: None,
                icon: GameSection::Launch.icon(),
                label: GameSection::Launch.label(),
            },
            GameSection::Launch.label_key(),
            "launch start executable exe target args arguments command line controller remap presets programs scripts before after actions sunshine discord quick launch",
        );
        if self.id.runner == Runner::Steam {
            push_if(
                PageMatch {
                    id: "steam-launch",
                    section: GameSection::Launch,
                    subtab: None,
                    highlight: Some("panel.steamLaunchOptions"),
                    icon: gpui_kit::assets::IconName::Terminal,
                    label: t("settings.field.panel_steam_launch.label"),
                },
                "settings.field.panel_steam_launch.label",
                "steam launch options %command% localconfig mangohud mangoapp gamescope gamemoderun winedlloverrides",
            );
        }
        for tab in self.display_perf_tabs(cx) {
            let kw = match tab.id {
                "gamescope" => {
                    "gamescope compositor resolution upscale fsr nis integer stretch hdr borderless fullscreen cursor vrr adaptive sync mangoapp steam integration wayland sharpness"
                }
                "display-gpu" => {
                    "display monitor gpu graphics prime discrete nvidia amd intel vulkan frame rate fps cap limit vrr pacing vsync sync performance gamemode gamemoderun reflex shader cache wayland hdr dlss fsr4 xess"
                }
                _ => "",
            };
            push_if(
                PageMatch {
                    id: tab.id,
                    section: GameSection::DisplayPerformance,
                    subtab: Some(tab.id),
                    highlight: None,
                    icon: tab.icon,
                    label: t(tab.label_key),
                },
                tab.label_key,
                kw,
            );
        }
        push_if(
            PageMatch {
                id: "hud",
                section: GameSection::PerformanceHud,
                subtab: None,
                highlight: None,
                icon: GameSection::PerformanceHud.icon(),
                label: GameSection::PerformanceHud.label(),
            },
            GameSection::PerformanceHud.label_key(),
            "hud mangohud mangoapp metal overlay fps frametime graph layout position hotkey stats vsync in-game stats",
        );
        for tab in self.upscaling_tabs(cx) {
            let kw = match tab.id {
                "optiscaler" => {
                    "optiscaler upscaling dlss xess fsr fsr4 upscaler fakenvapi optipatcher reflex latencyflex antilag anti-lag xell"
                }
                "frame-gen" => {
                    "frame generation frame gen fg interpolation lsfg lsfg-vk lossless scaling mako afmf smooth motion"
                }
                _ => "",
            };
            push_if(
                PageMatch {
                    id: tab.id,
                    section: GameSection::UpscalingFrameGen,
                    subtab: Some(tab.id),
                    highlight: None,
                    icon: tab.icon,
                    label: t(tab.label_key),
                },
                tab.label_key,
                kw,
            );
        }
        let mut shaders_kw = String::new();
        if self.supports_graphics_mods(cx) {
            shaders_kw
                .push_str("reshade renodx hdr shaders presets post-processing hotkey effects ");
        }
        if self.supports_vkbasalt(cx) {
            shaders_kw.push_str("vkbasalt cas fxaa smaa dls sweetfx quint shaders post-processing");
        }
        if !shaders_kw.is_empty() {
            push_if(
                PageMatch {
                    id: "shaders",
                    section: GameSection::ShadersHdr,
                    subtab: None,
                    highlight: None,
                    icon: GameSection::ShadersHdr.icon(),
                    label: self.section_label(GameSection::ShadersHdr, cx),
                },
                GameSection::ShadersHdr.label_key(),
                &shaders_kw,
            );
        }
        push_if(
            PageMatch {
                id: "replay",
                section: GameSection::Replay,
                subtab: None,
                highlight: None,
                icon: GameSection::Replay.icon(),
                label: GameSection::Replay.label(),
            },
            GameSection::Replay.label_key(),
            "clips replay clip record video capture shadowplay buffer instant replay gpu-screen-recorder hotkey",
        );
        push_if(
            PageMatch {
                id: "mods",
                section: GameSection::Mods,
                subtab: None,
                highlight: None,
                icon: GameSection::Mods.icon(),
                label: GameSection::Mods.label(),
            },
            GameSection::Mods.label_key(),
            "mods thunderstore nexus gamebanana profiles vanilla bepinex proxy dll",
        );
        push_if(
            PageMatch {
                id: "hex-patches",
                section: GameSection::HexPatches,
                subtab: None,
                highlight: None,
                icon: GameSection::HexPatches.icon(),
                label: GameSection::HexPatches.label(),
            },
            GameSection::HexPatches.label_key(),
            "hex patch editor binary exe ultrawide 21:9 32:9 aspect ratio fov black bars backup restore",
        );
        push_if(
            PageMatch {
                id: "saves",
                section: GameSection::CloudSaves,
                subtab: None,
                highlight: None,
                icon: GameSection::CloudSaves.icon(),
                label: GameSection::CloudSaves.label(),
            },
            GameSection::CloudSaves.label_key(),
            "saves cloud backup backups ludusavi sync restore snapshot snapshots path folder prefix",
        );
        push_if(
            PageMatch {
                id: "artwork",
                section: GameSection::Artwork,
                subtab: None,
                highlight: None,
                icon: GameSection::Artwork.icon(),
                label: GameSection::Artwork.label(),
            },
            GameSection::Artwork.label_key(),
            "artwork art cover poster grid hero background logo icon banner steamgriddb igdb",
        );
        if self.wine_tabs(cx).iter().any(|tab| tab.id == "tools") {
            push_if(
                PageMatch {
                    id: "tools",
                    section: GameSection::Wine,
                    subtab: Some("tools"),
                    highlight: None,
                    icon: gpui_kit::assets::IconName::Hammer,
                    label: t("settings.game.section.tools"),
                },
                "settings.game.section.tools",
                "tools prefix winecfg regedit winetricks run exe kill dxvk vkd3d wineconsole explorer",
            );
        }
        push_if(
            PageMatch {
                id: "log",
                section: GameSection::Log,
                subtab: None,
                highlight: None,
                icon: GameSection::Log.icon(),
                label: GameSection::Log.label(),
            },
            GameSection::Log.label_key(),
            "log logs diagnostics troubleshoot fix output errors warnings harmless crash share",
        );
        out
    }

    /// Navigate from search directly to `spec`'s home section/sub-tab and
    /// briefly highlight the matching row.
    pub(super) fn jump_to_field(
        &mut self,
        spec: &'static crate::registry::FieldSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (section, subtab) = match spec.section {
            FieldSection::Wine => (GameSection::Wine, Some("compatibility")),
            FieldSection::Launch => (GameSection::Launch, None),
            FieldSection::Gpu => (GameSection::DisplayPerformance, Some("display-gpu")),
            FieldSection::Performance => match crate::layout::game_subtab_of(spec) {
                Some("gamescope") => (GameSection::DisplayPerformance, Some("gamescope")),
                Some("hud") => (GameSection::PerformanceHud, None),
                Some("optiscaler") => (GameSection::UpscalingFrameGen, Some("optiscaler")),
                Some("replay") => (GameSection::Replay, None),
                _ => (GameSection::DisplayPerformance, Some("display-gpu")),
            },
            FieldSection::CloudSaves => (GameSection::CloudSaves, None),
            FieldSection::Artwork => (GameSection::Artwork, None),
            _ => (GameSection::Launch, None),
        };
        self.open_with_subtab(section, subtab, window, cx);
        self.form
            .update(cx, |f, cx| f.reveal_field(spec, window, cx));
    }

    /// Open the first search destination on `Enter` in the Game Settings search box.
    pub(super) fn open_first_search_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.query.trim().is_empty() {
            return;
        }
        if let Some(first) = self.matching_pages(cx).into_iter().next() {
            self.open_with_subtab(first.section, first.subtab, window, cx);
            if let Some(path) = first.highlight
                && let Some(spec) = crate::registry::find(path)
            {
                self.form
                    .update(cx, |f, cx| f.reveal_field(spec, window, cx));
            }
            return;
        }
        if let Some(spec) = self.form.read(cx).first_visible_field() {
            self.jump_to_field(spec, window, cx);
        }
    }

    pub(super) fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.query.is_empty() {
            return;
        }
        self.query.clear();
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.apply_filter(window, cx);
    }

    pub(super) fn render_search_with_pages(
        &self,
        pages: Vec<PageMatch>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .w_full()
            .gap_2()
            .child(group_heading(t("settings.search.pages"), cx))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .children(pages.into_iter().map(|m| {
                        let pid = m.id;
                        let sec = m.section;
                        let sub = m.subtab;
                        let hl = m.highlight;
                        Button::new(ElementId::Name(format!("search-game-page-{pid}").into()))
                            .debug_selector(move || format!("search-game-page-{pid}"))
                            .outline()
                            .rounded(CAPSULE_RADIUS)
                            .icon(m.icon)
                            .label(m.label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_with_subtab(sec, sub, window, cx);
                                if let Some(path) = hl
                                    && let Some(spec) = crate::registry::find(path)
                                {
                                    this.form
                                        .update(cx, |f, cx| f.reveal_field(spec, window, cx));
                                }
                            }))
                    })),
            )
            .child(self.form.clone())
            .into_any_element()
    }

    pub(super) fn default_section(&self, cx: &Context<Self>) -> GameSection {
        let sections = self.sections(cx);
        if self.id.runner == Runner::Steam {
            return if sections.contains(&GameSection::Launch) {
                GameSection::Launch
            } else {
                sections.get(1).copied().unwrap_or(GameSection::Changed)
            };
        }
        if self.uses_wine(cx) && sections.contains(&GameSection::Wine) {
            GameSection::Wine
        } else if sections.contains(&GameSection::Launch) {
            GameSection::Launch
        } else {
            sections.get(1).copied().unwrap_or(GameSection::Changed)
        }
    }
}
