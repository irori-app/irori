//! Native `irori-ui-kit` renderer for validated declarative extension UI slots
//! (`docs/EXTENSIONS.md` Section 3.3).
//!
//! Extensions never touch GPUI directly: validated `irori_extensions::UiSlotNode`
//! trees map onto [`ExtSlotWidget`] and render using Irori's native `Pill`,
//! `SectionCard`, `CapsuleBtn`, and `cx.theme()` primitives.

pub mod surface;

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClipboardItem, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div, px, rems,
};

use super::action_button::{CapsuleBtnExt as _, CapsuleBtnVariant, cap_btn_xs};
use super::layout::{heading_xs, muted_xs, row_between};
use super::pill::{Pill, PillTone};
use super::section_card::SectionCard;

/// Typed user interaction emitted by a rendered declarative [`ExtSlotWidget`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtSlotInteraction {
    /// User clicked a declarative `Button` with its extension-defined `action_id`.
    Button(String),
    /// User clicked a declarative `Link` with a validated `https://` URL.
    Link(String),
}

/// Callback invoked when a user clicks an interactive declarative `Button` or `Link`.
pub type ExtSlotActionFn = Rc<dyn Fn(ExtSlotInteraction, &mut Window, &mut App)>;

/// Strictly validate that a declarative extension link uses `https://` with an
/// explicit host, no embedded credentials, valid optional `:port`, and no
/// whitespace or control characters.
pub fn is_safe_https_href(href: &str) -> bool {
    let Some(rest) = href.strip_prefix("https://") else {
        return false;
    };
    if href.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return false;
    }
    let (host, port_opt) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((ip, tail)) = after_open.split_once(']') else {
            return false;
        };
        if ip.is_empty()
            || !ip.contains(':')
            || !ip
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
        {
            return false;
        }
        let port = if tail.is_empty() {
            None
        } else if let Some(p) = tail.strip_prefix(':') {
            Some(p)
        } else {
            return false;
        };
        (ip, port)
    } else {
        if authority.contains('[') || authority.contains(']') {
            return false;
        }
        match authority.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        }
    };
    if let Some(port) = port_opt
        && (port.is_empty()
            || !port.bytes().all(|b| b.is_ascii_digit())
            || port.parse::<u16>().ok().is_none_or(|p| p == 0))
    {
        return false;
    }
    !host.is_empty() && !host.starts_with('.') && !host.ends_with('.') && !host.contains("..")
}

/// Pure UI-kit representation of a validated declarative slot widget.
#[derive(Clone, Debug, PartialEq)]
pub enum ExtSlotWidget {
    Badge {
        label: SharedString,
        tone: PillTone,
    },
    Heading {
        text: SharedString,
    },
    Text {
        text: SharedString,
        muted: bool,
    },
    Metric {
        label: SharedString,
        value: SharedString,
    },
    Progress {
        label: Option<SharedString>,
        value: f32,
    },
    Button {
        label: SharedString,
        action_id: String,
    },
    Link {
        label: SharedString,
        href: String,
    },
    Card {
        title: Option<SharedString>,
        children: Vec<ExtSlotWidget>,
    },
    Row {
        children: Vec<ExtSlotWidget>,
    },
    Column {
        children: Vec<ExtSlotWidget>,
    },
    Sparkline {
        values: Vec<u16>,
        label: Option<SharedString>,
    },
    BarChart {
        bars: Vec<(SharedString, f32, PillTone)>,
        height_rem: f32,
    },
    StatGrid {
        columns: u8,
        items: Vec<(SharedString, SharedString, PillTone)>,
    },
    ChipList {
        items: Vec<(SharedString, PillTone)>,
    },
    Image {
        url: String,
        aspect: Option<f32>,
        alt: Option<SharedString>,
    },
    Tabs {
        active: String,
        tabs: Vec<(String, SharedString)>,
        content: Box<ExtSlotWidget>,
    },
}

impl ExtSlotWidget {
    pub fn badge(label: impl Into<SharedString>, tone: Option<&str>) -> Self {
        Self::Badge {
            label: label.into(),
            tone: slot_pill_tone(tone),
        }
    }

    pub fn heading(text: impl Into<SharedString>) -> Self {
        Self::Heading { text: text.into() }
    }

    pub fn text(text: impl Into<SharedString>, muted: bool) -> Self {
        Self::Text {
            text: text.into(),
            muted,
        }
    }

    pub fn metric(label: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        Self::Metric {
            label: label.into(),
            value: value.into(),
        }
    }

    pub fn progress(label: Option<SharedString>, value: f32) -> Self {
        Self::Progress { label, value }
    }

    pub fn button(label: impl Into<SharedString>, action_id: String) -> Self {
        Self::Button {
            label: label.into(),
            action_id,
        }
    }

    pub fn link(label: impl Into<SharedString>, href: String) -> Option<Self> {
        is_safe_https_href(&href).then(|| Self::Link {
            label: label.into(),
            href,
        })
    }

    pub fn card(title: Option<SharedString>, children: Vec<Self>) -> Self {
        Self::Card { title, children }
    }

    pub fn row(children: Vec<Self>) -> Self {
        Self::Row { children }
    }

    pub fn column(children: Vec<Self>) -> Self {
        Self::Column { children }
    }
}

/// Build an [`ExtSlotActionFn`] that opens validated `https://` links directly
/// via `cx.open_url` and forwards declarative `Button` clicks to `on_button`.
pub fn ext_slot_action_handler(
    on_button: impl Fn(String, &mut Window, &mut App) + 'static,
) -> ExtSlotActionFn {
    Rc::new(move |ev, window, cx| match ev {
        ExtSlotInteraction::Link(href) => {
            if is_safe_https_href(&href) {
                cx.open_url(&href);
            }
        }
        ExtSlotInteraction::Button(action_id) => on_button(action_id, window, cx),
    })
}

/// A delayed failure must not take focus from a newly selected control.
pub fn restore_ext_slot_focus(
    previous: Option<&gpui_kit::FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(handle) = previous
        && window.focused(cx).is_none()
    {
        window.focus(handle, cx);
    }
}

/// Apply clipboard copy and toast feedback from a validated `ui.action` outcome.
pub fn apply_ext_slot_feedback(
    copy_text: Option<String>,
    notice: Option<String>,
    copied_fallback: SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(copy) = copy_text {
        cx.write_to_clipboard(ClipboardItem::new_string(copy));
        let msg = notice.map(Into::into).unwrap_or(copied_fallback);
        window.push_notification(Notification::info(msg), cx);
    } else if let Some(msg) = notice {
        window.push_notification(Notification::info(msg), cx);
    }
}

/// Resolve a declarative tone string (`accent`, `info`, `success`, `warning`,
/// `danger`) onto Irori's [`PillTone`].
pub fn slot_pill_tone(tone: Option<&str>) -> PillTone {
    match tone.unwrap_or_default() {
        "primary" | "accent" => PillTone::Primary,
        "info" => PillTone::Info,
        "success" => PillTone::Success,
        "warning" => PillTone::Warning,
        "danger" => PillTone::Danger,
        _ => PillTone::Neutral,
    }
}

/// Normalize a progress ratio into `[0.0, 1.0]`, clamping non-finite values to `0.0`.
pub fn normalized_progress(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Render a validated declarative [`ExtSlotWidget`] tree into native GPUI elements.
pub fn render_ext_slot_widget(
    ext_id: &str,
    widget: &ExtSlotWidget,
    on_action: Option<ExtSlotActionFn>,
    cx: &App,
) -> AnyElement {
    let mut next_id = 0usize;
    render_node(ext_id, widget, &mut next_id, &on_action, cx)
}

fn next_node_id(counter: &mut usize) -> usize {
    let id = *counter;
    *counter = counter.wrapping_add(1);
    id
}

fn render_node(
    ext_id: &str,
    widget: &ExtSlotWidget,
    counter: &mut usize,
    on_action: &Option<ExtSlotActionFn>,
    cx: &App,
) -> AnyElement {
    let index = next_node_id(counter);
    let theme = cx.theme();
    match widget {
        ExtSlotWidget::Badge { label, tone } => {
            Pill::tonal(label.clone(), *tone).into_any_element()
        }
        ExtSlotWidget::Heading { text } => heading_xs(text.clone(), cx).into_any_element(),
        ExtSlotWidget::Text { text, muted } => {
            if *muted {
                muted_xs(text.clone(), cx).into_any_element()
            } else {
                div()
                    .min_w_0()
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(text.clone())
                    .into_any_element()
            }
        }
        ExtSlotWidget::Metric { label, value } => row_between()
            .gap(px(8.))
            .child(muted_xs(label.clone(), cx))
            .child(
                div()
                    .min_w_0()
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(value.clone()),
            )
            .into_any_element(),
        ExtSlotWidget::Progress { label, value } => {
            let pct = normalized_progress(*value);
            let mut col = v_flex().w_full().gap(px(4.));
            if let Some(l) = label {
                col = col.child(muted_xs(l.clone(), cx));
            }
            let track = div()
                .w_full()
                .h(px(6.))
                .rounded_full()
                .bg(theme.muted)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(gpui_kit::relative(pct))
                        .rounded_full()
                        .bg(theme.primary),
                );
            col.child(track).into_any_element()
        }
        ExtSlotWidget::Button { label, action_id } => {
            let name = format!("ext-slot-{ext_id}-btn-{index}");
            let id = ElementId::Name(name.clone().into());
            let cb = on_action.clone();
            let action_id = action_id.clone();
            cap_btn_xs(
                id,
                CapsuleBtnVariant::Outline,
                None,
                label.clone(),
                move |_, window, cx| {
                    if let Some(cb) = &cb {
                        cb(ExtSlotInteraction::Button(action_id.clone()), window, cx);
                    }
                },
            )
            .debug(name)
            .into_any_element()
        }
        ExtSlotWidget::Link { label, href } => {
            if !is_safe_https_href(href) {
                return muted_xs(label.clone(), cx).into_any_element();
            }
            let name = format!("ext-slot-{ext_id}-link-{index}");
            let id = ElementId::Name(name.clone().into());
            let cb = on_action.clone();
            let href = href.clone();
            cap_btn_xs(
                id,
                CapsuleBtnVariant::Ghost,
                Some(IconName::ExternalLink),
                label.clone(),
                move |_, window, cx| {
                    if let Some(cb) = &cb {
                        cb(ExtSlotInteraction::Link(href.clone()), window, cx);
                    }
                },
            )
            .debug(name)
            .into_any_element()
        }
        ExtSlotWidget::Card { title, children } => {
            let mut card = SectionCard::new().padded(true);
            if let Some(t) = title {
                card = card.title(t.clone());
            }
            let rows = children
                .iter()
                .map(|child| render_node(ext_id, child, counter, on_action, cx))
                .collect();
            card.rows(rows).into_any_element()
        }
        ExtSlotWidget::Row { children } => h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .children(
                children
                    .iter()
                    .map(|child| render_node(ext_id, child, counter, on_action, cx)),
            )
            .into_any_element(),
        ExtSlotWidget::Column { children } => v_flex()
            .w_full()
            .gap(px(6.))
            .children(
                children
                    .iter()
                    .map(|child| render_node(ext_id, child, counter, on_action, cx)),
            )
            .into_any_element(),
        other => render_v2_node(ext_id, index, other, counter, on_action, cx),
    }
}

/// The desktop sidebar renders its own form controls inside the same tabs.
pub fn render_tab_bar(
    ext_id: &str,
    index: usize,
    active: &str,
    tabs: &[(String, SharedString)],
    on_action: &Option<ExtSlotActionFn>,
) -> AnyElement {
    h_flex()
        .flex_wrap()
        .gap(rems(0.35))
        .children(tabs.iter().enumerate().map(|(ti, (tab_id, label))| {
            let is_active = tab_id == active;
            let name = format!("ext-slot-{ext_id}-tab-{index}-{ti}");
            let id = ElementId::Name(name.clone().into());
            let cb = on_action.clone();
            let action_id = format!("tab:{tab_id}");
            let variant = if is_active {
                CapsuleBtnVariant::Primary
            } else {
                CapsuleBtnVariant::Ghost
            };
            cap_btn_xs(id, variant, None, label.clone(), move |_, window, cx| {
                if let Some(cb) = &cb {
                    cb(ExtSlotInteraction::Button(action_id.clone()), window, cx);
                }
            })
            .debug(name)
        }))
        .into_any_element()
}

fn render_v2_node(
    ext_id: &str,
    index: usize,
    widget: &ExtSlotWidget,
    counter: &mut usize,
    on_action: &Option<ExtSlotActionFn>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    match widget {
        ExtSlotWidget::Sparkline { values, label } => {
            let max_v = values.iter().copied().max().unwrap_or(1).max(1) as f32;
            let mut col = v_flex().w_full().gap(rems(0.25));
            if let Some(l) = label {
                col = col.child(muted_xs(l.clone(), cx));
            }
            let bars = h_flex()
                .w_full()
                .h(rems(2.0))
                .items_end()
                .gap(px(2.))
                .children(values.iter().map(|&v| {
                    let frac = (f32::from(v) / max_v).clamp(0.08, 1.0);
                    div()
                        .flex_1()
                        .h(gpui_kit::relative(frac))
                        .rounded_t(px(2.))
                        .bg(theme.primary.opacity(0.85))
                }));
            col.child(bars).into_any_element()
        }
        ExtSlotWidget::BarChart { bars, height_rem } => {
            let max_v = bars
                .iter()
                .map(|(_, v, _)| if v.is_finite() { v.max(0.0) } else { 0.0 })
                .fold(0.0_f32, f32::max)
                .max(1.0);
            let h = height_rem.clamp(2.5, 16.0);
            h_flex()
                .w_full()
                .h(rems(h))
                .items_end()
                .gap(rems(0.5))
                .children(bars.iter().map(|(label, val, _tone)| {
                    let frac = (if val.is_finite() { *val } else { 0.0 } / max_v).clamp(0.06, 1.0);
                    v_flex()
                        .flex_1()
                        .h_full()
                        .justify_end()
                        .items_center()
                        .gap(rems(0.2))
                        .child(
                            div()
                                .w_full()
                                .h(gpui_kit::relative(frac))
                                .rounded_t(rems(0.25))
                                .bg(theme.primary),
                        )
                        .child(muted_xs(label.clone(), cx))
                }))
                .into_any_element()
        }
        ExtSlotWidget::StatGrid { columns, items } => {
            let cols = usize::from((*columns).clamp(1, 4));
            let mut root = v_flex().w_full().gap(rems(0.5));
            for row_items in items.chunks(cols) {
                let row = h_flex()
                    .w_full()
                    .gap(rems(0.5))
                    .children(row_items.iter().map(|(label, value, _tone)| {
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .p(rems(0.5))
                            .rounded(rems(0.5))
                            .bg(theme.muted.opacity(0.35))
                            .child(muted_xs(label.clone(), cx))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .text_color(theme.foreground)
                                    .child(value.clone()),
                            )
                    }));
                root = root.child(row);
            }
            root.into_any_element()
        }
        ExtSlotWidget::ChipList { items } => h_flex()
            .flex_wrap()
            .items_center()
            .gap(rems(0.35))
            .children(
                items
                    .iter()
                    .map(|(label, tone)| Pill::tonal(label.clone(), *tone)),
            )
            .into_any_element(),
        ExtSlotWidget::Image { url, aspect, alt } => {
            let aspect = aspect.unwrap_or(16.0 / 9.0).clamp(0.25, 4.0);
            let label = alt
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| SharedString::from(url.clone()));
            div()
                .w_full()
                .h(rems((12.0 / aspect).clamp(3.0, 14.0)))
                .rounded(rems(0.5))
                .bg(theme.muted.opacity(0.3))
                .px(rems(0.75))
                .flex()
                .items_center()
                .justify_center()
                .child(muted_xs(label, cx))
                .into_any_element()
        }
        ExtSlotWidget::Tabs {
            active,
            tabs,
            content,
        } => {
            let tab_bar = render_tab_bar(ext_id, index, active, tabs, on_action);
            v_flex()
                .w_full()
                .gap(rems(0.5))
                .child(tab_bar)
                .child(render_node(ext_id, content, counter, on_action, cx))
                .into_any_element()
        }
        _ => div().into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_declared_tones_to_pill_tones() {
        assert_eq!(slot_pill_tone(Some("accent")), PillTone::Primary);
        assert_eq!(slot_pill_tone(Some("success")), PillTone::Success);
        assert_eq!(slot_pill_tone(Some("danger")), PillTone::Danger);
        assert_eq!(slot_pill_tone(None), PillTone::Neutral);
    }

    #[test]
    fn normalized_progress_guards_non_finite_and_out_of_bounds_values() {
        assert_eq!(normalized_progress(f32::NAN), 0.0);
        assert_eq!(normalized_progress(f32::INFINITY), 0.0);
        assert_eq!(normalized_progress(f32::NEG_INFINITY), 0.0);
        assert_eq!(normalized_progress(-0.25), 0.0);
        assert_eq!(normalized_progress(1.75), 1.0);
        assert_eq!(normalized_progress(0.4), 0.4);
    }

    #[test]
    fn node_ids_are_monotonic_and_overflow_safe() {
        let mut counter = 0usize;
        let ids: Vec<usize> = (0..128).map(|_| next_node_id(&mut counter)).collect();
        let unique: std::collections::HashSet<usize> = ids.iter().copied().collect();
        assert_eq!(unique.len(), 128);
        let mut near_max = usize::MAX;
        assert_eq!(next_node_id(&mut near_max), usize::MAX);
        assert_eq!(next_node_id(&mut near_max), 0);
    }

    #[test]
    fn strictly_validates_https_links() {
        assert!(is_safe_https_href(
            "https://github.com/gab496218-ui/launchfix"
        ));
        assert!(is_safe_https_href(
            "https://github.com:443/gab496218-ui/launchfix"
        ));
        assert!(is_safe_https_href(
            "https://raw.githubusercontent.com/org/repo/main/fix.yaml"
        ));
        assert!(is_safe_https_href("https://[2001:db8::1]/path"));
        assert!(is_safe_https_href("https://[2001:db8::1]:8443/path"));
        assert!(!is_safe_https_href(
            "http://github.com/gab496218-ui/launchfix"
        ));
        assert!(!is_safe_https_href("javascript:alert(1)"));
        assert!(!is_safe_https_href("file:///etc/passwd"));
        assert!(!is_safe_https_href("https://"));
        assert!(!is_safe_https_href("https:///path"));
        assert!(!is_safe_https_href("https://user:pass@github.com/repo"));
        assert!(!is_safe_https_href("https://github.com/has space"));
        assert!(!is_safe_https_href("https://github.com/line\nbreak"));
        assert!(!is_safe_https_href("https://github.com/has\x07bell"));
        assert!(!is_safe_https_href("https://[::1"));
        assert!(!is_safe_https_href("https://[::1]foo"));
        assert!(!is_safe_https_href("https://[::1]:abc"));
        assert!(!is_safe_https_href("https://example.com:abc"));
        assert!(!is_safe_https_href("https://example.com:"));
        assert!(!is_safe_https_href("https://example.com:0"));
        assert!(!is_safe_https_href("https://example.com:99999"));
        assert!(!is_safe_https_href("https://example.com:443:80"));
    }

    #[gpui_kit::test]
    fn renders_card_with_typed_button_and_https_link(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{Context, IntoElement, Modifiers, Render};

        cx.update(gpui_kit::component::init);

        struct SlotHarness {
            widget: ExtSlotWidget,
            events: Rc<std::cell::RefCell<Vec<ExtSlotInteraction>>>,
        }

        impl Render for SlotHarness {
            fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let events = self.events.clone();
                let cb: ExtSlotActionFn = Rc::new(move |ev, _, _| {
                    events.borrow_mut().push(ev);
                });
                div().size_full().child(render_ext_slot_widget(
                    "community.launchfix",
                    &self.widget,
                    Some(cb),
                    cx,
                ))
            }
        }

        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let widget = ExtSlotWidget::Card {
            title: Some("Launchfix".into()),
            children: vec![
                ExtSlotWidget::Badge {
                    label: "Tested".into(),
                    tone: PillTone::Success,
                },
                ExtSlotWidget::Metric {
                    label: "Launch options".into(),
                    value: "PROTON_ENABLE_NVAPI=1 %command%".into(),
                },
                ExtSlotWidget::Row {
                    children: vec![
                        ExtSlotWidget::Button {
                            label: "Copy".into(),
                            action_id: "copy_launch_options".into(),
                        },
                        ExtSlotWidget::Link {
                            label: "GitHub".into(),
                            href: "https://github.com/gab496218-ui/launchfix".into(),
                        },
                        ExtSlotWidget::Link {
                            label: "Blocked".into(),
                            href: "http://insecure.example.com".into(),
                        },
                    ],
                },
            ],
        };

        let events_for_view = events.clone();
        let (_win, vcx) = cx.add_window_view(|_, _| SlotHarness {
            widget,
            events: events_for_view,
        });
        vcx.run_until_parked();

        let btn = vcx
            .debug_bounds("ext-slot-community.launchfix-btn-4")
            .expect("button rendered");
        let link = vcx
            .debug_bounds("ext-slot-community.launchfix-link-5")
            .expect("https link rendered");
        assert!(
            vcx.debug_bounds("ext-slot-community.launchfix-link-6")
                .is_none(),
            "insecure http:// link must not render a clickable control"
        );

        vcx.simulate_click(btn.center(), Modifiers::default());
        vcx.simulate_click(link.center(), Modifiers::default());
        vcx.run_until_parked();

        assert_eq!(
            *events.borrow(),
            vec![
                ExtSlotInteraction::Button("copy_launch_options".into()),
                ExtSlotInteraction::Link("https://github.com/gab496218-ui/launchfix".into()),
            ]
        );
    }
}
