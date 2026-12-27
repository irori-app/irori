//! Conditional card in `Sync`: manually added games seen on other computers
//! that are not yet present here, with one-click Add, Add all, Hide, and
//! post-add Open navigation.

use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
};
use irori_core::{GameId, InstallPlatform};
use irori_services_backups::{BackupsServiceExt as _, RemoteSideload};
use irori_ui::components::gdrive_sync::{
    SideloadHeaderActions, sync_sideloads_card, sync_sideloads_header_actions,
};
use irori_ui::components::sync_widgets::{
    sync_sideload_added_actions, sync_sideload_pending_actions, sync_sideload_row,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend, navigate};

use super::{SyncPanel, counted, section_header};

fn platform_label(platform: InstallPlatform) -> SharedString {
    match platform {
        InstallPlatform::Windows => SharedString::new_static("Windows"),
        InstallPlatform::Linux => SharedString::new_static("Linux"),
        InstallPlatform::Mac => SharedString::new_static("macOS"),
        InstallPlatform::Browser => t("settings.sync.sideloads.platform_web"),
    }
}

impl SyncPanel {
    pub(super) fn add_remote_sideload(
        &mut self,
        item: RemoteSideload,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.adding_sideload.is_some() || self.adding_all_sideloads {
            return;
        }
        let app_name = item.app_name.clone();
        self.adding_sideload = Some(app_name.clone());
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.add_remote_sideload(&app_name).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.adding_sideload = None;
                match result {
                    Ok(id) => {
                        let title = item.title.clone();
                        this.added_sideloads
                            .retain(|(r, _)| r.app_name != item.app_name);
                        this.added_sideloads.push((item, id));
                        this.refresh(cx);
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.sync.sideloads.added_one",
                                &[("title", &title)],
                            )),
                            cx,
                        );
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.sync.sideloads.add_failed")),
                        cx,
                    ),
                }
                cx.notify();
            }) {
                tracing::debug!("sync panel closed before add_remote_sideload finished: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn add_all_remote_sideloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.adding_sideload.is_some() || self.adding_all_sideloads {
            return;
        }
        self.adding_all_sideloads = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.add_all_remote_sideloads().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.adding_all_sideloads = false;
                match result {
                    Ok(added) => {
                        let count = added.len();
                        for (item, id) in added {
                            this.added_sideloads
                                .retain(|(r, _)| r.app_name != item.app_name);
                            this.added_sideloads.push((item, id));
                        }
                        this.refresh(cx);
                        if count > 0 {
                            window.push_notification(
                                Notification::success(counted(
                                    "settings.sync.sideloads.added_count_one",
                                    "settings.sync.sideloads.added_count_other",
                                    count,
                                )),
                                cx,
                            );
                        }
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.sync.sideloads.add_failed")),
                        cx,
                    ),
                }
                cx.notify();
            }) {
                tracing::debug!(
                    "sync panel closed before add_all_remote_sideloads finished: {e:#}"
                );
            }
        })
        .detach();
    }

    pub(super) fn dismiss_remote_sideload(&mut self, app_name: String, cx: &mut Context<Self>) {
        backend(cx).dismiss_remote_sideload(&app_name);
        self.refresh(cx);
    }

    pub(super) fn restore_dismissed_sideloads(&mut self, cx: &mut Context<Self>) {
        backend(cx).restore_dismissed_sideloads();
        self.refresh(cx);
    }

    pub(super) fn render_sideloads_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pending = &self.status.remote_sideloads;
        let dismissed = self.status.dismissed_sideload_count;
        if pending.is_empty() && self.added_sideloads.is_empty() && dismissed == 0 {
            return None;
        }
        let busy = self.adding_sideload.is_some() || self.adding_all_sideloads;

        let actions = sync_sideloads_header_actions(SideloadHeaderActions {
            dismissed,
            pending_len: pending.len(),
            adding_all: self.adding_all_sideloads,
            busy,
            show_hidden_label: t_args(
                "settings.sync.sideloads.show_hidden",
                &[("count", &dismissed.to_string())],
            ),
            add_all_label: t("settings.sync.sideloads.add_all"),
            on_restore: Box::new(
                cx.listener(|this, _, _, cx| this.restore_dismissed_sideloads(cx)),
            ),
            on_add_all: Box::new(
                cx.listener(|this, _, window, cx| this.add_all_remote_sideloads(window, cx)),
            ),
        });
        let header = section_header(
            t("settings.sync.sideloads.title"),
            "sync-sideloads-desc",
            t("settings.sync.sideloads.description"),
            actions,
            cx,
        );

        let total_rows = pending.len() + self.added_sideloads.len();
        let mut rows_col = v_flex().w_full();
        let mut row_ix = 0usize;

        for item in pending {
            let is_adding = self.adding_sideload.as_deref() == Some(item.app_name.as_str());
            let item_for_add = item.clone();
            let app_for_dismiss = item.app_name.clone();
            let trailing = sync_sideload_pending_actions(
                row_ix,
                t("settings.sync.sideloads.add"),
                t("settings.sync.sideloads.hide"),
                is_adding,
                busy,
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.add_remote_sideload(item_for_add.clone(), window, cx);
                })),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.dismiss_remote_sideload(app_for_dismiss.clone(), cx);
                })),
            );
            rows_col = rows_col.child(render_sideload_row(row_ix, item, trailing, cx));
            row_ix += 1;
        }

        for (item, game_id) in &self.added_sideloads {
            let nav_id: GameId = game_id.clone();
            let trailing = sync_sideload_added_actions(
                row_ix,
                t("settings.sync.sideloads.added"),
                t("settings.sync.sideloads.open"),
                Box::new(move |_, _, cx| navigate(Route::Game(nav_id.clone()), cx)),
                cx,
            );
            rows_col = rows_col.child(render_sideload_row(row_ix, item, trailing, cx));
            row_ix += 1;
        }

        let card = sync_sideloads_card(
            total_rows,
            t("settings.sync.sideloads.all_hidden"),
            rows_col,
            cx,
        );
        Some(
            v_flex()
                .w_full()
                .gap_1()
                .child(header)
                .child(card)
                .into_any_element(),
        )
    }
}

fn render_sideload_row(
    row_ix: usize,
    item: &RemoteSideload,
    trailing: AnyElement,
    cx: &Context<SyncPanel>,
) -> impl IntoElement {
    let device_label = if item.device_name.trim().is_empty() {
        t("settings.sync.another_computer")
    } else {
        SharedString::from(item.device_name.clone())
    };
    let on_device = t_args(
        "settings.sync.sideloads.on_device",
        &[("device", &device_label)],
    );
    let hint = item.hint.as_ref().map(|h| {
        let tip = t_args(
            "settings.sync.sideloads.path_tooltip",
            &[("device", &device_label), ("path", h)],
        );
        (SharedString::from(h.clone()), tip)
    });
    sync_sideload_row(
        row_ix,
        item.title.clone().into(),
        platform_label(item.platform),
        on_device,
        hint,
        trailing,
        cx,
    )
}
