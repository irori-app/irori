//! A bounded A-Z rail. Buttons jump by visible groups, so short screens
//! and pointer-only users can reach every title without mounting a long list.
use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _};
use irori_ui::components::StoreLogo;

pub(super) fn rail(room: f32, total: usize) -> (usize, bool) {
    let fit = |left: f32| ((room - left) / 3.1).clamp(1., 15.) as usize;
    let arrows = total > fit(8.5);
    (fit(if arrows { 14.5 } else { 8.5 }), arrows)
}
pub(super) fn row_count(area: f32, height: f32, total: usize) -> (usize, bool) {
    let fit = |bottom: f32| ((area - 4.4 - bottom) / height).clamp(1., 9.) as usize;
    let paginated = total > fit(0.);
    (fit(if paginated { 3. } else { 0. }), paginated)
}

pub(super) fn ordinal(n: usize, active: bool, c: Colors) -> AnyElement {
    div()
        .flex_shrink_0()
        .text_sm()
        .font_semibold()
        .text_color(if active { c.ring } else { c.muted_foreground })
        .child(format!("{n:02}"))
        .into_any_element()
}
pub(super) fn store(game: &GameInfo, c: Colors) -> Option<AnyElement> {
    StoreLogo::of_runner(game.runner_ref()).map(|logo| {
        logo.icon()
            .small()
            .text_color(c.foreground)
            .into_any_element()
    })
}

fn jump<T: Host>(
    id: &'static str,
    next: bool,
    target: (usize, char, usize),
    c: Colors,
    cx: &mut Context<T>,
) -> AnyElement {
    let (icon, label) = if next {
        (IconName::ChevronRight, "ui.collections.next")
    } else {
        (IconName::ChevronLeft, "ui.collections.previous")
    };
    h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(t(label))
        .size(rems(2.4))
        .justify_center()
        .items_center()
        .flex_shrink_0()
        .rounded(c.radius)
        .bg(c.muted)
        .text_color(c.foreground)
        .cursor_pointer()
        .hover(move |s| s.bg(c.primary).text_color(c.primary_foreground))
        .child(Icon::new(icon).small())
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.act(Action::Jump(target.0, target.1, target.2), window, cx);
        }))
        .into_any_element()
}

fn jump_to(at: usize, len: usize, count: usize, forward: bool) -> usize {
    let last = len.saturating_sub(1);
    // Keep the direction predictable, including the short last page.
    if forward {
        if at >= last {
            0
        } else {
            at.saturating_add(count).min(last)
        }
    } else if at == 0 {
        last
    } else {
        at.saturating_sub(count)
    }
}
pub(super) fn turn<T: Host>(
    index: &Index,
    next: bool,
    slots: usize,
    c: Colors,
    cx: &mut Context<T>,
) -> AnyElement {
    let n = jump_to(index.letter, index.groups.len(), slots, next);
    jump(
        if next {
            "hearth-next-letters"
        } else {
            "hearth-prev-letters"
        },
        next,
        (n, index.groups[n].0, 0),
        c,
        cx,
    )
}
pub(super) fn footer<T: Host>(
    index: &Index,
    range: std::ops::Range<usize>,
    c: Colors,
    cx: &mut Context<T>,
) -> AnyElement {
    let total = index.columns().len();
    let target = |next| {
        (
            index.letter,
            index.groups[index.letter].0,
            jump_to(index.item.unwrap_or_default(), total, range.len(), next),
        )
    };
    h_flex()
        .h(rems(3.))
        .w_full()
        .gap_3()
        .justify_center()
        .items_center()
        .child(jump("hearth-prev-page", false, target(false), c, cx))
        .when_some(index.item, |d, pos| {
            d.child(
                div()
                    .w(rems(6.))
                    .h(rems(0.26))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(c.muted)
                    .child(
                        div()
                            .h_full()
                            .bg(c.ring)
                            .w(gpui_kit::relative((pos + 1) as f32 / total.max(1) as f32)),
                    ),
            )
        })
        .child(
            div()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(format!("{}–{} / {}", range.start + 1, range.end, total)),
        )
        .child(jump("hearth-next-page", true, target(true), c, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_turns_include_every_title_even_at_small_and_odd_window_sizes() {
        for total in [1, 2, 8, 10, 16, 37, 10000] {
            for count in 1..=15 {
                let mut seen = vec![false; total];
                let mut at = 0;
                loop {
                    for it in index::visible(at, total, count) {
                        seen[it] = true
                    }
                    at = jump_to(at, total, count, true);
                    if at == 0 {
                        break;
                    }
                }
                assert!(seen.into_iter().all(|x| x));
            }
        }
        assert_eq!(rail(20., 26), (1, true));
        assert_eq!(row_count(25., 3.8, 3), (5, false));
        assert_eq!(row_count(25., 3.8, 200), (4, true));
    }
}
