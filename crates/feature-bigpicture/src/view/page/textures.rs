//! Big Picture `Game Page -> Options -> Texture packs` tab: controller-first
//! `archive.org` HD texture pack discovery, cancellable downloads with 2x
//! disk-space validation, local folder/archive install, and 1-click removal.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, Window};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_services_emulation::{EmulationServiceExt as _, RemoteTexturePack};
use irori_ui::i18n::t;
pub(crate) use irori_ui_bigpicture::emu_textures::BpTexturesState;
use irori_ui_bigpicture::emu_textures::progress_watch;

use super::options::{ControlDisplay, OptionItem, RowView};
use crate::view::BigPictureView;
use crate::view::file_picker::FilePickerTarget;

impl BigPictureView {
    pub(crate) fn ensure_bp_textures_loaded(&mut self, id: GameId, cx: &mut Context<Self>) {
        if self.bp_textures.game_id.as_ref() == Some(&id)
            && (self.bp_textures.loading || self.bp_textures.data.is_some())
        {
            return;
        }
        self.reload_bp_textures(id, true, cx);
    }

    pub(crate) fn reload_bp_textures(
        &mut self,
        id: GameId,
        fetch_remote: bool,
        cx: &mut Context<Self>,
    ) {
        self.bp_textures.game_id = Some(id.clone());
        self.bp_textures.loading = true;
        self.bp_textures.confirm_remove = false;
        self.bp_textures.error = None;
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            b.list_emu_texture_packs(&id, fetch_remote).await
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                this.bp_textures.loading = false;
                match res {
                    Ok(st) => {
                        this.bp_textures.data = Some(st);
                        this.bp_textures.error = None;
                    }
                    Err(e) => {
                        this.bp_textures.error = Some(format!("{e:#}").into());
                    }
                }
                cx.notify();
            }) {
                tracing::debug!(?err, "bigpicture released before texture reload completed");
            }
        })
        .detach();
    }

    pub(crate) fn bp_textures_items(&self, id: &GameId, cx: &App) -> Vec<OptionItem> {
        if !irori_ui::backend(cx).supports_emu_textures(id) {
            return Vec::new();
        }
        let mut items = Vec::new();
        if self.bp_textures.busy_cancel.is_some() {
            items.push(OptionItem::TextureCancel);
        }
        items.push(OptionItem::TextureRefresh);
        items.push(OptionItem::TextureInstallLocal);
        if let Some(st) = self
            .bp_textures
            .data
            .as_ref()
            .filter(|_| self.bp_textures.game_id.as_ref() == Some(id))
        {
            if st.installed.is_some() {
                items.push(OptionItem::TextureRemove);
            }
            for pack in &st.available {
                items.push(OptionItem::TextureInstallRemote(pack.id.clone()));
            }
        }
        items
    }

    pub(super) fn describe_texture_item(&self, item: &OptionItem) -> Option<RowView> {
        let busy = self.bp_textures.busy_cancel.is_some();
        match item {
            OptionItem::TextureCancel => Some(RowView::new(
                IconName::X,
                t("bigpicture.textures.cancel"),
                self.bp_textures.cancel_subtitle(),
                ControlDisplay::Action {
                    danger: true,
                    busy: false,
                    badge: None,
                },
            )),
            OptionItem::TextureRefresh => Some(RowView::new(
                IconName::RefreshCw,
                t("bigpicture.textures.search_online"),
                Some(self.bp_textures.refresh_subtitle()),
                ControlDisplay::Action {
                    danger: false,
                    busy: self.bp_textures.loading,
                    badge: None,
                },
            )),
            OptionItem::TextureInstallLocal => Some(RowView::new(
                IconName::FolderOpen,
                t("bigpicture.textures.install_local"),
                Some(t("bigpicture.textures.install_local_desc")),
                ControlDisplay::Action {
                    danger: false,
                    busy,
                    badge: None,
                },
            )),
            OptionItem::TextureRemove => {
                let (title, sub, badge) = self.bp_textures.remove_copy()?;
                Some(RowView::new(
                    IconName::Trash,
                    title,
                    Some(sub),
                    ControlDisplay::Action {
                        danger: true,
                        busy: self.bp_textures.removing,
                        badge: Some(badge),
                    },
                ))
            }
            OptionItem::TextureInstallRemote(pack_id) => {
                let (name, sub) = self.bp_textures.remote_pack_copy(pack_id)?;
                Some(RowView::new(
                    IconName::Download,
                    name,
                    Some(sub),
                    ControlDisplay::Action {
                        danger: false,
                        busy,
                        badge: Some((t("bigpicture.textures.install_action"), false)),
                    },
                ))
            }
            _ => None,
        }
    }

    pub(crate) fn activate_texture_item(
        &mut self,
        item: &OptionItem,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match item {
            OptionItem::TextureCancel => {
                self.bp_textures.confirm_remove = false;
                if let Some(cancel) = self.bp_textures.busy_cancel.as_ref() {
                    cancel.cancel();
                }
                cx.notify();
                true
            }
            OptionItem::TextureRefresh => {
                self.bp_textures.confirm_remove = false;
                self.reload_bp_textures(id, true, cx);
                true
            }
            OptionItem::TextureInstallLocal => {
                self.bp_textures.confirm_remove = false;
                let home = irori_core::paths::expand_home("~");
                self.open_file_picker(
                    t("bigpicture.textures.install_local"),
                    home,
                    FilePickerTarget::TexturePack(id),
                    cx,
                );
                true
            }
            OptionItem::TextureRemove => {
                if !self.bp_textures.confirm_remove {
                    self.bp_textures.confirm_remove = true;
                    self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                    cx.notify();
                } else {
                    self.bp_textures.confirm_remove = false;
                    self.remove_bp_texture_pack(id, window, cx);
                }
                true
            }
            OptionItem::TextureInstallRemote(pack_id) => {
                self.bp_textures.confirm_remove = false;
                if let Some(pack) = self.bp_textures.find_remote(pack_id).cloned() {
                    self.install_bp_remote_texture_pack(id, pack, window, cx);
                }
                true
            }
            _ => false,
        }
    }

    pub(crate) fn install_bp_local_texture_pack(
        &mut self,
        id: GameId,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bp_textures.busy_cancel.is_some() {
            return;
        }
        let cancel = CancellationToken::new();
        self.bp_textures.busy_cancel = Some(cancel.clone());
        cx.notify();
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            b.install_local_texture_pack(&id, path, cancel).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.bp_textures.busy_cancel = None;
                match res {
                    Ok(st) => {
                        this.bp_textures.data = Some(st);
                        window.push_notification(
                            Notification::success(t("bigpicture.textures.installed_ok")),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(Notification::error(format!("{e:#}")), cx);
                    }
                }
                cx.notify();
            }) {
                tracing::debug!(
                    ?err,
                    "bigpicture released before local texture install completed"
                );
            }
        })
        .detach();
    }

    fn install_bp_remote_texture_pack(
        &mut self,
        id: GameId,
        pack: RemoteTexturePack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bp_textures.busy_cancel.is_some() {
            return;
        }
        let cancel = CancellationToken::new();
        self.bp_textures.busy_cancel = Some(cancel.clone());
        let mut watch = progress_watch(pack.size_bytes);
        self.bp_textures.progress = watch.initial;
        let on_progress = watch.on_progress;
        self.bp_textures.progress_task = Some(cx.spawn(async move |this, cx| {
            while watch.rx.changed().await.is_ok() {
                let snap = *watch.rx.borrow_and_update();
                if this
                    .update(cx, |this, cx| {
                        this.bp_textures.progress = snap;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        cx.notify();
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            b.install_remote_texture_pack(&id, pack, cancel, on_progress)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.bp_textures.busy_cancel = None;
                this.bp_textures.progress_task = None;
                this.bp_textures.progress = None;
                match res {
                    Ok(st) => {
                        this.bp_textures.data = Some(st);
                        window.push_notification(
                            Notification::success(t("bigpicture.textures.installed_ok")),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(Notification::error(format!("{e:#}")), cx);
                    }
                }
                cx.notify();
            }) {
                tracing::debug!(
                    ?err,
                    "bigpicture released before remote texture install completed"
                );
            }
        })
        .detach();
    }

    fn remove_bp_texture_pack(&mut self, id: GameId, window: &mut Window, cx: &mut Context<Self>) {
        if self.bp_textures.removing || self.bp_textures.busy_cancel.is_some() {
            return;
        }
        self.bp_textures.removing = true;
        cx.notify();
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.remove_emu_texture_pack(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.bp_textures.removing = false;
                match res {
                    Ok(st) => {
                        this.bp_textures.data = Some(st);
                        window.push_notification(
                            Notification::success(t("bigpicture.textures.removed_ok")),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(Notification::error(format!("{e:#}")), cx);
                    }
                }
                cx.notify();
            }) {
                tracing::debug!(?err, "bigpicture released before texture removal completed");
            }
        })
        .detach();
    }
}
