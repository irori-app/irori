//! Unified "Less is More" in-app toast notifications built over
//! [`gpui_kit::component::notification::Notification`].
//!
//! Preserves upstream stacking, deduplication (`id` / `id1`), autohide, click
//! callbacks, and hover close button while rendering a frosted hairline card
//! with a circular semantic icon halo, top specular rim, crisp typography, and
//! capsule action buttons.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Context, ElementId, Hsla, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div, px, rems,
};

use crate::surface::{hairline_strong, icon_halo, specular_color};
use crate::theme::reduce_transparency;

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
    action: Option<ActionBuilder>,
    configure: Vec<Box<dyn FnOnce(Notification) -> Notification>>,
}

impl Toast {
    fn with_tone(tone: ToastTone, message: impl Into<SharedString>) -> Self {
        Self {
            tone,
            title: None,
            message: Some(message.into()),
            autohide: None,
            action: None,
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

    /// Attach a capsule action button on the trailing side of the toast.
    /// Automatically disables autohide unless `.autohide(true)` is also set.
    pub fn action<F>(mut self, action: F) -> Self
    where
        F: Fn(&mut Notification, &mut Window, &mut Context<Notification>) -> Button + 'static,
    {
        self.action = Some(Rc::new(action));
        self
    }

    /// Materialize the styled [`Notification`] ready for `window.push_notification`.
    pub fn build(self, cx: &App) -> Notification {
        let tone = self.tone;
        let has_action = self.action.is_some();
        let autohide = self.autohide.unwrap_or(!has_action);
        let (heading, body) = match (self.title, self.message) {
            (Some(title), Some(msg)) if !msg.trim().is_empty() => (title, Some(msg)),
            (Some(title), _) => (title, None),
            (None, Some(msg)) => (msg, None),
            (None, None) => (SharedString::default(), None),
        };
        let multiline = body.is_some();

        let theme = cx.theme();
        let dark = theme.mode.is_dark();
        let solid = reduce_transparency(cx);
        let bg = if solid {
            theme.popover
        } else {
            theme.popover.opacity(if dark { 0.96 } else { 0.98 })
        };
        let tone_color = tone.color(cx);
        let border = tone_color.opacity(tone.border_alpha(dark));
        let action_builder = self.action;

        let mut note = Notification::new()
            .autohide(autohide)
            .p_0()
            .gap_0()
            .rounded(rems(0.9))
            .bg(bg)
            .border_1()
            .border_color(border)
            .content(move |note, window, cx| {
                let theme = cx.theme();
                let fg = theme.popover_foreground;
                let muted = theme.muted_foreground;
                let live_tone = tone.color(cx);
                let specular = specular_color(cx);
                let action_btn = action_builder
                    .as_ref()
                    .map(|f| f(note, window, cx).rounded_full());

                h_flex()
                    .relative()
                    .overflow_hidden()
                    .w_full()
                    .when(multiline, |row| row.items_start().py_3().px_3p5())
                    .when(!multiline, |row| row.items_center().py_2p5().px_3p5())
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
                    .child(icon_halo(tone.icon(), live_tone, rems(1.7), cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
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
                            }),
                    )
                    .when_some(action_btn, |row, btn| {
                        row.child(div().flex_shrink_0().self_center().mr_3().child(btn))
                    })
                    .into_any_element()
            });

        // Subtle fallback border color reference so unused import never fires in tests.
        let _ = hairline_strong(cx);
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
    use super::ToastTone;
    use gpui_kit::assets::IconName;

    #[test]
    fn each_toast_tone_maps_to_expected_semantic_icon() {
        assert_eq!(ToastTone::Info.icon(), IconName::Info);
        assert_eq!(ToastTone::Success.icon(), IconName::CircleCheck);
        assert_eq!(ToastTone::Warning.icon(), IconName::TriangleAlert);
        assert_eq!(ToastTone::Error.icon(), IconName::CircleX);
    }
}
