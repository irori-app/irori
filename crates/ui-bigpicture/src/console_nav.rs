//! Shared console navigation. Only the selected game's aggregate is used here.
//! Buttons keep their hit boxes even when focus, progress or language changes.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, App, ClickEvent, Div, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, rems,
};
use gpui_kit::{Hsla, svg};
use irori_services::GameAchievements;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, legible_towards};

use crate::{Colors, Tab};

const TAB_W: f32 = 3.15;
const GAP: f32 = 0.50;
const LINE: f32 = 1.68;

/// A single underline moves between fixed hit targets.
pub fn global_tabs(active: Tab, c: Colors, buttons: impl IntoIterator<Item = AnyElement>) -> Div {
    h_flex()
        .relative()
        .gap(rems(GAP))
        .flex_none()
        .children(buttons)
        .child(
            div()
                .absolute()
                .bottom(rems(0.08))
                .h(px(3.))
                .w(rems(LINE))
                .rounded_full()
                .bg(c.primary)
                .with_spring(
                    "bp-tab-slide",
                    irori_ui::motion::emphasis(active == Tab::Library),
                    |el, t| el.left(rems((TAB_W - LINE) * 0.5 + (TAB_W + GAP) * t.clamp(0., 1.))),
                ),
        )
}

// Small cached masks avoid the full-viewport MSAA surface used by paint_path.
fn books(ink: Hsla) -> AnyElement {
    const MARK:&[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 3h4v18H2z M9 5h4v16H9z M15 3h4l3.5 18h-4z"/></svg>"#;
    svg()
        .data(MARK)
        .size(rems(1.62))
        .text_color(ink)
        .into_any_element()
}

/// Only the global destinations use icons. Game sections keep their labels.
pub fn tab_button(tab: Tab, current: bool, c: Colors) -> Stateful<Div> {
    let (id, icon) = match tab {
        Tab::Home => (
            "bp-tab-home",
            Icon::new(IconName::House)
                .size(rems(1.64))
                .into_any_element(),
        ),
        Tab::Library => (
            "bp-tab-library",
            books(if current {
                c.foreground
            } else {
                c.foreground.opacity(0.80)
            }),
        ),
    };
    let label = tab.label();
    v_flex()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Tab)
        .aria_label(label.clone())
        .aria_selected(current)
        .flex_none()
        .w(rems(TAB_W))
        .h(rems(2.8))
        .pb(rems(0.29))
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .text_color(c.foreground)
        .when(!current, |d| {
            d.text_color(c.foreground.opacity(0.80))
                .hover(|s| s.text_color(c.foreground).bg(c.foreground.opacity(0.1)))
        })
        .when(c.hearth && current, |d| d.bg(c.popover).rounded(c.radius))
        .tooltip(move |window, cx| irori_ui::tooltip::plain(label.clone(), window, cx))
        .child(icon)
}

/// Circular bottom-dock actions in the Dock Home layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockAction {
    Achievements,
    MediaHub,
    QuickAccess,
    Appearance,
    Power,
}

impl DockAction {
    pub const ALL: [Self; 5] = [
        Self::Achievements,
        Self::MediaHub,
        Self::QuickAccess,
        Self::Appearance,
        Self::Power,
    ];

    pub fn presentation(self, game: Option<&irori_core::GameInfo>) -> (IconName, SharedString) {
        let (icon, key) = match self {
            Self::Achievements => {
                let label = game.map_or_else(
                    || t("bigpicture.page.tab.achievements"),
                    |g| {
                        t_args(
                            "bigpicture.dock.achievements",
                            &[("title", g.title.as_str())],
                        )
                    },
                );
                return (IconName::Trophy, label);
            }
            Self::MediaHub => (IconName::Images, "bigpicture.dock.media"),
            Self::QuickAccess => (IconName::Menu, "bigpicture.dock.quick_access"),
            Self::Appearance => (IconName::Palette, "bigpicture.dock.appearance"),
            Self::Power => (IconName::Power, "bigpicture.dock.power"),
        };
        (icon, t(key))
    }
}

/// A partial answer can contain only unlocked items and cannot prove completion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trophy {
    Unknown,
    Empty,
    Locked,
    Progress(f32),
    Complete,
}

impl Trophy {
    pub fn from_cache(entry: Option<&GameAchievements>, confirmed_empty: bool) -> Self {
        match entry {
            Some(a) if a.partial || a.unlocked > a.total => Self::Unknown,
            Some(a) if a.total > 0 && a.unlocked == a.total => Self::Complete,
            Some(a) if a.unlocked > 0 => Self::Progress(100. * a.unlocked as f32 / a.total as f32),
            Some(a) if a.total > 0 => Self::Locked,
            _ if confirmed_empty => Self::Empty,
            _ => Self::Unknown,
        }
    }
}

/// Counts precede the title so an ellipsized long title never hides status.
pub fn trophy_caption(
    label: SharedString,
    entry: Option<&GameAchievements>,
    confirmed_empty: bool,
    offline: bool,
) -> (Trophy, SharedString) {
    let state = Trophy::from_cache(entry, confirmed_empty);
    let status = match (state, entry) {
        (Trophy::Empty, _) => t("bigpicture.overlay.no_achievements"),
        (Trophy::Unknown, Some(a)) if a.partial && a.unlocked > 0 => {
            format!("{}+", a.unlocked).into()
        }
        (Trophy::Unknown, Some(a)) if a.partial => "…".into(),
        (Trophy::Unknown, _) if offline => t("bigpicture.status.offline"),
        (Trophy::Unknown, _) | (_, None) => "—".into(),
        (_, Some(a)) => format!("{}/{}", a.unlocked, a.total).into(),
    };
    (state, format!("{status}  ·  {label}").into())
}

// Restrict the atlas to 99 possible arcs across the entire library. The
// numeric caption stays exact, including when the last unlock is pending.
fn progress_arc(percent: f32, ink: Hsla) -> impl IntoElement {
    let step = percent.round().clamp(1., 99.) as u8;
    // A radius of 15.9155 gives a circumference of 100 SVG units.
    let mark = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-17.3 -17.3 34.6 34.6"><circle r="15.9155" fill="none" stroke="black" stroke-width="1.48" stroke-dasharray="{step} 100" transform="rotate(-90)"/></svg>"#
    );
    svg()
        .data(mark.as_bytes())
        .absolute()
        .inset_0()
        .size_full()
        .text_color(ink)
}

fn glyph(icon: IconName, trophy: Option<Trophy>, focused: bool, c: Colors) -> AnyElement {
    let ink = if focused { c.background } else { c.foreground };
    let size = match icon {
        IconName::Menu => 1.72,
        IconName::Images => 1.62,
        _ => 1.56,
    };
    let symbol = Icon::new(icon).size(rems(size));
    let color = match trophy {
        Some(Trophy::Progress(value)) => {
            return div()
                .relative()
                .size(rems(2.76))
                .flex()
                .items_center()
                .justify_center()
                .child(progress_arc(value, if focused { ink } else { c.primary }))
                .child(symbol.text_color(ink))
                .into_any_element();
        }
        Some(Trophy::Complete) if !focused => {
            legible_towards(c.yellow, &[c.background], ICON_CONTRAST, c.foreground)
        }
        Some(Trophy::Unknown) if !focused => ink.opacity(0.78),
        Some(Trophy::Empty) if !focused => ink.opacity(0.5),
        _ => ink,
    };
    symbol.text_color(color).into_any_element()
}

/// Keep the power divider outside the button hit target.
pub fn dock_button(
    ix: usize,
    icon: IconName,
    label: SharedString,
    trophy: Option<Trophy>,
    focused: bool,
    c: Colors,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let power = icon == IconName::Power;
    let fill = if trophy == Some(Trophy::Complete) {
        legible_towards(c.yellow, &[c.background], ICON_CONTRAST, c.foreground)
    } else {
        c.ring
    };
    let button = div()
        .id(("bp-dock-action", ix))
        .debug_selector(move || format!("bp-dock-action-{ix}"))
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_selected(focused)
        .cursor_pointer()
        .size(rems(3.35))
        .flex_none()
        .rounded_full()
        .flex()
        .justify_center()
        .items_center()
        .when_else(
            focused,
            |d| d.bg(fill),
            |d| d.hover(|s| s.bg(c.foreground.opacity(0.16))),
        )
        .active(|s| s.opacity(0.8))
        .child(glyph(icon, trophy, focused, c))
        .tooltip(move |window, cx| irori_ui::tooltip::plain(label.clone(), window, cx))
        .on_click(on_click);
    h_flex()
        .items_center()
        .when(power, |d| {
            d.child(
                div()
                    .w(px(1.))
                    .h(rems(1.58))
                    .mr(rems(0.58))
                    .bg(c.foreground.opacity(0.24)),
            )
        })
        .child(button.relative().with_spring(
            ("bp-action-lift", ix),
            irori_ui::motion::emphasis(focused),
            |el, f| el.top(rems(-0.18 * f)),
        ))
}

/// Stable size for the action row across focus and language changes.
pub fn dock_bar(buttons: impl IntoIterator<Item = Div>, active: bool, c: Colors) -> Div {
    // Keep the cover and game header anchored when captions are absent.
    h_flex()
        .w_full()
        .flex_none()
        .h(rems(6.5))
        .pb_3()
        .justify_center()
        .items_end()
        .child(
            h_flex()
                .gap(rems(0.58))
                .px(rems(0.8))
                .py(rems(0.46))
                .items_center()
                .rounded_full()
                .border_1()
                .border_color(if active {
                    c.ring.opacity(0.82)
                } else {
                    c.foreground.opacity(0.22)
                })
                .bg(c.background.opacity(if active { 0.96 } else { 0.87 }))
                .children(buttons),
        )
}
