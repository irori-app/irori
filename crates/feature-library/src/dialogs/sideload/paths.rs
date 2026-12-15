//! File/folder picker rows and executable path auto-detection for `SideloadDialog`.

use std::future::Future;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{WindowExt as _, h_flex};
use gpui_kit::{Context, Entity, ParentElement as _, Styled as _, Window, div};
use irori_ui::i18n::t;
use irori_ui::wine_choice::WineChoice;

use crate::dialogs::{pick_file_in_dir, pick_path, text};

use super::SideloadDialog;
use super::helpers::{InstallerState, title_from_executable};
use super::openers::new_app_prefix;

impl SideloadDialog {
    /// Keep an untouched `install_folder` aligned when the user moves
    /// `executable` to another directory in the edit dialog.
    pub(super) fn sync_install_folder_for_executable(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.initial_install_folder.is_none() {
            return;
        }
        let current_folder = text(&self.install_folder, cx);
        if current_folder != self.last_synced_install_folder {
            return;
        }
        let raw_exe = text(&self.executable, cx);
        if raw_exe.is_empty() {
            return;
        }
        let expanded = irori_core::paths::expand_home(&raw_exe);
        if !expanded.is_absolute() || expanded.file_name().is_none() {
            return;
        }
        let next = irori_sideload::reconcile_install_folder(
            self.initial_executable.as_deref(),
            Some(&expanded),
            self.initial_install_folder.as_deref(),
            self.launch_link.is_some(),
        );
        let next_text = next
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        if next_text != current_folder {
            self.last_synced_install_folder = next_text.clone();
            self.install_folder
                .update(cx, |s, cx| s.set_value(next_text, window, cx));
        }
    }

    pub(super) fn sync_new_app_prefix(
        &self,
        state: &Entity<InputState>,
        event: &InputEvent,
        wine: &Entity<WineChoice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change)
            && self.provisional.is_none()
            && self.created_prefix.is_none()
            && !self.prefix_state.is_busy()
            && !self.installer.is_busy()
        {
            let title = state.read(cx).value().trim().to_string();
            let prefix = new_app_prefix(&title, cx);
            wine.update(cx, |w, cx| w.set_default_prefix(&prefix, window, cx));
        }
    }

    pub(super) fn browse(
        &mut self,
        target: fn(&Self) -> &Entity<InputState>,
        directories: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start_dir = (!directories && std::ptr::eq(target(self), &self.executable))
            .then(|| self.created_prefix.as_ref().map(|c| c.games_dir.clone()))
            .flatten();
        if let Some(dir) = start_dir {
            let picked = pick_file_in_dir(dir, t("library.sideload.picker.select"), cx);
            self.finish_browse(target, picked, window, cx);
        } else {
            let picked = pick_path(directories, t("library.sideload.picker.select"), cx);
            self.finish_browse(target, picked, window, cx);
        }
    }

    pub(super) fn finish_browse<F>(
        &mut self,
        target: fn(&Self) -> &Entity<InputState>,
        picked: F,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) where
        F: Future<Output = Option<PathBuf>> + 'static,
    {
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked.await else { return };
            let is_icon = this
                .read_with(cx, |this, _| std::ptr::eq(target(this), &this.icon))
                .unwrap_or(false);
            let value = if is_icon
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            {
                let exe = path.clone();
                let Ok(task) = cx.update(|_, cx| {
                    irori_ui::run(cx, async move {
                        irori_extras::shortcuts::icon::extract_custom_exe_icon(&exe).await
                    })
                }) else {
                    return;
                };
                match task.await {
                    Ok(png) => png.to_string_lossy().into_owned(),
                    Err(e) => {
                        this.update_in(cx, |_, window, cx| {
                            crate::notify_error(
                                t("library.sideload.picker.select"),
                                &e,
                                window,
                                cx,
                            );
                        })
                        .ok();
                        return;
                    }
                }
            } else {
                path.to_string_lossy().into_owned()
            };
            this.update_in(cx, |this, window, cx| {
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
                        && this.created_prefix.is_none()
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
                    this.prefix_found_exe = None;
                    this.sync_install_folder_for_executable(window, cx);
                    this.schedule_rom_detection(window, cx);
                }
                this.error = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Pick a folder in `Emulator` mode: if it is a single game folder
    /// (PS3/PS4/PS5/DOS), fill it into this dialog; if it contains games
    /// (such as `Downloads` or `ROMs`), switch seamlessly to the folder
    /// scanner so the user can pick which games to add.
    pub(super) fn browse_rom_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = pick_path(true, t("library.sideload.picker.select"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked.await else { return };
            let emulation = this
                .read_with(cx, |_, cx| crate::emulation_store(cx))
                .ok()
                .flatten();
            let check_path = path.clone();
            let (detected, has_nested_games) = cx
                .background_executor()
                .spawn(async move {
                    if let Some(sys) = super::sections::detect_emulated_path(&check_path) {
                        return (Some(sys), false);
                    }
                    let has_roms = emulation
                        .as_ref()
                        .is_some_and(|e| !e.scan_folder_preview(&check_path).is_empty());
                    let has_pc =
                        !has_roms && !irori_sideload::scan::scan_folder(&check_path).is_empty();
                    (None, has_roms || has_pc)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if detected.is_none() && has_nested_games {
                    this.discard_provisional(cx);
                    let handle = window.window_handle();
                    window.close_dialog(cx);
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            crate::dialogs::folder::open_add_dropped_folder_dialog(
                                path, window, cx,
                            );
                        });
                    });
                    return;
                }
                let value = path.to_string_lossy().into_owned();
                this.executable
                    .update(cx, |s, cx| s.set_value(value, window, cx));
                if text(&this.title, cx).is_empty()
                    && let Some(title) = title_from_executable(&path)
                {
                    this.title
                        .update(cx, |s, cx| s.set_value(title, window, cx));
                }
                if let Some(sys) = detected {
                    let sys_id = sys.id.clone();
                    this.rom_system_select
                        .update(cx, |s, cx| s.set_selected_value(&sys_id, window, cx));
                }
                this.error = None;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn path_row(
        &self,
        id: &'static str,
        target: fn(&Self) -> &Entity<InputState>,
        directories: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        self.path_row_inner(id, target, directories, window, cx)
    }

    pub(super) fn path_row_inner(
        &self,
        id: &'static str,
        target: fn(&Self) -> &Entity<InputState>,
        directories: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(crate::dialogs::collection_look::capsule_input(
                        target(self),
                        None,
                        false,
                        false,
                        window,
                        cx,
                    )),
            )
            .child(
                Button::new(id)
                    .outline()
                    .rounded_full()
                    .icon(IconName::FolderOpen)
                    .label(t("library.common.browse"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.browse(target, directories, window, cx)
                    })),
            )
    }
}
