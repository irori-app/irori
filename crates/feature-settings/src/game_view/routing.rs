//! Section applicability, dynamic sub-tab resolution, `LB`/`RB` stepping, and
//! page-level search matching for `GameSettingsView`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Selectable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use irori_core::{InstallPlatform, Runner};
use irori_services_emulation::EmulationServiceExt as _;
use irori_ui::backend;
use irori_ui::components::EmptyState;
use irori_ui::i18n::{t, t_args};

use crate::i18n::english;
use crate::layout::{GAME_DISPLAY_PERF_TABS, GAME_WINE_TABS, SubTab};
use crate::registry::FieldSection;
use crate::widgets::{CAPSULE_RADIUS, group_heading};

use super::sections::PageMatch;
use super::{GameSection, GameSettingsView};

fn matches_kw(tokens: &[&str], label: &SharedString, en_key: &str, keywords: &str) -> bool {
    let hay = irori_services::search::fold(&format!("{} {} {}", label, english(en_key), keywords));
    tokens.iter().all(|tok| hay.contains(tok))
}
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
                GameSection::Upscaling => "upscalers",
                GameSection::OptiScaler => "optiscaler",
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
        let overridden = self.form.read(cx).visible_overridden_count(cx);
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
            .is_some_and(|g| irori_services_media_tuning::supports_reshade(&g))
    }

    fn linux_graphics(&self, cx: &Context<Self>) -> bool {
        self.supports_graphics_mods(cx)
            || (cfg!(target_os = "linux")
                && backend(cx).game(&self.id).is_some_and(|g| g.is_installed))
    }

    fn supports_frame_gen(&self, cx: &Context<Self>) -> bool {
        cfg!(target_os = "linux") && self.linux_graphics(cx)
    }

    pub(super) fn steam_aurelia_launch(&self, cx: &Context<Self>) -> bool {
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
            matches!(f.section, FieldSection::Performance | FieldSection::Gpu)
                && f.supported_on_host()
                && (!is_steam || f.applies_to_steam_for(aurelia))
                && crate::layout::game_subtab_of(f) == Some(subtab)
        })
    }

    pub(super) fn wine_tabs(&self, cx: &Context<Self>) -> Vec<SubTab> {
        let is_steam = self.id.runner == Runner::Steam;
        let is_emulation = self.id.runner == Runner::Emulation;
        if cfg!(windows) || (is_steam && !cfg!(target_os = "linux")) || is_emulation {
            return Vec::new();
        }
        let uses_wine = self.uses_wine(cx);
        if is_steam && backend(cx).game(&self.id).is_none() {
            return Vec::new();
        }
        let show_compat = self.official_proton(cx) || uses_wine || self.has_wine_override(cx);
        GAME_WINE_TABS
            .iter()
            .copied()
            .filter(|tab| match tab.id {
                "compatibility" => show_compat,
                "tools" | "prefix-backups" => self.official_proton(cx) || (uses_wine && !is_steam),
                _ => false,
            })
            .collect()
    }

    pub(super) fn display_perf_tabs(&self, cx: &Context<Self>) -> Vec<SubTab> {
        // On Windows, RTSS frame limiting lives inside `FPS overlay` and
        // Windows GPU options live inside `Launch`.
        if cfg!(windows) {
            return Vec::new();
        }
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

    pub(super) fn supports_vkbasalt(&self, cx: &Context<Self>) -> bool {
        cfg!(target_os = "linux") && self.linux_graphics(cx)
    }

    pub(super) fn combined_upscaling(&self, cx: &Context<Self>) -> bool {
        self.uses_wine(cx)
            && self.supports_graphics_mods(cx)
            && self.has_subtab_fields("upscalers", cx)
    }

    pub(super) fn active_subtabs(&self, cx: &Context<Self>) -> Vec<SubTab> {
        match self.section {
            GameSection::Wine => self.wine_tabs(cx),
            GameSection::DisplayPerformance => self.display_perf_tabs(cx),
            GameSection::Upscaling | GameSection::OptiScaler if self.combined_upscaling(cx) => {
                vec![
                    crate::layout::tabs::tab(
                        "upscalers",
                        "settings.subtab.upscaling.overview",
                        IconName::Monitor,
                    ),
                    crate::layout::tabs::tab(
                        "optiscaler",
                        "settings.group.optiscaler",
                        GameSection::OptiScaler.icon(),
                    ),
                ]
            }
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
            GameSection::ShadersHdr
                if !self.supports_graphics_mods(cx) && self.supports_vkbasalt(cx) =>
            {
                SharedString::new_static("vkBasalt")
            }
            GameSection::OptiScaler if self.combined_upscaling(cx) => {
                GameSection::Upscaling.label()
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
            .is_some_and(|g| irori_services_mods::supports_mods(&g));
        let supports_hex = self.id.runner != Runner::Emulation
            && backend(cx)
                .game(&self.id)
                .is_some_and(|g| irori_services_media_tuning::hex_patch::supports_hex_patches(&g));
        let supports_cheats = backend(cx).supports_emu_cheats(&self.id);
        let supports_textures = backend(cx).supports_emu_textures(&self.id);
        let has_display_perf = !self.display_perf_tabs(cx).is_empty();
        let has_hud = self.has_subtab_fields("hud", cx);
        let has_optiscaler = self.supports_graphics_mods(cx);
        let has_frame_gen = self.supports_frame_gen(cx);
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
                .store(&self.id.runner)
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
                GameSection::OptiScaler => has_optiscaler,
                GameSection::FrameGen => has_frame_gen,
                GameSection::Upscaling => {
                    self.uses_wine(cx) && self.has_subtab_fields("upscalers", cx)
                }
                GameSection::ShadersHdr => has_shaders,
                GameSection::Replay => has_replay,
                GameSection::Mods => supports_mods,
                GameSection::HexPatches => supports_hex,
                GameSection::Cheats => self.emu_cheats.is_some() && supports_cheats,
                GameSection::Textures => self.emu_textures.is_some() && supports_textures,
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
        let applicable = self.sections(cx);
        let mut out = Vec::new();
        let mut push_if = |m: PageMatch, en_key: &str, keywords: &str| {
            if applicable.contains(&m.section) && matches_kw(&tokens, &m.label, en_key, keywords) {
                out.push(m);
            }
        };
        let sec_match = |id: &'static str, section: GameSection| PageMatch {
            id,
            section,
            subtab: None,
            highlight: None,
            icon: section.icon(),
            label: section.label(),
        };

        if self.form.read(cx).visible_overridden_count(cx) > 0 {
            push_if(
                sec_match("changed", GameSection::Changed),
                GameSection::Changed.label_key(),
                "changed overrides modified custom reset default",
            );
        }
        let wine_tabs = self.wine_tabs(cx);
        if self.official_proton(cx) {
            push_if(
                PageMatch {
                    icon: GameSection::Wine.icon(),
                    label: t("settings.proton.title"),
                    subtab: Some("compatibility"),
                    ..sec_match("proton", GameSection::Wine)
                },
                "settings.proton.title",
                "compatibility steam play proton wine",
            );
        } else if wine_tabs.iter().any(|tab| tab.id == "compatibility") {
            push_if(
                PageMatch {
                    subtab: Some("compatibility"),
                    ..sec_match("compatibility", GameSection::Wine)
                },
                GameSection::Wine.label_key(),
                "compatibility wine proton runner prefix umu dxvk vkd3d esync fsync ntsync wow64 nvapi sdl dll overrides environment sandbox",
            );
        }
        push_if(
            sec_match("launch", GameSection::Launch),
            GameSection::Launch.label_key(),
            "launch start executable exe target args arguments command line controller remap presets programs scripts before after actions sunshine discord quick launch",
        );
        if self.id.runner == Runner::Steam {
            push_if(
                PageMatch {
                    highlight: Some("panel.steamLaunchOptions"),
                    icon: IconName::Terminal,
                    label: t("settings.field.panel_steam_launch.label"),
                    ..sec_match("steam-launch", GameSection::Launch)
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
                    "display monitor gpu graphics prime discrete nvidia amd intel vulkan frame rate fps cap limit vrr pacing vsync sync performance gamemode gamemoderun reflex shader cache wayland hdr"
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
        for (id, section, kw) in [
            (
                "hud",
                GameSection::PerformanceHud,
                "hud mangohud mangoapp metal overlay fps frametime graph layout position hotkey stats vsync in-game stats",
            ),
            (
                "optiscaler",
                GameSection::OptiScaler,
                "optiscaler upscaling dlss xess fsr fsr4 upscaler fakenvapi optipatcher anr apex neural rendering reflex latencyflex antilag anti-lag xell",
            ),
            (
                "upscalers",
                GameSection::Upscaling,
                "upscaling fsr fsr4 dlss xess sharpness",
            ),
            (
                "frame-gen",
                GameSection::FrameGen,
                "frame generation frame gen fg interpolation lsfg lsfg-vk lossless scaling mako afmf smooth motion",
            ),
        ] {
            push_if(sec_match(id, section), section.label_key(), kw);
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
        for (id, section, kw) in [
            (
                "replay",
                GameSection::Replay,
                "clips replay clip record video capture shadowplay buffer instant replay gpu-screen-recorder hotkey",
            ),
            (
                "mods",
                GameSection::Mods,
                "mods thunderstore nexus gamebanana profiles vanilla bepinex proxy dll",
            ),
            (
                "hex-patches",
                GameSection::HexPatches,
                "hex patch editor binary exe ultrawide 21:9 32:9 aspect ratio fov black bars backup restore",
            ),
            (
                "saves",
                GameSection::CloudSaves,
                "saves cloud backup backups ludusavi sync restore snapshot snapshots path folder prefix",
            ),
            (
                "artwork",
                GameSection::Artwork,
                "artwork art cover poster grid hero background logo icon banner steamgriddb igdb",
            ),
        ] {
            push_if(sec_match(id, section), section.label_key(), kw);
        }
        if wine_tabs.iter().any(|tab| tab.id == "tools") {
            push_if(
                PageMatch {
                    id: "tools",
                    section: GameSection::Wine,
                    subtab: Some("tools"),
                    highlight: None,
                    icon: gpui_kit::assets::IconName::Hammer,
                    label: t("settings.compat.components"),
                },
                "settings.compat.components",
                "tools prefix winecfg regedit winetricks protontricks run exe kill dxvk vkd3d wineconsole explorer",
            );
            push_if(
                PageMatch {
                    subtab: Some("prefix-backups"),
                    label: t("settings.compat.backups"),
                    ..sec_match("prefix-backups", GameSection::Wine)
                },
                "settings.compat.backups",
                "snapshot backup restore prefix",
            );
        }
        push_if(
            sec_match("log", GameSection::Log),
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
        if cfg!(target_os = "linux")
            && (spec.path == "panel.performance-hud" || spec.group == "settings.group.frame_rate")
        {
            self.open_with_subtab(GameSection::PerformanceHud, None, window, cx);
            self.form
                .update(cx, |f, cx| f.show_fps_overview(spec.path, cx));
            return;
        }
        let (section, subtab) = super::changed_index::home_for_spec(spec);
        self.open_with_subtab(section, subtab, window, cx);
        self.form.update(cx, |f, cx| {
            if f.reveal_field(spec, window, cx) {
                f.focus_text(spec.path, window, cx);
            }
        });
    }

    pub(super) fn search_matches_highlight_changed(&self) -> bool {
        let q = irori_services::search::fold(&self.query);
        if q.is_empty() {
            return false;
        }
        let hay = irori_services::search::fold(&format!(
            "{} {} {} {} highlight changed modified diff override default",
            t("settings.nav.highlight_changed"),
            english("settings.nav.highlight_changed"),
            t("settings.game.highlight_changed_tip"),
            english("settings.game.highlight_changed_tip"),
        ));
        q.split(' ')
            .filter(|tok| !tok.is_empty())
            .all(|tok| hay.contains(tok))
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
        if self.search_matches_highlight_changed() {
            self.toggle_highlight_changed(cx);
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
        highlight_match: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let highlight_on = self.changed_index.is_some();
        v_flex()
            .w_full()
            .gap_2()
            .child(group_heading(t("settings.search.pages"), cx))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .when(highlight_match, |row| {
                        row.child(
                            Button::new("search-game-page-highlight-changed")
                                .debug_selector(|| "search-game-page-highlight-changed".into())
                                .outline()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Settings)
                                .label(t("settings.nav.highlight_changed"))
                                .selected(highlight_on)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_highlight_changed(cx);
                                })),
                        )
                    })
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

    pub(super) fn render_section_body(
        &self,
        (searching, highlight_match, no_results): (bool, bool, bool),
        overridden: usize,
        pages: Vec<PageMatch>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !searching
            && self.section == GameSection::Launch
            && self.official_proton(cx)
            && self.uses_wine(cx)
        {
            v_flex()
                .gap_3()
                .child(
                    Button::new("launch-proton-link")
                        .icon(IconName::Layers)
                        .label(t("settings.proton.title"))
                        .on_click(
                            cx.listener(|this, _, w, cx| this.set_section("compatibility", w, cx)),
                        ),
                )
                .child(self.form.clone())
                .into_any_element()
        } else if !searching && self.section == GameSection::Mods {
            self.mods_quick
                .as_ref()
                .map(|m| m.view.clone().into_any_element())
                .unwrap_or_else(|| div().into_any_element())
        } else if !searching && self.section == GameSection::HexPatches {
            self.hex_patches
                .as_ref()
                .map(|h| h.view.clone().into_any_element())
                .unwrap_or_else(|| div().into_any_element())
        } else if !searching && self.section == GameSection::Cheats {
            self.emu_cheats
                .as_ref()
                .map(|c| c.view.clone().into_any_element())
                .unwrap_or_else(|| div().into_any_element())
        } else if !searching && self.section == GameSection::Textures {
            self.emu_textures
                .as_ref()
                .map(|t| t.view.clone().into_any_element())
                .unwrap_or_else(|| div().into_any_element())
        } else if !searching
            && self.section == GameSection::Upscaling
            && self.combined_upscaling(cx)
        {
            self.upscaling_overview(cx).into_any_element()
        } else if !searching && self.section == GameSection::FrameGen {
            self.frame_gen
                .as_ref()
                .map(|fg| fg.view.clone().into_any_element())
                .unwrap_or_else(|| div().into_any_element())
        } else if !searching && self.section == GameSection::ShadersHdr {
            self.render_reshade(window, cx)
        } else if !searching
            && self.section == GameSection::Wine
            && (self.wine_tab != "compatibility" || self.official_proton(cx))
        {
            self.render_compatibility(window, cx)
        } else if !searching
            && self.section == GameSection::Changed
            && overridden == 0
            && !self.form.read(cx).has_undo(cx)
        {
            EmptyState::new(IconName::CircleCheck, t("settings.game.changed.none_title"))
                .description(t("settings.game.changed.none"))
                .into_any_element()
        } else if !searching && self.section == GameSection::Changed {
            self.render_changed(window, cx)
        } else if no_results {
            EmptyState::new(
                IconName::Search,
                t_args("settings.common.no_match", &[("query", self.query.trim())]),
            )
            .description(t("settings.search.empty_hint_game"))
            .into_any_element()
        } else if searching && (!pages.is_empty() || highlight_match) {
            self.render_search_with_pages(pages, highlight_match, cx)
        } else {
            self.form.clone().into_any_element()
        }
    }
}
