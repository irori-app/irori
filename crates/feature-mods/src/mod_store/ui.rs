//! Shared capsule badges, hairline banners, art frames, and toast helpers for `mod_store`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, App, Div, ElementId, Hsla, Img, IntoElement as _, ObjectFit, ParentElement as _,
    Rems, SharedString, Styled as _, StyledImage as _, Window, div, rems,
};
use irori_services_mods::ModStoreCard;
use irori_services_mods::ModsServiceExt as _;
use irori_services_mods::{ModsView, RemovedModUndo, format_compact_count};
use irori_ui::components::{PillTone, pill_div, status_banner as ui_status_banner};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{icon_halo, surface_box};
use irori_ui::theme::UiColors;
use irori_ui::toast::Toast;
use irori_ui::{backend, run};

use crate::common::{notify_success, row_between};

pub(super) fn push_error_toast(error: &anyhow::Error, window: &mut Window, cx: &mut App) {
    Toast::error(format!("{error:#}")).push(window, cx);
}

pub(super) fn install_outcome_summary(names: &[String], fallback: &str) -> SharedString {
    if names.len() <= 1 {
        t_args(
            "manage.mod_store.installed_one",
            &[(
                "name",
                names.first().map(String::as_str).unwrap_or(fallback),
            )],
        )
    } else {
        t_args(
            "manage.mod_store.installed_many",
            &[
                ("name", fallback),
                ("count", &(names.len() - 1).to_string()),
            ],
        )
    }
}

pub(super) fn sync_card_installed(card: &mut ModStoreCard, view: Option<&ModsView>) {
    if matches!(
        card.action,
        irori_services_mods::ModStoreAction::SteamWorkshopSubscribe { .. }
    ) {
        return;
    }
    let found = view.and_then(|v| {
        v.list
            .find_source(&super::catalog::store_mod_source(&card.action))
    });
    card.installed_mod_id = found.map(|m| m.id.clone());
    card.installed_version = found.and_then(|m| m.version.clone());
    if found.is_none() {
        card.has_update = false;
    } else if let (Some(ins_ver), Some(latest)) =
        (card.installed_version.as_deref(), card.version.as_deref())
    {
        card.has_update = !latest.is_empty() && ins_ver != latest;
    }
}

pub(super) fn window_rem_width(window: &Window) -> f32 {
    let rem_px: f32 = window.rem_size().into();
    let vis_w_px: f32 = irori_ui::style::visible_size(window).width.into();
    vis_w_px / rem_px.max(1.0)
}

pub(super) fn grid_cols_for_pane(window: &Window, min_card_rem: f32, max_cols: usize) -> usize {
    let avail_rem = (window_rem_width(window) - 8.75).max(16.0);
    ((avail_rem / min_card_rem).floor() as usize).clamp(1, max_cols)
}

pub(super) fn push_undo_remove_toast(
    undo: RemovedModUndo,
    game: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let (name, b) = (undo.entry.name.clone(), backend(cx));
    let in_flight = std::rc::Rc::new(std::cell::Cell::new(false));
    Toast::info(format!(
        "{} · {game}",
        t_args(
            "manage.mod_store.removed_notice",
            &[("name", name.as_str())]
        )
    ))
    .action(move |_, _, cx| {
        let note = cx.entity().downgrade();
        let busy = in_flight.clone();
        let (b, u) = (b.clone(), undo.clone());
        Button::new("mod-undo-remove")
            .primary()
            .xsmall()
            .rounded_full()
            .icon(IconName::Undo2)
            .label(t("manage.mod_store.undo"))
            .on_click(move |_, window, cx| {
                if busy.replace(true) {
                    return;
                }
                let busy = busy.clone();
                let note = note.clone();
                let (b, u) = (b.clone(), u.clone());
                let task = run(cx, async move { b.undo_remove_mod(u).await });
                window
                    .spawn(cx, async move |cx| {
                        let res = task.await;
                        let _ = cx.update(|w, cx| match res {
                            Ok(()) => {
                                if let Err(e) = note.update(cx, |n, cx| n.dismiss(w, cx)) {
                                    tracing::debug!(?e, "Undo notification already closed");
                                }
                                notify_success(t("manage.mod_store.restored"), w, cx)
                            }
                            Err(e) => {
                                busy.set(false);
                                push_error_toast(&e, w, cx)
                            }
                        });
                    })
                    .detach();
            })
    })
    .push(window, cx);
}

pub(super) fn tonal_badge(
    label: impl Into<SharedString>,
    tone: Hsla,
    icon: Option<IconName>,
    cx: &App,
) -> Div {
    pill_div(label.into(), PillTone::Custom(tone), icon, false, cx)
}

pub(super) fn neutral_badge(
    label: impl Into<SharedString>,
    icon: Option<IconName>,
    mono: bool,
    cx: &App,
) -> Div {
    pill_div(label.into(), PillTone::Neutral, icon, mono, cx)
}

pub(super) fn status_banner(
    id: impl Into<ElementId>,
    icon: IconName,
    tone: Hsla,
    message: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    ui_status_banner(
        id.into(),
        icon,
        PillTone::Custom(tone),
        message.into(),
        trailing,
        cx,
    )
}

pub(super) fn art_frame(art: Option<Img>, fallback: IconName, icon_size: Size, cx: &App) -> Div {
    let c = UiColors::of(cx);
    div()
        .rounded(cx.theme().radius)
        .overflow_hidden()
        .bg(c.muted_bg)
        .border_1()
        .border_color(c.hairline)
        .child(match art {
            Some(img) => img
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(c.muted)
                .child(Icon::new(fallback).with_size(icon_size))
                .into_any_element(),
        })
}

pub(super) fn sized_art_frame(
    art: Option<Img>,
    w: Rems,
    h: Rems,
    fallback: IconName,
    icon_size: Size,
    cx: &App,
) -> Div {
    art_frame(art, fallback, icon_size, cx)
        .w(w)
        .h(h)
        .flex_shrink_0()
}

pub(super) fn empty_surface(message: SharedString, cx: &App) -> Div {
    surface_box(cx)
        .w_full()
        .p_6()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(message)
}

pub(super) fn metric_chip(icon: IconName, count: u64) -> Div {
    h_flex()
        .items_center()
        .gap_1()
        .child(Icon::new(icon).xsmall().flex_shrink_0())
        .child(format_compact_count(count))
}

pub(super) fn search_icon(cx: &App) -> AnyElement {
    Icon::new(IconName::Search)
        .xsmall()
        .text_color(cx.theme().muted_foreground.opacity(0.85))
        .into_any_element()
}

pub(super) fn nexus_download_banner(
    prog: &super::nexus_window::NexusDownloadStatus,
    cx: &App,
) -> AnyElement {
    let pct = prog.percent.min(100);
    let mb = |b: u64| format!("{:.1} MB", b as f64 / (1024.0 * 1024.0));
    let detail = if prog.total > 0 {
        format!("{pct}% · {} / {}", mb(prog.received), mb(prog.total))
    } else if prog.received > 0 {
        mb(prog.received)
    } else {
        format!("{pct}%")
    };
    let c = UiColors::of(cx);
    v_flex()
        .w_full()
        .flex_shrink_0()
        .gap_2()
        .px_3p5()
        .py_2p5()
        .rounded(cx.theme().radius_lg)
        .bg(c.primary.opacity(0.08))
        .border_1()
        .border_color(c.primary.opacity(0.32))
        .child(
            row_between()
                .gap_3()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2p5()
                        .text_xs()
                        .font_medium()
                        .child(icon_halo(IconName::Download, c.primary, rems(1.45), cx))
                        .child(div().truncate().child(t_args(
                            "manage.mod_store.nexus.downloading_in_app",
                            &[("name", prog.name.as_str())],
                        ))),
                )
                .child(neutral_badge(detail, None, true, cx)),
        )
        .child(
            div()
                .w_full()
                .h(rems(0.3))
                .rounded_full()
                .bg(c.muted_bg)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .rounded_full()
                        .w(gpui_kit::relative((pct.max(4) as f32) / 100.0))
                        .bg(c.primary),
                ),
        )
        .into_any_element()
}
