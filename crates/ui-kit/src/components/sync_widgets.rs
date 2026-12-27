//! Pure presentational sync transport widgets (status header, Folder, WebDAV,
//! and rclone rows) shared by Settings > Sync.

mod rows;

pub use rows::{
    sync_conflicts_card, sync_connection_top_row, sync_copies_bar, sync_copy_row, sync_device_row,
    sync_muted_notice, sync_newer_version_banner, sync_section_header, sync_sideload_added_actions,
    sync_sideload_pending_actions, sync_sideload_row,
};

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::action_button::{CapsuleBtn, CapsuleBtnExt as _};
use super::pill::{CAPSULE_RADIUS, PillTone, pill_div};
use super::setting_row::capsule_input_shell;
use super::settings_widgets::{
    ClickHandler, muted, settings_label_with_tooltip as label_with_tooltip,
};
use crate::style::{ICON_CONTRAST, legible};
use crate::tooltip::plain as plain_tooltip;

/// State rendered by [`sync_status_header`].
pub enum SyncStatusKind {
    Error {
        title: SharedString,
        error: SharedString,
        last_ok: Option<SharedString>,
    },
    Success {
        last_at: SharedString,
        summary: SharedString,
    },
    Idle {
        label: SharedString,
    },
}

/// Top-left status summary inside the sync connection card.
pub fn sync_status_header(
    status: SyncStatusKind,
    danger_fg: Hsla,
    success_fg: Hsla,
    cx: &App,
) -> AnyElement {
    let muted_fg = cx.theme().muted_foreground;
    match status {
        SyncStatusKind::Error {
            title,
            error,
            last_ok,
        } => {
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
                                .text_color(danger_fg),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(danger_fg)
                                .child(title),
                        ),
                )
                .child(div().text_xs().text_color(muted_fg).child(error));
            if let Some(ok) = last_ok {
                col = col.child(muted(ok, cx));
            }
            col.into_any_element()
        }
        SyncStatusKind::Success { last_at, summary } => h_flex()
            .flex_1()
            .min_w_0()
            .gap_2p5()
            .items_start()
            .child(
                Icon::new(IconName::CircleCheck)
                    .text_color(success_fg)
                    .mt_0p5(),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(div().text_sm().font_semibold().truncate().child(last_at))
                    .child(div().text_xs().text_color(muted_fg).child(summary)),
            )
            .into_any_element(),
        SyncStatusKind::Idle { label } => div()
            .flex_1()
            .min_w_0()
            .text_sm()
            .font_semibold()
            .child(label)
            .into_any_element(),
    }
}

/// Properties for [`sync_folder_row`].
pub struct SyncFolderProps {
    pub label: SharedString,
    pub hint: SharedString,
    pub folder: String,
    pub empty_label: SharedString,
    pub choose_label: SharedString,
    pub reset_label: SharedString,
    pub on_pick: ClickHandler,
    pub on_reset: ClickHandler,
}

/// Folder transport configuration row.
pub fn sync_folder_row(props: SyncFolderProps, cx: &App) -> AnyElement {
    let muted_fg = cx.theme().muted_foreground;
    let mono = cx.theme().mono_font_family.clone();
    let has_folder = !props.folder.is_empty();
    let folder_text: SharedString = if has_folder {
        props.folder.into()
    } else {
        props.empty_label
    };
    v_flex()
        .w_full()
        .px_4()
        .py_3()
        .gap_1p5()
        .child(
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
                            props.label,
                            Some((SharedString::new_static("sync-folder-hint"), props.hint)),
                            muted_fg,
                        ))
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .when(has_folder, |d| d.font_family(mono))
                                .truncate()
                                .child(folder_text),
                        ),
                )
                .child(
                    CapsuleBtn::outline("sync-folder", props.choose_label)
                        .btn_icon(IconName::FolderOpen)
                        .on_press(props.on_pick),
                )
                .when(has_folder, |row| {
                    row.child(
                        Button::new("sync-folder-reset")
                            .ghost()
                            .small()
                            .label(props.reset_label)
                            .on_click(props.on_reset),
                    )
                }),
        )
        .into_any_element()
}

/// Properties for [`sync_webdav_section`].
pub struct SyncWebDavProps<'a> {
    pub url_label: SharedString,
    pub url_hint: SharedString,
    pub url: &'a Entity<InputState>,
    pub username_label: SharedString,
    pub username: &'a Entity<InputState>,
    pub password_label: SharedString,
    pub password: &'a Entity<InputState>,
    pub saved_as: Option<SharedString>,
    pub forget_label: SharedString,
    pub save_label: SharedString,
    pub on_forget: ClickHandler,
    pub on_save: ClickHandler,
}

/// WebDAV transport configuration section.
pub fn sync_webdav_section(props: SyncWebDavProps<'_>, cx: &App) -> AnyElement {
    let muted_fg = cx.theme().muted_foreground;
    let login = match props.saved_as {
        Some(saved_as) => h_flex()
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
                    .child(saved_as),
            )
            .child(
                CapsuleBtn::ghost("sync-forget-login", props.forget_label)
                    .on_press(props.on_forget),
            )
            .into_any_element(),
        None => h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(
                capsule_input_shell(cx).flex_1().min_w_32().child(
                    Input::new(props.username)
                        .appearance(false)
                        .aria_label(props.username_label)
                        .w_full(),
                ),
            )
            .child(
                capsule_input_shell(cx).flex_1().min_w_32().child(
                    Input::new(props.password)
                        .appearance(false)
                        .aria_label(props.password_label)
                        .w_full(),
                ),
            )
            .child(
                CapsuleBtn::outline("sync-save-login", props.save_label)
                    .btn_icon(IconName::LogIn)
                    .on_press(props.on_save),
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
                    props.url_label.clone(),
                    Some((SharedString::new_static("sync-webdav-hint"), props.url_hint)),
                    muted_fg,
                ))
                .child(
                    capsule_input_shell(cx).w_full().child(
                        Input::new(props.url)
                            .appearance(false)
                            .aria_label(props.url_label)
                            .w_full(),
                    ),
                ),
        )
        .child(login)
        .into_any_element()
}

/// Callback invoked when clicking an rclone remote chip.
pub type RemoteSelectFn = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// State rendered by [`sync_rclone_section`].
pub enum SyncRcloneView<'a> {
    Looking(SharedString),
    Missing {
        title: SharedString,
        hint: SharedString,
        get_label: SharedString,
        choose_label: SharedString,
        again_label: SharedString,
        install_url: &'static str,
        on_choose: ClickHandler,
        on_again: ClickHandler,
    },
    Found {
        remote_label: SharedString,
        remote_hint: SharedString,
        found_pill: SharedString,
        program: SharedString,
        show_custom_path: bool,
        again_label: SharedString,
        no_remotes_label: SharedString,
        remote_input: &'a Entity<InputState>,
        remotes: Result<Vec<String>, String>,
        on_again: ClickHandler,
        on_select_remote: RemoteSelectFn,
    },
}

/// rclone transport configuration section.
pub fn sync_rclone_section(view: SyncRcloneView<'_>, cx: &App) -> AnyElement {
    let t = cx.theme();
    let mut out = v_flex().w_full().px_4().py_3().gap_2p5();
    match view {
        SyncRcloneView::Looking(label) => out = out.child(muted(label, cx)),
        SyncRcloneView::Missing {
            title,
            hint,
            get_label,
            choose_label,
            again_label,
            install_url,
            on_choose,
            on_again,
        } => {
            let info_fg = legible(t.info, &[t.secondary], ICON_CONTRAST, cx);
            out = out
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(Icon::new(IconName::Info).small().text_color(info_fg))
                        .child(label_with_tooltip(
                            title,
                            Some((SharedString::new_static("rclone-missing-tip"), hint)),
                            t.muted_foreground,
                        )),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            CapsuleBtn::primary("rclone-get", get_label)
                                .btn_icon(IconName::ExternalLink)
                                .on_press(move |_, _, cx| cx.open_url(install_url)),
                        )
                        .child(
                            CapsuleBtn::outline("rclone-choose", choose_label)
                                .btn_icon(IconName::FolderOpen)
                                .on_press(on_choose),
                        )
                        .child(
                            CapsuleBtn::ghost("rclone-again", again_label)
                                .btn_icon(IconName::RefreshCw)
                                .on_press(on_again),
                        ),
                );
        }
        SyncRcloneView::Found {
            remote_label,
            remote_hint,
            found_pill,
            program,
            show_custom_path,
            again_label,
            no_remotes_label,
            remote_input,
            remotes,
            on_again,
            on_select_remote,
        } => {
            let tip_prog = program.clone();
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
                                    remote_label.clone(),
                                    Some((
                                        SharedString::new_static("sync-rclone-hint"),
                                        remote_hint,
                                    )),
                                    t.muted_foreground,
                                ))
                                .child(
                                    pill_div(found_pill, PillTone::Success, None, false, cx)
                                        .id("rclone-status-pill")
                                        .tooltip(move |w, cx| {
                                            plain_tooltip(tip_prog.clone(), w, cx)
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
                                            .text_color(t.muted_foreground)
                                            .font_family(t.mono_font_family.clone())
                                            .truncate()
                                            .child(program),
                                    )
                                })
                                .child(
                                    CapsuleBtn::icon_only(
                                        "rclone-refresh",
                                        IconName::RefreshCw,
                                        again_label,
                                    )
                                    .xs()
                                    .on_press(on_again),
                                ),
                        ),
                )
                .child(
                    capsule_input_shell(cx).w_full().child(
                        Input::new(remote_input)
                            .appearance(false)
                            .aria_label(remote_label)
                            .w_full(),
                    ),
                );
            match remotes {
                Ok(list) if list.is_empty() => out = out.child(muted(no_remotes_label, cx)),
                Ok(list) => {
                    out = out.child(h_flex().gap_1p5().flex_wrap().children(
                        list.into_iter().enumerate().map(|(i, r)| {
                            let remote = r.clone();
                            let on_sel = Rc::clone(&on_select_remote);
                            Button::new(("rclone-remote", i))
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .label(r)
                                .on_click(move |_, w, cx| on_sel(remote.clone(), w, cx))
                        }),
                    ));
                }
                Err(e) => out = out.child(muted(SharedString::from(e), cx)),
            }
        }
    }
    out.into_any_element()
}
