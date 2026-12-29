//! Top segment progress bar, year picker, auto-advance toggle, and bottom
//! navigation chrome for [`YearReviewView`].

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_ui::components::{BackdropInk, RowClickFn};
use irori_ui::i18n::t;

use super::motion::{reduced, segment_fill};
use super::primitives::{accent, glass_pill};
use super::view::YearReviewView;
use crate::stats::hero::{glow_shadow, icon_btn, row_mid, trunc};

fn glass_nav_btn(
    id: &'static str,
    icon: IconName,
    label: SharedString,
    disabled: bool,
    ink: BackdropInk,
    on_click: RowClickFn,
) -> AnyElement {
    Button::new(id)
        .ghost()
        .small()
        .rounded_full()
        .bg(ink.panel)
        .border_1()
        .border_color(ink.text.opacity(0.14))
        .icon(Icon::new(icon))
        .accessibility_label(label.clone())
        .tooltip(label)
        .disabled(disabled)
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .into_any_element()
}

impl YearReviewView {
    pub(super) fn render_top(&self, ink: BackdropInk, cx: &mut Context<Self>) -> AnyElement {
        let glow = accent(ink, cx);
        let auto_running = self.can_auto_run(cx);
        let total = self.current_story_duration();
        let elapsed_now = self.auto_elapsed_now();
        let start_frac = if self.auto_play
            && !reduced(cx)
            && !total.is_zero()
            && (auto_running || !elapsed_now.is_zero())
        {
            (elapsed_now.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let remaining = total.saturating_sub(elapsed_now);
        let segments: Vec<_> = (0..self.stories.len())
            .map(|ix| {
                let track = div()
                    .id(("year-segment", ix))
                    .flex_1()
                    .h(px(
                        if ix == self.index && irori_ui::theme::is_irori_night(cx) {
                            7.
                        } else {
                            4.
                        },
                    ))
                    .rounded_full()
                    .overflow_hidden()
                    .cursor_pointer()
                    .bg(ink.text.opacity(0.22))
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to(ix, cx)));
                if ix < self.index {
                    track.child(div().size_full().rounded_full().bg(glow))
                } else if ix == self.index {
                    track
                        .shadow(glow_shadow(glow.opacity(0.55), 8.))
                        .child(segment_fill(
                            SharedString::from(format!(
                                "yr-seg-{}-{}-{}",
                                self.slide_key, self.auto_gen, auto_running
                            )),
                            glow,
                            auto_running,
                            start_frac,
                            remaining,
                            cx,
                        ))
                } else {
                    track
                }
            })
            .collect();
        let year = self.year().map(|y| y.to_string()).unwrap_or_default();
        let (before, after) = (self.neighbour_year(-1), self.neighbour_year(1));
        let picker = self.has_multiple_years().then(|| {
            let step_year = |id, icon, key, target: Option<i32>, cx: &mut Context<Self>| {
                icon_btn(
                    id,
                    icon,
                    t(key),
                    true,
                    target.is_none(),
                    Box::new(cx.listener(move |this, _, _, cx| {
                        if let Some(y) = target {
                            this.pick_year(y, cx);
                        }
                    })),
                )
            };
            glass_pill(ink)
                .gap_1()
                .px_1()
                .py_0()
                .child(step_year(
                    "year-previous",
                    IconName::ChevronLeft,
                    "library.year.previous_year",
                    before,
                    cx,
                ))
                .child(
                    div()
                        .min_w(rems(3.5))
                        .text_center()
                        .text_sm()
                        .font_semibold()
                        .child(year),
                )
                .child(step_year(
                    "year-next",
                    IconName::ChevronRight,
                    "library.year.next_year",
                    after,
                    cx,
                ))
        });
        let auto_btn = (self.stories.len() > 1 && !reduced(cx)).then(|| {
            let (icon, label) = if self.auto_play {
                (IconName::Pause, t("library.year.auto_pause"))
            } else {
                (IconName::Play, t("library.year.auto_play"))
            };
            glass_nav_btn(
                "year-auto-toggle",
                icon,
                label,
                false,
                ink,
                Box::new(cx.listener(|this, _, _, cx| this.toggle_auto_play(cx))),
            )
        });
        v_flex()
            .id("year-top")
            .debug_selector(|| "year-top".into())
            .occlude()
            .w_full()
            .px_10()
            .pt_5()
            .gap_3()
            .child(h_flex().w_full().gap_1().children(segments))
            .child(
                row_mid(0.75)
                    .w_full()
                    .child(
                        row_mid(0.5)
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_semibold()
                            .text_color(ink.muted)
                            .child(Icon::new(IconName::Sparkles).small().text_color(glow))
                            .child(trunc(t("library.year.eyebrow"))),
                    )
                    .children(auto_btn)
                    .children(picker)
                    .child(glass_nav_btn(
                        "year-close",
                        IconName::X,
                        t("library.year.close"),
                        false,
                        ink,
                        Box::new(cx.listener(|this, _, _, cx| this.close(cx))),
                    )),
            )
            .into_any_element()
    }

    pub(super) fn render_bottom(&self, ink: BackdropInk, cx: &mut Context<Self>) -> AnyElement {
        if self.stories.is_empty() {
            return div().into_any_element();
        }
        let last = self.index + 1 == self.stories.len();
        let (fwd_icon, fwd_label) = if last {
            (IconName::X, t("library.year.close"))
        } else {
            (IconName::ChevronRight, t("library.year.forward"))
        };
        row_mid(0.75)
            .id("year-bottom")
            .debug_selector(|| "year-bottom".into())
            .occlude()
            .w_full()
            .px_10()
            .pb_5()
            .child(
                trunc(t("library.year.hint"))
                    .flex_1()
                    .text_xs()
                    .text_color(ink.muted),
            )
            .child(
                glass_pill(ink)
                    .text_xs()
                    .font_semibold()
                    .text_color(ink.text)
                    .child(format!("{} / {}", self.index + 1, self.stories.len())),
            )
            .child(glass_nav_btn(
                "year-back",
                IconName::ChevronLeft,
                t("library.year.back"),
                self.index == 0,
                ink,
                Box::new(cx.listener(|this, _, window, cx| this.step(-1, window, cx))),
            ))
            .child(glass_nav_btn(
                "year-forward",
                fwd_icon,
                fwd_label,
                false,
                ink,
                Box::new(cx.listener(move |this, _, window, cx| {
                    if last {
                        this.close(cx)
                    } else {
                        this.step(1, window, cx)
                    }
                })),
            ))
            .into_any_element()
    }

    pub(super) fn auto_elapsed_now(&self) -> Duration {
        self.auto_elapsed
            .saturating_add(self.auto_started.map_or(Duration::ZERO, |s| s.elapsed()))
    }
}
