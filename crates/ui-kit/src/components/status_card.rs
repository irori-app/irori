//! Non-generic hero status cards, inline empty states, and key-value rows.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Window, div, rems,
};

use crate::motion::gliding_progress;
use crate::style::{TEXT_CONTRAST, legible};
use crate::surface::{hairline, icon_halo, surface_box};

use super::pill::PillTone;

/// Tonal hero status card with icon halo, title, optional metadata, actions, and footer.
#[derive(IntoElement)]
pub struct HeroStatusCard {
    pub debug_id: Option<SharedString>,
    pub icon: IconName,
    pub tone: PillTone,
    pub title: SharedString,
    pub badge: Option<AnyElement>,
    pub subtitle: Option<SharedString>,
    pub progress: Option<(ElementId, Option<f32>)>,
    pub actions: Vec<AnyElement>,
    pub footer: Option<AnyElement>,
}

impl HeroStatusCard {
    pub fn new(icon: IconName, title: SharedString) -> Self {
        Self {
            debug_id: None,
            icon,
            tone: PillTone::Primary,
            title,
            badge: None,
            subtitle: None,
            progress: None,
            actions: Vec::new(),
            footer: None,
        }
    }
}

impl RenderOnce for HeroStatusCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = self.tone.accent(cx).unwrap_or(theme.primary);

        let night = crate::surface::is_night(cx);
        let text = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .min_w_0()
                            .when_else(night, |d| d.line_clamp(2), |d| d.truncate())
                            .child(self.title),
                    )
                    .when_some(self.badge, |row, badge| row.child(badge)),
            )
            .when_some(self.subtitle, |col, sub| {
                col.child(
                    div()
                        .text_xs()
                        .when(night, |d| d.text_sm())
                        .text_color(muted)
                        .child(sub),
                )
            })
            .when_some(self.progress, |col, (pid, pct)| {
                col.child(
                    div()
                        .w_full()
                        .max_w(rems(24.))
                        .pt_1()
                        .child(gliding_progress(pid, pct)),
                )
            });

        let top = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_4()
            .p_4()
            .when(night, |d| {
                d.bg(crate::surface::night_wash(theme.secondary, accent, 0.085))
                    .border_l_2()
                    .border_color(accent)
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(16.))
                    .max_w_full()
                    .items_start()
                    .gap_3p5()
                    .child(icon_halo(self.icon, accent, rems(2.5), cx))
                    .child(text),
            )
            .when(!self.actions.is_empty(), |row| {
                row.child(
                    h_flex()
                        .flex_wrap()
                        .flex_shrink_0()
                        .items_center()
                        .gap_2()
                        .children(self.actions),
                )
            });

        surface_box(cx)
            .flex()
            .flex_col()
            .w_full()
            .overflow_hidden()
            .when_some(self.debug_id, |d, sel| {
                d.debug_selector(move || sel.to_string())
            })
            .child(top)
            .when_some(self.footer, |col, footer| {
                col.child(hairline(cx)).child(footer)
            })
    }
}

fn card_row() -> Div {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_3()
        .px_4()
}

/// Compact single-line empty state placeholder for cards and lists.
pub fn inline_empty_state(
    icon: IconName,
    message: SharedString,
    action: Option<AnyElement>,
    cx: &App,
) -> Div {
    let muted = cx.theme().muted_foreground;
    card_row()
        .py_3()
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2p5()
                .child(Icon::new(icon).small().flex_shrink_0().text_color(muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(muted)
                        .when_else(
                            crate::surface::is_night(cx),
                            |d| d.whitespace_normal(),
                            |d| d.truncate(),
                        )
                        .child(message),
                ),
        )
        .when_some(action, |row, act| {
            row.child(div().flex_shrink_0().child(act))
        })
}

/// Label-value metadata row with optional monospace font, semantic tone ink, and trailing element.
pub fn key_value_row(
    label: SharedString,
    value: SharedString,
    mono: bool,
    tone: Option<PillTone>,
    trailing: Option<AnyElement>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let mono_family = theme.mono_font_family.clone();
    let surfaces = [theme.background, theme.secondary];
    let value_color = match tone.and_then(|t| t.accent(cx)) {
        Some(accent) => legible(accent, &surfaces, TEXT_CONTRAST, cx),
        None => theme.foreground,
    };

    card_row()
        .py_2()
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(muted)
                .child(label),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_end()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .text_sm()
                        .font_medium()
                        .text_color(value_color)
                        .truncate()
                        .when(mono, |d| d.font_family(mono_family))
                        .child(value),
                )
                .when_some(trailing, |row, el| {
                    row.child(div().flex_shrink_0().child(el))
                }),
        )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::{
        AppContext as _, Bounds, Context, Modifiers, Render, TestAppContext, VisualTestContext,
        Window, WindowBounds, WindowOptions, px, size,
    };

    use super::*;
    use crate::components::action_button::CapsuleBtn;
    use crate::components::pill::Pill;

    struct StatusCardHarness {
        hero_clicks: Rc<Cell<usize>>,
        empty_clicks: Rc<Cell<usize>>,
    }

    impl Render for StatusCardHarness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let hero_clicks = self.hero_clicks.clone();
            let empty_clicks = self.empty_clicks.clone();

            let mut hero_btn =
                CapsuleBtn::primary("hero-action", SharedString::new_static("Check now"));
            hero_btn.debug_id = Some(SharedString::new_static("hero-action-btn"));
            hero_btn.on_click = Some(Box::new(move |_, _, _| {
                hero_clicks.set(hero_clicks.get() + 1);
            }));

            let kv = key_value_row(
                SharedString::new_static("Version"),
                SharedString::new_static("1.2.3"),
                true,
                Some(PillTone::Info),
                Some(Pill::neutral(SharedString::new_static("x86_64")).into_any_element()),
                cx,
            )
            .debug_selector(|| "kv-row".into());

            let mut card =
                HeroStatusCard::new(IconName::Check, SharedString::new_static("Runtime ready"));
            card.debug_id = Some(SharedString::new_static("hero-status-card"));
            card.tone = PillTone::Success;
            card.badge = Some(
                Pill::tonal(SharedString::new_static("Active"), PillTone::Success)
                    .into_any_element(),
            );
            card.subtitle = Some(SharedString::new_static("All checks passed."));
            card.progress = Some((
                ElementId::Name(SharedString::new_static("hero-progress")),
                Some(0.65),
            ));
            card.actions.push(hero_btn.into_any_element());
            card.footer = Some(kv.into_any_element());

            let mut empty_btn =
                CapsuleBtn::outline("empty-action", SharedString::new_static("Add"));
            empty_btn.debug_id = Some(SharedString::new_static("empty-action-btn"));
            empty_btn.on_click = Some(Box::new(move |_, _, _| {
                empty_clicks.set(empty_clicks.get() + 1);
            }));

            let empty = inline_empty_state(
                IconName::Info,
                SharedString::new_static("No items configured yet."),
                Some(empty_btn.into_any_element()),
                cx,
            )
            .debug_selector(|| "inline-empty-state".into());

            v_flex().w(px(540.)).gap_3().p_3().child(card).child(empty)
        }
    }

    #[gpui_kit::test]
    fn status_card_empty_state_and_kv_row_render_and_fire_actions(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let hero_clicks = Rc::new(Cell::new(0));
        let empty_clicks = Rc::new(Cell::new(0));
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(600.), px(420.)),
                cx,
            ))),
            ..Default::default()
        });
        let h = hero_clicks.clone();
        let e = empty_clicks.clone();
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| {
                cx.new(|_| StatusCardHarness {
                    hero_clicks: h,
                    empty_clicks: e,
                })
            })
            .expect("open test window")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();

        for selector in [
            "hero-status-card",
            "kv-row",
            "inline-empty-state",
            "hero-action-btn",
            "empty-action-btn",
        ] {
            let bounds = vcx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} rendered"));
            assert!(
                bounds.size.width > px(0.) && bounds.size.height > px(0.),
                "{selector} bounds empty: {bounds:?}"
            );
        }

        let hero_btn = vcx.debug_bounds("hero-action-btn").expect("hero btn");
        vcx.simulate_click(hero_btn.center(), Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(hero_clicks.get(), 1);

        let empty_btn = vcx.debug_bounds("empty-action-btn").expect("empty btn");
        vcx.simulate_click(empty_btn.center(), Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(empty_clicks.get(), 1);
    }
}
