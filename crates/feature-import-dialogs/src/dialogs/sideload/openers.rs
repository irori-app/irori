//! Dialog footer and entry points for opening the add/edit sideload app dialog.

use std::cell::Cell;
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::{GameId, GameInfo};
use irori_ui::backend;
use irori_ui::components::clamped_modal_width;
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::sideload::{FoundGame, SideloadApp, SideloadPlatform};
use irori_ui::theme::UiColors;

use crate::dialogs::{CapsuleBtnExt as _, outline_btn, primary_btn};

use super::SideloadDialog;
use super::helpers::{danger_banner, title_from_executable};

pub struct SideloadFooter {
    dialog: Entity<SideloadDialog>,
    _observe: Subscription,
}

impl Render for SideloadFooter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.dialog.read(cx);
        if state.picker.is_some() {
            let cancel = self.dialog.clone();
            let apply = self.dialog.clone();
            return v_flex().id("sideload-footer").child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .child(outline_btn(
                        "art-cancel",
                        t("library.common.cancel"),
                        move |_, w, cx| cancel.update(cx, |d, cx| d.finish_art(false, w, cx)),
                    ))
                    .child(
                        primary_btn(
                            "art-apply",
                            t("library.sideload.apply_media"),
                            move |_, w, cx| apply.update(cx, |d, cx| d.finish_art(true, w, cx)),
                        )
                        .with_debug("art-apply")
                        .with_icon(IconName::Check),
                    ),
            );
        }
        if state.s.fetcher.is_some() {
            return v_flex().id("sideload-footer");
        }
        let (adding, saving, error) =
            (state.editing.is_none(), state.s.saving, state.error.clone());
        let browser = !state.s.emulated && state.platform == SideloadPlatform::Browser;
        let desktop_apps = state.s.desktop_apps_mode;
        let desktop_selected = if desktop_apps {
            state.desktop_apps_selected_count(cx)
        } else {
            0
        };
        let (hint, ready) = state.readiness_hint(cx);
        let (dialog, c) = (self.dialog.clone(), UiColors::of(cx));
        let submit_label = if !adding {
            t("library.common.save")
        } else if desktop_apps {
            if desktop_selected == 1 {
                t("library.sideload.desktop_apps.add_one")
            } else if desktop_selected > 1 {
                t_args(
                    "library.sideload.desktop_apps.add_other",
                    &[("count", &desktop_selected.to_string())],
                )
            } else {
                t("library.sideload.add_game")
            }
        } else if browser {
            t("library.sideload.add_web_app")
        } else {
            t("library.sideload.add_game")
        };
        let status = h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .text_xs()
            .text_color(if ready { c.success_fg } else { c.muted })
            .when(ready, |r| {
                r.child(Icon::new(IconName::Check).xsmall().flex_shrink_0())
            })
            .child(div().min_w_0().truncate().child(hint));
        let cancel = outline_btn("sideload-cancel", t("library.common.cancel"), |_, w, cx| {
            w.close_dialog(cx)
        });
        let save = primary_btn("sideload-save", submit_label, move |_, w, cx| {
            dialog.update(cx, |d, cx| d.save(w, cx));
        })
        .with_icon(if adding {
            IconName::Plus
        } else {
            IconName::Check
        })
        .with_loading(saving)
        .with_disabled(saving || (desktop_apps && desktop_selected == 0));

        v_flex()
            .id("sideload-footer")
            .w_full()
            .gap_3()
            .when_some(error, |this, e| {
                this.child(danger_banner("sideload-error", e, cx))
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .child(status)
                    .child(h_flex().flex_shrink_0().gap_2().child(cancel).child(save)),
            )
    }
}

pub(super) fn new_app_prefix(title: &str, cx: &App) -> PathBuf {
    let game = GameInfo {
        title: title.to_string(),
        ..Default::default()
    };
    irori_runtime::default_prefix(&backend(cx).settings.app(), &game)
}

pub(super) fn detected_non_shared_prefix(path: &std::path::Path, cx: &App) -> Option<PathBuf> {
    let detected = irori_runtime::enclosing_wine_prefix(path)?;
    let shared = irori_runtime::shared_default_prefix(&backend(cx).settings.app());
    (shared.as_deref() != Some(detected.as_path())).then_some(detected)
}

pub(super) fn installer_error(error: &anyhow::Error) -> SharedString {
    t_args(
        "library.sideload.error.installer",
        &[("error", &format!("{error:#}"))],
    )
}

pub(super) fn make_footer(view: &Entity<SideloadDialog>, cx: &mut App) -> Entity<SideloadFooter> {
    cx.new(|cx| SideloadFooter {
        _observe: cx.observe(view, |_, _, cx| cx.notify()),
        dialog: view.clone(),
    })
}

fn open_with(
    init: impl FnOnce(&mut Window, &mut Context<SideloadDialog>) -> SideloadDialog,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| {
        cx.on_release(|this: &mut SideloadDialog, cx| this.discard_provisional(cx))
            .detach();
        init(window, cx)
    });
    let footer = make_footer(&view, cx);
    let base_rem = if cfg!(target_os = "linux") { 56. } else { 52. };
    let (width, focus) = (clamped_modal_width(base_rem, window), Cell::new(true));
    irori_ui::components::open_dialog(window, cx, move |dialog, window, cx| {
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

fn open(editing: Option<String>, prefill: Option<SideloadApp>, window: &mut Window, cx: &mut App) {
    open_with(
        |w, cx| SideloadDialog::with_app(editing, prefill, w, cx),
        window,
        cx,
    );
}

pub fn open_add_game_dialog(window: &mut Window, cx: &mut App) {
    open(None, None, window, cx);
}

/// Open the add-game dialog pre-targeted at an existing Wine/Proton prefix.
///
/// Pre-fills `winePrefix` (leaving `wineVersion` inherited from the prefix
/// unless changed by the user) and pre-sets the "Prefix tool" toggle to
/// `as_tool`.
pub fn open_add_game_in_prefix_dialog(
    prefix: PathBuf,
    _wine: Option<irori_settings_schema::settings::WineInstallation>,
    as_tool: bool,
    window: &mut Window,
    cx: &mut App,
) {
    open_with(
        |w, cx| {
            let prefill = SideloadApp {
                platform: SideloadPlatform::Windows,
                ..Default::default()
            };
            let mut dialog = SideloadDialog::with_app(None, Some(prefill), w, cx);
            dialog.s.preset_prefix = Some(prefix.clone());
            dialog.s.is_prefix_tool = as_tool;
            dialog.compat_expanded = true;
            if let Some(wine_choice) = &dialog.wine {
                wine_choice.update(cx, |choice, cx| choice.set_prefix(&prefix, w, cx));
            }
            dialog
        },
        window,
        cx,
    );
}

pub fn open_add_emulated_game_dialog(system_id: String, window: &mut Window, cx: &mut App) {
    open_with(
        |w, cx| {
            let mut dialog = SideloadDialog::with_app(None, None, w, cx);
            if crate::emulation_store(cx).is_some() {
                dialog.s.emulated = true;
                dialog
                    .rom_system_select
                    .update(cx, |s, cx| s.set_selected_value(&system_id, w, cx));
            }
            dialog
        },
        window,
        cx,
    );
}

fn open_scanned_path(
    path: PathBuf,
    scan: impl FnOnce(PathBuf) -> SideloadApp + Send + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let found = backend(cx).spawn_blocking(move || scan(path));
    let task = irori_ui::run(cx, async move { Ok(found.await?) });
    window
        .spawn(cx, async move |cx| {
            if let Ok(prefill) = task.await {
                let _ = cx.update(|w, cx| open(None, Some(prefill), w, cx));
            }
        })
        .detach();
}

pub fn open_sideload_dialog_for_path(path: PathBuf, window: &mut Window, cx: &mut App) {
    let sideload = crate::sideload_store(cx);
    open_scanned_path(
        path,
        move |p| {
            let found = sideload
                .as_ref()
                .and_then(|s| s.scan_extracted_game(&p).or_else(|| s.game_of_file(&p)));
            match found {
                Some(game) => dropped_app(&p, Some(game)),
                None if p.is_dir() => SideloadApp {
                    title: title_from_executable(&p).unwrap_or_default(),
                    install_folder: Some(p),
                    ..Default::default()
                },
                None => dropped_app(&p, None),
            }
        },
        window,
        cx,
    );
}

pub fn open_add_dropped_file_dialog(file: PathBuf, window: &mut Window, cx: &mut App) {
    let sideload = crate::sideload_store(cx);
    open_scanned_path(
        file,
        move |f| dropped_app(&f, sideload.as_ref().and_then(|s| s.game_of_file(&f))),
        window,
        cx,
    );
}

pub(super) fn dropped_app(file: &Path, found: Option<FoundGame>) -> SideloadApp {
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

pub fn open_play_as_pc_game_dialog(id: &GameId, window: &mut Window, cx: &mut App) {
    let Some(game) = backend(cx).game(id) else {
        return;
    };
    let (prefill, rom) = (rom_as_app(&game), id.clone());
    open_with(
        |w, cx| {
            let mut dialog = SideloadDialog::with_app(None, Some(prefill), w, cx);
            (
                dialog.s.replaces,
                dialog.s.emulated,
                dialog.s.rom_auto_switched,
                dialog.s._detect_rom_task,
            ) = (Some(rom), false, None, None);
            dialog
        },
        window,
        cx,
    );
}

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

pub fn open_edit_app_dialog(app_name: String, window: &mut Window, cx: &mut App) {
    open(Some(app_name), None, window, cx);
}
