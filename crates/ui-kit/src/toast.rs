//! Unified "Less is More" in-app toast notifications built over
//! [`gpui_kit::component::notification::Notification`].
//!
//! Preserves upstream stacking, deduplication (`id` / `id1`), autohide, click
//! callbacks, and hover close button while rendering a frosted hairline card
//! with a circular semantic icon halo, top specular rim, crisp typography, and
//! capsule action buttons.

use std::{cell::Cell, rc::Rc};

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Context, ElementId, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window, div, px, rems,
};

use crate::reduce_transparency;
use crate::surface::{icon_halo, specular_color};

/// Semantic tone for a toast notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTone {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastTone {
    pub fn icon(self) -> IconName {
        match self {
            Self::Info => IconName::Info,
            Self::Success => IconName::CircleCheck,
            Self::Warning => IconName::TriangleAlert,
            Self::Error => IconName::CircleX,
        }
    }

    pub fn color(self, cx: &App) -> Hsla {
        let theme = cx.theme();
        match self {
            Self::Info => theme.info,
            Self::Success => theme.success,
            Self::Warning => theme.warning,
            Self::Error => theme.danger,
        }
    }

    fn border_alpha(self, dark: bool) -> f32 {
        match (self, dark) {
            (Self::Error | Self::Warning, true) => 0.36,
            (Self::Error | Self::Warning, false) => 0.42,
            (_, true) => 0.30,
            (_, false) => 0.34,
        }
    }
}

type ActionBuilder =
    Rc<dyn Fn(&mut Notification, &mut Window, &mut Context<Notification>) -> Button>;

/// Builder for a styled Irori toast backed by `gpui_kit::component::notification::Notification`.
pub struct Toast {
    tone: ToastTone,
    title: Option<SharedString>,
    message: Option<SharedString>,
    autohide: Option<bool>,
    details: Option<(SharedString, SharedString)>,
    actions: Vec<ActionBuilder>,
    configure: Vec<Box<dyn FnOnce(Notification) -> Notification>>,
}

impl Toast {
    fn with_tone(tone: ToastTone, message: impl Into<SharedString>) -> Self {
        Self {
            tone,
            title: None,
            message: Some(message.into()),
            autohide: None,
            details: None,
            actions: Vec::new(),
            configure: Vec::new(),
        }
    }

    /// Info toast (blue halo).
    pub fn info(message: impl Into<SharedString>) -> Self {
        Self::with_tone(ToastTone::Info, message)
    }

    /// Success toast (green halo).
    pub fn success(message: impl Into<SharedString>) -> Self {
        Self::with_tone(ToastTone::Success, message)
    }

    /// Warning toast (amber halo).
    pub fn warning(message: impl Into<SharedString>) -> Self {
        Self::with_tone(ToastTone::Warning, message)
    }

    /// Error toast (red halo).
    pub fn error(message: impl Into<SharedString>) -> Self {
        Self::with_tone(ToastTone::Error, message)
    }

    /// Set the bold heading line. When omitted, `message` renders as the
    /// primary single-line label for compact toasts.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set or replace the body message line.
    pub fn message(mut self, message: impl Into<SharedString>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Deduplicate this toast by type `T`.
    pub fn id<T: Sized + 'static>(mut self) -> Self {
        self.configure.push(Box::new(|n| n.id::<T>()));
        self
    }

    /// Deduplicate this toast by type `T` and runtime key.
    pub fn id1<T: Sized + 'static>(mut self, key: impl Into<ElementId>) -> Self {
        let key = key.into();
        self.configure.push(Box::new(move |n| n.id1::<T>(key)));
        self
    }

    /// Control whether this toast auto-hides. Defaults to `false` when an
    /// action button is attached, and `true` otherwise.
    pub fn autohide(mut self, autohide: bool) -> Self {
        self.autohide = Some(autohide);
        self
    }

    /// Attach a click handler to the toast surface.
    pub fn on_click(
        mut self,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.configure.push(Box::new(move |n| n.on_click(on_click)));
        self
    }

    /// Attach a close handler fired when the toast dismisses by any means.
    pub fn on_close(mut self, on_close: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.configure.push(Box::new(move |n| n.on_close(on_close)));
        self
    }

    /// Attach a capsule action button in the toast's footer row. Can be called
    /// multiple times to render a row of actions below the message without
    /// squeezing the text column. Automatically disables autohide unless
    /// `.autohide(true)` is also set.
    pub fn action<F>(mut self, action: F) -> Self
    where
        F: Fn(&mut Notification, &mut Window, &mut Context<Notification>) -> Button + 'static,
    {
        self.actions.push(Rc::new(action));
        self
    }

    /// Optional disclosure inside the notification, without closing its actions.
    pub fn details(mut self, label: SharedString, text: Option<String>) -> Self {
        self.details = text
            .filter(|v| !v.trim().is_empty())
            .map(|v| (label, v.into()));
        self
    }

    /// Materialize the styled [`Notification`] ready for `window.push_notification`.
    pub fn build(self, _cx: &App) -> Notification {
        let tone = self.tone;
        let has_action = !self.actions.is_empty() || self.details.is_some();
        let expanded = Rc::new(Cell::new(false));
        let details = self.details;
        let autohide = self.autohide.unwrap_or(!has_action);
        let (heading, body) = match (self.title, self.message) {
            (Some(title), Some(msg)) if !msg.trim().is_empty() => (title, Some(msg)),
            (Some(title), _) => (title, None),
            (None, Some(msg)) => (msg, None),
            (None, None) => (SharedString::default(), None),
        };
        let stacked = body.is_some() || has_action;

        let action_builders = self.actions;

        // Resolve surface background, border, and text colors lazily inside
        // `.content(...)` so toasts queued during startup (before Dark theme is
        // applied) never freeze light-theme popover backgrounds.
        let mut note = Notification::new()
            .autohide(autohide)
            .p_0()
            .gap_0()
            .rounded(rems(0.9))
            .bg(gpui_kit::transparent_black())
            .border_0()
            .content(move |note, window, cx| {
                let theme = cx.theme();
                let dark = theme.mode.is_dark();
                let solid = reduce_transparency(cx);
                let bg = if solid {
                    theme.popover
                } else {
                    theme.popover.opacity(if dark { 0.96 } else { 0.98 })
                };
                let fg = theme.popover_foreground;
                let muted = theme.muted_foreground;
                let live_tone = tone.color(cx);
                let border = live_tone.opacity(tone.border_alpha(dark));
                let specular = specular_color(cx);
                let mut action_btns: Vec<_> = action_builders
                    .iter()
                    .map(|f| f(note, window, cx).rounded_full())
                    .collect();

                if let Some((label, _)) = &details {
                    let open = expanded.clone();
                    action_btns.push(
                        Button::new("notice-details")
                            .small()
                            .ghost()
                            .rounded_full()
                            .icon(if open.get() {
                                IconName::ChevronUp
                            } else {
                                IconName::ChevronDown
                            })
                            .label(label.clone())
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.stop_propagation();
                                open.set(!open.get());
                                cx.notify();
                            })),
                    );
                }
                h_flex()
                    .debug_selector(|| "toast-surface".into())
                    .relative()
                    .overflow_hidden()
                    .w_full()
                    .rounded(rems(0.9))
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .when(stacked, |row| row.items_start().py_3().px_3p5())
                    .when(!stacked, |row| row.items_center().py_2p5().px_3p5())
                    .gap_2p5()
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left(rems(0.85))
                            .right(rems(0.85))
                            .h(px(1.))
                            .bg(specular),
                    )
                    .child(icon_halo(tone.icon(), live_tone, rems(1.95), cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .pr_5()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(fg)
                                    .whitespace_normal()
                                    .child(heading.clone()),
                            )
                            .when_some(body.clone(), |col, msg| {
                                col.child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .whitespace_normal()
                                        .child(msg),
                                )
                            })
                            .when_some(
                                details.as_ref().filter(|_| expanded.get()),
                                |col, (_, text)| {
                                    col.child(
                                        div()
                                            .mt_2()
                                            .p_2()
                                            .rounded_lg()
                                            .bg(live_tone.opacity(0.08))
                                            .text_sm()
                                            .text_color(fg)
                                            .whitespace_normal()
                                            .child(text.clone()),
                                    )
                                },
                            )
                            .when(!action_btns.is_empty(), |col| {
                                col.child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_2()
                                        .pt_1p5()
                                        .children(action_btns),
                                )
                            }),
                    )
                    .into_any_element()
            });

        for f in self.configure {
            note = f(note);
        }
        note
    }

    /// Build and push this toast directly onto `window`.
    pub fn push(self, window: &mut Window, cx: &mut App) {
        let note = self.build(cx);
        window.push_notification(note, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{Toast, ToastTone};
    use gpui_kit::assets::IconName;
    use gpui_kit::component::Sizable as _;
    use gpui_kit::component::button::{Button, ButtonVariants as _};

    #[test]
    fn each_toast_tone_maps_to_expected_semantic_icon() {
        assert_eq!(ToastTone::Info.icon(), IconName::Info);
        assert_eq!(ToastTone::Success.icon(), IconName::CircleCheck);
        assert_eq!(ToastTone::Warning.icon(), IconName::TriangleAlert);
        assert_eq!(ToastTone::Error.icon(), IconName::CircleX);
    }

    #[gpui_kit::test]
    fn toast_supports_multiple_actions_and_disables_autohide_by_default(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(gpui_kit::component::init);
        let toast = Toast::success("Enjoying Irori, give a star on GitHub")
            .title("Irori updated to 1.6.7")
            .action(|_, _, _| {
                Button::new("test-star")
                    .small()
                    .primary()
                    .icon(IconName::Star)
                    .label("Star on GitHub")
            })
            .action(|_, _, _| {
                Button::new("test-notes")
                    .small()
                    .outline()
                    .label("Release notes")
            });
        assert_eq!(toast.actions.len(), 2);
        assert_eq!(toast.autohide, None);
        cx.read(|cx| {
            let _note = toast.build(cx);
        });
    }

    #[gpui_kit::test]
    fn toast_built_before_dark_theme_does_not_freeze_light_background(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::component::{Root, Theme, ThemeMode, WindowExt as _};
        use gpui_kit::{
            AppContext as _, Bounds, Context, IntoElement, Render, Window, WindowBounds,
            WindowOptions, div, px, size,
        };

        struct Blank;
        impl Render for Blank {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
            }
        }

        cx.update(gpui_kit::init);
        cx.update(|cx| Theme::change(ThemeMode::Light, None, cx));

        // Build and push toast while still in Light theme (simulating startup before dark theme applies).
        let (handle, _) = cx.update(|cx| {
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(960.), px(600.)),
                    cx,
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(opts, cx, |w, cx| {
                let body = cx.new(|_| Blank);
                cx.new(|cx| Root::new(body, w, cx))
            })
            .expect("open toast test window")
        });

        let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            let mut note = Toast::warning("Dev extensions are disabled in safe mode.").build(cx);
            let outer_bg = gpui_kit::Styled::style(&mut note).background.clone();
            assert_eq!(
                outer_bg,
                Some(gpui_kit::Fill::Color(gpui_kit::transparent_black().into())),
                "outer Notification style must not eagerly freeze light-theme popover background"
            );
            w.push_notification(note, cx);
            Theme::change(ThemeMode::Dark, Some(w), cx);
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        assert!(
            vcx.debug_bounds("toast-surface").is_some(),
            "lazy-themed toast surface should render after switching to Dark theme"
        );
    }
}
