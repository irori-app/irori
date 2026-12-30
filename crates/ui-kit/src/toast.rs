//! In-app notices share a tone, a bounded reading area and a full-width action row.
//! GPUI owns placement, stacking, dismissal, focus and timeouts. The surface
//! resolves its theme at render time, even when queued during startup.

mod timing;

use std::{
    cell::{Cell, OnceCell},
    rc::Rc,
};

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window, div, linear_color_stop, linear_gradient,
    relative, rems,
};

use crate::motion;
use crate::reduce_transparency;
use crate::style::{ICON_CONTRAST, TEXT_CONTRAST, clamped_dropdown_max_h, legible, max_h_scroll};
use crate::surface::{hairline_color, hairline_strong, icon_halo};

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
}

type ActionBuilder =
    Rc<dyn Fn(&mut Notification, &mut Window, &mut Context<Notification>) -> Button>;

/// Builder for a styled Irori toast backed by `gpui_kit::component::notification::Notification`.
pub struct Toast {
    tone: ToastTone,
    icon: Option<IconName>,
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
            icon: None,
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

    /// Use a task-specific symbol while keeping the semantic color.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Set the bold heading line. When omitted, `message` renders as the
    /// primary label for compact toasts.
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

    /// Run an action once and dismiss, without triggering the surface click.
    /// The button keeps its own focus, accessible label and stable selector.
    pub fn dismiss_action(
        self,
        id: &'static str,
        style: impl Fn(Button) -> Button + 'static,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        let on_click = Rc::new(on_click);
        self.action(move |_, _, cx| {
            let on_click = on_click.clone();
            let btn = style(
                Button::new(id)
                    .small()
                    .debug_selector(move || id.to_string()),
            );
            btn.on_click(cx.listener(move |note, _, window, cx| {
                cx.stop_propagation();
                on_click(window, cx);
                note.dismiss(window, cx);
            }))
        })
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
        self.into()
    }

    /// Build and push this toast directly onto `window`.
    pub fn push(self, window: &mut Window, cx: &mut App) {
        window.push_notification(self, cx);
    }
}

impl From<Toast> for Notification {
    fn from(toast: Toast) -> Self {
        let Toast {
            tone,
            icon,
            title,
            message,
            autohide,
            details,
            actions,
            configure,
        } = toast;
        let autohide = autohide.unwrap_or(actions.is_empty() && details.is_none());
        let (heading, body) = match title {
            Some(title) => (title, message.filter(|s| !s.trim().is_empty())),
            None => (message.unwrap_or_default(), None),
        };
        let text = ToastText {
            icon: icon.unwrap_or_else(|| tone.icon()),
            heading,
            body,
            details: details.map(|(label, text)| Disclosure {
                label,
                text,
                expanded: Rc::default(),
            }),
        };

        let mounted = OnceCell::new();
        let mut note = Notification::new()
            .autohide(autohide)
            .p_0()
            .gap_0()
            .rounded(rems(1.))
            .bg(gpui_kit::transparent_black())
            .border_0()
            .content(move |note, window, cx| {
                let surface = mounted.get_or_init(|| timing::Surface::mounted(cx));
                let palette = Palette::new(tone, cx);
                let layer = surface.layer(window, cx);
                let reveal = layer.reveal(window, cx);
                let card = v_flex()
                    .debug_selector(|| "toast-surface".into())
                    .relative()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .rounded(rems(1.))
                    .bg(linear_gradient(
                        118.,
                        linear_color_stop(palette.tinted, 0.),
                        linear_color_stop(palette.base, 0.56),
                    ))
                    .border_1()
                    .border_color(palette.edge)
                    .hover(|el| el.border_color(palette.tone.opacity(0.48)));
                if reveal == 0. && matches!(layer, timing::Layer::Covered(_)) {
                    return surface
                        .finish(card, autohide, palette.tone, layer, reveal, cx)
                        .into_any_element();
                }
                let header = text.render(&palette, window, cx);
                let footer = (!actions.is_empty()).then(|| {
                    let compact = actions.len() >= 3;
                    h_flex()
                        .debug_selector(|| "toast-actions".into())
                        .flex_wrap()
                        .justify_end()
                        .items_center()
                        .gap_2()
                        .mx_3()
                        .pt_2()
                        .pb_2p5()
                        .border_t_1()
                        .border_color(hairline_color(cx))
                        .when(compact, |el| el.gap_1())
                        .children(actions.iter().map(|build| {
                            build(note, window, cx)
                                .min_w_0()
                                .max_w_full()
                                .h(rems(2.))
                                .px_3()
                                .font_semibold()
                                .rounded_full()
                                .cursor_pointer()
                                .when(compact, |b| b.compact().px_1p5())
                        }))
                });

                let card = card.child(
                    v_flex()
                        .w_full()
                        .flex_none()
                        .opacity(reveal)
                        .child(header)
                        .children(footer),
                );
                surface
                    .finish(card, autohide, palette.tone, layer, reveal, cx)
                    .into_any_element()
            });
        for f in configure {
            note = f(note);
        }
        note
    }
}

/// Both ends of the wash are rendered over the same popover. Check the
/// secondary text and glyph against the tinted end as well as the plain one.
struct Palette {
    base: Hsla,
    tinted: Hsla,
    edge: Hsla,
    tone: Hsla,
    ink: Hsla,
    muted: Hsla,
    link: Hsla,
    symbol: Hsla,
}

impl Palette {
    fn new(kind: ToastTone, cx: &App) -> Self {
        let theme = cx.theme();
        let tone = kind.color(cx);
        let base = theme.popover;
        let tinted = base.blend(tone.opacity(if theme.mode.is_dark() { 0.14 } else { 0.095 }));
        let backgrounds = [base, tinted];
        let halo = backgrounds.map(|bg| bg.blend(tone.opacity(0.19)));
        let alpha = if reduce_transparency(cx) { 1. } else { 0.985 };
        Self {
            base: base.opacity(alpha),
            tinted: tinted.opacity(alpha),
            tone,
            edge: base.blend(hairline_strong(cx)).blend(tone.opacity(0.17)),
            ink: legible(theme.popover_foreground, &backgrounds, TEXT_CONTRAST, cx),
            muted: legible(theme.muted_foreground, &backgrounds, TEXT_CONTRAST, cx),
            link: legible(tone, &backgrounds, TEXT_CONTRAST, cx),
            symbol: legible(tone, &halo, ICON_CONTRAST, cx),
        }
    }
}

struct Disclosure {
    label: SharedString,
    text: SharedString,
    expanded: Rc<Cell<bool>>,
}

impl Disclosure {
    fn toggle(&self, color: Hsla, cx: &mut Context<Notification>) -> Button {
        let expanded = self.expanded.clone();
        Button::new("notice-details")
            .debug_selector(|| "toast-toggle".into())
            .small()
            .compact()
            .ghost()
            .rounded_full()
            .text_color(color)
            .font_semibold()
            .cursor_pointer()
            .toggled(expanded.get())
            .when(expanded.get(), |b| b.bg(color.opacity(0.09)))
            .icon(if expanded.get() {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            })
            .label(self.label.clone())
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                expanded.set(!expanded.get());
                cx.notify();
            }))
    }
}

struct ToastText {
    icon: IconName,
    heading: SharedString,
    body: Option<SharedString>,
    details: Option<Disclosure>,
}

impl ToastText {
    fn render(&self, palette: &Palette, window: &Window, cx: &mut Context<Notification>) -> Div {
        let details = self.details.as_ref();
        let expanded = details.filter(|d| d.expanded.get());
        let compact = self.body.is_none() && details.is_none();
        let copy = v_flex()
            .w_full()
            .min_w_0()
            .gap_0p5()
            .text_color(palette.ink)
            .line_height(relative(1.38))
            .whitespace_normal()
            .child(
                div()
                    .debug_selector(|| "toast-heading".into())
                    .pr_5()
                    .text_size(rems(if compact { 0.875 } else { 1. }))
                    .font_bold()
                    .child(self.heading.clone()),
            )
            .when(!compact, |col| {
                col.child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .gap_x_1()
                        .text_size(rems(0.8125))
                        .text_color(palette.muted)
                        .when_some(self.body.clone(), |row, body| {
                            row.child(div().min_w_0().max_w_full().child(body))
                        })
                        .when_some(details, |row, d| row.child(d.toggle(palette.link, cx))),
                )
            })
            .when_some(expanded, |col, d| {
                let notes = div()
                    .debug_selector(|| "toast-details".into())
                    .mt_1p5()
                    .pl_2p5()
                    .pr_1()
                    .border_l_2()
                    .border_color(palette.tone.opacity(0.64))
                    .text_size(rems(0.8125))
                    .line_height(relative(1.48))
                    .child(d.text.clone());
                col.child(motion::rise_in(
                    "reveal-details",
                    notes,
                    f32::from(window.rem_size()) * 0.28,
                ))
            });

        // Keep long logs scrollable without scrolling the actions out of reach.
        let height = clamped_dropdown_max_h(11., window);
        let halo = icon_halo(
            self.icon,
            palette.symbol,
            rems(if compact { 1.82 } else { 2.36 }),
            cx,
        )
        .border_1()
        .border_color(palette.tone.opacity(0.32))
        .bg(linear_gradient(
            155.,
            linear_color_stop(palette.tone.opacity(0.19), 0.),
            linear_color_stop(palette.tone.opacity(0.035), 1.),
        ));

        h_flex()
            .w_full()
            .items_center()
            .when(expanded.is_some(), |row| row.items_start())
            .gap_3()
            .px_3p5()
            .py_3()
            .when(compact, |row| row.py_2p5().gap_2p5())
            .child(motion::content_in("status-tone", halo))
            .child(max_h_scroll("toast-copy", height, copy).flex_1().min_w_0())
    }
}

#[cfg(test)]
mod tests;
