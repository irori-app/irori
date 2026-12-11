//! Dialog footer and entry points for opening the add/edit sideload app dialog.

use std::cell::Cell;
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::{GameId, GameInfo};
use irori_sideload::{SideloadApp, SideloadPlatform};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible, visible_size};

use crate::dialogs::dialog_width;

use super::SideloadDialog;
use super::helpers::title_from_executable;

/// The dialog's footer: the error, readiness hint, Cancel and Add (or Save),
/// outside the scrolling form so they never move out of sight.
pub struct SideloadFooter {
    dialog: Entity<SideloadDialog>,
    _observe: Subscription,
}

impl SideloadFooter {
    fn new(dialog: Entity<SideloadDialog>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&dialog, |_, _, cx| cx.notify());
        Self {
            dialog,
            _observe: observe,
        }
    }
}

impl Render for SideloadFooter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.dialog.read(cx);
        if state.picker.is_some() || state.fetcher.is_some() {
            return v_flex().id("sideload-footer");
        }
        let adding = state.editing.is_none();
        let browser = !state.emulated && state.platform == SideloadPlatform::Browser;
        let saving = state.saving;
        let error = state.error.clone();
        let (hint, ready) = state.readiness_hint(cx);
        let dialog = self.dialog.clone();

        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let ready_fg = legible(theme.success, &[theme.background], TEXT_CONTRAST, cx);

        let submit_label = if !adding {
            t("library.common.save")
        } else if browser {
            t("library.sideload.add_web_app")
        } else {
            t("library.sideload.add_game")
        };

        v_flex()
            .id("sideload-footer")
            .w_full()
            .gap_3()
            .when_some(error, |this, e| {
                this.child(Alert::error("sideload-error", e))
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .text_color(if ready { ready_fg } else { muted })
                            .when(ready, |row| {
                                row.child(Icon::new(IconName::Check).xsmall().flex_shrink_0())
                            })
                            .child(div().min_w_0().truncate().child(hint)),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_2()
                            .child(
                                Button::new("sideload-cancel")
                                    .outline()
                                    .rounded_full()
                                    .label(t("library.common.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("sideload-save")
                                    .primary()
                                    .rounded_full()
                                    .icon(if adding {
                                        IconName::Plus
                                    } else {
                                        IconName::Check
                                    })
                                    .label(submit_label)
                                    .loading(saving)
                                    .disabled(saving)
                                    .on_click(move |_, window, cx| {
                                        dialog.update(cx, |d, cx| d.save(window, cx));
                                    }),
                            ),
                    ),
            )
    }
}

/// Where a new app called `title` gets its prefix by default.
pub(super) fn new_app_prefix(title: &str, cx: &App) -> PathBuf {
    let game = irori_core::GameInfo {
        title: title.to_string(),
        ..Default::default()
    };
    irori_runtime::default_prefix(&backend(cx).settings.app(), &game)
}

/// Error line for an installer that could not be started.
pub(super) fn installer_error(error: &anyhow::Error) -> SharedString {
    t_args(
        "library.sideload.error.installer",
        &[("error", &format!("{error:#}"))],
    )
}

fn open(editing: Option<String>, prefill: Option<SideloadApp>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        cx.on_release(|this: &mut SideloadDialog, cx| this.discard_provisional(cx))
            .detach();
        SideloadDialog::with_app(editing, prefill, window, cx)
    });
    show(view, window, cx);
}

fn show(view: Entity<SideloadDialog>, window: &mut Window, cx: &mut App) {
    let footer = cx.new(|cx| SideloadFooter::new(view.clone(), cx));
    let visible_w = visible_size(window).width;
    let max_w = (visible_w - window.rem_size() * 3.).max(dialog_width(window, 26.));
    let width = dialog_width(window, 52.).min(max_w);
    let focus = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if focus.replace(false) {
            let input = view.read(cx).title.clone();
            input.focus_handle(cx).focus(window, cx);
        }
        let title = view.read(cx).dialog_title(cx);
        dialog
            .title(title)
            .w(width)
            .child(view.clone())
            .footer(footer.clone())
    });
}

/// Open the "Add game" dialog for an app that is not from a store.
pub fn open_add_game_dialog(window: &mut Window, cx: &mut App) {
    open(None, None, window, cx);
}

/// Open the "Add game" dialog directly on the `Emulator` tab with `system_id`
/// pre-selected.
pub fn open_add_emulated_game_dialog(system_id: String, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        cx.on_release(|this: &mut SideloadDialog, cx| this.discard_provisional(cx))
            .detach();
        let mut dialog = SideloadDialog::with_app(None, None, window, cx);
        if crate::emulation_store(cx).is_some() {
            dialog.emulated = true;
            dialog
                .rom_system_select
                .update(cx, |s, cx| s.set_selected_value(&system_id, window, cx));
        }
        dialog
    });
    show(view, window, cx);
}

/// Open the "Add game" dialog pre-filled for a downloaded file or folder.
pub fn open_sideload_dialog_for_path(path: PathBuf, window: &mut Window, cx: &mut App) {
    let found = irori_ui::backend(cx).spawn_blocking({
        let path = path.clone();
        move || {
            let is_dir = path.is_dir();
            let game = irori_sideload::scan::scan_extracted_game(&path)
                .or_else(|| irori_sideload::scan::game_of_file(&path));
            (is_dir, game)
        }
    });
    let task = irori_ui::run(cx, async move { Ok(found.await?) });
    window
        .spawn(cx, async move |cx| {
            let (is_dir, found) = task.await.ok().unwrap_or((false, None));
            let _ = cx.update(|window, cx| {
                let prefill = match found {
                    Some(game) => dropped_app(&path, Some(game)),
                    None if is_dir => SideloadApp {
                        title: title_from_executable(&path).unwrap_or_default(),
                        install_folder: Some(path),
                        ..Default::default()
                    },
                    None => dropped_app(&path, None),
                };
                open(None, Some(prefill), window, cx);
            });
        })
        .detach();
}

/// Open the "Add game" dialog filled in for a file dropped on the library:
/// the game it starts when it is a program, desktop entry, shortcut or app
/// bundle, else just the file (a ROM, which the dialog offers to the ROM
/// library).
pub(crate) fn open_add_dropped_file_dialog(file: PathBuf, window: &mut Window, cx: &mut App) {
    let found = irori_ui::backend(cx).spawn_blocking({
        let file = file.clone();
        move || irori_sideload::scan::game_of_file(&file)
    });
    let task = irori_ui::run(cx, async move { Ok(found.await?) });
    window
        .spawn(cx, async move |cx| {
            let found = task.await.ok().flatten();
            let _ = cx.update(|window, cx| {
                open(None, Some(dropped_app(&file, found)), window, cx);
            });
        })
        .detach();
}

/// The new app a dropped file fills the form with.
pub(super) fn dropped_app(
    file: &Path,
    found: Option<irori_sideload::scan::FoundGame>,
) -> SideloadApp {
    match found {
        Some(game) => SideloadApp {
            cover_art: game
                .icon
                .as_ref()
                .filter(|p| crate::dialogs::is_picture(p))
                .map(|p| p.display().to_string()),
            title: game.title,
            executable: Some(game.executable),
            platform: game.platform,
            install_folder: game.install_folder,
            launcher_args: game.args,
            ..Default::default()
        },
        None => SideloadApp {
            title: title_from_executable(file).unwrap_or_default(),
            executable: Some(file.to_path_buf()),
            ..Default::default()
        },
    }
}

/// Open the "Add game" dialog filled in from a ROM library entry, to play
/// its file as a PC game instead (a Windows or native program the scan took
/// for a ROM). Saving moves what the user keeps about the entry (favourite,
/// categories, playtime, title and art, status, rating, notes) to the new
/// app and takes the entry out of the ROM library; the file stays.
pub fn open_play_as_pc_game_dialog(id: &GameId, window: &mut Window, cx: &mut App) {
    let Some(game) = backend(cx).game(id) else {
        return;
    };
    let prefill = rom_as_app(&game);
    let rom = id.clone();
    let view = cx.new(|cx| {
        cx.on_release(|this: &mut SideloadDialog, cx| this.discard_provisional(cx))
            .detach();
        let mut dialog = SideloadDialog::with_app(None, Some(prefill), window, cx);
        dialog.replaces = Some(rom);
        dialog.emulated = false;
        dialog.rom_auto_switched = None;
        dialog._detect_rom_task = None;
        dialog
    });
    show(view, window, cx);
}

/// The app a ROM entry becomes: its file as the program, Windows for a
/// Windows program and this system's own otherwise, its title and art.
pub(super) fn rom_as_app(game: &GameInfo) -> SideloadApp {
    let file = game
        .install
        .as_ref()
        .map(|i| i.executable.trim())
        .filter(|e| !e.is_empty())
        .map(PathBuf::from)
        .or_else(|| game.install_path());
    let windows = file.as_deref().is_some_and(|f| {
        f.extension().is_some_and(|e| {
            ["exe", "bat", "cmd", "msi", "lnk"]
                .iter()
                .any(|w| e.eq_ignore_ascii_case(w))
        })
    });
    let platform = match irori_core::HostPlatform::current() {
        _ if windows => SideloadPlatform::Windows,
        irori_core::HostPlatform::Mac => SideloadPlatform::Mac,
        irori_core::HostPlatform::Windows => SideloadPlatform::Windows,
        irori_core::HostPlatform::Linux => SideloadPlatform::Linux,
    };
    SideloadApp {
        title: game.title.clone(),
        executable: file,
        platform,
        cover_art: game.art_cover.clone(),
        background_art: game.art_background.clone(),
        ..Default::default()
    }
}

/// Open the edit dialog of a manually added app.
pub(crate) fn open_edit_app_dialog(app_name: String, window: &mut Window, cx: &mut App) {
    open(Some(app_name), None, window, cx);
}
