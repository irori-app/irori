//! Non-generic modal layout shell, responsive width clamping, icon-halo dialog
//! titles, and styled confirmation dialogs.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, SharedString, Styled as _, Window, div, rems,
};

use crate::style::{max_h_scroll, visible_size};
use crate::surface::icon_halo;

use super::pill::{CAPSULE_RADIUS, PillTone};

/// Callback invoked by modal confirm or close actions.
pub type ModalActionFn = Rc<dyn Fn(&mut Window, &mut App)>;

/// Compute a responsive dialog width clamped to `visible_size(window).width - 4 rem`
/// so dialogs fit cleanly on 1280x800 Steam Deck and narrow desktop windows.
pub fn clamped_modal_width(target_rems: f32, window: &Window) -> Pixels {
    let rem = window.rem_size();
    let max_w = (visible_size(window).width - rem * 4.0).max(rem * 16.0);
    (rem * target_rems).min(max_w)
}

/// Dialog title element pairing a semantic circular [`icon_halo`] with `title`.
pub fn modal_title_with_icon(
    icon: IconName,
    tone: PillTone,
    title: SharedString,
    cx: &App,
) -> AnyElement {
    let accent = tone.accent(cx).unwrap_or(cx.theme().primary);
    h_flex()
        .items_center()
        .gap_2p5()
        .min_w_0()
        .child(icon_halo(icon, accent, rems(1.9), cx))
        .when(crate::surface::is_night(cx), |d| d.text_lg())
        .child(div().flex_1().min_w_0().truncate().child(title))
        .into_any_element()
}

/// Non-generic modal body + optional scrollable viewport + [`DialogFooter`].
#[derive(IntoElement)]
pub struct ModalShell {
    body: AnyElement,
    scroll: Option<(ElementId, f32)>,
    footer_actions: Vec<AnyElement>,
}

impl ModalShell {
    pub fn new(body: AnyElement) -> Self {
        Self {
            body,
            scroll: None,
            footer_actions: Vec::new(),
        }
    }

    /// Wrap the body in [`max_h_scroll`] capped at `max_rems` and clamped to
    /// `visible_size(window).height` via [`super::dialog_helpers::clamped_modal_height`].
    pub fn scrollable(mut self, id: ElementId, max_rems: f32) -> Self {
        self.scroll = Some((id, max_rems));
        self
    }

    pub fn footer_action(mut self, action: AnyElement) -> Self {
        self.footer_actions.push(action);
        self
    }

    pub fn footer_actions(mut self, actions: Vec<AnyElement>) -> Self {
        self.footer_actions.extend(actions);
        self
    }
}

impl RenderOnce for ModalShell {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let body = match self.scroll {
            Some((id, max_rems)) => {
                let cap = super::dialog_helpers::clamped_modal_height(max_rems, window);
                max_h_scroll(id, cap, div().w_full().child(self.body)).into_any_element()
            }
            None => self.body,
        };
        let has_footer = !self.footer_actions.is_empty();
        v_flex()
            .w_full()
            .gap_4()
            .child(body)
            .when(has_footer, |col| {
                col.child(
                    DialogFooter::new()
                        .when(crate::surface::is_night(cx), |footer| {
                            footer
                                .border_t_1()
                                .border_color(crate::surface::hairline_strong(cx))
                                .pt_3()
                        })
                        .flex_wrap()
                        .gap_2()
                        .children(self.footer_actions),
                )
            })
    }
}

/// Non-generic configuration for [`open_confirm_modal`].
pub struct ConfirmModalSpec {
    pub id_prefix: &'static str,
    pub icon: IconName,
    pub title: SharedString,
    pub description: SharedString,
    pub cancel_label: SharedString,
    pub confirm_label: SharedString,
    pub danger: bool,
    pub width_rems: f32,
}

impl ConfirmModalSpec {
    pub fn new(
        id_prefix: &'static str,
        icon: IconName,
        title: SharedString,
        description: SharedString,
        cancel_label: SharedString,
        confirm_label: SharedString,
    ) -> Self {
        Self {
            id_prefix,
            icon,
            title,
            description,
            cancel_label,
            confirm_label,
            danger: false,
            width_rems: 28.0,
        }
    }

    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    pub fn width_rems(mut self, width_rems: f32) -> Self {
        self.width_rems = width_rems;
        self
    }
}

/// Open a centered confirmation dialog with a circular semantic icon halo and
/// capsule footer buttons. Calls `on_confirm` via `window.defer` after closing.
pub fn open_confirm_modal(
    spec: ConfirmModalSpec,
    on_confirm: ModalActionFn,
    window: &mut Window,
    cx: &mut App,
) {
    crate::components::open_dialog(window, cx, move |dialog, window, cx| {
        let width = clamped_modal_width(spec.width_rems, window);
        let tone = if spec.danger {
            PillTone::Danger
        } else {
            PillTone::Primary
        };
        let muted_fg = cx.theme().muted_foreground;
        let on_confirm = on_confirm.clone();
        let title_el = modal_title_with_icon(spec.icon, tone, spec.title.clone(), cx);
        let cancel_id = ElementId::Name(format!("{}-cancel", spec.id_prefix).into());
        let confirm_id = ElementId::Name(format!("{}-confirm", spec.id_prefix).into());

        let prefix = spec.id_prefix;
        let cancel_btn = Button::new(cancel_id)
            .debug_selector(move || format!("{prefix}-cancel"))
            .ghost()
            .rounded(CAPSULE_RADIUS)
            .label(spec.cancel_label.clone())
            .on_click(|_, window, cx| window.close_dialog(cx))
            .into_any_element();

        let confirm_btn = Button::new(confirm_id)
            .debug_selector(move || format!("{prefix}-confirm"))
            .rounded(CAPSULE_RADIUS)
            .icon(spec.icon)
            .label(spec.confirm_label.clone())
            .when(spec.danger, |b| b.danger())
            .when(!spec.danger, |b| b.primary())
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                let cb = on_confirm.clone();
                window.defer(cx, move |window, cx| cb(window, cx));
            })
            .into_any_element();

        dialog.title(title_el).w(width).child(
            ModalShell::new(
                div()
                    .text_sm()
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .text_color(muted_fg)
                    .when(spec.danger, |d| {
                        d.p_3().rounded_lg().bg(cx.theme().danger.opacity(0.08))
                    })
                    .child(spec.description.clone())
                    .into_any_element(),
            )
            .footer_actions(vec![cancel_btn, confirm_btn]),
        )
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui_kit::component::Root;
    use gpui_kit::{
        AppContext as _, Bounds, Context, Modifiers, Render, TestAppContext, VisualTestContext,
        WindowBounds, WindowOptions, px, size,
    };

    use super::*;

    struct BlankView;

    impl Render for BlankView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui_kit::test]
    fn clamped_modal_width_respects_narrow_windows_and_target_width(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let narrow = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(480.), px(400.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(narrow, cx, |_, cx| cx.new(|_| BlankView))
                .expect("open narrow test window")
        });
        cx.update_window(handle, |_, window, _| {
            let rem = window.rem_size();
            let clamped = clamped_modal_width(50.0, window);
            let max_allowed = (visible_size(window).width - rem * 4.0).max(rem * 16.0);
            assert!(clamped <= max_allowed);
            let small = clamped_modal_width(12.0, window);
            assert_eq!(small, rem * 12.0);
        })
        .expect("window open");
    }

    #[gpui_kit::test]
    fn scrollable_modal_shell_clamps_height_and_keeps_footer_visible_at_960x600_22px_rem(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(960.), px(600.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                let body = cx.new(|_| BlankView);
                cx.new(|cx| Root::new(body, window, cx))
            })
            .expect("open 960x600 test window")
        });

        let confirmed = Rc::new(Cell::new(0usize));
        let confirmed_click = Rc::clone(&confirmed);
        let expected_cap = cx
            .update_window(handle, move |_, window, cx| {
                window.set_rem_size(px(22.));
                let cap = crate::components::dialog_helpers::clamped_modal_height(32.0, window);
                crate::components::open_dialog(window, cx, move |dialog, window, cx| {
                    let confirmed_click = Rc::clone(&confirmed_click);
                    let width = clamped_modal_width(36.0, window);
                    let ok_btn = Button::new("modal-shell-ok")
                        .debug_selector(|| "modal-shell-ok".into())
                        .primary()
                        .rounded(CAPSULE_RADIUS)
                        .label("Confirm")
                        .on_click(move |_, window, cx| {
                            confirmed_click.set(confirmed_click.get() + 1);
                            window.close_dialog(cx);
                        })
                        .into_any_element();
                    dialog
                        .title(modal_title_with_icon(
                            IconName::Settings,
                            PillTone::Primary,
                            "Tall scrollable modal".into(),
                            cx,
                        ))
                        .w(width)
                        .child(
                            ModalShell::new(
                                div()
                                    .h(px(1400.))
                                    .w_full()
                                    .child("Very tall modal body")
                                    .into_any_element(),
                            )
                            .scrollable(ElementId::Name("tall-modal-scroll".into()), 32.0)
                            .footer_action(ok_btn),
                        )
                });
                cap
            })
            .expect("open dialog");

        // 32 rem at 22 px is 704 px, which exceeds the 600 px window and must clamp.
        assert!(
            expected_cap < px(32.0 * 22.0),
            "expected clamped height below 704px, got {expected_cap:?}"
        );

        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });

        let ok_bounds = vcx
            .debug_bounds("modal-shell-ok")
            .expect("modal footer button rendered");
        assert!(
            ok_bounds.bottom() <= px(600.) && ok_bounds.top() >= px(0.),
            "footer button clipped outside 960x600 viewport at 22px rem: {ok_bounds:?}"
        );

        vcx.simulate_click(ok_bounds.center(), Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(confirmed.get(), 1);
        assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
    }
}
