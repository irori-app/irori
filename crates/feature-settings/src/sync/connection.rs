//! Card 1 of `Sync`: connection status, method selector (`Off | Folder |
//! WebDAV | rclone`), credentials/paths, device name, and playtime-only toggle.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div,
};
use irori_core::{SyncArtworkMode, SyncMode, SyncPrefs};
use irori_services_backups::backup_schedule::local_time;
use irori_services_backups::sync::rclone::INSTALL_URL as RCLONE_INSTALL_URL;
use irori_ui::components::{PillTone, pill_div};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::{UiColors, backend};

use crate::widgets::{
    CAPSULE_RADIUS, RowState, SegmentedOption, capsule_choice, capsule_input_shell, field_row,
    group_panel, label_with_tooltip, muted,
};

use super::{SyncPanel, counted};

const MODES: [SyncMode; 4] = [
    SyncMode::Off,
    SyncMode::Folder,
    SyncMode::Webdav,
    SyncMode::Rclone,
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
        }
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

        let top_row = if mode == SyncMode::Off {
            div()
                .w_full()
                .px_4()
                .py_3()
                .text_sm()
                .font_medium()
                .child(t("settings.sync.off_headline"))
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_3()
                .flex_wrap()
                .items_center()
                .justify_between()
                .child(if incomplete {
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
                })
                .child(
                    Button::new("sync-now")
                        .when(!incomplete, |b| b.primary())
                        .when(incomplete, |b| b.outline())
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::RefreshCw)
                        .label(if busy {
                            t("settings.sync.syncing")
                        } else {
                            t("settings.sync.now")
                        })
                        .loading(busy)
                        .disabled(busy || incomplete)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.sync_now(true, window, cx)),
                        ),
                )
                .into_any_element()
        };

        let mode_items = MODES.iter().enumerate().map(|(ix, &target)| {
            let label = match target {
                SyncMode::Off => t("settings.sync.mode_off"),
                SyncMode::Folder => t("settings.sync.mode_folder"),
                SyncMode::Webdav => SharedString::new_static("WebDAV"),
                SyncMode::Rclone => SharedString::new_static("rclone"),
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
                ..RowState::default()
            },
            capsule_choice(mode_items, false, cx),
            cx,
        );

        let mut card = group_panel(cx)
            .child(top_row)
            .child(sep(method_row.into_any_element()));

        if mode != SyncMode::Off
            && !incomplete
            && let Some(last) = &self.status.last
        {
            if last.newer_version {
                card = card.child(
                    h_flex()
                        .w_full()
                        .px_4()
                        .py_2p5()
                        .gap_2()
                        .items_start()
                        .border_t_1()
                        .border_color(c.hairline)
                        .bg(c.warning.opacity(0.08))
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .small()
                                .text_color(c.warn_fg)
                                .mt_0p5(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(c.warn_fg)
                                .child(t("settings.sync.newer_version")),
                        ),
                );
            }
            let unreadable: Vec<&str> = last
                .skipped
                .iter()
                .filter(|s| s.ends_with(".json"))
                .map(String::as_str)
                .collect();
            if !unreadable.is_empty() {
                card = card.child(
                    div()
                        .px_4()
                        .py_2()
                        .border_t_1()
                        .border_color(c.hairline)
                        .child(muted(
                            t_args(
                                "settings.sync.unreadable",
                                &[("files", &unreadable.join(", "))],
                            ),
                            cx,
                        )),
                );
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
                capsule_input_shell(cx)
                    .w_64()
                    .max_w_full()
                    .child(
                        Input::new(&self.device)
                            .id("sync-device-name")
                            .appearance(false)
                            .aria_label(t("settings.sync.device_name"))
                            .w_full(),
                    )
                    .into_any_element(),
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
            SyncMode::Folder => {
                let folder = prefs.folder.trim().to_string();
                let mono = cx.theme().mono_font_family.clone();
                h_flex()
                    .px_4()
                    .py_3()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(label_with_tooltip(
                                t("settings.sync.folder_label"),
                                Some((
                                    SharedString::new_static("sync-folder-hint"),
                                    t("settings.sync.folder_hint"),
                                )),
                                c.muted,
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .when(!folder.is_empty(), |d| d.font_family(mono))
                                    .truncate()
                                    .child(if folder.is_empty() {
                                        t("settings.sync.folder_none")
                                    } else {
                                        folder.into()
                                    }),
                            ),
                    )
                    .child(
                        Button::new("sync-folder")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::FolderOpen)
                            .label(t("settings.sync.choose_folder"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.pick_folder(window, cx)),
                            ),
                    )
                    .when(!prefs.folder.trim().is_empty(), |row| {
                        row.child(
                            Button::new("sync-folder-reset")
                                .ghost()
                                .small()
                                .label(t("settings.backup.use_default_folder"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    backend(cx).settings.update_app(|a| a.sync.folder.clear());
                                    this.devices = None;
                                    cx.notify();
                                })),
                        )
                    })
                    .into_any_element()
            }
            SyncMode::Webdav => {
                let login = match &self.saved_user {
                    Some(user) => h_flex()
                        .w_full()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(c.muted)
                                .child(t_args("settings.sync.login_saved_as", &[("user", user)])),
                        )
                        .child(
                            Button::new("sync-forget-login")
                                .ghost()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.sync.forget_login"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_forget_login(window, cx)
                                })),
                        )
                        .into_any_element(),
                    None => h_flex()
                        .w_full()
                        .gap_2()
                        .flex_wrap()
                        .items_center()
                        .child(
                            capsule_input_shell(cx).flex_1().min_w_32().child(
                                Input::new(&self.username)
                                    .appearance(false)
                                    .aria_label(t("settings.sync.username"))
                                    .w_full(),
                            ),
                        )
                        .child(
                            capsule_input_shell(cx).flex_1().min_w_32().child(
                                Input::new(&self.password)
                                    .appearance(false)
                                    .aria_label(t("settings.sync.password"))
                                    .w_full(),
                            ),
                        )
                        .child(
                            Button::new("sync-save-login")
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::LogIn)
                                .label(t("settings.sync.save_login"))
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.save_login(window, cx)),
                                ),
                        )
                        .into_any_element(),
                };
                v_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_2p5()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(label_with_tooltip(
                                t("settings.sync.webdav_url"),
                                Some((
                                    SharedString::new_static("sync-webdav-hint"),
                                    t("settings.sync.login_hint"),
                                )),
                                c.muted,
                            ))
                            .child(
                                capsule_input_shell(cx).w_full().child(
                                    Input::new(&self.url)
                                        .appearance(false)
                                        .aria_label(t("settings.sync.webdav_url"))
                                        .w_full(),
                                ),
                            ),
                    )
                    .child(login)
                    .into_any_element()
            }
            SyncMode::Rclone => div()
                .px_4()
                .py_3()
                .child(self.render_rclone(prefs, c, cx))
                .into_any_element(),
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
            Switch::new("sync-playtime-only")
                .checked(playtime_only)
                .accessibility_label(t("settings.sync.playtime_only"))
                .on_change(cx.listener(|this, on: &bool, window, cx| {
                    let on = *on;
                    backend(cx)
                        .settings
                        .update_app(|s| s.sync.playtime_only = on);
                    this.sync_now(false, window, cx);
                }))
                .into_any_element(),
            cx,
        )
        .into_any_element()
    }

    fn render_artwork_row(
        &self,
        artwork_mode: SyncArtworkMode,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                selected: artwork_mode == target,
                on_click: Box::new(cx.listener(move |this, _, window, cx| {
                    let b = backend(cx);
                    if b.settings.app().sync.artwork != target {
                        b.settings.update_app(|s| s.sync.artwork = target);
                        this.sync_now(false, window, cx);
                    }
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
            div()
                .debug_selector(|| "sync-game-settings".into())
                .child(
                    Switch::new("sync-game-settings")
                        .checked(enabled)
                        .accessibility_label(t("settings.sync.game_settings"))
                        .on_change(cx.listener(|this, on: &bool, window, cx| {
                            let on = *on;
                            backend(cx)
                                .settings
                                .update_app(|s| s.sync.game_settings = on);
                            this.sync_now(false, window, cx);
                        })),
                )
                .into_any_element(),
            cx,
        )
        .into_any_element()
    }

    fn render_sync_status_header(&self, busy: bool, c: UiColors, cx: &Context<Self>) -> AnyElement {
        match &self.status.last {
            Some(last) if last.error.is_some() => {
                let error = last.error.clone().unwrap_or_default();
                let mut col = v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Icon::new(IconName::CircleAlert)
                                    .small()
                                    .text_color(c.danger_fg),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(c.danger_fg)
                                    .child(t("settings.sync.failed")),
                            ),
                    )
                    .child(div().text_xs().text_color(c.muted).child(error));
                if let Some(ok) = &self.status.last_success {
                    col = col.child(muted(
                        t_args("settings.sync.last", &[("time", &local_time(ok))]),
                        cx,
                    ));
                }
                col.into_any_element()
            }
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
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .items_start()
                    .child(
                        Icon::new(IconName::CircleCheck)
                            .text_color(c.success_fg)
                            .mt_0p5(),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().text_sm().font_semibold().truncate().child(t_args(
                                "settings.sync.last",
                                &[("time", &local_time(&last.at))],
                            )))
                            .child(div().text_xs().text_color(c.muted).child(summary)),
                    )
                    .into_any_element()
            }
            None => div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .font_semibold()
                .child(if busy {
                    t("settings.sync.syncing")
                } else {
                    t("settings.sync.never")
                })
                .into_any_element(),
        }
    }

    /// rclone: found or how to get it, and the remote to sync with.
    fn render_rclone(
        &self,
        prefs: &SyncPrefs,
        c: UiColors,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let mut out = v_flex().w_full().gap_2p5();
        match &self.rclone {
            None => out = out.child(muted(t("settings.sync.rclone_looking"), cx)),
            Some(None) => {
                let info_fg = legible(c.info, &[c.secondary], ICON_CONTRAST, cx);
                out = out
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Icon::new(IconName::Info).small().text_color(info_fg))
                            .child(label_with_tooltip(
                                t("settings.sync.rclone_missing_title"),
                                Some((
                                    SharedString::new_static("rclone-missing-tip"),
                                    t("settings.sync.rclone_missing"),
                                )),
                                c.muted,
                            )),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                Button::new("rclone-get")
                                    .primary()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::ExternalLink)
                                    .label(t("settings.sync.rclone_get"))
                                    .on_click(|_, _, cx| cx.open_url(RCLONE_INSTALL_URL)),
                            )
                            .child(
                                Button::new("rclone-choose")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::FolderOpen)
                                    .label(t("settings.sync.rclone_choose"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.choose_rclone(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("rclone-again")
                                    .ghost()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::RefreshCw)
                                    .label(t("settings.sync.rclone_again"))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.look_for_rclone(cx)),
                                    ),
                            ),
                    );
            }
            Some(Some(info)) => {
                let found = match &info.version {
                    Some(v) => t_args("settings.sync.rclone_found", &[("version", v)]),
                    None => t("settings.sync.rclone_found_no_version"),
                };
                let program: SharedString = info.program.clone().into();
                let show_custom_path = !prefs.rclone_path.trim().is_empty();
                out = out
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .min_w_0()
                                    .child(label_with_tooltip(
                                        t("settings.sync.rclone_remote"),
                                        Some((
                                            SharedString::new_static("sync-rclone-hint"),
                                            t("settings.sync.rclone_hint"),
                                        )),
                                        c.muted,
                                    ))
                                    .child(
                                        pill_div(found, PillTone::Success, None, false, cx)
                                            .id("rclone-status-pill")
                                            .tooltip(move |window, cx| {
                                                irori_ui::tooltip::plain(
                                                    program.clone(),
                                                    window,
                                                    cx,
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .when(show_custom_path, |row| {
                                        row.child(
                                            div()
                                                .text_xs()
                                                .text_color(c.muted)
                                                .font_family(cx.theme().mono_font_family.clone())
                                                .truncate()
                                                .child(info.program.clone()),
                                        )
                                    })
                                    .child(
                                        Button::new("rclone-refresh")
                                            .ghost()
                                            .xsmall()
                                            .rounded(CAPSULE_RADIUS)
                                            .icon(IconName::RefreshCw)
                                            .accessibility_label(t("settings.sync.rclone_again"))
                                            .tooltip(t("settings.sync.rclone_again"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.look_for_rclone(cx)
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        capsule_input_shell(cx).w_full().child(
                            Input::new(&self.remote)
                                .appearance(false)
                                .aria_label(t("settings.sync.rclone_remote"))
                                .w_full(),
                        ),
                    );
                match &info.remotes {
                    Ok(remotes) if remotes.is_empty() => {
                        out = out.child(muted(t("settings.sync.rclone_no_remotes"), cx));
                    }
                    Ok(remotes) => {
                        out = out.child(h_flex().gap_1p5().flex_wrap().children(
                            remotes.iter().enumerate().map(|(i, r)| {
                                let remote = r.clone();
                                Button::new(("rclone-remote", i))
                                    .outline()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .label(r.clone())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.set_remote(remote.clone(), window, cx)
                                    }))
                            }),
                        ));
                    }
                    Err(e) => out = out.child(muted(SharedString::from(e.clone()), cx)),
                }
            }
        }
        out
    }
}
