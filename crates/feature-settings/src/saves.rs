//! Per-game "Sync now" panel of the Cloud saves card: safe 3-way segmented
//! direction rail (`Auto | Download | Upload`), 1-click `Sync` button, and a
//! dedicated `•••` overflow menu for destructive force overwrites.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window, div, rems,
};
use irori_core::{GameId, InstallPlatform, Runner, StatusKind, SyncDirection};
use irori_ui::components::CapsuleBtn;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::launch_programs::CapsuleBtnExt as _;
use crate::widgets::{
    CAPSULE_RADIUS, ConfirmDialogSpec, SegmentedOption, capsule_choice, label_with_tooltip,
    open_confirm_dialog,
};

#[cfg(test)]
pub(crate) const DIRECTIONS: [SyncDirection; 5] = [
    SyncDirection::Download,
    SyncDirection::Upload,
    SyncDirection::Auto,
    SyncDirection::ForceDownload,
    SyncDirection::ForceUpload,
];

const SAFE_DIRECTIONS: [SyncDirection; 3] = [
    SyncDirection::Auto,
    SyncDirection::Download,
    SyncDirection::Upload,
];

const fn direction_meta(d: SyncDirection) -> (&'static str, &'static str, &'static str) {
    match d {
        SyncDirection::Auto => (
            "auto",
            "settings.saves.direction.auto",
            "settings.saves.direction.auto_short",
        ),
        SyncDirection::Download => (
            "download",
            "settings.saves.direction.download",
            "settings.saves.direction.download_short",
        ),
        SyncDirection::Upload => (
            "upload",
            "settings.saves.direction.upload",
            "settings.saves.direction.upload_short",
        ),
        SyncDirection::ForceDownload => (
            "force-download",
            "settings.saves.direction.force_download",
            "settings.saves.direction.force_download_short",
        ),
        SyncDirection::ForceUpload => (
            "force-upload",
            "settings.saves.direction.force_upload",
            "settings.saves.direction.force_upload_short",
        ),
    }
}

pub(crate) fn direction_key(d: SyncDirection) -> &'static str {
    direction_meta(d).0
}

#[cfg(test)]
pub(crate) fn direction_from_key(key: &str) -> Option<SyncDirection> {
    DIRECTIONS.into_iter().find(|d| direction_key(*d) == key)
}

pub(crate) fn direction_label(d: SyncDirection) -> &'static str {
    direction_meta(d).1
}

fn direction_short_label(d: SyncDirection) -> &'static str {
    direction_meta(d).2
}

pub(crate) fn sync_unavailable_reason(
    installed: bool,
    store_supports: bool,
    game_has_cloud_saves: bool,
    online: bool,
) -> Option<&'static str> {
    if !store_supports {
        Some("settings.saves.unavailable.store")
    } else if !game_has_cloud_saves {
        Some("settings.saves.unavailable.game")
    } else if !installed {
        Some("settings.saves.unavailable.not_installed")
    } else if !online {
        Some("settings.saves.unavailable.offline")
    } else {
        None
    }
}

pub(crate) fn summarize_output(output: &str) -> Option<String> {
    let line = output.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    let mut chars = line.chars();
    let mut s: String = chars.by_ref().take(200).collect();
    if chars.next().is_some() {
        s.push('…');
    }
    Some(s)
}

pub(crate) struct SaveSyncPanel {
    id: GameId,
    direction: SyncDirection,
    syncing: bool,
    result: Option<(bool, SharedString)>,
    _subscriptions: Vec<Subscription>,
}

impl SaveSyncPanel {
    pub(crate) fn new(id: GameId, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = models(cx);
        let (statuses, accounts, library) =
            (m.statuses.clone(), m.accounts.clone(), m.library.clone());
        Self {
            id,
            direction: SyncDirection::Download,
            syncing: false,
            result: None,
            _subscriptions: vec![
                cx.observe(&statuses, |_, _, cx| cx.notify()),
                cx.observe(&accounts, |_, _, cx| cx.notify()),
                cx.observe(&library, |_, _, cx| cx.notify()),
            ],
        }
    }

    fn unavailable(&self, cx: &Context<Self>) -> Option<&'static str> {
        let b = backend(cx);
        let Some(game) = b.game(&self.id) else {
            return Some("settings.saves.unavailable.unknown_game");
        };
        let store_supports = b
            .store(&self.id.runner)
            .is_some_and(|s| s.supports_cloud_saves());
        if let Some(reason) = sync_unavailable_reason(
            game.is_installed,
            store_supports,
            game.cloud_save_enabled,
            models(cx).accounts.read(cx).online,
        ) {
            return Some(reason);
        }
        (self.id.runner == Runner::Gog && game.installed_platform() == Some(InstallPlatform::Linux))
            .then_some("settings.saves.unavailable.game")
    }

    fn busy(&self, cx: &Context<Self>) -> bool {
        self.syncing
            || models(cx).statuses.read(cx).kind(&self.id) == Some(StatusKind::SyncingSaves)
    }

    fn request_sync(
        &mut self,
        direction: SyncDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if direction != SyncDirection::ForceUpload {
            return self.confirm_sync(direction, false, window, cx);
        }
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(
            cx,
            async move { b.forced_upload_deletes_cloud_saves(&id).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let deletes = task.await.unwrap_or(false);
            let _ = this.update_in(cx, |this, window, cx| {
                this.confirm_sync(direction, deletes, window, cx)
            });
        })
        .detach();
    }

    fn confirm_sync(
        &mut self,
        direction: SyncDirection,
        deletes: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (icon, title_key, desc_key, ok_key) = match direction {
            SyncDirection::ForceDownload => (
                IconName::CloudDownload,
                "settings.saves.force_download.title",
                "settings.saves.force_download.description",
                "settings.saves.force_download.confirm",
            ),
            SyncDirection::ForceUpload => (
                IconName::CloudUpload,
                "settings.saves.force_upload.title",
                "settings.saves.force_upload.description",
                "settings.saves.force_upload.confirm",
            ),
            _ => return self.sync(direction, window, cx),
        };
        let name = backend(cx)
            .game(&self.id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| self.id.app_name.to_string());
        let description = if deletes {
            t_args(
                "settings.saves.force_upload.deletes_description",
                &[("title", &name)],
            )
        } else {
            t(desc_key)
        };
        let weak = cx.entity().downgrade();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "save-sync-force",
                icon,
                title: t_args(title_key, &[("title", &name)]),
                description,
                confirm_label: t(ok_key),
                danger: true,
            },
            move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.sync(direction, window, cx));
            },
            window,
            cx,
        );
    }

    fn sync(&mut self, direction: SyncDirection, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy(cx) {
            return;
        }
        self.syncing = true;
        self.result = None;
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move { b.sync_saves(&id, direction).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.syncing = false;
                match result {
                    Ok(output) => {
                        let summary = summarize_output(&output)
                            .map(SharedString::from)
                            .unwrap_or_else(|| t("settings.saves.in_sync"));
                        window.push_notification(
                            Notification::success(t("settings.saves.synced")),
                            cx,
                        );
                        this.result = Some((true, summary));
                    }
                    Err(e) => {
                        let msg = format!("{e:#}");
                        window.push_notification(
                            Notification::error(msg.clone()).title(t("settings.saves.failed")),
                            cx,
                        );
                        this.result = Some((false, msg.into()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for SaveSyncPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (c, reason, busy) = (UiColors::of(cx), self.unavailable(cx), self.busy(cx));
        let disabled = reason.is_some() || busy;
        let entity = cx.entity();

        let options: Vec<_> = SAFE_DIRECTIONS
            .into_iter()
            .map(|dir| {
                let (key, e) = (direction_key(dir), entity.clone());
                SegmentedOption {
                    id: ElementId::Name(format!("save-sync-dir-{key}").into()),
                    debug_id: format!("save-sync-dir-{key}"),
                    label: t(direction_short_label(dir)),
                    tooltip: Some(t(direction_label(dir))),
                    selected: self.direction == dir,
                    on_click: Box::new(move |_, _, cx| {
                        e.update(cx, |this, cx| {
                            this.direction = dir;
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();

        let force_menu = Button::new("save-sync-force-menu")
            .ghost()
            .xsmall()
            .compact()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Ellipsis)
            .tooltip(t("settings.saves.force_more"))
            .accessibility_label(t("settings.saves.force_more"))
            .disabled(disabled)
            .dropdown_menu(move |menu, _, cx| {
                let warn = cx.theme().warning;
                let item = |dir, icon, label_key| {
                    let e = entity.clone();
                    PopupMenuItem::new(t(label_key))
                        .icon(Icon::new(icon).text_color(warn))
                        .on_click(move |_, window, cx| {
                            e.update(cx, |this, cx| this.request_sync(dir, window, cx));
                        })
                };
                menu.item(item(
                    SyncDirection::ForceDownload,
                    IconName::CloudDownload,
                    "settings.saves.direction.force_download_short",
                ))
                .item(item(
                    SyncDirection::ForceUpload,
                    IconName::CloudUpload,
                    "settings.saves.direction.force_upload_short",
                ))
            });

        let selected_dir = self.direction;
        let sync_label = if busy {
            t("settings.saves.syncing")
        } else {
            t("settings.saves.sync_btn")
        };
        v_flex()
            .gap_2p5()
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(label_with_tooltip(
                        t("settings.saves.sync_now"),
                        Some((
                            SharedString::new_static("panel.sync-saves"),
                            t("settings.field.panel_sync_saves.tip"),
                        )),
                        c.muted,
                    ))
                    .child(force_menu),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(
                        div()
                            .min_w(rems(11.))
                            .child(capsule_choice(options, disabled, cx)),
                    )
                    .child(
                        CapsuleBtn::outline("save-sync-now", sync_label)
                            .btn_icon(IconName::RefreshCw)
                            .busy(busy)
                            .off(disabled)
                            .on_press(cx.listener(move |this, _, window, cx| {
                                this.request_sync(selected_dir, window, cx)
                            })),
                    ),
            )
            .when_some(reason, |v, r| {
                v.child(
                    h_flex()
                        .gap_1()
                        .text_xs()
                        .text_color(c.muted)
                        .child(Icon::new(IconName::Info).xsmall())
                        .child(t(r)),
                )
            })
            .when_some(self.result.clone(), |v, (ok, msg)| {
                v.child(
                    div()
                        .text_xs()
                        .text_color(if ok { c.muted } else { c.danger_fg })
                        .child(msg),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_keys_round_trip() {
        for d in DIRECTIONS {
            assert_eq!(direction_from_key(direction_key(d)), Some(d));
        }
        assert_eq!(direction_from_key("sideways"), None);
        assert_eq!(DIRECTIONS[0], SyncDirection::Download);
    }

    #[test]
    fn unavailable_reasons_in_priority_order() {
        assert_eq!(sync_unavailable_reason(true, true, true, true), None);
        assert_eq!(
            sync_unavailable_reason(true, false, true, true),
            Some("settings.saves.unavailable.store")
        );
        assert_eq!(
            sync_unavailable_reason(false, true, false, true),
            Some("settings.saves.unavailable.game")
        );
        assert_eq!(
            sync_unavailable_reason(false, true, true, true),
            Some("settings.saves.unavailable.not_installed")
        );
        assert_eq!(
            sync_unavailable_reason(true, true, true, false),
            Some("settings.saves.unavailable.offline")
        );
    }

    #[test]
    fn output_summary_is_the_last_line() {
        assert_eq!(
            summarize_output("a\nSync complete\n\n").as_deref(),
            Some("Sync complete")
        );
        assert_eq!(summarize_output("  \n"), None);
        let long = "x".repeat(300);
        assert_eq!(summarize_output(&long).unwrap().chars().count(), 201);
    }
}
