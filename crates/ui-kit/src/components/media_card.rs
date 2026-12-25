//! Pure visual layout primitives for desktop media pickers (`Preview video`,
//! `Theme music`, `ffmpeg` hint banner, and music capsules).

use gpui_kit::assets::IconName;
use gpui_kit::component::Size;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ExternalPaths, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, Styled as _, Window, div, rems,
};

use super::dialog_controls::{DialogBtnExt as _, icon_btn, outline_btn};
use crate::style::{KeyboardFocusable as _, UiColors};
use crate::surface::icon_halo;

/// Outer tonal container for compact `Preview video` / `Theme music` cards.
pub fn media_card_shell(
    has_active: bool,
    has_warning: bool,
    icon: IconName,
    title: SharedString,
    badge: Option<AnyElement>,
    cx: &App,
) -> Div {
    let c = UiColors::of(cx);
    v_flex()
        .flex_1()
        .min_w_0()
        .p_2()
        .gap_2()
        .rounded_xl()
        .bg(if has_active && !has_warning {
            c.primary.opacity(0.05)
        } else {
            c.secondary.opacity(0.45)
        })
        .border_1()
        .border_color(if has_warning {
            c.warning.opacity(0.55)
        } else if has_active {
            c.primary.opacity(0.45)
        } else {
            c.hairline
        })
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_1()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .child(Icon::new(icon).xsmall().text_color(c.muted))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_semibold()
                                .text_color(c.fg)
                                .child(title),
                        ),
                )
                .children(badge),
        )
}

/// Video poster preview well inside a compact media card.
pub fn media_card_thumb_frame(
    img_el: AnyElement,
    right_meta: Option<SharedString>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    div()
        .relative()
        .w_full()
        .h(rems(5.0))
        .rounded_lg()
        .overflow_hidden()
        .bg(c.muted_bg)
        .border_1()
        .border_color(c.hairline)
        .child(img_el)
        .when_some(right_meta, |box_el, d| {
            box_el.child(
                div()
                    .absolute()
                    .bottom_1()
                    .right_1()
                    .px_1p5()
                    .py(rems(0.08))
                    .rounded_md()
                    .bg(c.bg.opacity(0.82))
                    .text_xs()
                    .text_color(c.fg)
                    .child(d),
            )
        })
        .into_any_element()
}

/// Filename/hint well inside a compact media card.
pub fn media_card_body_text(
    file_name: Option<SharedString>,
    empty_hint: SharedString,
    right_meta: Option<SharedString>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    h_flex()
        .w_full()
        .h(rems(2.6))
        .px_2p5()
        .gap_2()
        .items_center()
        .justify_between()
        .rounded_lg()
        .bg(c.muted_bg.opacity(0.85))
        .border_1()
        .border_color(c.hairline)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(if file_name.is_some() { c.fg } else { c.muted })
                .child(file_name.unwrap_or(empty_hint)),
        )
        .when_some(right_meta, |row, d| {
            row.child(div().flex_shrink_0().text_xs().text_color(c.muted).child(d))
        })
        .into_any_element()
}

/// Compact inline warning banner for a missing `ffmpeg` binary.
pub fn ffmpeg_hint_banner(
    can_download: bool,
    installing: bool,
    missing_label: SharedString,
    download_label: SharedString,
    on_download: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    h_flex()
        .w_full()
        .px_2p5()
        .py_1p5()
        .gap_2()
        .items_center()
        .justify_between()
        .rounded_lg()
        .bg(c.warning.opacity(0.12))
        .border_1()
        .border_color(c.warning.opacity(0.4))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(c.fg)
                .child(missing_label),
        )
        .when(can_download, |row| {
            row.child(
                outline_btn("media-download-ffmpeg", download_label, on_download)
                    .with_size(Size::XSmall)
                    .with_loading(installing),
            )
        })
        .into_any_element()
}

/// Pure presentation inputs for [`music_capsule_shell`].
pub struct MusicCapsuleVisual {
    pub id_prefix: &'static str,
    pub name: Option<SharedString>,
    pub empty_label: SharedString,
    pub subtitle: Option<SharedString>,
    pub warning: bool,
    pub file_label: SharedString,
    pub folder_label: SharedString,
    pub clear_label: SharedString,
}

/// Boxed click handler for optional media card actions.
pub type MediaClickCallback = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Pure visual layout for a compact music picker capsule.
pub fn music_capsule_shell(
    v: MusicCapsuleVisual,
    play_btn: Option<AnyElement>,
    on_pick_file: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_pick_folder: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_clear: Option<MediaClickCallback>,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let drop_bg = c.primary.opacity(0.08);
    let has_name = v.name.is_some();
    let id_prefix = v.id_prefix;
    h_flex()
        .id(id_prefix)
        .w_full()
        .px_2p5()
        .py_1p5()
        .gap_2()
        .items_center()
        .justify_between()
        .rounded_xl()
        .bg(c.secondary.opacity(0.38))
        .border_1()
        .border_color(if v.warning {
            c.warning.opacity(0.55)
        } else {
            c.hairline
        })
        .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(c.primary).bg(drop_bg))
        .keyboard_focusable(cx)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(icon_halo(IconName::Music, c.primary, rems(1.5), cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_medium()
                                .text_color(if has_name { c.fg } else { c.muted })
                                .child(v.name.unwrap_or(v.empty_label)),
                        )
                        .when_some(v.subtitle, |col, sub| {
                            col.child(
                                div()
                                    .text_xs()
                                    .text_color(if v.warning { c.warning } else { c.muted })
                                    .child(sub),
                            )
                        }),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .children(play_btn)
                .child(
                    outline_btn(
                        SharedString::from(format!("{id_prefix}-file")),
                        v.file_label,
                        on_pick_file,
                    )
                    .with_size(Size::XSmall),
                )
                .child(
                    outline_btn(
                        SharedString::from(format!("{id_prefix}-folder")),
                        v.folder_label,
                        on_pick_folder,
                    )
                    .with_size(Size::XSmall),
                )
                .when_some(on_clear, |row, cb| {
                    row.child(
                        icon_btn(
                            SharedString::from(format!("{id_prefix}-clear")),
                            IconName::Close,
                            v.clear_label,
                            move |e, w, cx| cb(e, w, cx),
                        )
                        .with_compact(),
                    )
                }),
        )
}
