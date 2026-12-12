//! Per-game "Sync now" panel of the Cloud saves card: safe 3-way segmented
//! direction rail (`Auto | Download | Upload`), 1-click `Sync` button, and a
//! dedicated `•••` overflow menu for destructive force overwrites.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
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
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::{backend, models};

use crate::widgets::{CAPSULE_RADIUS, SegmentedOption, capsule_choice, label_with_tooltip};

/// Directions offered, in menu order.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const DIRECTIONS: [SyncDirection; 5] = [
    SyncDirection::Download,
    SyncDirection::Upload,
    SyncDirection::Auto,
    SyncDirection::ForceDownload,
    SyncDirection::ForceUpload,
];

/// Safe directions shown on the 1-click capsule rail.
const SAFE_DIRECTIONS: [SyncDirection; 3] = [
    SyncDirection::Auto,
    SyncDirection::Download,
    SyncDirection::Upload,
];

/// Stable key of a direction.
pub(crate) fn direction_key(d: SyncDirection) -> &'static str {
    match d {
        SyncDirection::Auto => "auto",
        SyncDirection::Download => "download",
        SyncDirection::Upload => "upload",
        SyncDirection::ForceDownload => "force-download",
        SyncDirection::ForceUpload => "force-upload",
    }
}

#[cfg(test)]
pub(crate) fn direction_from_key(key: &str) -> Option<SyncDirection> {
    DIRECTIONS.into_iter().find(|d| direction_key(*d) == key)
}

/// Translation key of a direction's full description (used as tooltip).
pub(crate) fn direction_label(d: SyncDirection) -> &'static str {
    match d {
        SyncDirection::Auto => "settings.saves.direction.auto",
        SyncDirection::Download => "settings.saves.direction.download",
        SyncDirection::Upload => "settings.saves.direction.upload",
        SyncDirection::ForceDownload => "settings.saves.direction.force_download",
        SyncDirection::ForceUpload => "settings.saves.direction.force_upload",
    }
}

fn direction_short_label(d: SyncDirection) -> &'static str {
    match d {
        SyncDirection::Auto => "settings.saves.direction.auto_short",
        SyncDirection::Download => "settings.saves.direction.download_short",
        SyncDirection::Upload => "settings.saves.direction.upload_short",
        SyncDirection::ForceDownload => "settings.saves.direction.force_download_short",
        SyncDirection::ForceUpload => "settings.saves.direction.force_upload_short",
    }
}

/// Translation key of why a manual sync can't run, or `None` when it can.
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

/// The line of a sync report worth showing after a sync.
pub(crate) fn summarize_output(output: &str) -> Option<String> {
    let line = output.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    let mut s: String = line.chars().take(200).collect();
    if line.chars().count() > 200 {
        s.push('…');
    }
    Some(s)
}

/// Manual cloud-save sync of one game with a safe 3-way rail and overflow
/// force-overwrite menu.
pub(crate) struct SaveSyncPanel {
    id: GameId,
    direction: SyncDirection,
    syncing: bool,
    /// Outcome of the last sync: success flag and message.
    result: Option<(bool, SharedString)>,
    _subscriptions: Vec<Subscription>,
}

impl SaveSyncPanel {
    pub(crate) fn new(id: GameId, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = models(cx);
        let (statuses, accounts, library) =
            (m.statuses.clone(), m.accounts.clone(), m.library.clone());
        let subscriptions = vec![
            cx.observe(&statuses, |_, _, cx| cx.notify()),
            cx.observe(&accounts, |_, _, cx| cx.notify()),
            cx.observe(&library, |_, _, cx| cx.notify()),
        ];
        Self {
            id,
            direction: SyncDirection::Download,
            syncing: false,
            result: None,
            _subscriptions: subscriptions,
        }
    }

    fn unavailable(&self, cx: &Context<Self>) -> Option<&'static str> {
        let b = backend(cx);
        let Some(game) = b.game(&self.id) else {
            return Some("settings.saves.unavailable.unknown_game");
        };
        let store_supports = b
            .store(self.id.runner)
            .is_some_and(|s| s.supports_cloud_saves());
        if let Some(reason) = sync_unavailable_reason(
            game.is_installed,
            store_supports,
            game.cloud_save_enabled,
            models(cx).accounts.read(cx).online,
        ) {
            return Some(reason);
        }
        if self.id.runner == Runner::Gog
            && game.installed_platform() == Some(InstallPlatform::Linux)
        {
            return Some("settings.saves.unavailable.game");
        }
        None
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
        // A forced upload from a folder without saves deletes the cloud
        // saves, and the question must say so: look at the folder first, off
        // the UI thread. When that can't be told, the usual question stays.
        let b = backend(cx);
        let id = self.id.clone();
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

    /// Ask before a forced sync (`deletes`: a forced upload takes the cloud
    /// saves away), or sync right away.
    fn confirm_sync(
        &mut self,
        direction: SyncDirection,
        deletes: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, description, ok) = match direction {
            SyncDirection::ForceDownload => (
                "settings.saves.force_download.title",
                "settings.saves.force_download.description",
                "settings.saves.force_download.confirm",
            ),
            SyncDirection::ForceUpload => (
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
        let title = t_args(title, &[("title", &name)]);
        let description = if deletes {
            t_args(
                "settings.saves.force_upload.deletes_description",
                &[("title", &name)],
            )
        } else {
            t(description)
        };
        let ok = t(ok);
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let weak = weak.clone();
            alert
                .title(title.clone())
                .description(description.clone())
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(ok.clone())
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let weak = weak.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.sync(direction, window, cx));
                    });
                    true
                })
        });
    }

    fn sync(&mut self, direction: SyncDirection, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy(cx) {
            return;
        }
        self.syncing = true;
        self.result = None;
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.sync_saves(&id, direction).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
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
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

impl Render for SaveSyncPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted_fg = theme.muted_foreground;
        let danger = legible(theme.danger, &[theme.secondary], TEXT_CONTRAST, cx);
        let reason = self.unavailable(cx);
        let busy = self.busy(cx);
        let disabled = reason.is_some() || busy;
        let entity = cx.entity();

        let options = SAFE_DIRECTIONS.into_iter().map(|dir| {
            let key = direction_key(dir);
            let e = entity.clone();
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
        });

        let menu_entity = entity.clone();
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
                let dl = menu_entity.clone();
                let ul = menu_entity.clone();
                let warn = cx.theme().warning;
                menu.item(
                    PopupMenuItem::new(t("settings.saves.direction.force_download_short"))
                        .icon(Icon::new(IconName::CloudDownload).text_color(warn))
                        .on_click(move |_, window, cx| {
                            dl.update(cx, |this, cx| {
                                this.request_sync(SyncDirection::ForceDownload, window, cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(t("settings.saves.direction.force_upload_short"))
                        .icon(Icon::new(IconName::CloudUpload).text_color(warn))
                        .on_click(move |_, window, cx| {
                            ul.update(cx, |this, cx| {
                                this.request_sync(SyncDirection::ForceUpload, window, cx);
                            });
                        }),
                )
            });

        let selected_dir = self.direction;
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
                        muted_fg,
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
                        Button::new("save-sync-now")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::RefreshCw)
                            .label(if busy {
                                t("settings.saves.syncing")
                            } else {
                                t("settings.saves.sync_btn")
                            })
                            .loading(busy)
                            .disabled(disabled)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.request_sync(selected_dir, window, cx);
                            })),
                    ),
            )
            .when_some(reason, |v, r| {
                v.child(
                    h_flex()
                        .gap_1()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(Icon::new(IconName::Info).xsmall())
                        .child(t(r)),
                )
            })
            .when_some(self.result.clone(), |v, (ok, msg)| {
                v.child(
                    div()
                        .text_xs()
                        .text_color(if ok { muted_fg } else { danger })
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
