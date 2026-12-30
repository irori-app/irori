//! One keyboard stop for the whole 28-day chart. Each column is a pair
//! of local dates, oldest on the left and today at the far right.
use super::*;

fn totals(days: &[usize; 28]) -> [usize; 14] {
    std::array::from_fn(|i| days[2 * i] + days[2 * i + 1])
}

fn bar(value: usize, peak: usize, height: f32, cx: &App) -> Div {
    div()
        .rounded_sm()
        .h(rems(0.3 + value as f32 / peak.max(1) as f32 * height))
        .bg(cx
            .theme()
            .primary
            .opacity(if value > 0 { 0.95 } else { 0.2 }))
}

pub(super) fn activity(index: usize, days: &[usize; 28], details: bool, cx: &App) -> Div {
    let counts = totals(days);
    if details {
        return div().w_full().child(SessionBars { index, counts });
    }
    let peak = counts.iter().copied().max().unwrap_or_default();
    h_flex()
        .w_full()
        .gap_1()
        .items_end()
        .children(counts.into_iter().map(|v| bar(v, peak, 1.55, cx).flex_1()))
}

#[derive(IntoElement)]
struct SessionBars {
    index: usize,
    counts: [usize; 14],
}

impl RenderOnce for SessionBars {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let chosen = w.use_keyed_state(("chart-cursor", self.index), cx, |_, _| 13usize);
        let active = *chosen.read(cx);
        let today = chrono::Local::now().date_naive();
        let first = today - chrono::Duration::days(27 - 2 * active as i64);
        let last = first + chrono::Duration::days(1);
        let hint: SharedString = format!(
            "{} – {}   ·   {}",
            first.format("%d/%m"),
            last.format("%d/%m"),
            self.counts[active]
        )
        .into();
        let accent = cx.theme().primary;
        let peak = self.counts.iter().copied().max().unwrap_or_default();
        let mut map = h_flex().w_full().gap_1();
        for (i, value) in self.counts.into_iter().enumerate() {
            let selected = chosen.clone();
            map = map.child(
                v_flex()
                    .id((SharedString::from(format!("chart-pair-{}", self.index)), i))
                    .flex_1()
                    .h(rems(3.5))
                    .justify_end()
                    .rounded_sm()
                    .when(i == active, |d| d.bg(accent.opacity(0.22)))
                    .on_hover(move |over, _, cx| {
                        if *over && *selected.read(cx) != i {
                            selected.update(cx, |v, cx| {
                                *v = i;
                                cx.notify()
                            });
                        }
                    })
                    .child(bar(value, peak, 3.2, cx).w_full()),
            );
        }
        v_flex()
            .id(("activity-chart", self.index))
            .keyboard_focusable(cx)
            .aria_label(hint.clone())
            .gap_1()
            .w_full()
            .on_key_down(move |e, _, cx| {
                let next = match e.keystroke.key.as_str() {
                    "left" => active.saturating_sub(1),
                    "right" => (active + 1).min(13),
                    _ => return,
                };
                cx.stop_propagation();
                chosen.update(cx, |v, cx| {
                    *v = next;
                    cx.notify()
                });
            })
            .child(map)
            .child(div().text_xs().truncate().child(hint))
    }
}

#[test]
fn chart_includes_today_once_and_preserves_all_sessions() {
    let days = std::array::from_fn(|i| i);
    let pairs = totals(&days);
    assert_eq!((pairs[0], pairs[13]), (1, 53));
    assert_eq!(pairs.iter().sum::<usize>(), days.iter().sum::<usize>());
    assert_eq!(totals(&[0; 28]), [0; 14]);
}
