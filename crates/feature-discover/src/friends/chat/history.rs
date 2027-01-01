//! The shared conversation timeline. The mini window puts the timestamp
//! below each bubble so long text can use all the available width.
use super::{Chat, FriendsDialog};
use chrono::Timelike as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;

impl FriendsDialog {
    pub(super) fn history(
        chat: &mut Chat,
        side: bool,
        compact: bool,
        height: f32,
        cx: &gpui_kit::Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (muted, primary, bg, radius) = (
            theme.muted_foreground,
            theme.primary,
            theme.foreground.opacity(0.075),
            theme.radius_lg,
        );
        let time_color = legible(
            muted,
            &[
                theme.secondary.blend(primary.opacity(0.21)),
                theme.secondary.blend(bg),
            ],
            TEXT_CONTRAST,
            cx,
        );
        let language = irori_ui::i18n::language();
        let mut previous = None;
        let anchor = chat.anchor.take();
        let messages = chat.thread.messages.iter().enumerate().map(|(index, msg)| {
            let local = i64::try_from(msg.timestamp)
                .ok()
                .filter(|s| *s > 0)
                .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
                .map(|d| d.with_timezone(&chrono::Local));
            let time = local.map(|d| irori_ui::format::clock(d.hour(), d.minute(), &language));
            let day = local
                .map(|d| d.date_naive())
                .filter(|d| previous.replace(*d) != Some(*d));
            let line = h_flex()
                .w_full()
                .flex_shrink_0()
                .when(compact, |v| v.text_size(rems(0.85)))
                .when(msg.from_self, |v| v.justify_end())
                .child(
                    v_flex()
                        .w(gpui_kit::relative(0.85))
                        .max_w(rems(28.))
                        .when_else(msg.from_self, |d| d.items_end(), |d| d.items_start())
                        .child(
                            v_flex()
                                .debug_selector(|| "friends-bubble".into())
                                .max_w_full()
                                .rounded(radius)
                                .when_else(
                                    msg.from_self,
                                    |d| d.rounded_br_sm(),
                                    |d| d.rounded_bl_sm(),
                                )
                                .px_3()
                                .py_2()
                                .bg(if msg.from_self {
                                    primary.opacity(0.21)
                                } else {
                                    bg
                                })
                                .child(
                                    div()
                                        .line_height(rems(if compact { 1.24 } else { 1.4 }))
                                        .child(msg.text.clone()),
                                )
                                .when_some(time.clone().filter(|_| !compact), |d, time| {
                                    d.child(
                                        div()
                                            .mt_0p5()
                                            .text_right()
                                            .text_xs()
                                            .text_color(time_color)
                                            .child(time),
                                    )
                                }),
                        )
                        .when_some(time.filter(|_| compact), |v, time| {
                            v.child(
                                div()
                                    .mt_0p5()
                                    .text_size(rems(0.7))
                                    .text_color(muted)
                                    .child(time),
                            )
                        }),
                );
            v_flex()
                .w_full()
                .flex_shrink_0()
                .when_some(day, |v, d| {
                    v.child(
                        h_flex()
                            .debug_selector(move || format!("friends-day-{index}"))
                            .w_full()
                            .gap_3()
                            .items_center()
                            .py_2()
                            .child(div().flex_1().border_b_1().border_color(hairline_color(cx)))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(irori_ui::dates::calendar_date(d, true)),
                            )
                            .child(div().flex_1().border_b_1().border_color(hairline_color(cx))),
                    )
                })
                .child(line)
        });
        v_flex()
            .when_some(anchor, |d, (row, y)| {
                let scroll = chat.scroll.clone();
                let index = row + usize::from(!compact);
                // Use the new layout so wrapped text and date separators count.
                d.on_children_prepainted(move |_, window, _| {
                    if let Some(bounds) = scroll.bounds_for_item(index) {
                        let mut offset = scroll.offset();
                        offset.y = (scroll.bounds().top() + y - bounds.top())
                            .clamp(-scroll.max_offset().y, gpui_kit::Pixels::ZERO);
                        if offset != scroll.offset() {
                            scroll.set_offset(offset);
                            window.request_animation_frame();
                        }
                    }
                })
            })
            .id("friends-messages")
            .debug_selector(|| "friends-messages".into())
            .w_full()
            .when_else(
                side || compact,
                |d| d.flex_1().min_h_0(),
                |d| d.h(rems(height)),
            )
            .gap_2()
            .overflow_y_scroll()
            .track_scroll(&chat.scroll)
            .when(chat.unread > 0, |d| {
                d.on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
            })
            // Keep short threads by the editor. When the list overflows,
            // a zero-height spacer leaves the first message reachable.
            .when(!compact, |d| d.child(div().flex_1().min_h_0()))
            .children(messages)
            .into_any_element()
    }
}
