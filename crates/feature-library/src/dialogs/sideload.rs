//! Adding and editing apps that are not from a store ("sideloaded" apps):
//! native and Windows programs, and web apps.
//!
//! Compared with Heroic: the platform can be changed when editing, launch
//! arguments are part of the form, the title is not truncated or stripped of
//! characters, addresses are completed only on save (so `http://` survives),
//! and no third-party image lookup runs behind the user's back (art is found
//! on SteamGridDB only when the user asks).
//!
//! "Run installer…" runs a Windows setup program in the app's Wine prefix
//! before its executable is known. A new app is added first (with the
//! installer as its program) so it has settings and a prefix; the prefix
//! path is pinned so renaming the app later keeps the installed files. If
//! the dialog is closed without saving, that provisional entry is removed.
//!
//! The form keeps the core setup on the left (title, platform, executable or
//! address, collapsible Compatibility for Windows games, and collapsible Launch
//! & details with launch arguments, environment variables, and metadata) paired
//! with a live Library preview panel on the right for cover/banner art, and
//! Add stays in the dialog's footer.

use std::collections::BTreeSet;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::form::{field, v_form};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, App, AppContext as _, BoxShadow, Context, ElementId, Entity,
    Focusable as _, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription,
    Task, Window, div, point, px, rems, transparent_black,
};
use irori_core::{GameId, GameMode, Runner, Store as _};
use irori_extras::shortcuts::{self, ShortcutTargets};
use irori_sideload::{SideloadApp, SideloadPlatform};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, visible_size};
use irori_ui::wine_choice::{WineChoice, WineSetup};
use irori_ui::{Route, backend, navigate};

use super::steamgrid::{ArtKind, ArtPicker, ArtPickerEvent};
use super::{optional_text, pick_path, text};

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

mod helpers;
mod installer;
mod openers;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use helpers::InstallerRun;
use helpers::{
    ArtUrlTarget, FIND_ONLINE_FLASH_DURATION, InstallerState, active_accent, double_flash_strength,
    env_placeholder, platform_icon, platform_label,
};
pub use helpers::{SaveMode, save_mode, title_from_executable};
pub(crate) use helpers::{format_env_vars, parse_env_vars};
use openers::new_app_prefix;
pub(crate) use openers::{open_add_dropped_file_dialog, open_edit_app_dialog};
pub use openers::{
    open_add_game_dialog, open_play_as_pc_game_dialog, open_sideload_dialog_for_path,
};

/// The add/edit form.
pub struct SideloadDialog {
    /// Library id of the app being edited; `None` when adding.
    editing: Option<String>,
    title: Entity<InputState>,
    executable: Entity<InputState>,
    arguments: Entity<InputState>,
    /// Per-game environment variables (`enviromentOptions`), formatted as
    /// space-separated `KEY=VALUE` pairs.
    env_vars: Entity<InputState>,
    /// Whether the edited game already had an explicit `enviromentOptions`
    /// override, so clearing the field resets it cleanly.
    had_env_override: bool,
    /// A command line that starts a Linux or macOS game instead of its
    /// program.
    command: Entity<InputState>,
    install_folder: Entity<InputState>,
    url: Entity<InputState>,
    user_agent: Entity<InputState>,
    cover: Entity<InputState>,
    background: Entity<InputState>,
    pub(crate) description: Entity<TextareaState>,
    developer: Entity<InputState>,
    release_date: Entity<InputState>,
    genres: Entity<InputState>,
    /// The app's modes as PCGamingWiki says.
    known_modes: Vec<GameMode>,
    /// The app's modes as ticked; kept as the user's own (`GameOverrides`).
    modes: BTreeSet<GameMode>,
    platform: SideloadPlatform,
    fullscreen: bool,
    /// The link another launcher starts the app from (Playnite's games);
    /// the form doesn't show it, so it is kept as it was.
    launch_link: Option<String>,
    /// The ROM library entry this new app replaces ("Play as a PC game…"):
    /// what the user keeps about it moves to the app, and the ROM leaves
    /// the library.
    replaces: Option<GameId>,
    saving: bool,
    /// Saved successfully (a provisional entry is then kept).
    saved: bool,
    /// Library id of an app added only to run its installer; it becomes the
    /// new app on save and is removed if the dialog closes without saving.
    provisional: Option<String>,
    installer: InstallerState,
    error: Option<SharedString>,
    /// The Wine or Proton build and prefix of a Windows program; `None` on
    /// Windows, which runs it itself.
    wine: Option<Entity<WineChoice>>,
    /// Whether the Compatibility disclosure card is expanded.
    compat_expanded: bool,
    /// Whether the "Launch & details" disclosure card is expanded.
    more: bool,
    /// Inline URL/path input currently open inside the Library preview panel.
    art_url_editor: Option<ArtUrlTarget>,
    /// One-click keyless Steam artwork fetch is currently running.
    fetching_art: bool,
    _fetch_art_task: Option<Task<()>>,
    /// Active 2x border-flash generation on "Find online…" after a Steam miss.
    find_online_flash: Option<u64>,
    next_flash_seq: u64,
    /// The SteamGridDB picker, shown instead of the form while open.
    picker: Option<Entity<ArtPicker>>,
    _picker_subscription: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl SideloadDialog {
    /// The dialog for `editing`, or for a new app filled in from `prefill`
    /// (a file dropped on the library).
    pub(crate) fn with_app(
        editing: Option<String>,
        prefill: Option<SideloadApp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let stored = editing
            .as_deref()
            .and_then(|name| crate::sideload_store(cx).and_then(|s| s.app(name)));
        let given = stored.is_some() || prefill.is_some();
        let existing = stored.or(prefill).unwrap_or_default();
        let path_text = |p: &Option<PathBuf>| {
            p.as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let initial_platform = if given {
            existing.platform
        } else {
            SideloadPlatform::default()
        };
        let (initial_env, had_env_override) = match &editing {
            Some(name) => {
                let id = GameId::new(Runner::Sideload, name.as_str());
                let b = backend(cx);
                let overrides = b.settings.overrides(&id);
                let effective = b.settings.game(&id);
                if overrides.is_overridden("enviromentOptions") {
                    (format_env_vars(&effective.environment_options), true)
                } else {
                    (String::new(), false)
                }
            }
            None => (String::new(), false),
        };
        let mut input = |placeholder: SharedString, value: String| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        let title = input(
            t("library.sideload.placeholder.title"),
            existing.title.clone(),
        );
        let executable = input("/path/to/game".into(), path_text(&existing.executable));
        let arguments = input(
            t("library.sideload.placeholder.arguments"),
            existing.launcher_args.clone(),
        );
        let env_vars = input(env_placeholder(initial_platform), initial_env.clone());
        let command = input(
            t("library.sideload.placeholder.command"),
            existing.command.clone().unwrap_or_default(),
        );
        let install_folder = input(
            t("library.sideload.placeholder.install_folder"),
            path_text(&existing.install_folder),
        );
        let url = input(
            "https://example.com/game".into(),
            existing.browser_url.clone().unwrap_or_default(),
        );
        let user_agent = input(
            t("library.sideload.placeholder.optional"),
            existing.custom_user_agent.clone().unwrap_or_default(),
        );
        let cover = input(
            t("library.sideload.placeholder.image"),
            existing.cover_art.clone().unwrap_or_default(),
        );
        let background = input(
            t("library.sideload.placeholder.image"),
            existing.background_art.clone().unwrap_or_default(),
        );
        let developer = input(
            t("library.sideload.placeholder.optional"),
            existing.developer.clone().unwrap_or_default(),
        );
        let release_date = input(
            "2024-05-30".into(),
            existing.release_date.clone().unwrap_or_default(),
        );
        let genres = input(
            t("library.sideload.placeholder.optional"),
            existing.genres.join(", "),
        );
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(t("library.sideload.placeholder.optional"))
                .default_value(existing.description.clone().unwrap_or_default())
        });

        let (known_modes, modes) = match &editing {
            Some(name) => {
                let id = GameId::new(Runner::Sideload, name.as_str());
                let known = backend(cx).known_game_modes(&id);
                let own = irori_ui::models(cx)
                    .library
                    .read(cx)
                    .user
                    .overrides
                    .get(&id.key())
                    .and_then(|o| o.game_modes.clone());
                let ticked = own.unwrap_or_else(|| known.clone()).into_iter().collect();
                (known, ticked)
            }
            None => (Vec::new(), BTreeSet::new()),
        };

        let wine =
            (irori_core::HostPlatform::current() != irori_core::HostPlatform::Windows).then(|| {
                let stored = editing.as_deref().and_then(|name| {
                    let game = crate::sideload_store(cx)?.game(name)?;
                    Some((GameId::new(Runner::Sideload, name), game))
                });
                cx.new(|cx| match stored {
                    Some((id, game)) => WineChoice::for_game(&id, &game, window, cx),
                    None => {
                        let prefix = new_app_prefix(&existing.title, cx);
                        let mut choice = WineChoice::new(&prefix, window, cx);
                        if let Some(detected) = existing
                            .executable
                            .as_deref()
                            .and_then(irori_runtime::enclosing_wine_prefix)
                        {
                            choice.set_prefix(&detected, window, cx);
                        }
                        choice
                    }
                })
            });
        let more = editing.is_some()
            && (!existing.launcher_args.is_empty()
                || !initial_env.is_empty()
                || existing.command.is_some()
                || existing.install_folder.is_some()
                || existing.custom_user_agent.is_some()
                || existing
                    .description
                    .as_deref()
                    .is_some_and(|d| !d.is_empty())
                || existing.developer.is_some()
                || existing.release_date.is_some()
                || existing.genres.iter().any(|g| !g.trim().is_empty())
                || !modes.is_empty());

        let art = irori_ui::art::art_store(cx);
        let mut subscriptions = vec![cx.observe(&art, |_, _, cx| cx.notify())];
        if let Some(wine) = &wine {
            subscriptions.push(cx.observe(wine, |_, _, cx| cx.notify()));
        }
        // A new app's prefix is named after it.
        if editing.is_none()
            && let Some(wine) = &wine
        {
            let wine = wine.clone();
            subscriptions.push(cx.subscribe_in(
                &title,
                window,
                move |_, state, event, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let title = state.read(cx).value().trim().to_string();
                        let prefix = new_app_prefix(&title, cx);
                        wine.update(cx, |w, cx| w.set_default_prefix(&prefix, window, cx));
                    }
                },
            ));
        }
        for state in [&title, &executable, &url, &env_vars] {
            subscriptions.push(
                cx.subscribe_in(state, window, |this, _, event, window, cx| match event {
                    InputEvent::Change => {
                        this.error = None;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.save(window, cx),
                    _ => {}
                }),
            );
        }
        for state in [
            &cover,
            &background,
            &arguments,
            &command,
            &install_folder,
            &user_agent,
            &developer,
            &release_date,
            &genres,
        ] {
            subscriptions.push(cx.subscribe(state, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }

        Self {
            platform: initial_platform,
            fullscreen: existing.launch_fullscreen,
            launch_link: existing.launch_link.clone(),
            replaces: None,
            editing,
            title,
            executable,
            arguments,
            env_vars,
            had_env_override,
            command,
            install_folder,
            url,
            user_agent,
            cover,
            background,
            description,
            developer,
            release_date,
            genres,
            known_modes,
            modes,
            saving: false,
            saved: false,
            provisional: None,
            installer: InstallerState::Idle,
            error: None,
            wine,
            compat_expanded: false,
            more,
            art_url_editor: None,
            fetching_art: false,
            _fetch_art_task: None,
            find_online_flash: None,
            next_flash_seq: 0,
            picker: None,
            _picker_subscription: None,
            _subscriptions: subscriptions,
        }
    }

    /// The Wine choice to apply to the app, when it is a Windows program
    /// played through Wine.
    pub(super) fn wine_setup(&self, cx: &App) -> Option<WineSetup> {
        (self.platform == SideloadPlatform::Windows)
            .then(|| self.wine.as_ref().map(|w| w.read(cx).setup(cx)))
            .flatten()
    }

    pub(super) fn dialog_title(&self, cx: &App) -> SharedString {
        match (&self.picker, &self.editing) {
            (Some(p), _) => p.read(cx).kind().title(),
            (None, Some(_)) => t("library.sideload.title.edit"),
            (None, None) => t("library.sideload.title.add"),
        }
    }

    /// Fetch official Steam cover + background art for the entered title
    /// without requiring any API key. Only runs when explicitly clicked.
    fn fetch_art(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fetching_art {
            return;
        }
        let title = text(&self.title, cx);
        if title.is_empty() {
            return;
        }
        self.fetching_art = true;
        cx.notify();
        let query = title.clone();
        let language = irori_ui::i18n::language();
        let linked_app_id = self.editing.as_deref().and_then(|app_name| {
            let b = backend(cx);
            let id = GameId::new(Runner::Sideload, app_name);
            let library = b.library();
            let game = library.get(&id)?;
            match b.steam_link(game) {
                irori_services::SteamLink::Chosen(app_id) => Some(u64::from(app_id)),
                _ => None,
            }
        });
        let task = irori_ui::run(cx, async move {
            if let Some(app_id) = linked_app_id {
                let art = irori_extras::wiki::resolve_steam_artwork_in(app_id, &language).await;
                let name = art.name.unwrap_or_else(|| query.clone());
                return Ok(Some((name, art.cover_url, art.hero_url)));
            }
            let matches = irori_extras::wiki::search_steam_artwork_in(&query, &language).await?;
            let wanted = irori_services::search::fold(&query);
            let picked = matches
                .iter()
                .find(|m| irori_services::search::fold(&m.name) == wanted)
                .or_else(|| {
                    matches.iter().find(|m| {
                        let lower = m.name.to_ascii_lowercase();
                        !lower.contains("soundtrack") && !lower.contains(" demo")
                    })
                })
                .or_else(|| matches.first());
            let Some(picked) = picked else {
                return Ok(None);
            };
            let art = irori_extras::wiki::resolve_steam_artwork_in(picked.app_id, &language).await;
            let name = art.name.unwrap_or_else(|| picked.name.clone());
            Ok(Some((name, art.cover_url, art.hero_url)))
        });
        self._fetch_art_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.apply_fetch_art_result(&title, result, window, cx);
            });
        }));
    }

    /// Apply the outcome of a keyless Steam artwork fetch to the dialog.
    pub(crate) fn apply_fetch_art_result(
        &mut self,
        title: &str,
        result: anyhow::Result<Option<(String, String, String)>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fetching_art = false;
        match result {
            Ok(Some((name, cover_url, hero_url))) => {
                self.cover
                    .update(cx, |s, cx| s.set_value(cover_url, window, cx));
                self.background
                    .update(cx, |s, cx| s.set_value(hero_url, window, cx));
                self.find_online_flash = None;
                window.push_notification(
                    Notification::success(t_args(
                        "library.sideload.fetch_art_found",
                        &[("name", &name)],
                    )),
                    cx,
                );
            }
            Ok(None) => {
                self.next_flash_seq = self.next_flash_seq.wrapping_add(1).max(1);
                self.find_online_flash = Some(self.next_flash_seq);
                window.push_notification(
                    Notification::info(t_args(
                        "library.sideload.fetch_art_none",
                        &[("title", title)],
                    )),
                    cx,
                );
            }
            Err(e) => {
                crate::notify_error(t("library.sideload.fetch_art_failed"), &e, window, cx);
            }
        }
        cx.notify();
    }

    /// Remove the entry created for an installer when the app was not saved.
    pub(super) fn discard_provisional(&mut self, cx: &mut App) {
        if let InstallerState::Running { cancel, .. } = &self.installer {
            cancel.cancel();
        }
        let Some(name) = self.provisional.take().filter(|_| !self.saved) else {
            return;
        };
        let Some(store) = crate::sideload_store(cx) else {
            return;
        };
        let b = backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            if let Err(e) = store.remove_app(&name, false).await {
                tracing::warn!("removing unsaved app {name}: {e:#}");
            }
            b.settings
                .remove_game(&GameId::new(Runner::Sideload, name.as_str()));
        })
        .detach();
    }

    fn find_art(&mut self, kind: ArtKind, window: &mut Window, cx: &mut Context<Self>) {
        self.find_online_flash = None;
        let title = text(&self.title, cx);
        let picker = cx.new(|cx| ArtPicker::for_sideload(kind, &title, window, cx));
        picker.update(cx, |p, cx| p.focus(window, cx));
        self._picker_subscription = Some(cx.subscribe_in(
            &picker,
            window,
            move |this, _, event: &ArtPickerEvent, window, cx| {
                if let ArtPickerEvent::Picked(url) = event {
                    let input = if kind == ArtKind::Background {
                        &this.background
                    } else {
                        &this.cover
                    };
                    let url = url.clone();
                    input.update(cx, |s, cx| s.set_value(url, window, cx));
                }
                this.picker = None;
                this._picker_subscription = None;
                this.title.focus_handle(cx).focus(window, cx);
                cx.notify();
            },
        ));
        self.picker = Some(picker);
        cx.notify();
    }

    pub(crate) fn collect(&self, cx: &App) -> SideloadApp {
        let path = |input: &Entity<InputState>| optional_text(input, cx).map(PathBuf::from);
        SideloadApp {
            title: text(&self.title, cx),
            executable: path(&self.executable),
            platform: self.platform,
            browser_url: optional_text(&self.url, cx),
            custom_user_agent: optional_text(&self.user_agent, cx),
            launch_fullscreen: self.fullscreen,
            cover_art: optional_text(&self.cover, cx),
            background_art: optional_text(&self.background, cx),
            install_folder: path(&self.install_folder),
            launcher_args: text(&self.arguments, cx),
            description: Some(self.description.read(cx).value().to_string()),
            developer: optional_text(&self.developer, cx),
            release_date: optional_text(&self.release_date, cx),
            genres: text(&self.genres, cx)
                .split(',')
                .map(str::to_string)
                .collect(),
            launch_link: self.launch_link.clone(),
            command: matches!(
                self.platform,
                SideloadPlatform::Linux | SideloadPlatform::Mac
            )
            .then(|| optional_text(&self.command, cx))
            .flatten(),
        }
    }

    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let app = self.collect(cx);
        if let Err(e) = app.clone().normalized() {
            self.error = Some(format!("{e:#}").into());
            cx.notify();
            return;
        }
        let env_vars = if app.platform == SideloadPlatform::Browser {
            Vec::new()
        } else {
            match parse_env_vars(&text(&self.env_vars, cx)) {
                Ok(vars) => vars,
                Err(err) => {
                    self.error = Some(err);
                    cx.notify();
                    return;
                }
            }
        };
        let Some(store) = crate::sideload_store(cx) else {
            self.error = Some(t("library.sideload.error.unavailable"));
            cx.notify();
            return;
        };
        let title = app.title.trim().to_string();
        let mode = save_mode(self.editing.as_deref(), self.provisional.as_deref());
        let b = backend(cx);
        let settings = b.settings.app();
        let modes = super::chosen_modes(&self.known_modes, &self.modes);
        let setup = self.wine_setup(cx);
        let had_env_override = self.had_env_override;
        let replaces = self.replaces.clone();
        self.saving = true;
        self.error = None;
        cx.notify();

        let ui_language = settings.ui_language.clone();
        let task = irori_ui::run(cx, async move {
            let mut app = app;
            if matches!(mode, SaveMode::Add | SaveMode::Finish(_))
                && app.cover_art.is_none()
                && !cfg!(test)
                && let Some((cover, hero)) =
                    irori_extras::wiki::steam_art_for_title_in(&app.title, &ui_language).await
            {
                app.cover_art = Some(cover);
                if app.background_art.is_none() {
                    app.background_art = Some(hero);
                }
            }
            let (id, added) = match mode {
                SaveMode::Edit(name) => {
                    store.edit_app(&name, app).await?;
                    (GameId::new(Runner::Sideload, name.as_str()), false)
                }
                SaveMode::Finish(name) => {
                    store.edit_app(&name, app).await?;
                    (GameId::new(Runner::Sideload, name.as_str()), true)
                }
                SaveMode::Add => (store.add_app(app).await?, true),
            };
            if let Some(setup) = &setup
                && let Some(game) = store.game(&id.app_name)
            {
                setup.apply(&b, &id, &game);
            }
            if !env_vars.is_empty() {
                if let Ok(value) = serde_json::to_value(&env_vars) {
                    b.settings
                        .set_game_value(&id, "enviromentOptions", Some(value));
                }
            } else if had_env_override {
                b.settings.set_game_value(&id, "enviromentOptions", None);
            }
            let mut own = b
                .userdata
                .snapshot()
                .overrides
                .get(&id.key())
                .cloned()
                .unwrap_or_default();
            if own.game_modes != modes {
                own.game_modes = modes;
                b.userdata.set_overrides(&id, own);
            }
            if !added {
                return Ok(false);
            }
            if let Some(rom) = &replaces {
                b.userdata.carry_over(rom, &id);
                // A ROM leaves the library by being hidden there; its file stays.
                if let Err(e) = b.uninstall(rom, Default::default()).await {
                    tracing::warn!("taking {rom} out of the ROM library: {e:#}");
                }
            }
            let targets = ShortcutTargets::from_settings(&settings);
            if (targets.desktop || targets.app_menu || targets.steam)
                && let Some(game) = store.game(&id.app_name)
                && let Err(e) = shortcuts::add(&game, &settings, targets).await
            {
                tracing::warn!("adding shortcuts for {id}: {e:#}");
            }
            Ok(true)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(added) => {
                        this.saved = true;
                        window.close_dialog(cx);
                        let message = if added {
                            t_args("library.sideload.notify.added", &[("title", &title)])
                        } else {
                            t_args("library.sideload.notify.saved", &[("title", &title)])
                        };
                        window.push_notification(Notification::success(message), cx);
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn browse(
        &mut self,
        target: fn(&Self) -> &Entity<InputState>,
        directories: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = pick_path(directories, t("library.sideload.picker.select"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked.await else { return };
            this.update_in(cx, |this, window, cx| {
                let value = path.to_string_lossy().into_owned();
                let input = target(this).clone();
                input.update(cx, |s, cx| s.set_value(value, window, cx));
                // Suggest a title from the executable when none was entered.
                if std::ptr::eq(target(this), &this.executable) {
                    if text(&this.title, cx).is_empty()
                        && let Some(title) = title_from_executable(&path)
                    {
                        this.title
                            .update(cx, |s, cx| s.set_value(title, window, cx));
                    }
                    if this.editing.is_none()
                        && let Some(wine) = &this.wine
                        && wine.read(cx).setup(cx).prefix.is_empty()
                        && let Some(detected) = irori_runtime::enclosing_wine_prefix(&path)
                    {
                        wine.update(cx, |w, cx| w.set_prefix(&detected, window, cx));
                    }
                    if matches!(
                        this.installer,
                        InstallerState::Choose { .. } | InstallerState::Manual { .. }
                    ) {
                        this.installer = InstallerState::Idle;
                    }
                }
                this.error = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn path_row(
        &self,
        id: &'static str,
        target: fn(&Self) -> &Entity<InputState>,
        directories: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        self.path_row_inner(id, target, directories, cx)
    }

    fn path_row_inner(
        &self,
        id: &'static str,
        target: fn(&Self) -> &Entity<InputState>,
        directories: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        h_flex()
            .w_full()
            .gap_2()
            .child(div().flex_1().min_w_0().child(Input::new(target(self))))
            .child(
                Button::new(id)
                    .outline()
                    .icon(IconName::FolderOpen)
                    .label(t("library.common.browse"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.browse(target, directories, window, cx)
                    })),
            )
    }
}

impl SideloadDialog {
    /// The system a picked file is a game of, when it is a ROM rather than
    /// a program (DOS programs count as programs here).
    fn rom_system(&self, cx: &App) -> Option<&'static irori_engines::System> {
        let path = PathBuf::from(text(&self.executable, cx));
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        if matches!(
            ext.as_str(),
            "exe"
                | "com"
                | "bat"
                | "cmd"
                | "ps1"
                | "vbs"
                | "sh"
                | "appimage"
                | "msi"
                | "lnk"
                | "desktop"
                | "app"
        ) {
            return None;
        }
        match irori_engines::systems::by_extension(&ext).as_slice() {
            [one] => Some(one),
            _ => None,
        }
    }

    /// Put the picked ROM in the ROM library and open its page.
    fn add_as_rom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = crate::emulation_store(cx) else {
            return;
        };
        let path = PathBuf::from(text(&self.executable, cx));
        let title = optional_text(&self.title, cx);
        self.saving = true;
        cx.notify();
        let task = irori_ui::run(cx, async move { store.add_game(&path, None, title).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(id) => {
                        this.discard_provisional(cx);
                        window.close_dialog(cx);
                        navigate(Route::Game(id), cx);
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl SideloadDialog {
    /// The hints above the form: a console game's file, or store games.
    fn render_hints(
        &self,
        rom_system: Option<&irori_engines::System>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui_kit::AnyElement> {
        let mut out = Vec::new();
        if let Some(system) = rom_system {
            out.push(
                Alert::info(
                    "sideload-rom-hint",
                    t_args(
                        "library.sideload.rom_hint.body",
                        &[("system", &system.name)],
                    ),
                )
                .title(t("library.sideload.rom_hint.title"))
                .into_any_element(),
            );
            out.push(
                h_flex()
                    .justify_end()
                    .child(
                        Button::new("sideload-add-rom")
                            .primary()
                            .small()
                            .icon(IconName::Joystick)
                            .label(t("library.sideload.rom_hint.add"))
                            .loading(self.saving)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.add_as_rom(window, cx)),
                            ),
                    )
                    .into_any_element(),
            );
        } else if self.editing.is_none() {
            let theme = cx.theme();
            let muted = theme.muted_foreground;
            let active_fg = active_accent(cx);
            let shortcuts = h_flex()
                .items_center()
                .flex_wrap()
                .gap_1p5()
                .min_w_0()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(muted)
                        .pr_1()
                        .child(t("library.sideload.quick_import")),
                )
                .child(
                    Button::new("sideload-folder")
                        .xsmall()
                        .outline()
                        .icon(IconName::FolderPlus)
                        .label(t("library.sideload.scan_folder_chip"))
                        .tooltip(t("library.folder.open_tooltip"))
                        .on_click(|_, window, cx| {
                            window.close_dialog(cx);
                            super::folder::open_add_folder_dialog(window, cx);
                        }),
                )
                .when(cfg!(target_os = "linux"), |el| {
                    el.child(
                        Button::new("sideload-lutris")
                            .xsmall()
                            .outline()
                            .icon(IconName::ScrollText)
                            .label(t("library.sideload.lutris_chip"))
                            .tooltip(t("library.sideload.lutris_script_tooltip"))
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                super::lutris::open_lutris_installer(None, window, cx);
                            }),
                    )
                });
            out.push(
                h_flex()
                    .id("sideload-quick-bar")
                    .debug_selector(|| "sideload-quick-bar".into())
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .px_2p5()
                    .py_1p5()
                    .rounded(theme.radius)
                    .bg(theme.secondary.opacity(0.35))
                    .border_1()
                    .border_color(theme.border.opacity(0.7))
                    .child(shortcuts)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("library.sideload.store_game_prompt")),
                            )
                            .child(
                                Button::new("sideload-accounts")
                                    .xsmall()
                                    .ghost()
                                    .text_color(active_fg)
                                    .label(t("library.sideload.accounts_link"))
                                    .child(Icon::new(IconName::ArrowRight).xsmall())
                                    .tooltip(t("library.sideload.store_hint.body"))
                                    .on_click(|_, window, cx| {
                                        window.close_dialog(cx);
                                        navigate(Route::Stores, cx);
                                    }),
                            ),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    /// Count of optional fields currently filled inside "Launch & details".
    fn launch_details_count(&self, cx: &App) -> usize {
        let browser = self.platform == SideloadPlatform::Browser;
        let native = matches!(
            self.platform,
            SideloadPlatform::Linux | SideloadPlatform::Mac
        );
        let mut count = 0usize;
        if browser {
            if !text(&self.user_agent, cx).is_empty() {
                count += 1;
            }
            if self.fullscreen {
                count += 1;
            }
        } else {
            if !text(&self.arguments, cx).is_empty() {
                count += 1;
            }
            if !text(&self.env_vars, cx).is_empty() {
                count += 1;
            }
            if native && !text(&self.command, cx).is_empty() {
                count += 1;
            }
            if !text(&self.install_folder, cx).is_empty() {
                count += 1;
            }
        }
        if !text(&self.developer, cx).is_empty() {
            count += 1;
        }
        if !text(&self.release_date, cx).is_empty() {
            count += 1;
        }
        if !text(&self.genres, cx).is_empty() {
            count += 1;
        }
        if !self.modes.is_empty() {
            count += 1;
        }
        if !self.description.read(cx).value().trim().is_empty() {
            count += 1;
        }
        count
    }

    /// Plain-language readiness hint for the footer bar.
    pub(super) fn readiness_hint(&self, cx: &App) -> (SharedString, bool) {
        if text(&self.title, cx).is_empty() {
            return (t("library.sideload.hint.enter_title"), false);
        }
        if self.platform == SideloadPlatform::Browser {
            if text(&self.url, cx).is_empty() {
                return (t("library.sideload.hint.enter_url"), false);
            }
            return (t("library.sideload.hint.ready"), true);
        }
        let native = matches!(
            self.platform,
            SideloadPlatform::Linux | SideloadPlatform::Mac
        );
        let has_command = native
            && !text(&self.command, cx).is_empty()
            && !text(&self.install_folder, cx).is_empty();
        let has_exec = !text(&self.executable, cx).is_empty();
        if !has_exec && !has_command && self.launch_link.is_none() {
            return (t("library.sideload.hint.enter_executable"), false);
        }
        (t("library.sideload.hint.ready"), true)
    }

    /// Collapsible Compatibility card holding Wine/Proton build and Prefix.
    fn render_compatibility_card(
        &self,
        wine: Entity<WineChoice>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let (build_name, customized, no_builds, has_custom_prefix) = {
            let w = wine.read(cx);
            (
                w.build_summary(cx),
                w.is_customized(cx),
                w.has_no_builds(),
                !w.setup(cx).prefix.is_empty(),
            )
        };
        let expanded = self.compat_expanded || no_builds;
        let summary = if has_custom_prefix {
            t_args(
                "library.sideload.compat_summary_custom",
                &[("build", build_name.as_ref())],
            )
        } else {
            t_args(
                "library.sideload.compat_summary_auto",
                &[("build", build_name.as_ref())],
            )
        };

        let theme = cx.theme();
        let radius = theme.radius;
        let border = theme.border;
        let card_bg = theme.secondary.opacity(0.32);
        let body_bg = theme.background.opacity(0.35);
        let hover_bg = theme.secondary.opacity(0.55);
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let warning = theme.warning;
        let active_fg = active_accent(cx);
        let warn_fg = legible(warning, &[theme.background], TEXT_CONTRAST, cx);

        let (pill_label, pill_bg, pill_fg) = if no_builds {
            (
                t("library.sideload.compat_no_runtime"),
                warning.opacity(0.18),
                warn_fg,
            )
        } else if customized {
            (
                t("library.sideload.compat_customized"),
                primary.opacity(0.16),
                active_fg,
            )
        } else {
            (
                t("library.sideload.compat_default"),
                theme.muted.opacity(0.75),
                muted,
            )
        };

        v_flex()
            .id("sideload-compatibility-card")
            .debug_selector(|| "sideload-compatibility-card".into())
            .w_full()
            .rounded(radius)
            .bg(card_bg)
            .border_1()
            .border_color(if expanded {
                border
            } else {
                border.opacity(0.75)
            })
            .overflow_hidden()
            .child(
                h_flex()
                    .id("sideload-compatibility-toggle")
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.compat_expanded = !this.compat_expanded;
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2p5()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .p_1p5()
                                    .rounded_md()
                                    .bg(theme.muted.opacity(0.65))
                                    .border_1()
                                    .border_color(border.opacity(0.6))
                                    .text_color(muted)
                                    .child(Icon::new(IconName::Cpu).xsmall()),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(fg)
                                                    .truncate()
                                                    .child(t("library.sideload.compatibility")),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(pill_bg)
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(pill_fg)
                                                    .child(pill_label),
                                            ),
                                    )
                                    .child(
                                        div().text_xs().text_color(muted).truncate().child(summary),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(muted)
                            .child(if expanded {
                                t("library.sideload.hide")
                            } else {
                                t("library.sideload.customize")
                            })
                            .child(
                                Icon::new(if expanded {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .xsmall(),
                            ),
                    ),
            )
            .when(expanded, |card| {
                card.child(
                    div()
                        .id("sideload-compatibility-body")
                        .debug_selector(|| "sideload-compatibility-body".into())
                        .w_full()
                        .p_3()
                        .bg(body_bg)
                        .border_t_1()
                        .border_color(border.opacity(0.75))
                        .child(wine),
                )
            })
            .into_any_element()
    }

    /// Collapsible "Launch & details" card holding launch arguments,
    /// full-width environment variables, command/install folder, and metadata.
    fn render_launch_details_card(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let browser = self.platform == SideloadPlatform::Browser;
        let native = matches!(
            self.platform,
            SideloadPlatform::Linux | SideloadPlatform::Mac
        );
        let count = self.launch_details_count(cx);
        let expanded = self.more;

        let theme = cx.theme();
        let radius = theme.radius;
        let border = theme.border;
        let card_bg = theme.secondary.opacity(0.32);
        let body_bg = theme.background.opacity(0.35);
        let hover_bg = theme.secondary.opacity(0.55);
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let active_fg = active_accent(cx);

        let count_pill = (count > 0).then(|| {
            let label = if count == 1 {
                t("library.sideload.launch_details_count_one")
            } else {
                t_args(
                    "library.sideload.launch_details_count_other",
                    &[("count", &count.to_string())],
                )
            };
            div()
                .flex_shrink_0()
                .px_1p5()
                .py_0p5()
                .rounded_full()
                .bg(primary.opacity(0.16))
                .text_xs()
                .font_medium()
                .text_color(active_fg)
                .child(label)
        });

        let summary = if count > 0 {
            t("library.sideload.launch_details_configured")
        } else {
            t("library.sideload.launch_details_summary")
        };

        v_flex()
            .w_full()
            .rounded(radius)
            .bg(card_bg)
            .border_1()
            .border_color(if expanded {
                border
            } else {
                border.opacity(0.75)
            })
            .overflow_hidden()
            .child(
                h_flex()
                    .id("sideload-more")
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.more = !this.more;
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2p5()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .p_1p5()
                                    .rounded_md()
                                    .bg(theme.muted.opacity(0.65))
                                    .border_1()
                                    .border_color(border.opacity(0.6))
                                    .text_color(muted)
                                    .child(Icon::new(IconName::SlidersHorizontal).xsmall()),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(fg)
                                                    .truncate()
                                                    .child(t("library.sideload.launch_details")),
                                            )
                                            .children(count_pill),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .truncate()
                                            .child(summary),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(muted)
                            .child(if expanded {
                                t("library.sideload.hide")
                            } else {
                                t("library.sideload.configure")
                            })
                            .child(
                                Icon::new(if expanded {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .xsmall(),
                            ),
                    ),
            )
            .when(expanded, |card| {
                card.child(
                    div()
                        .debug_selector(|| "sideload-panel-details".into())
                        .w_full()
                        .p_3()
                        .bg(body_bg)
                        .border_t_1()
                        .border_color(border.opacity(0.75))
                        .child(
                            v_form()
                                .when(!browser, |form| {
                                    form.child(
                                        field()
                                            .label(t("library.sideload.field.arguments"))
                                            .child(Input::new(&self.arguments)),
                                    )
                                    .child(
                                        field()
                                            .label(t("library.sideload.field.env_vars"))
                                            .description(t("library.sideload.env_vars_hint"))
                                            .child(
                                                div()
                                                    .id("sideload-env-vars")
                                                    .debug_selector(|| "sideload-env-vars".into())
                                                    .w_full()
                                                    .child(Input::new(&self.env_vars)),
                                            ),
                                    )
                                    .when(native, |form| {
                                        form.child(
                                            field()
                                                .label(t("library.sideload.field.command"))
                                                .description(t("library.sideload.command_hint"))
                                                .child(Input::new(&self.command)),
                                        )
                                    })
                                    .child(
                                        field()
                                            .label(t("library.sideload.field.install_folder"))
                                            .description(t("library.sideload.install_folder_hint"))
                                            .child(self.path_row(
                                                "browse-folder",
                                                |this| &this.install_folder,
                                                true,
                                                cx,
                                            )),
                                    )
                                })
                                .when(browser, |form| {
                                    form.child(
                                        field()
                                            .label(t("library.sideload.field.user_agent"))
                                            .description(t("library.sideload.user_agent_hint"))
                                            .child(Input::new(&self.user_agent)),
                                    )
                                    .child(
                                        field().label_indent(false).child(
                                            Switch::new("sideload-fullscreen")
                                                .label(t("library.sideload.fullscreen"))
                                                .checked(self.fullscreen)
                                                .on_change(cx.listener(|this, v: &bool, _, cx| {
                                                    this.fullscreen = *v;
                                                    cx.notify();
                                                })),
                                        ),
                                    )
                                })
                                .child(
                                    field().label_indent(false).child(
                                        h_flex()
                                            .w_full()
                                            .gap_3()
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    v_form().child(
                                                        field()
                                                            .label(t(
                                                                "library.sideload.field.developer",
                                                            ))
                                                            .child(Input::new(&self.developer)),
                                                    ),
                                                ),
                                            )
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    v_form().child(
                                                        field()
                                                            .label(t(
                                                                "library.sideload.field.release_date",
                                                            ))
                                                            .child(Input::new(&self.release_date)),
                                                    ),
                                                ),
                                            ),
                                    ),
                                )
                                .child(
                                    field()
                                        .label(t("library.sideload.field.genres"))
                                        .description(t("library.sideload.genres_hint"))
                                        .child(Input::new(&self.genres)),
                                )
                                .child(field().label(irori_ui::game_mode::title()).child(
                                    super::mode_boxes(
                                        &self.modes,
                                        |this: &mut Self| &mut this.modes,
                                        cx,
                                    ),
                                ))
                                .child(
                                    field()
                                        .label(t("library.sideload.field.description"))
                                        .description(t("library.sideload.description_hint"))
                                        .child(Textarea::new(&self.description)),
                                ),
                        ),
                )
            })
            .into_any_element()
    }

    /// Always-visible Library preview & artwork panel (Proposal B right column).
    fn render_artwork_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let cover_url = optional_text(&self.cover, cx);
        let bg_url = optional_text(&self.background, cx);
        let has_cover = cover_url.is_some();
        let has_bg = bg_url.is_some();
        let cover_img = cover_url
            .as_deref()
            .and_then(|u| art_img(u, physical_width(rems(16.), window), false, cx));
        let bg_img = bg_url
            .as_deref()
            .and_then(|u| art_img(u, physical_width(rems(16.), window), false, cx));

        let title_text = text(&self.title, cx);
        let title_empty = title_text.is_empty();
        let display_title: SharedString = if title_empty {
            t("library.sideload.preview.untitled")
        } else {
            title_text.into()
        };
        let platform_badge = platform_label(self.platform);
        let fetching_art = self.fetching_art;

        let theme = cx.theme();
        let radius = theme.radius;
        let radius_lg = theme.radius_lg;
        let border = theme.border;
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let muted_bg = theme.muted;
        let card_bg = theme.secondary.opacity(0.32);
        let scrim_bg = theme.background.opacity(0.86);
        let editor_bg = theme.background.opacity(0.55);
        let primary = theme.primary;
        let active_fg = active_accent(cx);
        let success = theme.success;
        let success_fg = legible(success, &[theme.background], TEXT_CONTRAST, cx);

        let (status_label, status_bg, status_fg) = match (has_cover, has_bg) {
            (true, true) => (
                t("library.sideload.preview.both_set"),
                success.opacity(0.16),
                success_fg,
            ),
            (true, false) => (
                t("library.sideload.preview.cover_set"),
                success.opacity(0.16),
                success_fg,
            ),
            (false, true) => (
                t("library.sideload.preview.banner_set"),
                success.opacity(0.16),
                success_fg,
            ),
            (false, false) => (
                t("library.sideload.preview.empty"),
                muted_bg.opacity(0.8),
                muted,
            ),
        };

        let base_border = theme.input;
        let accent = theme.ring;
        let flash_seq = self.find_online_flash;

        let art_actions = |target: ArtUrlTarget,
                           browse_id: &'static str,
                           url_id: &'static str,
                           find_id: &'static str,
                           clear_id: &'static str,
                           has_value: bool,
                           cx: &mut Context<Self>| {
            let is_cover = target == ArtUrlTarget::Cover;
            let kind = if is_cover {
                ArtKind::Cover
            } else {
                ArtKind::Background
            };
            let flash_name = if is_cover {
                "find-cover-flash"
            } else {
                "find-background-flash"
            };
            let upload_tip = if is_cover {
                t("library.sideload.preview.upload_cover")
            } else {
                t("library.sideload.preview.upload_background")
            };
            let remove_tip = if is_cover {
                t("library.sideload.preview.remove_cover")
            } else {
                t("library.sideload.preview.remove_background")
            };
            let url_active = self.art_url_editor == Some(target);
            let find_button = Button::new(find_id)
                .debug_selector(move || find_id.into())
                .xsmall()
                .ghost()
                .icon(IconName::Search)
                .tooltip(t("library.common.find_online"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.art_url_editor = None;
                    this.find_art(kind, window, cx);
                }));
            let find_btn = match flash_seq {
                Some(seq) => find_button
                    .with_animation(
                        ElementId::NamedInteger(flash_name.into(), seq),
                        Animation::new(FIND_ONLINE_FLASH_DURATION),
                        move |btn, delta| {
                            let s = double_flash_strength(delta);
                            if s <= 0.01 {
                                return btn;
                            }
                            btn.border_color(base_border.blend(accent.opacity(s)))
                                .shadow(vec![BoxShadow {
                                    color: accent.opacity(0.45 * s),
                                    offset: point(px(0.), px(0.)),
                                    blur_radius: px(2. * s),
                                    spread_radius: px(1.5 * s),
                                    inset: false,
                                }])
                        },
                    )
                    .into_any_element(),
                None => find_button.into_any_element(),
            };
            h_flex()
                .items_center()
                .gap_0p5()
                .p_0p5()
                .rounded_md()
                .bg(scrim_bg)
                .border_1()
                .border_color(border.opacity(0.8))
                .child(
                    Button::new(browse_id)
                        .xsmall()
                        .ghost()
                        .icon(IconName::Upload)
                        .tooltip(upload_tip)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if is_cover {
                                this.browse(|d| &d.cover, false, window, cx);
                            } else {
                                this.browse(|d| &d.background, false, window, cx);
                            }
                        })),
                )
                .child(
                    Button::new(url_id)
                        .xsmall()
                        .ghost()
                        .selected(url_active)
                        .icon(IconName::Link)
                        .tooltip(t("library.sideload.preview.url_action"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.art_url_editor == Some(target) {
                                this.art_url_editor = None;
                            } else {
                                this.art_url_editor = Some(target);
                                let input = if is_cover {
                                    &this.cover
                                } else {
                                    &this.background
                                };
                                input.focus_handle(cx).focus(window, cx);
                            }
                            cx.notify();
                        })),
                )
                .child(find_btn)
                .when(has_value, |bar| {
                    bar.child(
                        Button::new(clear_id)
                            .xsmall()
                            .ghost()
                            .icon(IconName::Trash)
                            .tooltip(remove_tip)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let input = if is_cover {
                                    &this.cover
                                } else {
                                    &this.background
                                };
                                input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                                cx.notify();
                            })),
                    )
                })
        };

        let cover_card = div()
            .relative()
            .w_full()
            .h(rems(12.25))
            .overflow_hidden()
            .rounded(radius)
            .bg(muted_bg)
            .border_1()
            .border_color(if has_cover {
                border
            } else {
                border.opacity(0.85)
            })
            .when(!has_cover, |el| el.border_dashed())
            .map(|frame| match cover_img {
                Some(img) => frame.child(img.size_full().object_fit(ObjectFit::Cover)),
                None => frame.child(
                    v_flex()
                        .size_full()
                        .pb_8()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .text_color(muted)
                        .child(Icon::new(IconName::Image).large())
                        .child(
                            div()
                                .text_xs()
                                .px_2()
                                .truncate()
                                .child(t("library.sideload.preview.cover")),
                        ),
                ),
            })
            .child(div().absolute().top_2().right_2().child(art_actions(
                ArtUrlTarget::Cover,
                "browse-cover",
                "edit-cover-url",
                "find-cover",
                "clear-cover",
                has_cover,
                cx,
            )))
            .child(
                h_flex()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2p5()
                    .py_2()
                    .bg(scrim_bg)
                    .border_t_1()
                    .border_color(border.opacity(0.55))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .when(!title_empty, |d| d.font_semibold().text_color(fg))
                            .when(title_empty, |d| d.text_color(muted))
                            .truncate()
                            .child(display_title),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(primary.opacity(0.16))
                            .border_1()
                            .border_color(primary.opacity(0.45))
                            .text_xs()
                            .font_medium()
                            .text_color(active_fg)
                            .child(platform_badge),
                    ),
            );

        let banner_card = div()
            .relative()
            .w_full()
            .h(rems(5.0))
            .overflow_hidden()
            .rounded(radius)
            .bg(muted_bg)
            .border_1()
            .border_color(if has_bg { border } else { border.opacity(0.85) })
            .when(!has_bg, |el| el.border_dashed())
            .map(|frame| match bg_img {
                Some(img) => frame.child(img.size_full().object_fit(ObjectFit::Cover)),
                None => frame.child(
                    h_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .gap_1p5()
                        .text_color(muted)
                        .child(Icon::new(IconName::Image).small())
                        .child(
                            div()
                                .text_xs()
                                .truncate()
                                .child(t("library.sideload.preview.background")),
                        ),
                ),
            })
            .child(
                div()
                    .absolute()
                    .top_2()
                    .left_2()
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(scrim_bg)
                    .border_1()
                    .border_color(border.opacity(0.6))
                    .text_xs()
                    .font_medium()
                    .text_color(fg)
                    .child(t("library.sideload.preview.banner")),
            )
            .child(div().absolute().top_2().right_2().child(art_actions(
                ArtUrlTarget::Background,
                "browse-background",
                "edit-background-url",
                "find-background",
                "clear-background",
                has_bg,
                cx,
            )));

        let url_editor = self.art_url_editor.map(|target| {
            let (label, input) = match target {
                ArtUrlTarget::Cover => (t("library.common.cover_art"), &self.cover),
                ArtUrlTarget::Background => {
                    (t("library.sideload.field.background"), &self.background)
                }
            };
            v_flex()
                .id("sideload-art-url-editor")
                .w_full()
                .gap_1p5()
                .p_2()
                .rounded(radius)
                .bg(editor_bg)
                .border_1()
                .border_color(border)
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(fg)
                                .truncate()
                                .child(label),
                        )
                        .child(
                            Button::new("sideload-art-url-done")
                                .xsmall()
                                .ghost()
                                .label(t("library.sideload.preview.done"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.art_url_editor = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(Input::new(input).small())
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("library.sideload.art_hint")),
                )
        });

        let fetch_label = if has_cover || has_bg {
            t("library.sideload.fetch_art_refetch")
        } else {
            t("library.sideload.fetch_art_auto")
        };

        v_flex()
            .id("sideload-panel-artwork")
            .debug_selector(|| "sideload-panel-artwork".into())
            .w_full()
            .gap_2p5()
            .p_3()
            .rounded(radius_lg)
            .bg(card_bg)
            .border_1()
            .border_color(border.opacity(0.75))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .truncate()
                            .child(t("library.sideload.preview.title")),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_1p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(status_bg)
                            .text_xs()
                            .font_medium()
                            .text_color(status_fg)
                            .child(status_label),
                    ),
            )
            .child(cover_card)
            .child(banner_card)
            .children(url_editor)
            .child(
                Button::new("sideload-fetch-art")
                    .debug_selector(|| "sideload-fetch-art".into())
                    .w_full()
                    .outline()
                    .icon(IconName::Sparkles)
                    .label(fetch_label)
                    .tooltip(t("library.sideload.fetch_art_tooltip"))
                    .loading(fetching_art)
                    .disabled(fetching_art || title_empty)
                    .on_click(cx.listener(|this, _, window, cx| this.fetch_art(window, cx))),
            )
            .into_any_element()
    }

    #[cfg(test)]
    pub(crate) fn toggle_more_for_test(&mut self, open: bool, cx: &mut Context<Self>) {
        self.more = open;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn toggle_compat_for_test(&mut self, open: bool, cx: &mut Context<Self>) {
        self.compat_expanded = open;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_env_vars_for_test(
        &mut self,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = value.to_string();
        self.env_vars
            .update(cx, |s, cx| s.set_value(value, window, cx));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn find_online_flash_for_test(&self) -> Option<u64> {
        self.find_online_flash
    }

    #[cfg(test)]
    pub(crate) fn picker_for_test(&self) -> Option<Entity<ArtPicker>> {
        self.picker.clone()
    }
}

impl Render for SideloadDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(picker) = &self.picker {
            return v_flex().id("sideload-art").child(picker.clone());
        }
        let rom_system = self.rom_system(cx).filter(|_| self.editing.is_none());
        let hints = self.render_hints(rom_system, cx);
        let browser = self.platform == SideloadPlatform::Browser;
        let windows = self.platform == SideloadPlatform::Windows;
        let installer_busy = self.installer.is_busy();
        let installer_panel = windows.then(|| self.render_installer_state(cx)).flatten();
        let platform = self.platform;
        let compat_card = self
            .wine
            .clone()
            .filter(|_| windows)
            .map(|wine| self.render_compatibility_card(wine, cx));
        let launch_card = self.render_launch_details_card(cx);
        let artwork_panel = self.render_artwork_panel(window, cx);
        let split = visible_size(window).width >= window.rem_size() * 48.;

        let theme = cx.theme();
        let primary = theme.primary;
        let active_fg = active_accent(cx);
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let rail_bg = theme.secondary.opacity(0.45);
        let hover_bg = theme.secondary.opacity(0.85);
        let border = theme.border;
        let radius = theme.radius;

        let platform_selector = h_flex()
            .id("sideload-platform")
            .p_0p5()
            .gap_1()
            .rounded(radius)
            .bg(rail_bg)
            .border_1()
            .border_color(border)
            .children(PLATFORMS.iter().enumerate().map(|(ix, &p)| {
                let selected = platform == p;
                h_flex()
                    .id(SharedString::from(format!("platform-{ix}")))
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .text_xs()
                    .when(selected, |el| {
                        el.bg(primary.opacity(0.18))
                            .border_color(primary)
                            .text_color(active_fg)
                            .font_semibold()
                    })
                    .when(!selected, |el| {
                        el.border_color(transparent_black())
                            .text_color(muted)
                            .hover(move |s| s.bg(hover_bg).text_color(fg))
                    })
                    .child(Icon::new(platform_icon(p)).xsmall().flex_shrink_0())
                    .child(div().min_w_0().truncate().child(platform_label(p)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.platform != p {
                            this.platform = p;
                            this.error = None;
                            let placeholder = env_placeholder(p);
                            this.env_vars
                                .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
                            cx.notify();
                        }
                    }))
            }));

        let left_column = v_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(
                v_form()
                    .child(
                        field()
                            .label(t("library.sideload.field.title"))
                            .child(Input::new(&self.title)),
                    )
                    .child(
                        field()
                            .label(t("library.sideload.field.platform"))
                            .when(browser, |f| f.description(t("library.sideload.web_hint")))
                            .child(platform_selector),
                    )
                    .when(!browser, |form| {
                        let exec_header = h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(fg)
                                    .child(t("library.sideload.field.executable")),
                            )
                            .when(windows, |row| {
                                row.child(
                                    Button::new("run-installer")
                                        .xsmall()
                                        .ghost()
                                        .text_color(active_fg)
                                        .icon(IconName::PackageOpen)
                                        .label(t("library.sideload.need_installer"))
                                        .tooltip(t("library.sideload.run_installer_tooltip"))
                                        .loading(installer_busy)
                                        .disabled(installer_busy)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.run_installer(window, cx)
                                        })),
                                )
                            });
                        form.child(
                            field()
                                .label_indent(false)
                                .description(match platform {
                                    SideloadPlatform::Windows => {
                                        t("library.sideload.executable_hint.windows")
                                    }
                                    _ => t("library.sideload.executable_hint.native"),
                                })
                                .child(v_flex().w_full().gap_1p5().child(exec_header).child(
                                    self.path_row(
                                        "browse-executable",
                                        |this| &this.executable,
                                        false,
                                        cx,
                                    ),
                                )),
                        )
                        .when_some(installer_panel, |form, panel| {
                            form.child(field().label_indent(false).child(panel))
                        })
                    })
                    .when(browser, |form| {
                        form.child(
                            field()
                                .label(t("library.sideload.field.address"))
                                .child(Input::new(&self.url)),
                        )
                    }),
            )
            .children(compat_card)
            .child(launch_card);

        let body = if split {
            h_flex()
                .w_full()
                .items_start()
                .gap_4()
                .child(left_column)
                .child(div().w(rems(17.5)).flex_shrink_0().child(artwork_panel))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_4()
                .child(left_column)
                .child(artwork_panel)
                .into_any_element()
        };

        v_flex()
            .id("sideload-form")
            .gap_3p5()
            .children(hints)
            .child(body)
    }
}
