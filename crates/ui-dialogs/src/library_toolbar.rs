//! Native Library controls and their layout. The Library supplies live tabs,
//! so Studio can edit them without referencing the Library feature.
use gpui_kit::{
    AnyElement, App, Global, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _,
    assets::IconName,
    component::{button::Button, h_flex, v_flex},
    prelude::FluentBuilder as _,
    rems,
};
use irori_settings_schema::settings::{LibraryControl as Key, LibraryToolbar, TabKey};
use irori_ui::i18n::t;

pub type TabList = Vec<(TabKey, IconName, SharedString)>;
pub struct LibraryTabs(pub fn(&mut App) -> TabList);
impl Global for LibraryTabs {}
pub type Controls = Vec<(Key, AnyElement)>;

fn catalog(cx: &mut App) -> Vec<(Key, (IconName, SharedString))> {
    let mut items = Vec::new();
    if let Some(tabs) = cx.try_global::<LibraryTabs>().map(|h| h.0) {
        items.extend(tabs(cx).into_iter().map(|(k, i, l)| (Key::Tab(k), (i, l))));
    }
    for (key, icon, label) in actions() {
        items.push((key, (icon, t(label))));
    }
    items
}
fn actions() -> [(Key, IconName, &'static str); 13] {
    use IconName as I;
    [
        (Key::Filters, I::ListFilter, "library.toolbar.filters"),
        (
            Key::Account,
            I::CircleUser,
            "library.filters.section.account",
        ),
        (Key::Search, I::Search, "ui.controller_hint.search"),
        (Key::Shuffle, I::Dices, "library.random.button"),
        (Key::View, I::LayoutDashboard, "library.look.tooltip"),
        (Key::Home, I::House, "ui.studio.start"),
        (Key::Widgets, I::Grid3x3, "ui.studio.widgets"),
        (Key::Refresh, I::RefreshCw, "library.header.refresh"),
        (Key::Add, I::Plus, "library.header.add"),
        (Key::Downloads, I::Download, "shell.nav.downloads"),
        (Key::Settings, I::Settings, "shell.nav.settings"),
        (
            Key::Selection,
            I::Gamepad2,
            "addons.scene.block.library.edit.field.title",
        ),
        (Key::Clock, I::Clock, "addons.widgets.clock"),
    ]
}

pub fn sized(button: Button, layout: &LibraryToolbar, key: Key) -> Button {
    let Some(p) = layout.get(&key) else {
        return button;
    };
    use gpui_kit::component::Sizable as _;
    let button = if let Some(text) = p.caption
        && let Some((_, _, label)) = actions().into_iter().find(|(k, _, _)| k == &key)
    {
        if text {
            button.label(t(label))
        } else {
            button
                .label("")
                .accessibility_label(t(label))
                .tooltip(t(label))
        }
    } else {
        button
    };
    button
        .when(
            p.height_rem().is_some_and(|h| h >= 2.5) && p.width_rem().unwrap_or(3.) >= 2.,
            |b| b.large(),
        )
        .when_some(p.width_rem(), |b, w| b.w(rems(w)).px_1().overflow_hidden())
        .when_some(p.height_rem(), |b, h| b.h(rems(h)))
}

pub struct Actions {
    pub counter: Option<AnyElement>,
    pub buttons: Controls,
}
impl Actions {
    pub fn native(self) -> AnyElement {
        h_flex()
            .debug_selector(|| "library-header-actions".into())
            .gap_1p5()
            .items_center()
            .flex_shrink_0()
            .children(self.counter)
            .children(self.buttons.into_iter().map(|(_, el)| el))
            .into_any_element()
    }
}

/// One horizontal scroll viewport surrounds all rows. Intrinsic widths,
/// popover triggers and expanding search inputs remain real native elements.
pub fn rows(
    layout: &LibraryToolbar,
    mut items: Controls,
    selected: Option<&str>,
    searching: bool,
) -> AnyElement {
    use gpui_kit::component::{Sizable as _, button::ButtonVariants as _};
    use irori_ui::{Route, navigate};
    for (key, id, route) in [
        (
            Key::Settings,
            "bar-settings",
            Route::Settings("general".into()),
        ),
        (Key::Downloads, "bar-downloads", Route::Downloads),
    ] {
        if layout.get(&key).is_some_and(|p| !p.hidden)
            && let Some((_, icon, label)) = actions().into_iter().find(|(k, _, _)| k == &key)
        {
            let button = Button::new(id)
                .small()
                .ghost()
                .rounded_full()
                .icon(icon)
                .tooltip(t(label))
                .on_click(move |_, _, cx| navigate(route.clone(), cx));
            items.push((key.clone(), sized(button, layout, key).into_any_element()));
        }
    }
    for key in [Key::Selection, Key::Clock] {
        if let Some(p) = layout.get(&key).filter(|p| !p.hidden) {
            let label = if key == Key::Clock {
                chrono::Local::now().format("%H:%M").to_string()
            } else {
                selected.unwrap_or_default().to_owned()
            };
            let el = h_flex()
                .justify_center()
                .items_center()
                .h(rems(p.height_rem().unwrap_or(2.)))
                .w(rems(p.width_rem().unwrap_or(if key == Key::Clock {
                    5.
                } else {
                    16.
                })))
                .child(gpui_kit::div().truncate().child(label));
            items.push((key, el.into_any_element()));
        }
    }
    let mut lines: [Vec<AnyElement>; 3] = Default::default();
    for (slot, item) in layout.arrange(items) {
        if !slot.hidden || (slot.key == Key::Search && searching) {
            lines[usize::from(slot.row)].push(item);
        }
    }
    v_flex()
        .gap_1p5()
        .flex_shrink_0()
        .children(lines.into_iter().filter(|r| !r.is_empty()).map(|row| {
            h_flex()
                .items_center()
                .flex_shrink_0()
                .gap_1p5()
                .children(row)
        }))
        .into_any_element()
}
mod editor;
pub use editor::open;

pub fn search_delta(window: &gpui_kit::Window, width: Option<f32>) -> f32 {
    let rem_px = f32::from(window.rem_size()).max(1.);
    let width_rem = f32::from(irori_ui::style::visible_size(window).width) / rem_px;
    let search_expand_delta = if width_rem >= 68. {
        14.0
    } else if width_rem >= 52. {
        10.3
    } else {
        7.3
    };

    width.unwrap_or_default().max(search_expand_delta + 2.2) - 2.2
}

pub fn counter(
    narrowed_label: Option<SharedString>,
    muted: gpui_kit::Hsla,
    hairline: gpui_kit::Hsla,
) -> Option<AnyElement> {
    use gpui_kit::{component::StyledExt as _, div, px};
    narrowed_label.map(|label| {
        h_flex()
            .items_center()
            .child(
                div()
                    .debug_selector(|| "library-narrowed-count".into())
                    .text_xs()
                    .font_medium()
                    .text_color(muted)
                    .child(label),
            )
            .child(div().w(px(1.)).h(rems(0.95)).mx_0p5().bg(hairline))
            .into_any_element()
    })
}
