//! Game list row rendering and treemap tile frame helpers for `StoragePanel`.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, div, relative, rems,
};
use irori_core::util::format_bytes;
use irori_core::{GameId, Runner};
use irori_services::storage::{CleanedUp, GameSize};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::{Route, navigate};

use super::model::{chart_colors, played_label};
use super::{GAME_ROW_REM, IDLE_DAYS, THUMB_ART_PX};
use crate::treemap::Rect;

/// One game of the game list, ready to draw.
pub(super) struct GameRow {
    pub(super) game: GameSize,
    pub(super) drive_label: SharedString,
    pub(super) folder: Option<PathBuf>,
    pub(super) art_url: Option<String>,
    pub(super) can_uninstall: bool,
    pub(super) days: Option<i64>,
    pub(super) share: f32,
}

pub(super) fn game_row(
    ix: usize,
    row: &GameRow,
    show_drive_pill: bool,
    show_share_bar: bool,
    cx: &mut App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let hover = irori_ui::surface::hover_wash(cx);
    let chart_0 = chart_colors(cx)[0];
    let id: GameId = row.game.id.clone();
    let nav_id = id.clone();
    let folder = row.folder.clone();
    let thumb_art = row
        .art_url
        .as_deref()
        .and_then(|u| irori_ui::components::art_img(u, THUMB_ART_PX, false, cx));
    let thumb = h_flex()
        .w(rems(3.25))
        .h(rems(2.0))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius)
        .overflow_hidden()
        .bg(c.bg)
        .border_1()
        .border_color(c.hairline)
        .map(|box_| match thumb_art {
            Some(img) => box_.child(img.size_full().object_fit(ObjectFit::Cover)),
            None => box_.child(Icon::new(IconName::Gamepad2).small().text_color(c.muted)),
        });

    let open_tip = t("settings.storage.open_folder");
    let mut open_btn = CapsuleBtn::new(
        ElementId::Name(format!("storage-open-{ix}").into()),
        CapsuleBtnVariant::Ghost,
    );
    open_btn.icon = Some(IconName::FolderOpen);
    open_btn.a11y_label = Some(open_tip.clone());
    open_btn.tooltip = Some(open_tip);
    open_btn.disabled = folder.is_none();
    open_btn.on_click = Some(Box::new(move |_, _, cx| {
        if let Some(folder) = &folder {
            cx.open_with_system(folder);
        }
    }));

    let origin = match &id.runner {
        Runner::Sideload => t("settings.storage.source_manual"),
        Runner::Emulation => t("settings.storage.source_emulation"),
        Runner::Launchers => t("settings.storage.source_launchers"),
        store => SharedString::from(store.short_name().to_string()),
    };
    let uninstall_tip = if row.can_uninstall {
        t("settings.storage.uninstall")
    } else {
        t_args(
            "settings.storage.managed_by",
            &[(
                "store",
                if id.runner == Runner::Launchers {
                    origin.as_ref()
                } else {
                    id.runner.store_name()
                },
            )],
        )
    };
    let mut uninstall_btn = CapsuleBtn::new(
        ElementId::Name(format!("storage-uninstall-{ix}").into()),
        CapsuleBtnVariant::Ghost,
    );
    uninstall_btn.icon = Some(IconName::Trash);
    uninstall_btn.disabled = !row.can_uninstall;
    uninstall_btn.a11y_label = Some(uninstall_tip.clone());
    uninstall_btn.tooltip = Some(uninstall_tip);
    if row.can_uninstall {
        let uid = id.clone();
        uninstall_btn.on_click = Some(Box::new(move |_, w, cx| {
            irori_ui::hooks::uninstall(uid.clone(), w, cx)
        }));
    }

    let played_color = if row.days.is_none() || row.days.is_some_and(|d| d >= IDLE_DAYS) {
        c.warn_fg
    } else {
        c.muted
    };

    h_flex()
        .id(ElementId::Name(format!("storage-game-{ix}").into()))
        .w_full()
        .h(rems(GAME_ROW_REM))
        .px_4()
        .gap_3()
        .items_center()
        .hover(move |s| s.bg(hover))
        .when(ix > 0, |d| d.border_t_1().border_color(c.hairline))
        .child(
            h_flex()
                .id(ElementId::Name(format!("storage-page-{ix}").into()))
                .keyboard_focusable(cx)
                .cursor_pointer()
                .flex_1()
                .min_w_0()
                .gap_3()
                .items_center()
                .on_click(move |_, _, cx| navigate(Route::Game(nav_id.clone()), cx))
                .child(thumb)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .truncate()
                                .child(row.game.title.clone()),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .min_w_0()
                                .items_center()
                                .text_xs()
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(played_color)
                                        .child(played_label(row.days)),
                                )
                                .child(div().truncate().text_color(c.muted).child(origin))
                                .when(show_drive_pill, |h| {
                                    h.child(
                                        div()
                                            .flex_shrink_0()
                                            .px_2()
                                            .rounded_full()
                                            .bg(c.bg)
                                            .border_1()
                                            .border_color(c.hairline)
                                            .text_color(c.muted)
                                            .child(row.drive_label.clone()),
                                    )
                                }),
                        ),
                ),
        )
        .when(show_share_bar, |h| {
            h.child(
                div().w(rems(5.5)).flex_shrink_0().child(
                    div()
                        .w_full()
                        .h(rems(0.35))
                        .rounded_full()
                        .bg(c.muted_bg)
                        .overflow_hidden()
                        .child(div().h_full().w(relative(row.share)).bg(chart_0)),
                ),
            )
        })
        .child(
            div()
                .w(rems(5.25))
                .flex_shrink_0()
                .text_right()
                .text_sm()
                .font_medium()
                .child(format_bytes(row.game.bytes)),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .justify_end()
                .gap_1()
                .child(open_btn)
                .child(uninstall_btn),
        )
        .into_any_element()
}

/// What a finished cleanup says.
pub(super) fn cleaned_text(done: CleanedUp, reloaded_library: bool) -> SharedString {
    let (freed, trashed) = (format_bytes(done.freed), format_bytes(done.trashed));
    if reloaded_library && done.trashed == 0 {
        return t_args(
            "settings.storage.cleanup.freed_and_reloaded",
            &[("size", &freed)],
        );
    }
    match (done.freed > 0, done.trashed > 0) {
        (_, false) => t_args("settings.storage.freed", &[("size", &freed)]),
        (false, true) => t_args("settings.storage.trashed", &[("size", &trashed)]),
        (true, true) => t_args(
            "settings.storage.freed_and_trashed",
            &[("freed", &freed), ("trashed", &trashed)],
        ),
    }
}

pub(super) fn wrap_tile(rect: Rect, tile: AnyElement) -> AnyElement {
    div()
        .absolute()
        .left(relative(rect.x))
        .top(relative(rect.y))
        .w(relative(rect.w))
        .h(relative(rect.h))
        .p(rems(0.13))
        .child(tile)
        .into_any_element()
}

pub(super) fn tile_frame(radius: gpui_kit::Pixels, fill: Hsla) -> gpui_kit::Div {
    div()
        .relative()
        .size_full()
        .overflow_hidden()
        .rounded(radius)
        .bg(fill)
}

pub(super) fn tile_label(
    title: &str,
    bytes: u64,
    bg: Hsla,
    fg: Hsla,
    muted_fg: Hsla,
) -> AnyElement {
    v_flex()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .px_2()
        .py_1p5()
        .bg(gpui_kit::linear_gradient(
            180.,
            gpui_kit::linear_color_stop(bg.opacity(0.7), 0.),
            gpui_kit::linear_color_stop(bg, 1.),
        ))
        .text_xs()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(fg)
                .font_semibold()
                .child(title.to_string()),
        )
        .child(div().text_color(muted_fg).child(format_bytes(bytes)))
        .into_any_element()
}
