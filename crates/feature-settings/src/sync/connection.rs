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
    Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div,
};
use irori_core::{SyncMode, SyncPrefs};
use irori_services::backup_schedule::local_time;
use irori_services::sync::rclone::INSTALL_URL as RCLONE_INSTALL_URL;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;

use crate::widgets::{
    CAPSULE_RADIUS, RowState, SegmentedOption, capsule_choice, capsule_input_shell, field_row,
    group_panel, label_with_tooltip, muted, plain_tooltip, semantic_pill_tag,
};

use super::{SyncPanel, counted};

const MODES: [SyncMode; 4] = [
    SyncMode::Off,
    SyncMode::Folder,
    SyncMode::Webdav,
    SyncMode::Rclone,
];

impl SyncPanel {
    pub(super) fn render_connection_card(
        &self,
        prefs: &SyncPrefs,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let border = hairline_color(cx);
        let muted_fg = theme.muted_foreground;
        let success = legible(theme.success, &[theme.secondary], ICON_CONTRAST, cx);
        let warning_fg = legible(theme.warning, &[theme.secondary], TEXT_CONTRAST, cx);
        let mode = prefs.mode;
        let rclone_missing = mode == SyncMode::Rclone && matches!(self.rclone, Some(None));

        // Row 1: When Off -> calm headline; when active -> status + "Sync now"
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
            let status_left = self.render_sync_status_header(busy, success, muted_fg, cx);
            h_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_3()
                .flex_wrap()
                .items_center()
                .justify_between()
                .child(status_left)
                .child(
                    Button::new("sync-now")
                        .when(!rclone_missing, |b| b.primary())
                        .when(rclone_missing, |b| b.outline())
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::RefreshCw)
                        .label(if busy {
                            t("settings.sync.syncing")
                        } else {
                            t("settings.sync.now")
                        })
                        .loading(busy)
                        .disabled(busy || rclone_missing)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.sync_now(true, window, cx)),
                        ),
                )
                .into_any_element()
        };

        // Row 2: Sync method selector
        let mode_items: Vec<SegmentedOption> = MODES
            .iter()
            .enumerate()
            .map(|(ix, m)| {
                let label = match m {
                    SyncMode::Off => t("settings.sync.mode_off"),
                    SyncMode::Folder => t("settings.sync.mode_folder"),
                    SyncMode::Webdav => SharedString::new_static("WebDAV"),
                    SyncMode::Rclone => SharedString::new_static("rclone"),
                };
                let target = *m;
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
            })
            .collect();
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
            .child(div().border_t_1().border_color(border).child(method_row));

        // Optional status alerts (newer version, unreadable files)
        if mode != SyncMode::Off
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
                        .border_color(border)
                        .bg(theme.warning.opacity(0.08))
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .small()
                                .text_color(warning_fg)
                                .mt_0p5(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(warning_fg)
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
                card = card.child(div().px_4().py_2().border_t_1().border_color(border).child(
                    muted(
                        t_args(
                            "settings.sync.unreadable",
                            &[("files", &unreadable.join(", "))],
                        ),
                        cx,
                    ),
                ));
            }
        }

        // Row 3: Method-specific connection controls
        match mode {
            SyncMode::Off => {}
            SyncMode::Folder => {
                let folder = prefs.folder.trim().to_string();
                let mono = cx.theme().mono_font_family.clone();
                card = card.child(
                    div().border_t_1().border_color(border).child(
                        v_flex().w_full().px_4().py_3().gap_1p5().child(
                            h_flex()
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
                                            muted_fg,
                                        ))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted_fg)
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
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.pick_folder(window, cx)
                                        })),
                                ),
                        ),
                    ),
                );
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
                                .text_color(muted_fg)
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
                card = card.child(
                    div().border_t_1().border_color(border).child(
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
                                        muted_fg,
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
                            .child(login),
                    ),
                );
            }
            SyncMode::Rclone => {
                card = card.child(
                    div()
                        .border_t_1()
                        .border_color(border)
                        .px_4()
                        .py_3()
                        .child(self.render_rclone(prefs, cx)),
                );
            }
        }

        // Rows 4 & 5: Device name & playtime-only toggle (when active)
        if mode != SyncMode::Off {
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
            let playtime_row = field_row(
                RowState {
                    label: t("settings.sync.playtime_only"),
                    tooltip: Some((
                        SharedString::new_static("sync-playtime-only"),
                        t("settings.sync.playtime_only_help"),
                    )),
                    ..RowState::default()
                },
                Switch::new("sync-playtime-only")
                    .checked(prefs.playtime_only)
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
            );
            card = card
                .child(div().border_t_1().border_color(border).child(device_row))
                .child(div().border_t_1().border_color(border).child(playtime_row));
        }

        card
    }

    fn render_sync_status_header(
        &self,
        busy: bool,
        success: gpui_kit::Hsla,
        muted_fg: gpui_kit::Hsla,
        cx: &Context<Self>,
    ) -> gpui_kit::AnyElement {
        match &self.status.last {
            Some(last) if last.error.is_some() => {
                let error = last.error.clone().unwrap_or_default();
                let danger = legible(
                    cx.theme().danger,
                    &[cx.theme().secondary],
                    TEXT_CONTRAST,
                    cx,
                );
                let mut col = v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Icon::new(IconName::CircleAlert).small().text_color(danger))
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(danger)
                                    .child(t("settings.sync.failed")),
                            ),
                    )
                    .child(div().text_xs().text_color(muted_fg).child(error));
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
                            .text_color(success)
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
                            .child(div().text_xs().text_color(muted_fg).child(summary)),
                    )
                    .into_any_element()
            }
            None if !busy => div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .font_semibold()
                .child(t("settings.sync.never"))
                .into_any_element(),
            None => v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child(t("settings.sync.syncing")),
                )
                .into_any_element(),
        }
    }

    /// rclone: found or how to get it, and the remote to sync with.
    fn render_rclone(&self, prefs: &SyncPrefs, cx: &Context<Self>) -> impl IntoElement {
        let muted_fg = cx.theme().muted_foreground;
        let mut out = v_flex().w_full().gap_2p5();
        match &self.rclone {
            None => out = out.child(muted(t("settings.sync.rclone_looking"), cx)),
            Some(None) => {
                let info_fg = legible(cx.theme().info, &[cx.theme().secondary], ICON_CONTRAST, cx);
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
                                muted_fg,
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
                                        muted_fg,
                                    ))
                                    .child(
                                        div()
                                            .id("rclone-status-pill")
                                            .tooltip(move |window, cx| {
                                                plain_tooltip(program.clone(), window, cx)
                                            })
                                            .child(semantic_pill_tag(
                                                found,
                                                cx.theme().success,
                                                cx,
                                            )),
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
                                                .text_color(muted_fg)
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
