//! Quick menu items and RomM sync.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, Window};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::super::{BigPictureView, Overlay, PickerKind};
use crate::model::{MenuItem, menu_items};
use irori_ui_bigpicture::types::QuickChoiceRow;

impl BigPictureView {
    pub(crate) fn menu(&self, cx: &App) -> Vec<MenuItem> {
        let (total_active, _, paused) = Self::downloads_pause_state(cx);
        let app = &models(cx).settings.read(cx).app;
        let scale = (!app.ui.big_picture_scale_auto).then_some(app.ui.big_picture_scale);
        menu_items(
            total_active > 0,
            paused,
            irori_ui::hooks::romm_configured(cx),
            scale,
            self.look.layout(),
            app.big_picture.sounds,
            &self.power,
        )
    }

    pub(crate) fn activate_menu_item(
        &mut self,
        item: MenuItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        match item {
            MenuItem::PauseDownloads | MenuItem::ResumeDownloads => {
                let pause = item == MenuItem::PauseDownloads;
                let task = irori_ui::run(cx, async move {
                    if pause {
                        b.pause_all_downloads();
                    } else {
                        b.resume_all_downloads();
                    }
                    Ok(())
                });
                cx.spawn_in(window, async move |_, cx| {
                    if let Err(e) = task.await {
                        let _ = cx.update(|window, cx| {
                            window.push_notification(
                                Notification::error(format!("{e:#}"))
                                    .title(t("bigpicture.error.downloads")),
                                cx,
                            )
                        });
                    }
                })
                .detach();
            }
            MenuItem::InterfaceSize(_) | MenuItem::Layout(_) | MenuItem::Sounds(_) => {
                let row = match item {
                    MenuItem::InterfaceSize(_) => QuickChoiceRow::InterfaceSize,
                    MenuItem::Layout(_) => QuickChoiceRow::Layout,
                    _ => QuickChoiceRow::NavSounds,
                };
                self.open_picker(PickerKind::QuickChoice { row }, cx);
            }
            MenuItem::Themes => self.open_editor(cx),
            MenuItem::ToggleFullscreen => window.toggle_fullscreen(),
            MenuItem::SetUpEmulation => {
                self.overlay = None;
                crate::exit_big_picture(cx);
                irori_ui::hooks::open_emulation_setup(window, cx);
            }
            MenuItem::SyncRomm => self.sync_romm(window, cx),
            MenuItem::ExitBigPicture => {
                self.overlay = None;
                crate::exit_big_picture(cx);
            }
            MenuItem::SoundOutput => self.open_audio_output_picker(window, cx),
            MenuItem::QuitIrori => cx.quit(),
            MenuItem::Power(action) => self.overlay = Some(Overlay::Power { action, choice: 0 }),
        }
        cx.notify();
    }

    /// Run an on-demand RomM library sync and report completion or error via a
    /// Big Picture notification without leaving Game Mode.
    pub(crate) fn sync_romm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.syncing_romm {
            return;
        }
        let Some(task) = irori_ui::hooks::sync_romm(cx) else {
            return;
        };
        self.syncing_romm = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.syncing_romm = false;
                match result {
                    Ok(summary) => {
                        let msg = if summary.games == 1 {
                            t("bigpicture.romm.sync_done_one")
                        } else {
                            t_args(
                                "bigpicture.romm.sync_done_other",
                                &[("count", &summary.games.to_string())],
                            )
                        };
                        window.push_notification(Notification::success(msg), cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("bigpicture.romm.sync_failed")),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
