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
//! installer as its program) so it has settings and a prefix; renaming the
//! app later keeps that prefix through `StoredApp::prefix_name`. If the
//! dialog is closed without saving, that provisional entry is removed.
//!
//! The form keeps the core setup on the left (title, platform, executable or
//! address, collapsible Compatibility for Windows games, and collapsible Launch
//! & details with launch arguments, environment variables, and metadata) paired
//! with a live Library preview panel on the right for cover/banner art, and
//! Add stays in the dialog's footer.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::form::{field, v_form};
use gpui_kit::component::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, ExternalPaths, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, rems, transparent_black,
};
use irori_core::{GameId, GameMode, Runner, Store as _};
use irori_engines::Host;
use irori_engines::bios::{FileState, SystemBios, SystemState};
use irori_extras::shortcuts::{self, ShortcutTargets};
use irori_services::EngineStatus;
use irori_sideload::{SideloadApp, SideloadPlatform};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, visible_size};
use irori_ui::wine_choice::{WineChoice, WineSetup};

use super::steamgrid::ArtPicker;
use super::{optional_text, text};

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
mod helpers;
mod installer;
mod openers;
mod paths;
mod sections;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use helpers::InstallerRun;
use helpers::{
    ArtUrlTarget, InstallerState, active_accent, env_placeholder, platform_icon, platform_label,
};
pub use helpers::{SaveMode, save_mode};
pub(crate) use helpers::{format_env_vars, parse_env_vars};
pub(crate) use openers::{open_add_dropped_file_dialog, open_edit_app_dialog};
pub use openers::{
    open_add_emulated_game_dialog, open_add_game_dialog, open_play_as_pc_game_dialog,
    open_sideload_dialog_for_path,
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
    /// Whether adding a console/retro game through `EmulationStore` instead of
    /// a PC/Web sideload app.
    emulated: bool,
    /// Chosen emulated system id in `Emulator` mode (all 31 catalog systems).
    rom_system_select: Entity<sections::RomSystemSelect>,
    /// System name shown in the info banner when a picked ROM auto-switched
    /// the dialog into `Emulator` mode.
    rom_auto_switched: Option<SharedString>,
    /// Per-system BIOS readiness loaded from configured BIOS folders.
    bios: HashMap<String, SystemBios>,
    /// Installed emulator statuses so Emulator mode shows live readiness.
    engine_statuses: Vec<EngineStatus>,
    /// Background detection of a picked file or folder's emulated system.
    _detect_rom_task: Option<Task<()>>,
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
                        let prefix = openers::new_app_prefix(&existing.title, cx);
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

        let rom_system_select = cx.new(|cx| {
            SelectState::new(sections::rom_system_items(), None, window, cx).searchable(true)
        });
        let art = irori_ui::art::art_store(cx);
        let mut subscriptions = vec![
            cx.observe(&art, |_, _, cx| cx.notify()),
            cx.observe(&rom_system_select, |_, _, cx| cx.notify()),
        ];
        if let Some(wine) = &wine {
            subscriptions.push(cx.observe(wine, |_, _, cx| cx.notify()));
        }
        // A new app's prefix is named after it until an installer creates one.
        if editing.is_none()
            && let Some(wine) = &wine
        {
            let wine = wine.clone();
            subscriptions.push(cx.subscribe_in(&title, window, move |this, st, ev, w, cx| {
                this.sync_new_app_prefix(st, ev, &wine, w, cx);
            }));
        }
        for state in [&title, &url, &env_vars] {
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
        subscriptions.push(
            cx.subscribe_in(
                &executable,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::Change => {
                        this.error = None;
                        this.schedule_rom_detection(window, cx);
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.save(window, cx),
                    _ => {}
                },
            ),
        );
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

        let mut this = Self {
            platform: initial_platform,
            emulated: false,
            rom_system_select,
            rom_auto_switched: None,
            bios: HashMap::new(),
            engine_statuses: Vec::new(),
            _detect_rom_task: None,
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
        };
        if this.editing.is_none() && crate::emulation_store(cx).is_some() {
            this.load_bios(window, cx);
        }
        if this.editing.is_none() && !text(&this.executable, cx).is_empty() {
            this.schedule_rom_detection(window, cx);
        }
        this
    }

    fn load_bios(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let (bios, engines) = futures::join!(b.bios_statuses(), b.engine_statuses());
            Ok((bios, engines))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((bios, engines)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.bios = bios.into_iter().map(|s| (s.system.clone(), s)).collect();
                this.engine_statuses = engines;
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_bios_files(&mut self, system_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("library.sideload.bios.add_file")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let _ = this.update_in(cx, |_, window, cx| {
                let b = backend(cx);
                let task = irori_ui::run(cx, async move {
                    b.import_system_bios_files(system_id, paths).await
                });
                cx.spawn_in(window, async move |this, cx| match task.await {
                    Ok(_) => {
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.load_bios(window, cx);
                            cx.notify();
                        });
                    }
                    Err(e) => {
                        let _ = this.update_in(cx, |this, _, cx| {
                            this.error = Some(format!("{e:#}").into());
                            cx.notify();
                        });
                    }
                })
                .detach();
            });
        })
        .detach();
    }

    fn handle_bios_drop(
        &mut self,
        system_id: String,
        dropped: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if dropped.is_empty() {
            return;
        }
        let b = backend(cx);
        let task = if dropped.len() == 1 && dropped[0].is_dir() {
            let dir = dropped[0].clone();
            irori_ui::run(
                cx,
                async move { b.set_system_bios_folder(system_id, dir).await },
            )
        } else {
            let files: Vec<PathBuf> = dropped.iter().filter(|p| p.is_file()).cloned().collect();
            if files.is_empty() {
                return;
            }
            irori_ui::run(cx, async move {
                b.import_system_bios_files(system_id, files).await
            })
        };
        cx.spawn_in(window, async move |this, cx| match task.await {
            Ok(_) => {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.load_bios(window, cx);
                    cx.notify();
                });
            }
            Err(e) => {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.error = Some(format!("{e:#}").into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn clear_bios_folder(
        &mut self,
        system_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let task = irori_ui::run(
            cx,
            async move { b.clear_system_bios_folder(&system_id).await },
        );
        cx.spawn_in(window, async move |this, cx| match task.await {
            Ok(_) => {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.load_bios(window, cx);
                    cx.notify();
                });
            }
            Err(e) => {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.error = Some(format!("{e:#}").into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn pick_bios_folder(&mut self, system_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = super::pick_path(true, t("library.sideload.bios.choose"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = prompt.await else { return };
            let _ = this.update_in(cx, |_, window, cx| {
                let b = backend(cx);
                let task = irori_ui::run(cx, async move {
                    b.set_system_bios_folder(system_id, path).await
                });
                cx.spawn_in(window, async move |this, cx| match task.await {
                    Ok(_) => {
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.load_bios(window, cx);
                            cx.notify();
                        });
                    }
                    Err(e) => {
                        let _ = this.update_in(cx, |this, _, cx| {
                            this.error = Some(format!("{e:#}").into());
                            cx.notify();
                        });
                    }
                })
                .detach();
            });
        })
        .detach();
    }

    fn render_bios_row(
        &self,
        sys: &'static irori_engines::System,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let hairline = irori_ui::surface::hairline_color(cx);
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let success = theme.success;
        let warning = theme.warning;
        let card_bg = theme.secondary.opacity(0.35);

        let primary = theme.primary;
        let drop_bg = theme.drop_target;
        let app = backend(cx).settings.app();
        let own_folder = app
            .system_bios_folders
            .get(&sys.id)
            .filter(|s| !s.trim().is_empty())
            .cloned();
        let has_own_folder = own_folder.is_some();
        let bios_folder = own_folder.unwrap_or_else(|| app.bios_folder.clone());
        let has_folder = !bios_folder.trim().is_empty();
        let bios_path = PathBuf::from(&bios_folder);
        let sys_id_for_pick = sys.id.clone();
        let sys_id_for_files = sys.id.clone();
        let sys_id_for_drop = sys.id.clone();
        let sys_id_for_clear = sys.id.clone();

        let format_files = |status: &SystemBios, state: FileState| -> String {
            status
                .files
                .iter()
                .filter(|f| f.state == state)
                .take(3)
                .map(|f| match &f.region {
                    Some(r) => format!("{} ({r})", f.name),
                    None => f.name.clone(),
                })
                .collect::<Vec<_>>()
                .join(", ")
        };

        let (icon, status_color, status_text) = match self.bios.get(&sys.id) {
            Some(status) => match status.state {
                SystemState::Ready => (
                    IconName::CircleCheck,
                    success,
                    t("library.sideload.bios.ready"),
                ),
                SystemState::Missing => (
                    IconName::TriangleAlert,
                    warning,
                    t_args(
                        "library.sideload.bios.missing",
                        &[("files", &format_files(status, FileState::Missing))],
                    ),
                ),
                SystemState::Unrecognized => (
                    IconName::TriangleAlert,
                    warning,
                    t_args(
                        "library.sideload.bios.unrecognized",
                        &[("files", &format_files(status, FileState::Unrecognized))],
                    ),
                ),
                SystemState::Optional => (
                    IconName::Info,
                    muted,
                    t_args(
                        "library.sideload.bios.optional",
                        &[("files", &format_files(status, FileState::Missing))],
                    ),
                ),
            },
            None => {
                let names: String = sys
                    .bios
                    .files
                    .iter()
                    .take(3)
                    .map(|f| f.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                (
                    IconName::Cpu,
                    muted,
                    t_args("library.sideload.bios.checking", &[("files", &names)]),
                )
            }
        };

        let folder_line: SharedString = if has_folder {
            bios_folder.into()
        } else {
            t("library.sideload.bios.not_chosen")
        };

        h_flex()
            .id("sideload-bios-card")
            .w_full()
            .px_3()
            .py_2()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded(rems(0.75))
            .bg(card_bg)
            .border_1()
            .border_color(if status_color == warning {
                warning.opacity(0.45)
            } else {
                hairline
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.border_color(primary).bg(drop_bg)
            })
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.handle_bios_drop(sys_id_for_drop.clone(), paths.paths(), window, cx)
            }))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .min_w_0()
                            .child(
                                Icon::new(icon)
                                    .xsmall()
                                    .text_color(status_color)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(if status_color == muted {
                                        fg
                                    } else {
                                        status_color
                                    })
                                    .truncate()
                                    .child(status_text),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(folder_line),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1p5()
                    .items_center()
                    .when(has_folder, |row| {
                        row.child(
                            Button::new("sideload-open-bios-folder")
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(IconName::ExternalLink)
                                .tooltip(t("library.sideload.bios.open_folder"))
                                .on_click(move |_, _, cx| cx.reveal_path(&bios_path)),
                        )
                    })
                    .when(has_own_folder, |row| {
                        row.child(
                            Button::new("sideload-clear-bios-folder")
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(IconName::X)
                                .tooltip(t("library.sideload.bios.clear_folder"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.clear_bios_folder(sys_id_for_clear.clone(), window, cx)
                                })),
                        )
                    })
                    .child(
                        Button::new("sideload-add-bios-file")
                            .outline()
                            .xsmall()
                            .icon(IconName::File)
                            .label(t("library.sideload.bios.add_file"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.pick_bios_files(sys_id_for_files.clone(), window, cx)
                            })),
                    )
                    .child(
                        Button::new("sideload-choose-bios")
                            .outline()
                            .xsmall()
                            .icon(IconName::FolderOpen)
                            .label(t("library.sideload.bios.choose"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.pick_bios_folder(sys_id_for_pick.clone(), window, cx)
                            })),
                    ),
            )
            .into_any_element()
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
        if self.emulated {
            self.add_as_rom(window, cx);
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
    pub(crate) fn error_for_test(&self) -> Option<&str> {
        self.error.as_deref()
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
        let emulated = self.emulated;
        let can_emulate = self.editing.is_none()
            && self.replaces.is_none()
            && crate::emulation_store(cx).is_some();
        let hints = self.render_hints(cx);
        let browser = !emulated && self.platform == SideloadPlatform::Browser;
        let windows = !emulated && self.platform == SideloadPlatform::Windows;
        let installer_busy = self.installer.is_busy();
        let installer_panel = windows.then(|| self.render_installer_state(cx)).flatten();
        let platform = self.platform;
        let compat_card = self
            .wine
            .clone()
            .filter(|_| windows)
            .map(|wine| self.render_compatibility_card(wine, cx));
        let launch_card = (!emulated).then(|| self.render_launch_details_card(cx));
        let artwork_panel = self.render_artwork_panel(window, cx);
        let split = visible_size(window).width >= window.rem_size() * 48.;

        let hairline = irori_ui::surface::hairline_color(cx);
        let active_fg = active_accent(cx);
        let theme = cx.theme();
        let primary = theme.primary;
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let rail_bg = theme.secondary.opacity(0.42);
        let hover_bg = theme.secondary.opacity(0.85);

        let platform_selector = h_flex()
            .id("sideload-platform")
            .p_1()
            .gap_1()
            .rounded(rems(0.75))
            .bg(rail_bg)
            .border_1()
            .border_color(hairline)
            .children(PLATFORMS.iter().enumerate().map(|(ix, &p)| {
                let selected = !emulated && platform == p;
                h_flex()
                    .id(SharedString::from(format!("platform-{ix}")))
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_1()
                    .rounded(rems(0.55))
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
                        if this.emulated || this.platform != p {
                            this.emulated = false;
                            this.rom_auto_switched = None;
                            this.platform = p;
                            this.error = None;
                            let placeholder = env_placeholder(p);
                            this.env_vars
                                .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
                            cx.notify();
                        }
                    }))
            }))
            .when(can_emulate, |row| {
                row.child(
                    h_flex()
                        .id("platform-emulator")
                        .debug_selector(|| "platform-emulator".into())
                        .flex_1()
                        .min_w_0()
                        .justify_center()
                        .items_center()
                        .gap_1p5()
                        .px_2p5()
                        .py_1()
                        .rounded(rems(0.55))
                        .border_1()
                        .cursor_pointer()
                        .keyboard_focusable(cx)
                        .text_xs()
                        .when(emulated, |el| {
                            el.bg(primary.opacity(0.18))
                                .border_color(primary)
                                .text_color(active_fg)
                                .font_semibold()
                        })
                        .when(!emulated, |el| {
                            el.border_color(transparent_black())
                                .text_color(muted)
                                .hover(move |s| s.bg(hover_bg).text_color(fg))
                        })
                        .child(Icon::new(IconName::Gamepad2).xsmall().flex_shrink_0())
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(t("library.sideload.platform.emulator")),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            if !this.emulated {
                                this.emulated = true;
                                this.rom_auto_switched = None;
                                this.error = None;
                                this.schedule_rom_detection(window, cx);
                                cx.notify();
                            }
                        })),
                )
            });

        let selected_sys = emulated
            .then(|| {
                self.selected_rom_system(cx)
                    .and_then(|id| irori_engines::systems::get(&id))
            })
            .flatten();
        let selected_sys_hint = emulated.then(|| {
            selected_sys
                .and_then(|sys| {
                    let choice = if self.engine_statuses.is_empty() {
                        irori_engines::choices_for(&sys.id).into_iter().next()
                    } else {
                        backend(cx)
                            .system_engine(&sys.id, &self.engine_statuses)
                            .or_else(|| irori_engines::choices_for(&sys.id).into_iter().next())
                    }?;
                    let manifest = irori_engines::engine(&choice.engine)?;
                    let st = self
                        .engine_statuses
                        .iter()
                        .find(|s| s.manifest.id == choice.engine);
                    let ready = st.is_some_and(|s| s.plays(&choice));
                    let host = Host::current();
                    let has_fp = irori_engines::flatpak::is_available();
                    let auto_install = !ready
                        && (manifest.downloadable_on(host)
                            || manifest.installable_via_flatpak(host, has_fp)
                            || (choice.core.is_some() && st.is_some_and(|s| s.is_installed())));
                    let key = if ready {
                        "library.sideload.emulator_system_ready"
                    } else if auto_install {
                        "library.sideload.emulator_system_auto_install"
                    } else {
                        "library.sideload.emulator_system_engine"
                    };
                    Some(t_args(key, &[("engine", &manifest.name)]))
                })
                .unwrap_or_else(|| t("library.sideload.emulator_system_hint"))
        });
        let bios_row = selected_sys
            .filter(|sys| !sys.bios.files.is_empty())
            .map(|sys| self.render_bios_row(sys, cx));

        let left_column = v_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(
                v_form()
                    .child(
                        field()
                            .label(t("library.sideload.field.title"))
                            .when(emulated, |f| {
                                f.description(t("library.sideload.emulator_title_hint"))
                            })
                            .child(Input::new(&self.title)),
                    )
                    .child(
                        field()
                            .label(t("library.sideload.field.platform"))
                            .when(browser, |f| f.description(t("library.sideload.web_hint")))
                            .child(platform_selector),
                    )
                    .when(emulated, |form| {
                        form.child(
                            field()
                                .label(t("library.sideload.field.rom_file"))
                                .description(t("library.sideload.rom_file_hint"))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .child(Input::new(&self.executable)),
                                        )
                                        .child(
                                            Button::new("browse-rom-file")
                                                .outline()
                                                .icon(IconName::File)
                                                .label(t("library.sideload.browse_file"))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.browse(
                                                        |d| &d.executable,
                                                        false,
                                                        window,
                                                        cx,
                                                    )
                                                })),
                                        )
                                        .child(
                                            Button::new("browse-rom-folder")
                                                .outline()
                                                .icon(IconName::FolderOpen)
                                                .label(t("library.sideload.browse_folder"))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.browse_rom_folder(window, cx)
                                                })),
                                        ),
                                ),
                        )
                        .child(
                            field()
                                .label(t("library.sideload.field.system"))
                                .when_some(selected_sys_hint.clone(), |f, hint| f.description(hint))
                                .child(
                                    Select::new(&self.rom_system_select)
                                        .placeholder(t("library.sideload.system_placeholder")),
                                ),
                        )
                        .when_some(bios_row, |form, row| {
                            form.child(
                                field()
                                    .label(t("library.sideload.field.bios"))
                                    .description(t("library.sideload.bios.hint"))
                                    .child(row),
                            )
                        })
                    })
                    .when(!browser && !emulated, |form| {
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
            .children(launch_card);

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
