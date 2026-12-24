//! Thin `BigPictureView` wiring for `Game Page -> Options -> Cheats & Patches`;
//! filter state and row metadata live in `irori_ui_bigpicture::emu_cheats`.

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, SharedString, Window};
use irori_core::GameId;
use irori_services_emulation::EmulationServiceExt as _;
use irori_ui::i18n::{t, t_args};
pub(crate) use irori_ui_bigpicture::emu_cheats::BpCheatsState;
use irori_ui_bigpicture::emu_cheats::cheat_entry_meta;

use super::options::{ControlDisplay, OptionItem, RowView};
use crate::view::BigPictureView;

impl BigPictureView {
    pub(crate) fn ensure_bp_cheats_loaded(&mut self, id: GameId, cx: &mut Context<Self>) {
        if self.bp_cheats.game_id.as_ref() == Some(&id)
            && (self.bp_cheats.loading || self.bp_cheats.data.is_some())
        {
            return;
        }
        self.reload_bp_cheats(id, cx);
    }

    pub(crate) fn reload_bp_cheats(&mut self, id: GameId, cx: &mut Context<Self>) {
        self.bp_cheats.game_id = Some(id.clone());
        self.bp_cheats.loading = true;
        self.bp_cheats.error = None;
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.list_emu_cheats(&id).await });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                this.bp_cheats.loading = false;
                match res {
                    Ok(list) => {
                        this.bp_cheats.data = Some(list);
                        this.bp_cheats.error = None;
                    }
                    Err(e) => {
                        this.bp_cheats.error = Some(format!("{e:#}").into());
                    }
                }
                cx.notify();
            }) {
                tracing::debug!(?err, "bp cheats reload dropped");
            }
        })
        .detach();
    }

    pub(crate) fn bp_cheats_items(&self, id: &GameId, cx: &App) -> Vec<OptionItem> {
        if !irori_ui::backend(cx).supports_emu_cheats(id) {
            return Vec::new();
        }
        let mut items = vec![OptionItem::CheatFilter];
        if let Some(list) = self
            .bp_cheats
            .data
            .as_ref()
            .filter(|_| self.bp_cheats.game_id.as_ref() == Some(id))
        {
            if list.can_update_official {
                items.push(OptionItem::CheatUpdateOfficial);
            }
            for entry in &list.entries {
                if self.bp_cheats.filter.matches(entry.category) {
                    items.push(OptionItem::CheatToggle(entry.id.clone()));
                }
            }
        }
        items
    }

    pub(super) fn describe_cheat_item(&self, item: &OptionItem) -> Option<RowView> {
        match item {
            OptionItem::CheatFilter => Some(RowView::new(
                IconName::SlidersHorizontal,
                t("bigpicture.cheats.filter_row"),
                Some(self.bp_cheats.filter_subtitle()),
                ControlDisplay::Picker {
                    label: self.bp_cheats.filter.label(),
                    fill: None,
                },
            )),
            OptionItem::CheatUpdateOfficial => Some(RowView::new(
                IconName::Download,
                t("bigpicture.cheats.update_official"),
                Some(t("bigpicture.cheats.update_official_desc")),
                ControlDisplay::Action {
                    danger: false,
                    busy: self.bp_cheats.updating_official,
                    badge: None,
                },
            )),
            OptionItem::CheatToggle(cheat_id) => {
                let entry = self
                    .bp_cheats
                    .data
                    .as_ref()?
                    .entries
                    .iter()
                    .find(|e| e.id == *cheat_id)?;
                let (icon, subtitle) = cheat_entry_meta(entry);
                Some(RowView::new(
                    icon,
                    SharedString::from(entry.name.clone()),
                    subtitle,
                    ControlDisplay::Switch(entry.enabled),
                ))
            }
            _ => None,
        }
    }

    pub(crate) fn activate_cheat_item(
        &mut self,
        item: &OptionItem,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match item {
            OptionItem::CheatFilter => {
                self.bp_cheats.filter = self.bp_cheats.filter.next();
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                cx.notify();
                true
            }
            OptionItem::CheatUpdateOfficial => {
                if self.bp_cheats.updating_official {
                    return true;
                }
                self.bp_cheats.updating_official = true;
                cx.notify();
                let b = irori_ui::backend(cx);
                let reload_id = id.clone();
                let task =
                    irori_ui::run(cx, async move { b.update_official_emu_patches(&id).await });
                cx.spawn_in(window, async move |this, cx| {
                    let res = task.await;
                    if let Err(err) = this.update_in(cx, |this, window, cx| {
                        this.bp_cheats.updating_official = false;
                        match res {
                            Ok(report) => {
                                let kb = (report.bytes / 1024).max(1).to_string();
                                window.push_notification(
                                    Notification::success(t_args(
                                        "bigpicture.cheats.updated_official",
                                        &[("kb", kb.as_str())],
                                    )),
                                    cx,
                                );
                                this.reload_bp_cheats(reload_id, cx);
                            }
                            Err(e) => {
                                window.push_notification(Notification::error(format!("{e:#}")), cx);
                            }
                        }
                        cx.notify();
                    }) {
                        tracing::debug!(?err, "bp cheats official update dropped");
                    }
                })
                .detach();
                true
            }
            OptionItem::CheatToggle(cheat_id) => {
                if self.bp_cheats.toggling.is_some() {
                    return true;
                }
                let next_on = self
                    .bp_cheats
                    .data
                    .as_ref()
                    .and_then(|d| d.entries.iter().find(|e| e.id == *cheat_id))
                    .map(|e| !e.enabled)
                    .unwrap_or(true);
                self.bp_cheats.toggling = Some(cheat_id.clone());
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                cx.notify();
                let b = irori_ui::backend(cx);
                let cid = cheat_id.clone();
                let task = irori_ui::run(
                    cx,
                    async move { b.toggle_emu_cheat(&id, cid, next_on).await },
                );
                cx.spawn_in(window, async move |this, cx| {
                    let res = task.await;
                    if let Err(err) = this.update_in(cx, |this, window, cx| {
                        this.bp_cheats.toggling = None;
                        match res {
                            Ok(list) => this.bp_cheats.data = Some(list),
                            Err(e) => {
                                window.push_notification(Notification::error(format!("{e:#}")), cx);
                            }
                        }
                        cx.notify();
                    }) {
                        tracing::debug!(?err, "bp cheats toggle dropped");
                    }
                })
                .detach();
                true
            }
            _ => false,
        }
    }
}
