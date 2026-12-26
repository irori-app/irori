//! Adding and editing manually added ("sideloaded") apps: native, Windows, web, and emulated ROMs.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::form::{field, v_form};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, ExternalPaths, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, rems,
};
use irori_core::{GameId, GameMode, Runner, SandboxSettings};
use irori_engines::Host;
use irori_engines::bios::{FileState, SystemBios, SystemState};
use irori_extras::shortcuts::{self, ShortcutTargets};
use irori_services::EngineStatus;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::sideload::{SideloadApp, SideloadPlatform};
use irori_ui::style::visible_size;
use irori_ui::wine_choice::{WineChoice, WineSetup};

use super::steamgrid::ArtPicker;
use super::{labeled_input, optional_text, text};

const PLATFORMS: &[SideloadPlatform] = if cfg!(target_os = "macos") {
    &[
        SideloadPlatform::Mac,
        SideloadPlatform::Windows,
        SideloadPlatform::Browser,
    ]
} else if cfg!(windows) {
    &[SideloadPlatform::Windows, SideloadPlatform::Browser]
} else {
    &[
        SideloadPlatform::Windows,
        SideloadPlatform::Linux,
        SideloadPlatform::Browser,
    ]
};

mod artwork;
pub(crate) mod auto_match;
mod bios;
mod flatpak;
mod helpers;
mod installer;
mod media;
mod metadata;
mod ms_store;
mod openers;
mod paths;
mod prefix;
mod render;
pub(crate) mod rom_systems;
mod sandbox;
mod sections;
#[cfg(test)]
mod tests;
mod track;

#[cfg(test)]
pub(crate) use helpers::InstallerRun;
pub(crate) use helpers::parse_env_vars;
use helpers::{
    ArtUrlTarget, InstallerState, PendingLinks, active_accent, apply_pending_links,
    effective_sideload_art, env_placeholder, game_overrides, is_unlinked_synced, path_str,
    persist_app, persist_kind, platform_icon, platform_label, sync_saved_sideload_overrides,
    validate_for_kind,
};
pub use helpers::{SaveMode, save_mode};
pub use openers::{open_add_dropped_file_dialog, open_edit_app_dialog};
pub use openers::{
    open_add_emulated_game_dialog, open_add_game_dialog, open_play_as_pc_game_dialog,
    open_sideload_dialog_for_path,
};

#[derive(Default)]
struct SideloadState {
    emulated: bool,
    not_installed: bool,
    flatpak_mode: bool,
    flatpak: flatpak::FlatpakPickerState,
    ms_store_mode: bool,
    ms_store: ms_store::MsStorePickerState,
    rom_auto_switched: Option<SharedString>,
    bios: HashMap<String, SystemBios>,
    engine_statuses: Vec<EngineStatus>,
    _detect_rom_task: Option<Task<()>>,
    replaces: Option<GameId>,
    pending_links: PendingLinks,
    pending_extra: irori_services::FetchedApply,
    pending_square: Option<String>,
    pending_wide: Option<String>,
    pending_logo: Option<String>,
    auto_match: Option<super::metadata_fetch::FetchedMetadata>,
    auto_match_applied: bool,
    auto_match_expanded: bool,
    auto_match_searching: bool,
    auto_match_candidates: Vec<super::metadata_fetch::Candidate>,
    auto_match_candidates_query: String,
    auto_match_query: String,
    auto_match_dismissed_query: String,
    auto_filled: auto_match::AutoFilledFields,
    icon_from_exe: bool,
    _auto_match_task: Option<Task<()>>,
    _exe_icon_task: Option<Task<()>>,
    saving: bool,
    saved: bool,
    provisional: Option<String>,
    prefix_state: prefix::PrefixCreateState,
    finding_prefix_exe: bool,
    prefix_found_exe: Option<SharedString>,
    art_url_editor: Option<ArtUrlTarget>,
    fetching_art: bool,
    preview_video: Option<String>,
    preview_audio: Option<String>,
    video_probe: super::media_picker::SlotProbe,
    audio_probe: super::media_picker::SlotProbe,
    _fetch_art_task: Option<Task<()>>,
    #[cfg(test)]
    next_flash_seq: u64,
    fetcher: Option<Entity<super::metadata_fetch::MetadataFetcher>>,
    _fetcher_subscription: Option<Subscription>,
    _picker_subscription: Option<Subscription>,
}

impl SideloadState {
    fn with_overrides(
        user_ov: Option<&irori_core::GameOverrides>,
        existing: &SideloadApp,
        editing_unlinked_synced: bool,
    ) -> Self {
        let mut s = Self {
            not_installed: editing_unlinked_synced
                && existing
                    .remote_path_hint
                    .as_deref()
                    .map(str::trim)
                    .is_none_or(str::is_empty),
            pending_square: user_ov.and_then(|o| o.art_square.clone()),
            pending_wide: user_ov.and_then(|o| o.art_wide.clone()),
            pending_logo: user_ov.and_then(|o| o.art_logo.clone()),
            preview_video: user_ov.and_then(|o| o.preview_video.clone()),
            preview_audio: user_ov.and_then(|o| o.preview_audio.clone()),
            ..Default::default()
        };
        if let Some(stub) = flatpak::selected_from_existing(existing) {
            (s.flatpak_mode, s.flatpak.selected, s.flatpak.choosing) = (true, Some(stub), false);
        }
        if let Some(stub) = ms_store::selected_from_existing(existing) {
            (s.ms_store_mode, s.ms_store.selected, s.ms_store.choosing) = (true, Some(stub), false);
        }
        s
    }
}

pub struct SideloadDialog {
    editing: Option<String>,
    title: Entity<InputState>,
    executable: Entity<InputState>,
    arguments: Entity<InputState>,
    env_vars: Entity<InputState>,
    had_env_override: bool,
    command: Entity<InputState>,
    flatpak_search: Entity<InputState>,
    ms_store_search: Entity<InputState>,
    working_dir: Entity<InputState>,
    track_mode: track::TrackMode,
    track_process: Entity<InputState>,
    track_folder: Entity<InputState>,
    install_folder: Entity<InputState>,
    initial_executable: Option<PathBuf>,
    initial_install_folder: Option<PathBuf>,
    last_synced_install_folder: String,
    url: Entity<InputState>,
    user_agent: Entity<InputState>,
    cover: Entity<InputState>,
    background: Entity<InputState>,
    icon: Entity<InputState>,
    pub(crate) description: Entity<TextareaState>,
    developer: Entity<InputState>,
    publisher: Entity<InputState>,
    release_date: Entity<InputState>,
    genres: Entity<InputState>,
    series: Entity<InputState>,
    themes: Entity<InputState>,
    existing_game_modes: Option<Vec<GameMode>>,
    platform: SideloadPlatform,
    rom_system_select: Entity<sections::RomSystemSelect>,
    fullscreen: bool,
    launch_link: Option<String>,
    remote_path_hint: Option<String>,
    editing_unlinked_synced: bool,
    installer: InstallerState,
    error: Option<SharedString>,
    wine: Option<Entity<WineChoice>>,
    created_prefix: Option<irori_runtime::CreatedPrefix>,
    sandbox: SandboxSettings,
    sandbox_default: SandboxSettings,
    had_sandbox_override: bool,
    compat_expanded: bool,
    more: bool,
    find_online_flash: Option<u64>,
    picker: Option<Entity<ArtPicker>>,
    images: Entity<irori_ui::art::LruImageCache>,
    s: SideloadState,
    _subscriptions: Vec<Subscription>,
}

use media::init_wine_choice;

impl SideloadDialog {
    pub(super) fn set_error(&mut self, msg: SharedString, cx: &mut Context<Self>) {
        self.error = Some(msg);
        cx.notify();
    }

    pub(super) fn is_native(&self) -> bool {
        matches!(
            self.platform,
            SideloadPlatform::Linux | SideloadPlatform::Mac
        )
    }

    pub(crate) fn with_app(
        editing: Option<String>,
        prefill: Option<SideloadApp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let stored = editing
            .as_deref()
            .and_then(|n| crate::sideload_store(cx)?.app(n));
        let given = stored.is_some() || prefill.is_some();
        let existing = stored.or(prefill).unwrap_or_default();
        let opt_path = |p: &Option<PathBuf>| p.as_deref().map(path_str).unwrap_or_default();
        let initial_flatpak_mode = existing.flatpak_id.is_some();
        let initial_platform = if initial_flatpak_mode {
            SideloadPlatform::Linux
        } else if given {
            existing.platform
        } else {
            SideloadPlatform::default()
        };
        let b = backend(cx);
        let sandbox_default = b.settings.app().store_sandbox_for(&Runner::Sideload);
        let loaded =
            track::load_edit_settings(&b, editing.as_deref(), &existing.track, sandbox_default);
        let (icov, ibg, iico) = if editing.is_some() {
            effective_sideload_art(&existing, loaded.user_ov.as_ref())
        } else {
            (
                existing.cover_art.clone(),
                existing.background_art.clone(),
                existing.icon_art.clone(),
            )
        };
        let (opt_ph, img_ph) = (
            t("library.sideload.placeholder.optional"),
            t("library.sideload.placeholder.image"),
        );
        let mut inp = |ph, val, cx: &mut Context<Self>| labeled_input(ph, val, window, cx);
        let title = inp(
            t("library.sideload.placeholder.title"),
            Some(existing.title.clone()),
            cx,
        );
        let executable = inp(
            "/path/to/game".into(),
            Some(opt_path(&existing.executable)),
            cx,
        );
        let arguments = inp(
            if initial_flatpak_mode {
                t("library.sideload.placeholder.flatpak_args")
            } else {
                t("library.sideload.placeholder.arguments")
            },
            Some(existing.launcher_args.clone()),
            cx,
        );
        let env_vars = inp(
            env_placeholder(initial_platform),
            Some(loaded.env.clone()),
            cx,
        );
        let command = inp(
            t("library.sideload.placeholder.command"),
            existing.command.clone(),
            cx,
        );
        let flatpak_search = inp(t("library.sideload.flatpak.search"), None, cx);
        let ms_store_search = inp(t("library.sideload.ms_store.search"), None, cx);
        let working_dir = inp(
            flatpak::working_dir_placeholder(existing.flatpak_id.as_deref()),
            Some(loaded.working_dir.clone()),
            cx,
        );
        let track_process = inp(
            t("library.sideload.track.process_placeholder"),
            Some(loaded.track_process),
            cx,
        );
        let track_folder = inp(
            t("library.sideload.placeholder.install_folder"),
            Some(loaded.track_folder),
            cx,
        );
        let init_folder_str = opt_path(&existing.install_folder);
        let install_folder = inp(
            t("library.sideload.placeholder.install_folder"),
            Some(init_folder_str.clone()),
            cx,
        );
        let url = inp(
            "https://example.com/game".into(),
            existing.browser_url.clone(),
            cx,
        );
        let user_agent = inp(opt_ph.clone(), existing.custom_user_agent.clone(), cx);
        let cover = inp(img_ph.clone(), icov, cx);
        let background = inp(img_ph.clone(), ibg, cx);
        let icon = inp(img_ph, iico, cx);
        let developer = inp(opt_ph.clone(), existing.developer.clone(), cx);
        let publisher = inp(
            opt_ph.clone(),
            loaded.user_ov.as_ref().and_then(|o| o.publisher.clone()),
            cx,
        );
        let release_date = inp("2024-05-30".into(), existing.release_date.clone(), cx);
        let genres = inp(opt_ph.clone(), Some(existing.genres.join(", ")), cx);
        let series = inp(opt_ph.clone(), None, cx);
        let themes = inp(opt_ph.clone(), None, cx);
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(opt_ph)
                .default_value(existing.description.clone().unwrap_or_default())
        });

        let wine = init_wine_choice(editing.as_deref(), &existing, window, cx);
        let editing_unlinked_synced = is_unlinked_synced(editing.is_some(), &existing);
        let more = track::should_expand_more(
            editing.is_some(),
            &existing,
            &loaded.env,
            loaded.track_mode != track::TrackMode::Auto || !loaded.working_dir.is_empty(),
        );

        let rom_system_select = cx.new(|cx| {
            SelectState::new(sections::rom_system_items(), None, window, cx).searchable(true)
        });
        let initial_state = SideloadState::with_overrides(
            loaded.user_ov.as_ref(),
            &existing,
            editing_unlinked_synced,
        );
        let mut this = Self {
            editing,
            title,
            executable,
            arguments,
            env_vars,
            had_env_override: loaded.had_env,
            command,
            flatpak_search,
            ms_store_search,
            working_dir,
            track_mode: loaded.track_mode,
            track_process,
            track_folder,
            install_folder,
            initial_executable: existing.executable,
            initial_install_folder: existing.install_folder,
            last_synced_install_folder: init_folder_str,
            url,
            user_agent,
            cover,
            background,
            icon,
            description,
            developer,
            publisher,
            release_date,
            genres,
            series,
            themes,
            existing_game_modes: loaded.user_ov.and_then(|o| o.game_modes),
            platform: initial_platform,
            rom_system_select,
            fullscreen: existing.launch_fullscreen,
            editing_unlinked_synced,
            launch_link: existing.launch_link,
            remote_path_hint: existing.remote_path_hint,
            installer: InstallerState::Idle,
            error: None,
            wine,
            created_prefix: None,
            sandbox: loaded.sandbox,
            sandbox_default,
            had_sandbox_override: loaded.had_sandbox,
            compat_expanded: false,
            more,
            find_online_flash: None,
            picker: None,
            images: irori_ui::art::LruImageCache::new(16, cx),
            s: initial_state,
            _subscriptions: Vec::new(),
        };
        this.attach_subscriptions(window, cx);
        this.init_new_app_tasks(window, cx);
        cx.on_release(|_, cx| irori_ui::ambient_media::stop_audition(cx))
            .detach();
        this.refresh_media_probes(cx);
        this
    }

    fn attach_subscriptions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let art = irori_ui::art::art_store(cx);
        let mut subs = vec![
            cx.observe(&art, |_, _, cx| cx.notify()),
            cx.observe(&self.rom_system_select, |_, _, cx| cx.notify()),
        ];
        if let Some(wine) = &self.wine {
            subs.push(cx.observe(wine, |_, _, cx| cx.notify()));
            if self.editing.is_none() {
                let wine = wine.clone();
                subs.push(
                    cx.subscribe_in(&self.title, window, move |t, st, ev, w, cx| {
                        t.sync_new_app_prefix(st, ev, &wine, w, cx)
                    }),
                );
            }
        }
        for (state, is_title) in [
            (&self.title, true),
            (&self.url, false),
            (&self.env_vars, false),
            (&self.working_dir, false),
        ] {
            subs.push(
                cx.subscribe_in(state, window, move |this, _, ev, w, cx| match ev {
                    InputEvent::Change => {
                        this.error = None;
                        if matches!(this.s.prefix_state, prefix::PrefixCreateState::Failed(_)) {
                            this.s.prefix_state = prefix::PrefixCreateState::Idle;
                        }
                        if is_title {
                            this.schedule_auto_match(w, cx);
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.save(w, cx),
                    _ => {}
                }),
            );
        }
        subs.push(
            cx.subscribe_in(&self.executable, window, |this, _, ev, w, cx| match ev {
                InputEvent::Change => {
                    this.error = None;
                    this.sync_install_folder_for_executable(w, cx);
                    this.schedule_rom_detection(w, cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.save(w, cx),
                _ => {}
            }),
        );
        for state in [
            &self.cover,
            &self.background,
            &self.icon,
            &self.arguments,
            &self.command,
            &self.flatpak_search,
            &self.ms_store_search,
            &self.track_process,
            &self.track_folder,
            &self.install_folder,
            &self.user_agent,
            &self.developer,
            &self.publisher,
            &self.release_date,
            &self.genres,
            &self.series,
            &self.themes,
        ] {
            subs.push(cx.subscribe(state, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }
        self._subscriptions = subs;
    }

    pub(super) fn collect_pending_extra(&self, cx: &App) -> irori_services::FetchedApply {
        let mut extra = self.s.pending_extra.clone();
        extra.publisher = optional_text(&self.publisher, cx);
        extra.series = optional_text(&self.series, cx);
        let themes: Vec<String> = text(&self.themes, cx)
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        extra.themes = (!themes.is_empty()).then_some(themes);
        extra
    }

    fn init_new_app_tasks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            return;
        }
        if crate::emulation_store(cx).is_some() {
            self.load_bios(window, cx);
        }
        if !text(&self.executable, cx).is_empty() {
            self.schedule_rom_detection(window, cx);
        }
        if !text(&self.title, cx).is_empty() {
            self.schedule_auto_match(window, cx);
        }
    }

    pub(crate) fn collect(&self, cx: &App) -> SideloadApp {
        let path = |input: &Entity<InputState>| optional_text(input, cx).map(PathBuf::from);
        let flatpak_id = self
            .s
            .flatpak_mode
            .then(|| self.s.flatpak.selected.as_ref().map(|a| a.app_id.clone()))
            .flatten();
        let track = if self.platform == SideloadPlatform::Browser || self.launch_link.is_some() {
            irori_ui::store_ports::sideload::SessionTrack::Auto
        } else {
            self.collect_track(cx)
        };
        let mut app = SideloadApp {
            title: text(&self.title, cx),
            executable: if self.s.flatpak_mode {
                None
            } else {
                path(&self.executable)
            },
            platform: if self.s.flatpak_mode {
                SideloadPlatform::Linux
            } else {
                self.platform
            },
            browser_url: optional_text(&self.url, cx),
            custom_user_agent: optional_text(&self.user_agent, cx),
            launch_fullscreen: self.fullscreen,
            cover_art: optional_text(&self.cover, cx),
            background_art: optional_text(&self.background, cx),
            icon_art: optional_text(&self.icon, cx),
            install_folder: if self.s.flatpak_mode {
                None
            } else {
                path(&self.install_folder)
            },
            launcher_args: text(&self.arguments, cx),
            description: Some(self.description.read(cx).value().to_string()),
            developer: optional_text(&self.developer, cx),
            release_date: optional_text(&self.release_date, cx),
            genres: text(&self.genres, cx)
                .split(',')
                .map(str::to_string)
                .collect(),
            launch_link: (!self.s.flatpak_mode)
                .then(|| self.launch_link.clone())
                .flatten(),
            command: (!self.s.flatpak_mode && self.is_native())
                .then(|| optional_text(&self.command, cx))
                .flatten(),
            flatpak_id,
            ms_store_aumid: None,
            track,
            remote_path_hint: if self.s.flatpak_mode || self.s.ms_store_mode {
                None
            } else {
                self.remote_path_hint.clone()
            },
        };
        if self.s.ms_store_mode {
            ms_store::apply_selected(&mut app, self.s.ms_store.selected.as_ref());
        }
        app
    }

    pub(super) fn saving_unlinked_synced(&self, app: &SideloadApp) -> bool {
        is_unlinked_synced(self.editing_unlinked_synced, app)
    }

    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.s.saving {
            return;
        }
        if self.s.emulated {
            return self.add_as_rom(window, cx);
        }
        if self.s.flatpak_mode && self.s.flatpak.selected.is_none() {
            return self.set_error(t("library.sideload.hint.choose_flatpak"), cx);
        }
        if self.s.ms_store_mode && self.s.ms_store.selected.is_none() {
            return self.set_error(t("library.sideload.hint.choose_ms_store"), cx);
        }
        let app = self.collect(cx);
        let Some(store) = crate::sideload_store(cx) else {
            return self.set_error(t("library.sideload.error.unavailable"), cx);
        };
        let not_installed = self.is_not_installed_mode();
        let kind = persist_kind(not_installed, self.saving_unlinked_synced(&app));
        if let Err(e) = validate_for_kind(store.as_ref(), kind, &app) {
            return self.set_error(format!("{e:#}").into(), cx);
        }
        let env_vars = if app.platform == SideloadPlatform::Browser || not_installed {
            Vec::new()
        } else {
            match parse_env_vars(&text(&self.env_vars, cx)) {
                Ok(vars) => vars,
                Err(err) => return self.set_error(err, cx),
            }
        };
        let (title, mode, b) = (
            app.title.trim().to_string(),
            save_mode(self.editing.as_deref(), self.s.provisional.as_deref()),
            backend(cx),
        );
        let settings = b.settings.app();
        let (modes, pending_links, pending_extra, pending_extra_art, setup) = (
            self.existing_game_modes.clone(),
            self.s.pending_links.clone(),
            self.collect_pending_extra(cx),
            (
                self.s.pending_square.clone(),
                self.s.pending_wide.clone(),
                self.s.pending_logo.clone(),
            ),
            (!not_installed).then(|| self.wine_setup(cx)).flatten(),
        );
        let (had_env, sb, had_sb, platform, flatpak_mode, ms_store_mode, replaces) = (
            self.had_env_override,
            self.sandbox,
            self.had_sandbox_override,
            self.platform,
            self.s.flatpak_mode,
            self.s.ms_store_mode,
            self.s.replaces.clone(),
        );
        let saved_track = app.track.clone();
        let saved_working_dir = flatpak_mode
            .then(|| optional_text(&self.working_dir, cx))
            .flatten();
        let (preview_video, preview_audio) =
            (self.s.preview_video.clone(), self.s.preview_audio.clone());
        (self.s.saving, self.error) = (true, None);
        cx.notify();

        let task = irori_ui::run(cx, async move {
            let mut app = app;
            app.track = irori_ui::store_ports::sideload::SessionTrack::Auto;
            let added = matches!(mode, SaveMode::Add | SaveMode::Finish(_));
            let id = persist_app(store.as_ref(), mode, kind, app).await?;
            if !not_installed {
                if let (Some(setup), Some(game)) = (&setup, store.game(&id.app_name)) {
                    setup.apply(&b, &id, &game);
                }
                if !env_vars.is_empty() {
                    if let Ok(val) = serde_json::to_value(&env_vars) {
                        b.settings
                            .set_game_value(&id, "enviromentOptions", Some(val));
                    }
                } else if had_env {
                    b.settings.set_game_value(&id, "enviromentOptions", None);
                }
                track::apply_track_and_cwd_settings(
                    &b,
                    &id,
                    &saved_track,
                    saved_working_dir.as_deref(),
                );
                let store_default = b.settings.app().store_sandbox_for(&Runner::Sideload);
                if let Some(plan) = sandbox::plan_sideload_sandbox_override(
                    platform,
                    flatpak_mode || ms_store_mode,
                    sb,
                    store_default,
                    had_sb,
                    irori_runtime::sandbox::applies_to(&Runner::Sideload),
                ) {
                    b.settings.set_game_value(
                        &id,
                        "iroriSandbox",
                        plan.and_then(|s| serde_json::to_value(s).ok()),
                    );
                }
            }
            let mut own = game_overrides(&b, &id).unwrap_or_default();
            let mut ov_changed = sync_saved_sideload_overrides(&mut own, modes);
            let (sq, wide, logo) = pending_extra_art;
            if let Some(u) = sq {
                own.art_square = Some(u);
                ov_changed = true;
            }
            if let Some(u) = wide {
                own.art_wide = Some(u);
                ov_changed = true;
            }
            if let Some(u) = logo {
                own.art_logo = Some(u);
                ov_changed = true;
            }
            if own.preview_video != preview_video {
                own.preview_video = preview_video;
                ov_changed = true;
            }
            if own.preview_audio != preview_audio {
                own.preview_audio = preview_audio;
                ov_changed = true;
            }
            if ov_changed {
                b.userdata.set_overrides(&id, own);
            }
            apply_pending_links(&b, &id, &pending_links);
            if pending_extra != irori_services::FetchedApply::default() {
                b.apply_fetched_metadata(&id, pending_extra).await;
            }
            if !added {
                b.refresh_game_shortcuts(&id).await;
                return Ok(false);
            }
            if let Some(rom) = &replaces {
                // The ROM leaves the library only once its play history has
                // moved, so a failed move keeps both entries and loses nothing.
                match b.carry_over_game(rom, &id) {
                    Ok(()) => {
                        if let Err(e) = b.uninstall(rom, Default::default()).await {
                            tracing::warn!("taking {rom} out of the ROM library: {e:#}");
                        }
                    }
                    Err(e) => tracing::warn!("keeping {rom}: moving its play history: {e:#}"),
                }
            }
            let targets = ShortcutTargets::from_settings(&settings);
            if !not_installed
                && (targets.desktop || targets.app_menu || targets.steam)
                && let Some(game) = store.game(&id.app_name)
                && let Err(e) = shortcuts::add(&game, &settings, targets).await
            {
                tracing::warn!("adding shortcuts for {id}: {e:#}");
            }
            Ok(true)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.s.saving = false;
                match result {
                    Ok(added) => {
                        this.s.saved = true;
                        w.close_dialog(cx);
                        let msg = if added {
                            t_args("library.sideload.notify.added", &[("title", &title)])
                        } else {
                            t_args("library.sideload.notify.saved", &[("title", &title)])
                        };
                        w.push_notification(irori_ui::toast::Toast::success(msg).build(cx), cx);
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
