//! Non-generic responsive modal dialog helpers built on [`super::modal_shell`].

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{Cancel, Dialog, DialogEntrance, DialogFooter};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, SharedString, Styled as _, Window, div,
};

use super::modal_shell::{ModalActionFn, clamped_modal_width, modal_title_with_icon};
use super::pill::{CAPSULE_RADIUS, PillTone};
use crate::style::{max_h_scroll, visible_size};

/// All desktop dialogs settle near their final position. GPUI applies the
/// theme's short travel and normal duration, and skips the entrance when
/// motion is reduced. A builder may still opt out for a particular surface.
pub fn open_dialog(
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
) {
    window.open_dialog(cx, move |dialog, window, cx| {
        build(dialog.entrance(DialogEntrance::FadeSlide), window, cx)
    });
}

/// Lazy dialog body builder invoked when `Dialog` renders.
pub type ModalBodyFn = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// Lazy dialog footer builder returning footer action elements or a footer row.
pub type ModalFooterFn = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// Configuration for [`open_modal_shell`] (`scroll` uses [`max_h_scroll`] +
/// [`clamped_modal_height`]; `on_close` is deferred via `window.defer`).
#[derive(Default)]
pub struct ModalShellSpec {
    pub title: SharedString,
    pub icon: Option<(IconName, PillTone)>,
    pub width_rems: f32,
    pub scroll: Option<(ElementId, f32)>,
    pub on_close: Option<ModalActionFn>,
}

impl ModalShellSpec {
    pub fn new(title: SharedString, width_rems: f32) -> Self {
        Self {
            title,
            width_rems,
            ..Default::default()
        }
    }
}

/// Clamp a modal body's max scroll height to `visible_size(window).height - 12 rem` (`10 rem` floor).
pub fn clamped_modal_height(target_rems: f32, window: &Window) -> Pixels {
    let rem = window.rem_size();
    let max_h = (visible_size(window).height - rem * 12.0).max(rem * 10.0);
    (rem * target_rems).min(max_h)
}

/// Open a responsive dialog with [`clamped_modal_width`], optional icon-halo title, bounded scroll
/// body, pinned `Dialog::footer`, and deferred `on_close`. Create persistent entities before calling.
pub fn open_modal_shell(
    spec: ModalShellSpec,
    body: ModalBodyFn,
    footer: Option<ModalFooterFn>,
    window: &mut Window,
    cx: &mut App,
) {
    open_dialog(window, cx, move |dialog, window, cx| {
        let title = match spec.icon {
            Some((ic, tone)) => modal_title_with_icon(ic, tone, spec.title.clone(), cx),
            None => spec.title.clone().into_any_element(),
        };
        let mut body_el = body(window, cx);
        if let Some((id, max_rems)) = spec.scroll.clone() {
            let cap = clamped_modal_height(max_rems, window);
            body_el = max_h_scroll(id, cap, div().w_full().child(body_el)).into_any_element();
        }
        let mut dialog = dialog
            .title(title)
            .w(clamped_modal_width(spec.width_rems, window))
            .child(div().w_full().min_w_0().child(body_el));
        if let Some(build_footer) = footer.as_ref() {
            dialog = dialog.footer(build_footer(window, cx));
        }
        if let Some(cb) = spec.on_close.clone() {
            dialog = dialog.on_close(move |_, window, cx| {
                let cb = Rc::clone(&cb);
                window.defer(cx, move |w, cx| cb(w, cx));
            });
        }
        dialog
    });
}

/// Standard dialog footer with optional left muted hint and right-aligned [`DialogFooter`] actions.
pub fn modal_footer(
    left_hint: Option<SharedString>,
    actions: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let right = DialogFooter::new()
        .flex_wrap()
        .gap_2()
        .flex_shrink_0()
        .children(actions);
    let Some(hint) = left_hint.filter(|h| !h.is_empty()) else {
        return right.w_full().into_any_element();
    };
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .debug_selector(|| "modal-footer-hint".into())
                .flex_1()
                .min_w(gpui_kit::rems(12.))
                .max_w_full()
                .whitespace_normal()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(hint),
        )
        .child(right)
        .into_any_element()
}

/// Capsule ghost button that closes the active dialog via `Cancel` so `Dialog::on_close` runs.
pub fn close_modal_button(id: &'static str, label: SharedString) -> AnyElement {
    CloseModalButton(id, label).into_any_element()
}

#[derive(IntoElement)]
struct CloseModalButton(&'static str, SharedString);

impl RenderOnce for CloseModalButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (id, label) = (self.0, self.1);
        let key = ElementId::Name(format!("{id}-anchor").into());
        let anchor = window
            .use_keyed_state(key, cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        Button::new(id)
            .ghost()
            .small()
            .rounded(CAPSULE_RADIUS)
            .label(label)
            .debug_selector(move || id.to_string())
            .child(div().absolute().size_0().track_focus(&anchor))
            .on_click(move |_, window, cx| {
                if anchor.contains(&anchor, window) {
                    anchor.dispatch_action(&Cancel, window, cx);
                } else {
                    window.close_dialog(cx);
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui_kit::{
        AppContext as _, Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds,
        WindowOptions, px, size,
    };

    use super::*;

    fn open_test_window(
        width: f32,
        height: f32,
        cx: &mut TestAppContext,
    ) -> gpui_kit::AnyWindowHandle {
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(width), px(height)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| gpui_kit::Empty))
                .expect("open test window")
        });
        handle
    }

    #[gpui_kit::test]
    fn clamped_modal_dimensions_respect_narrow_and_desktop_viewports(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);

        let narrow = open_test_window(480., 320., cx);
        cx.update_window(narrow, |_, window, _| {
            let rem = window.rem_size();
            let vis = visible_size(window);

            let max_w = (vis.width - rem * 4.0).max(rem * 16.0);
            assert_eq!(clamped_modal_width(60.0, window), max_w);
            assert_eq!(clamped_modal_width(14.0, window), rem * 14.0);

            let max_h = (vis.height - rem * 12.0).max(rem * 10.0);
            assert_eq!(clamped_modal_height(40.0, window), max_h);
            assert!(clamped_modal_height(40.0, window) >= rem * 10.0);
            assert_eq!(clamped_modal_height(8.0, window), rem * 8.0);
        })
        .expect("narrow window open");

        let deck = open_test_window(1280., 800., cx);
        cx.update_window(deck, |_, window, _| {
            let rem = window.rem_size();
            let vis = visible_size(window);

            assert_eq!(clamped_modal_width(36.0, window), rem * 36.0);
            let max_h = (vis.height - rem * 12.0).max(rem * 10.0);
            assert_eq!(clamped_modal_height(60.0, window), max_h);
            assert_eq!(clamped_modal_height(20.0, window), rem * 20.0);
        })
        .expect("deck window open");
    }

    #[gpui_kit::test]
    fn open_modal_shell_renders_footer_actions_and_defers_on_close(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
        let handle = open_test_window(720., 520., cx);

        let action_clicks = Rc::new(Cell::new(0usize));
        let close_calls = Rc::new(Cell::new(0usize));

        let on_action = Rc::clone(&action_clicks);
        let on_close_cb = Rc::clone(&close_calls);
        cx.update_window(handle, move |_, window, cx| {
            let spec = ModalShellSpec {
                icon: Some((IconName::Settings, PillTone::Primary)),
                scroll: Some((
                    ElementId::Name(SharedString::new_static("modal-scroll")),
                    20.0,
                )),
                on_close: Some(Rc::new(move |_, _| {
                    on_close_cb.set(on_close_cb.get() + 1);
                })),
                ..ModalShellSpec::new(SharedString::new_static("Manage profiles"), 34.0)
            };
            let body: ModalBodyFn = Rc::new(|_, _| {
                div()
                    .debug_selector(|| "modal-body-probe".into())
                    .h(px(120.))
                    .child("Modal body content")
                    .into_any_element()
            });
            let footer: ModalFooterFn = Rc::new(move |_, cx| {
                let on_action = Rc::clone(&on_action);
                let apply_btn = Button::new("modal-apply-btn")
                    .primary()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .label(SharedString::new_static("Apply"))
                    .debug_selector(|| "modal-apply-btn".into())
                    .on_click(move |_, _, _| {
                        on_action.set(on_action.get() + 1);
                    })
                    .into_any_element();
                modal_footer(
                    Some(SharedString::new_static("Changes apply immediately")),
                    vec![
                        close_modal_button("modal-close-btn", SharedString::new_static("Close")),
                        apply_btn,
                    ],
                    cx,
                )
            });
            open_modal_shell(spec, body, Some(footer), window, cx);
        })
        .expect("open modal shell");

        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });

        assert!(vcx.update(|w, cx| w.has_active_dialog(cx)));
        let body_bounds = vcx.debug_bounds("modal-body-probe").expect("body rendered");
        let apply_bounds = vcx
            .debug_bounds("modal-apply-btn")
            .expect("apply button rendered");
        let close_bounds = vcx
            .debug_bounds("modal-close-btn")
            .expect("close button rendered");
        assert!(body_bounds.size.height > px(0.));
        assert!(apply_bounds.size.width > px(0.));
        assert!(close_bounds.size.width > px(0.));

        // Clicking a footer action invokes its callback without closing the dialog.
        vcx.simulate_click(apply_bounds.center(), Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(action_clicks.get(), 1);
        assert!(vcx.update(|w, cx| w.has_active_dialog(cx)));
        assert_eq!(close_calls.get(), 0);

        // Clicking close_modal_button closes the dialog and fires deferred on_close.
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        let close_bounds = vcx
            .debug_bounds("modal-close-btn")
            .expect("close button rendered before click");
        vcx.simulate_click(close_bounds.center(), Modifiers::default());
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        assert!(!vcx.update(|w, cx| w.has_active_dialog(cx)));
        assert_eq!(close_calls.get(), 1);
    }

    #[gpui_kit::test]
    fn open_modal_shell_pins_footer_below_tall_body_on_short_viewport(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let handle = open_test_window(600., 360., cx);

        cx.update_window(handle, |_, window, cx| {
            let spec = ModalShellSpec::new(SharedString::new_static("Tall content"), 30.0);
            let body: ModalBodyFn = Rc::new(|_, _| {
                div()
                    .h(px(900.))
                    .child("Long unscrolled body")
                    .into_any_element()
            });
            let footer: ModalFooterFn = Rc::new(|_, cx| {
                modal_footer(
                    None,
                    vec![close_modal_button(
                        "pinned-close-btn",
                        SharedString::new_static("Close"),
                    )],
                    cx,
                )
            });
            open_modal_shell(spec, body, Some(footer), window, cx);
        })
        .expect("open tall modal");

        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });

        let close_bounds = vcx
            .debug_bounds("pinned-close-btn")
            .expect("pinned footer close button rendered");
        assert!(
            close_bounds.bottom() <= px(360.),
            "footer scrolled off short viewport: {close_bounds:?}"
        );
        vcx.simulate_click(close_bounds.center(), Modifiers::default());
        vcx.run_until_parked();
        assert!(!vcx.update(|w, cx| w.has_active_dialog(cx)));
    }
}
