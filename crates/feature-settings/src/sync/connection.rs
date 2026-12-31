//! Card 1 of `Sync`: connection status, method selector (Off / Folder /
//! WebDAV / rclone / Google Drive), device name, playtime-only, artwork, and
//! game-settings toggles.

use std::rc::Rc;

use gpui_kit::component::StyledExt as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div,
};
use irori_services_backups::backup_schedule::local_time;
use irori_settings_schema::{SyncArtworkMode, SyncMode, SyncPrefs};
use irori_ui::components::gdrive_sync::{sync_switch_control, sync_text_field_control};
use irori_ui::components::sync_widgets::{
    SyncFolderProps, SyncRcloneView, SyncStatusKind, SyncWebDavProps, sync_connection_top_row,
    sync_folder_row, sync_muted_notice, sync_newer_version_banner, sync_rclone_section,
    sync_status_header, sync_webdav_section,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{UiColors, backend};

use crate::widgets::{RowState, SegmentedOption, capsule_choice, field_row, group_panel};

use super::SyncPanel;
use super::copies::counted;

const RCLONE_INSTALL_URL: &str = "https://rclone.org/install/";

const MODES: [SyncMode; 5] = [
    SyncMode::Off,
    SyncMode::Folder,
    SyncMode::Webdav,
    SyncMode::Rclone,
    SyncMode::GoogleDrive,
];

const ARTWORK_MODES: [SyncArtworkMode; 3] = [
    SyncArtworkMode::Off,
    SyncArtworkMode::LinksOnly,
    SyncArtworkMode::LinksAndFiles,
];

impl SyncPanel {
    pub(crate) fn can_sync(&self, cx: &gpui_kit::App) -> bool {
        let p = &backend(cx).settings.app().sync;
        match p.mode {
            SyncMode::Off => false,
            SyncMode::Folder => !p.folder.trim().is_empty(),
            SyncMode::Webdav => {
                let url = p.webdav_url.trim();
                (url.starts_with("https://") || url.starts_with("http://"))
                    && url::Url::parse(url).is_ok_and(|u| u.has_host())
            }
            SyncMode::Rclone => {
                !matches!(self.rclone, Some(None))
                    && irori_services_backups::sync::rclone::is_remote(&p.rclone_remote)
            }
            SyncMode::GoogleDrive => {
                self.gdrive.account.is_some()
                    && self.gdrive.signing_in.is_none()
                    && !self.is_gdrive_session_expired()
            }
        }
    }

    pub(crate) fn is_gdrive_session_expired(&self) -> bool {
        self.status
            .last
            .as_ref()
            .is_some_and(|last| last.session_expired)
    }

    #[cfg(test)]
    pub(crate) fn sync_unavailable_for_mode(&self, mode: SyncMode) -> bool {
        let rclone_missing = mode == SyncMode::Rclone && matches!(self.rclone, Some(None));
        let gdrive_unready = mode == SyncMode::GoogleDrive
            && (self.gdrive.account.is_none()
                || self.gdrive.signing_in.is_some()
                || self.is_gdrive_session_expired());
        rclone_missing || gdrive_unready
    }

    fn render_top_row(
        &self,
        mode: SyncMode,
        incomplete: bool,
        busy: bool,
        c: UiColors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if mode == SyncMode::Off {
            return Some(
                div()
                    .w_full()
                    .px_4()
                    .py_3()
                    .text_sm()
                    .font_medium()
                    .child(t("settings.sync.off_headline"))
                    .into_any_element(),
            );
        }
        if mode == SyncMode::GoogleDrive && incomplete {
            return None;
        }
        let left = if incomplete {
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(c.warn_fg)
                .debug_selector(|| "sync-incomplete".into())
                .child(t("settings.sync.incomplete"))
                .into_any_element()
        } else {
            self.render_sync_status_header(busy, c, cx)
        };
        let label = if busy {
            t("settings.sync.syncing")
        } else {
            t("settings.sync.now")
        };
        Some(
            sync_connection_top_row(
                left,
                label,
                incomplete,
                busy,
                Box::new(cx.listener(|this, _, window, cx| this.sync_now(true, window, cx))),
            )
            .into_any_element(),
        )
    }

    pub(super) fn render_connection_card(
        &self,
        prefs: &SyncPrefs,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let c = UiColors::of(cx);
        let mode = prefs.mode;
        let incomplete = mode != SyncMode::Off && !self.can_sync(cx);
        let sep = |el: AnyElement| div().border_t_1().border_color(c.hairline).child(el);
        let top_row = self.render_top_row(mode, incomplete, busy, c, cx);

        let mode_items = MODES.iter().enumerate().map(|(ix, &target)| {
            let label = match target {
                SyncMode::Off => t("settings.sync.mode_off"),
                SyncMode::Folder => t("settings.sync.mode_folder"),
                SyncMode::Webdav => SharedString::new_static("WebDAV"),
                SyncMode::Rclone => SharedString::new_static("rclone"),
                SyncMode::GoogleDrive => SharedString::new_static("Google Drive"),
            };
            SegmentedOption {
                id: ElementId::Name(format!("sync-mode-{ix}").into()),
                debug_id: format!("sync-mode-{ix}"),
                label,
                tooltip: None,
                selected: mode == target,
                on_click: Box::new(cx.listener(move |this, _, window, cx| {
                    this.set_mode(target, window, cx);
                })),
            }
        });
        let method_row = field_row(
            RowState {
                label: t("settings.sync.method_label"),
                tooltip: Some((
                    SharedString::new_static("sync-method"),
                    t("settings.sync.method_help"),
                )),
                stacked: true,
                ..RowState::default()
            },
            div()
                .w_full()
                .child(capsule_choice(mode_items, false, cx))
                .into_any_element(),
            cx,
        );

        let mut card = group_panel(cx);
        let method_el = method_row.into_any_element();
        if let Some(top) = top_row {
            card = card.child(top).child(sep(method_el));
        } else {
            card = card.child(method_el);
        }

        if mode != SyncMode::Off
            && !incomplete
            && let Some(last) = &self.status.last
        {
            if last.newer_version {
                card = card.child(sync_newer_version_banner(
                    t("settings.sync.newer_version"),
                    c.warn_fg,
                    c.warning.opacity(0.08),
                    cx,
                ));
            }
            let unreadable: Vec<&str> = last
                .skipped
                .iter()
                .filter(|s| s.ends_with(".json"))
                .map(String::as_str)
                .collect();
            if !unreadable.is_empty() {
                card = card.child(sync_muted_notice(
                    t_args(
                        "settings.sync.unreadable",
                        &[("files", &unreadable.join(", "))],
                    ),
                    cx,
                ));
            }
        }

        if mode != SyncMode::Off {
            card = card.child(sep(self.render_transport(prefs, c, cx)));
            let device_row = field_row(
                RowState {
                    label: t("settings.sync.device_name"),
                    tooltip: Some((
                        SharedString::new_static("sync-device-name"),
                        t("settings.sync.device_name_hint"),
                    )),
                    ..RowState::default()
                },
                sync_text_field_control(
                    &self.device,
                    "sync-device-name",
                    t("settings.sync.device_name"),
                    cx,
                ),
                cx,
            );
            card = card
                .child(sep(device_row.into_any_element()))
                .child(sep(self.render_playtime_row(prefs.playtime_only, cx)));
            if !prefs.playtime_only {
                card = card
                    .child(sep(self.render_artwork_row(prefs.artwork, cx)))
                    .child(sep(self.render_game_settings_row(prefs.game_settings, cx)));
            }
        }

        card
    }

    fn render_transport(
        &self,
        prefs: &SyncPrefs,
        c: UiColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match prefs.mode {
            SyncMode::Off => div().into_any_element(),
            SyncMode::Folder => sync_folder_row(
                SyncFolderProps {
                    label: t("settings.sync.folder_label"),
                    hint: t("settings.sync.folder_hint"),
                    folder: prefs.folder.trim().to_string(),
                    empty_label: t("settings.sync.folder_none"),
                    choose_label: t("settings.sync.choose_folder"),
                    reset_label: t("settings.backup.use_default_folder"),
                    on_pick: Box::new(cx.listener(|this, _, w, cx| this.pick_folder(w, cx))),
                    on_reset: Box::new(cx.listener(|this, _, _, cx| {
                        backend(cx).settings.update_app(|a| a.sync.folder.clear());
                        this.devices = None;
                        cx.notify();
                    })),
                },
                cx,
            ),
            SyncMode::Webdav => sync_webdav_section(
                SyncWebDavProps {
                    url_label: t("settings.sync.webdav_url"),
                    url_hint: t("settings.sync.login_hint"),
                    url: &self.url,
                    username_label: t("settings.sync.username"),
                    username: &self.username,
                    password_label: t("settings.sync.password"),
                    password: &self.password,
                    saved_as: self
                        .saved_user
                        .as_deref()
                        .map(|user| t_args("settings.sync.login_saved_as", &[("user", user)])),
                    forget_label: t("settings.sync.forget_login"),
                    save_label: t("settings.sync.save_login"),
                    on_forget: Box::new(
                        cx.listener(|this, _, w, cx| this.confirm_forget_login(w, cx)),
                    ),
                    on_save: Box::new(cx.listener(|this, _, w, cx| this.save_login(w, cx))),
                },
                cx,
            ),
            SyncMode::Rclone => self.render_rclone(prefs, cx),
            SyncMode::GoogleDrive => self.render_gdrive(c, cx),
        }
    }

    fn render_playtime_row(&self, playtime_only: bool, cx: &mut Context<Self>) -> AnyElement {
        field_row(
            RowState {
                label: t("settings.sync.playtime_only"),
                tooltip: Some((
                    SharedString::new_static("sync-playtime-only"),
                    t("settings.sync.playtime_only_help"),
                )),
                ..RowState::default()
            },
            sync_switch_control(
                "sync-playtime-only",
                playtime_only,
                t("settings.sync.playtime_only"),
                false,
                Box::new(cx.listener(|this, on: &bool, window, cx| {
                    let on = *on;
                    backend(cx)
                        .settings
                        .update_app(|s| s.sync.playtime_only = on);
                    this.sync_now(false, window, cx);
                })),
            ),
            cx,
        )
        .into_any_element()
    }

    fn render_artwork_row(&self, artwork: SyncArtworkMode, cx: &mut Context<Self>) -> AnyElement {
        let artwork_items = ARTWORK_MODES.iter().enumerate().map(|(ix, &target)| {
            let label = match target {
                SyncArtworkMode::Off => t("settings.sync.artwork.off"),
                SyncArtworkMode::LinksOnly => t("settings.sync.artwork.links"),
                SyncArtworkMode::LinksAndFiles => t("settings.sync.artwork.links_and_files"),
            };
            SegmentedOption {
                id: ElementId::Name(format!("sync-artwork-{ix}").into()),
                debug_id: format!("sync-artwork-{ix}"),
                label,
                tooltip: None,
                selected: artwork == target,
                on_click: Box::new(cx.listener(move |this, _, window, cx| {
                    backend(cx).settings.update_app(|s| s.sync.artwork = target);
                    this.sync_now(false, window, cx);
                })),
            }
        });
        field_row(
            RowState {
                label: t("settings.sync.artwork.label"),
                tooltip: Some((
                    SharedString::new_static("sync-artwork"),
                    t("settings.sync.artwork.help"),
                )),
                ..RowState::default()
            },
            capsule_choice(artwork_items, false, cx),
            cx,
        )
        .into_any_element()
    }

    fn render_game_settings_row(&self, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        field_row(
            RowState {
                label: t("settings.sync.game_settings"),
                tooltip: Some((
                    SharedString::new_static("sync-game-settings"),
                    t("settings.sync.game_settings_help"),
                )),
                ..RowState::default()
            },
            sync_switch_control(
                "sync-game-settings",
                enabled,
                t("settings.sync.game_settings"),
                true,
                Box::new(cx.listener(|this, on: &bool, window, cx| {
                    let on = *on;
                    backend(cx)
                        .settings
                        .update_app(|s| s.sync.game_settings = on);
                    this.sync_now(false, window, cx);
                })),
            ),
            cx,
        )
        .into_any_element()
    }

    fn render_sync_status_header(&self, busy: bool, c: UiColors, cx: &Context<Self>) -> AnyElement {
        let kind = match &self.status.last {
            Some(last) if last.error.is_some() => SyncStatusKind::Error {
                title: t("settings.sync.failed"),
                error: last.error.clone().unwrap_or_default().into(),
                last_ok: self
                    .status
                    .last_success
                    .as_deref()
                    .map(|ok| t_args("settings.sync.last", &[("time", &local_time(ok))])),
            },
            Some(last) => {
                let summary = if last.changed == 0 && last.sessions_added == 0 {
                    t("settings.sync.nothing_new")
                } else if last.sessions_added == 0 {
                    counted(
                        "settings.sync.changes_one",
                        "settings.sync.changes_other",
                        last.changed,
                    )
                } else {
                    counted(
                        "settings.sync.sessions_one",
                        "settings.sync.sessions_other",
                        last.sessions_added,
                    )
                };
                SyncStatusKind::Success {
                    last_at: t_args("settings.sync.last", &[("time", &local_time(&last.at))]),
                    summary,
                }
            }
            None => SyncStatusKind::Idle {
                label: if busy {
                    t("settings.sync.syncing")
                } else {
                    t("settings.sync.never")
                },
            },
        };
        sync_status_header(kind, c.danger_fg, c.success_fg, cx)
    }

    fn render_rclone(&self, prefs: &SyncPrefs, cx: &Context<Self>) -> AnyElement {
        let view = match &self.rclone {
            None => SyncRcloneView::Looking(t("settings.sync.rclone_looking")),
            Some(None) => SyncRcloneView::Missing {
                title: t("settings.sync.rclone_missing_title"),
                hint: t("settings.sync.rclone_missing"),
                get_label: t("settings.sync.rclone_get"),
                choose_label: t("settings.sync.rclone_choose"),
                again_label: t("settings.sync.rclone_again"),
                install_url: RCLONE_INSTALL_URL,
                on_choose: Box::new(cx.listener(|this, _, w, cx| this.choose_rclone(w, cx))),
                on_again: Box::new(cx.listener(|this, _, _, cx| this.look_for_rclone(cx))),
            },
            Some(Some(info)) => {
                let entity = cx.entity().downgrade();
                SyncRcloneView::Found {
                    remote_label: t("settings.sync.rclone_remote"),
                    remote_hint: t("settings.sync.rclone_hint"),
                    found_pill: match &info.version {
                        Some(v) => t_args("settings.sync.rclone_found", &[("version", v)]),
                        None => t("settings.sync.rclone_found_no_version"),
                    },
                    program: info.program.clone().into(),
                    show_custom_path: !prefs.rclone_path.trim().is_empty(),
                    again_label: t("settings.sync.rclone_again"),
                    no_remotes_label: t("settings.sync.rclone_no_remotes"),
                    remote_input: &self.remote,
                    remotes: info.remotes.clone(),
                    on_again: Box::new(cx.listener(|this, _, _, cx| this.look_for_rclone(cx))),
                    on_select_remote: Rc::new(move |remote, w, cx| {
                        if let Err(e) = entity.update(cx, |this, cx| this.set_remote(remote, w, cx))
                        {
                            tracing::debug!("SyncPanel closed before rclone select: {e:#}");
                        }
                    }),
                }
            }
        };
        sync_rclone_section(view, cx)
    }
}
