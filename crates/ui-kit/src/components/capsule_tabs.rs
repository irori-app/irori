use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div,
};

use crate::style::KeyboardFocusable as _;

type ClickHandler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

/// One option inside a [`CapsuleTabs`] bar.
pub struct CapsuleTab {
    label: SharedString,
    icon: Option<IconName>,
    badge: Option<SharedString>,
    suffix: Option<AnyElement>,
    selector: Option<&'static str>,
}

impl CapsuleTab {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            badge: None,
            suffix: None,
            selector: None,
        }
    }

    /// Override the pill's element id and debug selector (defaults to `{bar_id}-{ix}`).
    pub fn debug_selector(mut self, selector: &'static str) -> Self {
        self.selector = Some(selector);
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn opt_icon(mut self, icon: Option<IconName>) -> Self {
        self.icon = icon;
        self
    }

    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    pub fn opt_badge(mut self, badge: Option<SharedString>) -> Self {
        self.badge = badge;
        self
    }

    /// Append a custom trailing indicator (for example, a warning tag or status dot).
    pub fn opt_suffix(mut self, suffix: Option<AnyElement>) -> Self {
        self.suffix = suffix;
        self
    }
}

/// Pill-shaped capsule tab switcher matching Irori's Stats navigation bar.
///
/// On solid page surfaces (Settings, Game Page) it renders a subtle bordered
/// track; call [`Self::translucent`] when placing it over artwork.
#[derive(IntoElement)]
pub struct CapsuleTabs {
    id: &'static str,
    items: Vec<CapsuleTab>,
    selected: usize,
    translucent: bool,
    on_click: Option<ClickHandler>,
    preview: Option<(f32, gpui_kit::Hsla, gpui_kit::Hsla)>,
}

impl CapsuleTabs {
    pub fn new(id: &'static str) -> Self {
        Self {
            id,
            items: Vec::new(),
            selected: 0,
            translucent: false,
            on_click: None,
            preview: None,
        }
    }

    /// Render an inert copy for a scaled canvas. The parent receives all input.
    pub fn preview(mut self, scale: f32, panel: gpui_kit::Hsla, text: gpui_kit::Hsla) -> Self {
        self.preview = Some((scale.clamp(0., 1.), panel, text));
        self
    }

    pub fn selected_index(mut self, selected: usize) -> Self {
        self.selected = selected;
        self
    }

    /// Use a translucent track for placement over game art or hero backdrops.
    pub fn translucent(mut self) -> Self {
        self.translucent = true;
        self
    }

    pub fn child(mut self, tab: CapsuleTab) -> Self {
        self.items.push(tab);
        self
    }

    pub fn children(mut self, tabs: impl IntoIterator<Item = CapsuleTab>) -> Self {
        self.items.extend(tabs);
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for CapsuleTabs {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let hairline = crate::surface::hairline_color(cx);
        let (track, border, active, active_border, fg, muted_fg, hover, badge_bg) = (
            if self.translucent {
                theme.background.opacity(0.6)
            } else {
                theme.secondary
            },
            hairline,
            theme
                .primary
                .opacity(if theme.mode.is_dark() { 0.18 } else { 0.12 }),
            theme.primary.opacity(0.55),
            theme.foreground,
            theme.muted_foreground,
            crate::surface::hover_wash(cx),
            theme.background.opacity(0.75),
        );
        let active_badge_bg = theme
            .primary
            .opacity(if theme.mode.is_dark() { 0.24 } else { 0.16 });
        let id = self.id;
        let selected_ix = self.selected;
        let interactive = self.preview.is_none();
        let (stroke, track, border, active, active_border, fg, muted_fg) =
            if let Some((scale, panel, text)) = self.preview {
                (
                    gpui_kit::px(scale),
                    panel,
                    text.opacity(0.18),
                    text.opacity(0.09),
                    text.opacity(0.5),
                    text,
                    text.opacity(0.8),
                )
            } else {
                (
                    gpui_kit::px(1.),
                    track,
                    border,
                    active,
                    active_border,
                    fg,
                    muted_fg,
                )
            };
        let on_click = self.on_click.filter(|_| interactive);
        let translucent = self.translucent;
        let compact_pills = self.items.len() >= 5;

        div().flex().child(
            h_flex()
                .id(ElementId::Name(id.into()))
                .debug_selector(move || id.to_string())
                .flex_wrap()
                .items_center()
                .gap_0p5()
                .p_1()
                .rounded(gpui_kit::rems(1.1))
                .bg(track)
                .when(!translucent, |bar| bar.border(stroke).border_color(border))
                .children(self.items.into_iter().enumerate().map(|(ix, item)| {
                    let selected = ix == selected_ix;
                    let on_click = on_click.clone();
                    let pill_id: SharedString = match item.selector {
                        Some(sel) => SharedString::from(sel),
                        None => format!("{id}-{ix}").into(),
                    };
                    let pill_selector = pill_id.clone();
                    let pill = h_flex()
                        .id(ElementId::Name(pill_id))
                        .debug_selector(move || pill_selector.to_string())
                        .when(interactive, |pill| {
                            pill.keyboard_focusable(cx).cursor_pointer()
                        })
                        .gap_1p5()
                        .items_center()
                        .when(compact_pills, |d| d.px_2p5())
                        .when(!compact_pills, |d| d.px_3())
                        .py_1()
                        .rounded_full()
                        .text_sm()
                        .font_medium()
                        .border(stroke)
                        .map(|d| {
                            if selected {
                                d.border_color(active_border).text_color(fg).font_semibold()
                            } else {
                                d.border_color(gpui_kit::transparent_black())
                                    .text_color(muted_fg)
                                    .when(interactive, |d| {
                                        d.hover(move |s| s.bg(hover).text_color(fg))
                                    })
                            }
                        })
                        .children(item.icon.map(|i| Icon::new(i).small()))
                        .child(item.label)
                        .when_some(item.badge, |row, badge| {
                            row.child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .text_xs()
                                    .map(|b| {
                                        if selected {
                                            b.bg(active_badge_bg)
                                                .border_1()
                                                .border_color(gpui_kit::transparent_black())
                                                .text_color(fg)
                                        } else {
                                            b.bg(badge_bg)
                                                .border_1()
                                                .border_color(border)
                                                .text_color(muted_fg)
                                        }
                                    })
                                    .child(badge),
                            )
                        })
                        .when_some(item.suffix, |row, suffix| row.child(suffix));
                    let pill = match on_click {
                        Some(cb) => pill.on_click(move |_, window, cx| cb(&ix, window, cx)),
                        None => pill,
                    };
                    crate::motion::selection_fill(("capsule", ix), pill, selected, active)
                })),
        )
    }
}
