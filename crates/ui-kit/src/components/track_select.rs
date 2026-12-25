//! Scrollable main-track dropdown selector and pure visual media-card layout
//! primitives shared by desktop media pickers (`EditGameDialog`,
//! `SideloadDialog`, and `Game Settings -> Media`).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled as _, Window, div,
    relative, rems, transparent_black,
};

use crate::style::{KeyboardFocusable as _, TEXT_CONTRAST, UiColors, legible, max_h_scroll};
use crate::surface::{hover_wash, popover_frame};

/// Selection callback for [`track_select`]: `None` clears the main track
/// (returning to shuffle), `Some(filename)` pins that filename as the first
/// track on arrival.
pub type TrackSelectFn = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;

/// Localized copy required by [`track_select`].
#[derive(Debug, Clone)]
pub struct TrackSelectLabels {
    pub title: SharedString,
    pub none_shuffle: SharedString,
}

/// Compact capsule trigger + scrollable popover listing `None (shuffle)` first
/// followed by the sorted filenames in `tracks`.
///
/// Callers should only mount this selector when the theme music target is a
/// folder containing at least 2 tracks.
pub fn track_select(
    id_prefix: &'static str,
    tracks: &[String],
    selected: Option<&str>,
    labels: TrackSelectLabels,
    on_select: TrackSelectFn,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let active_selection = selected
        .map(str::trim)
        .filter(|s| !s.is_empty() && tracks.iter().any(|t| t == s));
    let has_selection = active_selection.is_some();
    let display_value: SharedString = active_selection
        .map(|s| SharedString::from(s.to_owned()))
        .unwrap_or_else(|| labels.none_shuffle.clone());
    let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);

    let trigger_id = SharedString::from(format!("{id_prefix}-main-track"));
    let trigger_sel = trigger_id.clone();
    let trigger_content = h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_1p5()
        .child(
            Icon::new(IconName::Star)
                .xsmall()
                .flex_shrink_0()
                .text_color(if has_selection { active_fg } else { c.muted }),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(if has_selection { active_fg } else { c.muted })
                .child(labels.title.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_medium()
                .text_color(if has_selection { c.fg } else { c.muted })
                .child(display_value),
        )
        .child(
            Icon::new(IconName::ChevronDown)
                .xsmall()
                .flex_shrink_0()
                .text_color(c.muted),
        );

    let base_btn = Button::new(trigger_id)
        .debug_selector(move || trigger_sel.to_string())
        .small()
        .rounded_full()
        .w_full()
        .px_2p5()
        .child(trigger_content);
    let trigger = if has_selection {
        base_btn
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(c.primary.opacity(0.14))
                    .foreground(active_fg)
                    .hover(c.primary.opacity(0.22))
                    .active(c.primary.opacity(0.28)),
            )
            .border_1()
            .border_color(c.primary.opacity(0.45))
    } else {
        base_btn.outline()
    };

    let mut trigger_style = StyleRefinement::default();
    trigger_style.size.width = Some(relative(1.0).into());

    let tracks_owned: Vec<String> = tracks.to_vec();
    let selected_owned: Option<String> = active_selection.map(str::to_owned);
    let pop_id = SharedString::from(format!("{id_prefix}-main-track-popover"));

    Popover::new(pop_id)
        .appearance(false)
        .overlay_closable(true)
        .anchor(Anchor::TopLeft)
        .trigger_style(trigger_style)
        .trigger(trigger)
        .content(move |_, _, cx| {
            let pop = cx.entity().downgrade();
            let c = UiColors::of(cx);
            let mut rows = Vec::with_capacity(tracks_owned.len() + 1);

            let on_none = Rc::clone(&on_select);
            let pop_none = pop.clone();
            let none_sel = format!("{id_prefix}-main-track-none");
            rows.push(track_option_row(
                SharedString::from(none_sel.clone()),
                none_sel,
                IconName::Dices,
                labels.none_shuffle.clone(),
                selected_owned.is_none(),
                move |window, cx| {
                    on_none(None, window, cx);
                    pop_none.update(cx, |s, cx| s.dismiss(window, cx)).ok();
                },
                cx,
            ));

            for (ix, track) in tracks_owned.iter().enumerate() {
                let is_active = selected_owned.as_deref() == Some(track.as_str());
                let on_pick = Rc::clone(&on_select);
                let pop_pick = pop.clone();
                let picked = track.clone();
                let row_sel = format!("{id_prefix}-main-track-opt-{ix}");
                rows.push(track_option_row(
                    SharedString::from(row_sel.clone()),
                    row_sel,
                    IconName::Music,
                    SharedString::from(track.clone()),
                    is_active,
                    move |window, cx| {
                        on_pick(Some(picked.clone()), window, cx);
                        pop_pick.update(cx, |s, cx| s.dismiss(window, cx)).ok();
                    },
                    cx,
                ));
            }

            let list = v_flex().w_full().gap_0p5().pr_1().children(rows);
            let scroll_id = SharedString::from(format!("{id_prefix}-main-track-scroll"));
            let panel = v_flex()
                .w(rems(19.0))
                .max_w(rems(22.0))
                .gap_1p5()
                .child(
                    div()
                        .px_2()
                        .text_xs()
                        .font_semibold()
                        .text_color(c.muted)
                        .child(labels.title.clone()),
                )
                .child(max_h_scroll(scroll_id, rems(13.5), list));
            popover_frame(panel, cx)
        })
        .into_any_element()
}

fn track_option_row(
    id: impl Into<ElementId>,
    selector: String,
    icon: IconName,
    label: SharedString,
    active: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let hover = hover_wash(cx);
    let popover = cx.theme().popover;
    let active_fg = legible(c.primary, &[popover, c.secondary], TEXT_CONTRAST, cx);

    h_flex()
        .id(id)
        .debug_selector(move || selector.clone())
        .w_full()
        .min_w_0()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2()
        .py_1p5()
        .rounded(cx.theme().radius)
        .border_1()
        .text_xs()
        .cursor_pointer()
        .keyboard_focusable(cx)
        .when(active, |el| {
            el.bg(c.primary.opacity(0.14))
                .border_color(c.primary.opacity(0.45))
                .font_semibold()
                .text_color(active_fg)
        })
        .when(!active, |el| {
            el.bg(transparent_black())
                .border_color(transparent_black())
                .font_medium()
                .text_color(c.fg)
                .hover(move |s| s.bg(hover))
        })
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    Icon::new(icon)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(if active { active_fg } else { c.muted }),
                )
                .child(div().flex_1().min_w_0().truncate().child(label)),
        )
        .when(active, |el| {
            el.child(
                Icon::new(IconName::Check)
                    .xsmall()
                    .flex_shrink_0()
                    .text_color(active_fg),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui_kit::{
        AppContext as _, Bounds, Context, Modifiers, Render, TestAppContext, VisualTestContext,
        WindowBounds, WindowOptions, px, size,
    };

    use super::*;

    struct TrackSelectHarness {
        tracks: Vec<String>,
        selected: Option<String>,
        picks: Rc<RefCell<Vec<Option<String>>>>,
    }

    impl Render for TrackSelectHarness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let entity = cx.entity().clone();
            let picks = Rc::clone(&self.picks);
            let on_select: TrackSelectFn = Rc::new(move |next, _, cx| {
                picks.borrow_mut().push(next.clone());
                entity.update(cx, |this, cx| {
                    this.selected = next;
                    cx.notify();
                });
            });
            v_flex().w(px(360.)).p_4().child(track_select(
                "test-theme",
                &self.tracks,
                self.selected.as_deref(),
                TrackSelectLabels {
                    title: SharedString::new_static("Main track"),
                    none_shuffle: SharedString::new_static("None (shuffle)"),
                },
                on_select,
                cx,
            ))
        }
    }

    #[gpui_kit::test]
    fn track_select_opens_popover_and_dispatches_track_and_shuffle_choices(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let picks = Rc::new(RefCell::new(Vec::new()));
        let picks_h = Rc::clone(&picks);
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(520.), px(420.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, view) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| {
                cx.new(|_| TrackSelectHarness {
                    tracks: vec![
                        "01_Title_Theme.mp3".into(),
                        "02_Boss_Battle_Extended_Orchestral_Arrangement_Very_Long_Name.flac".into(),
                        "03_Credits.ogg".into(),
                    ],
                    selected: None,
                    picks: picks_h,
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

        // Click trigger to open popover.
        let trigger = vcx
            .debug_bounds("test-theme-main-track")
            .expect("trigger bounds");
        vcx.simulate_click(trigger.center(), Modifiers::default());
        vcx.run_until_parked();

        // Click second track (index 1).
        let opt1 = vcx
            .debug_bounds("test-theme-main-track-opt-1")
            .expect("track option 1 bounds");
        vcx.simulate_click(opt1.center(), Modifiers::default());
        vcx.run_until_parked();

        assert_eq!(
            view.read_with(&vcx, |h, _| h.selected.clone()),
            Some("02_Boss_Battle_Extended_Orchestral_Arrangement_Very_Long_Name.flac".into())
        );

        // Re-open popover and select "None (shuffle)".
        let trigger = vcx
            .debug_bounds("test-theme-main-track")
            .expect("trigger bounds");
        vcx.simulate_click(trigger.center(), Modifiers::default());
        vcx.run_until_parked();

        let none_opt = vcx
            .debug_bounds("test-theme-main-track-none")
            .expect("none option bounds");
        vcx.simulate_click(none_opt.center(), Modifiers::default());
        vcx.run_until_parked();

        assert_eq!(view.read_with(&vcx, |h, _| h.selected.clone()), None);
        assert_eq!(picks.borrow().len(), 2);
    }
}
