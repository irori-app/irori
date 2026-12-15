//! Shared capsule badges, hairline banners, and toast helpers for `mod_store`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window, div, rems,
};
use irori_services::RemovedModUndo;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_strong, icon_halo};
use irori_ui::toast::Toast;
use irori_ui::{backend, run};

use crate::common::notify_success;

/// Push an untitled error toast backed by [`irori_ui::toast::Toast`].
pub(super) fn push_error_toast(error: &anyhow::Error, window: &mut Window, cx: &mut App) {
    Toast::error(format!("{error:#}")).push(window, cx);
}

/// Push an info toast with an inline `Undo` button that restores a soft-removed mod.
pub(super) fn push_undo_remove_toast(undo: RemovedModUndo, window: &mut Window, cx: &mut App) {
    let name = undo.entry.name.clone();
    let b = backend(cx).clone();
    let undo_for_click = undo.clone();
    Toast::info(t_args(
        "manage.mod_store.removed_notice",
        &[("name", name.as_str())],
    ))
    .action(move |_, _, _| {
        let b = b.clone();
        let u = undo_for_click.clone();
        Button::new("mod-undo-remove")
            .primary()
            .xsmall()
            .rounded_full()
            .icon(IconName::Undo2)
            .label(t("manage.mod_store.undo"))
            .on_click(move |_, window, cx| {
                let b = b.clone();
                let u = u.clone();
                let task = run(cx, async move { b.undo_remove_mod(u).await });
                window
                    .spawn(cx, async move |cx| {
                        let res = task.await;
                        let _ = cx.update(|w, cx| match res {
                            Ok(()) => notify_success(t("manage.mod_store.restored"), w, cx),
                            Err(e) => push_error_toast(&e, w, cx),
                        });
                    })
                    .detach();
            })
    })
    .push(window, cx);
}

/// Compact `rounded_full()` translucent tonal pill badge (`tone.opacity(0.15)`
/// fill, `tone.opacity(0.45)` border, contrast-checked ink).
pub(super) fn tonal_badge(
    label: impl Into<SharedString>,
    tone: Hsla,
    icon: Option<IconName>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let fg = legible(
        tone,
        &[theme.background, theme.secondary],
        TEXT_CONTRAST,
        cx,
    );
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(tone.opacity(0.15))
        .border_1()
        .border_color(tone.opacity(0.45))
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .when_some(icon, |row, name| {
            row.child(Icon::new(name).xsmall().text_color(fg))
        })
        .child(label.into())
}

/// Compact `rounded_full()` neutral hairline badge for versions, providers,
/// and secondary metadata.
pub(super) fn neutral_badge(
    label: impl Into<SharedString>,
    icon: Option<IconName>,
    mono: bool,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let family = theme.mono_font_family.clone();
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(theme.muted.opacity(0.48))
        .border_1()
        .border_color(hairline_strong(cx))
        .text_xs()
        .font_medium()
        .text_color(muted)
        .when(mono, |el| el.font_family(family))
        .when_some(icon, |row, name| {
            row.child(Icon::new(name).xsmall().text_color(muted))
        })
        .child(label.into())
}

/// Translucent hairline status banner with a circular [`icon_halo`] and
/// optional trailing action element, replacing legacy `Alert::*` boxes.
pub(super) fn status_banner(
    id: impl Into<ElementId>,
    icon: IconName,
    tone: Hsla,
    message: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let fg = legible(
        tone,
        &[theme.background, theme.secondary],
        TEXT_CONTRAST,
        cx,
    );
    h_flex()
        .id(id)
        .w_full()
        .items_center()
        .justify_between()
        .gap_3()
        .px_3p5()
        .py_2p5()
        .rounded(theme.radius_lg)
        .bg(tone.opacity(0.10))
        .border_1()
        .border_color(tone.opacity(0.32))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2p5()
                .child(icon_halo(icon, tone, rems(1.5), cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_medium()
                        .text_color(fg)
                        .whitespace_normal()
                        .child(message.into()),
                ),
        )
        .children(trailing)
        .into_any_element()
}

/// Pinned Nexus in-app download progress banner with determinate bar.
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
    let fill = (pct.max(4) as f32) / 100.0;
    let theme = cx.theme();
    v_flex()
        .w_full()
        .flex_shrink_0()
        .gap_2()
        .px_3p5()
        .py_2p5()
        .rounded(theme.radius_lg)
        .bg(theme.primary.opacity(0.08))
        .border_1()
        .border_color(theme.primary.opacity(0.32))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2p5()
                        .text_xs()
                        .font_medium()
                        .child(icon_halo(IconName::Download, theme.primary, rems(1.45), cx))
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
                .bg(theme.muted)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .rounded_full()
                        .w(gpui_kit::relative(fill))
                        .bg(theme.primary),
                ),
        )
        .into_any_element()
}
