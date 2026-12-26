//! File/folder picker rows and executable path auto-detection for `SideloadDialog`.

use std::future::Future;
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{Context, Entity, ParentElement as _, Styled as _, Window, div};
use irori_ui::i18n::t;
use irori_ui::wine_choice::WineChoice;

use crate::dialogs::{CapsuleBtnExt as _, outline_btn, pick_file_in_dir, pick_path, text};

use super::SideloadDialog;
use super::helpers::{InstallerState, cap_input, path_str, set_input, title_from_executable};
use super::openers::new_app_prefix;

impl SideloadDialog {
    fn fill_title_from_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if text(&self.title, cx).is_empty()
            && let Some(title) = title_from_executable(path)
        {
            set_input(&self.title, title, window, cx);
            self.schedule_auto_match(window, cx);
        }
    }

    pub(super) fn sync_install_folder_for_executable(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (current, raw_exe) = (text(&self.install_folder, cx), text(&self.executable, cx));
        if self.initial_install_folder.is_none()
            || current != self.last_synced_install_folder
            || raw_exe.is_empty()
        {
            return;
        }
        let expanded = irori_core::paths::expand_home(&raw_exe);
        if !expanded.is_absolute() || expanded.file_name().is_none() {
            return;
        }
        let next_text = crate::sideload_store(cx)
            .and_then(|s| {
                s.reconcile_install_folder(
                    self.initial_executable.as_deref(),
                    Some(&expanded),
                    self.initial_install_folder.as_deref(),
                    self.launch_link.is_some(),
                )
            })
            .as_deref()
            .map(path_str)
            .unwrap_or_default();
        if next_text != current {
            self.last_synced_install_folder = next_text.clone();
            set_input(&self.install_folder, next_text, window, cx);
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
            && self.s.provisional.is_none()
            && self.s.preset_prefix.is_none()
            && self.created_prefix.is_none()
            && !self.s.prefix_state.is_busy()
            && !self.installer.is_busy()
        {
            let prefix = new_app_prefix(state.read(cx).value().trim(), cx);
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
            .then(|| {
                self.created_prefix
                    .as_ref()
                    .map(|c| c.games_dir.clone())
                    .or_else(|| {
                        self.s.preset_prefix.as_ref().map(|p| {
                            let drive_c = p.join("drive_c");
                            if drive_c.is_dir() { drive_c } else { p.clone() }
                        })
                    })
            })
            .flatten();
        let prompt = t("library.sideload.picker.select");
        if let Some(dir) = start_dir {
            let picked = pick_file_in_dir(dir, prompt, cx);
            self.finish_browse(target, picked, window, cx);
        } else {
            let picked = pick_path(directories, prompt, cx);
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
        let session = self.picker.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked.await else { return };
            let is_icon = this
                .read_with(cx, |this, _| {
                    std::ptr::eq(target(this), &this.icon)
                        || std::ptr::eq(target(this), &this.draft_images[2])
                })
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
                    Ok(png) => path_str(&png),
                    Err(e) => {
                        let _ = this.update_in(cx, |_, w, cx| {
                            irori_ui::toast::notify_error(
                                t("library.sideload.picker.select"),
                                &e,
                                w,
                                cx,
                            );
                        });
                        return;
                    }
                }
            } else {
                path_str(&path)
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if session.is_some() && this.picker != session {
                    return;
                }
                let input = target(this).clone();
                set_input(&input, value, window, cx);
                if std::ptr::eq(target(this), &this.icon) {
                    this.s.icon_from_exe = false;
                }
                if std::ptr::eq(target(this), &this.executable) {
                    if this.editing.is_none()
                        && this.s.replaces.is_none()
                        && !this.s.emulated
                        && !this.s.flatpak_mode
                        && !this.s.ms_store_mode
                        && this.created_prefix.is_none()
                    {
                        use super::SideloadPlatform;
                        let ext = path
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or_default()
                            .to_ascii_lowercase();
                        let platform = match ext.as_str() {
                            "exe" => SideloadPlatform::Windows,
                            "appimage" | "x86_64" => SideloadPlatform::Linux,
                            _ => this.platform,
                        };
                        if super::PLATFORMS.contains(&platform) {
                            this.platform = platform;
                        }
                    }
                    this.fill_title_from_path(&path, window, cx);
                    if this.editing.is_none()
                        && this.created_prefix.is_none()
                        && let Some(wine) = &this.wine
                        && wine.read(cx).setup(cx).prefix.is_empty()
                        && let Some(detected) =
                            super::openers::detected_non_shared_prefix(&path, cx)
                    {
                        wine.update(cx, |w, cx| w.set_prefix(&detected, window, cx));
                    }
                    if matches!(
                        this.installer,
                        InstallerState::Choose { .. } | InstallerState::Manual { .. }
                    ) {
                        this.installer = InstallerState::Idle;
                    }
                    this.s.prefix_found_exe = None;
                    this.sync_install_folder_for_executable(window, cx);
                    this.schedule_rom_detection(window, cx);
                }
                this.error = None;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn browse_rom_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let system = self.selected_rom_system(cx);
        let hint = system.clone();
        let picked = pick_path(true, t("library.sideload.picker.select"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked.await else { return };
            let (emulation, sideload) = this
                .read_with(cx, |_, cx| {
                    (crate::emulation_store(cx), crate::sideload_store(cx))
                })
                .ok()
                .unwrap_or((None, None));
            let check = path.clone();
            let (detected, has_nested) = cx
                .background_executor()
                .spawn(async move {
                    if let Some(sys) =
                        super::sections::detect_emulated_path(&check, emulation.as_ref())
                    {
                        return (Some(sys), false);
                    }
                    let has_roms = emulation.as_ref().is_some_and(|e| {
                        !e.preview_for_system(&check, hint.as_deref()).0.is_empty()
                    });
                    let has_pc = sideload
                        .as_ref()
                        .is_some_and(|s| !s.scan_folder(&check).is_empty());
                    (None, has_roms || has_pc)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if detected.is_none() && has_nested {
                    this.discard_provisional(cx);
                    let handle = window.window_handle();
                    window.close_dialog(cx);
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, w, cx| {
                            irori_ui::import_dialogs::open_rom_folder_dialog(path, system, w, cx);
                        });
                    });
                    return;
                }
                set_input(&this.executable, path_str(&path), window, cx);
                this.fill_title_from_path(&path, window, cx);
                if let Some(sys) = detected {
                    let id = sys.id.clone();
                    this.rom_system_select
                        .update(cx, |s, cx| s.set_selected_value(&id, window, cx));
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
        let browse = outline_btn(
            id,
            t("library.common.browse"),
            cx.listener(move |this, _, w, cx| this.browse(target, directories, w, cx)),
        )
        .with_icon(IconName::FolderOpen);
        h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(cap_input(target(self), window, cx)),
            )
            .child(browse)
    }
}
