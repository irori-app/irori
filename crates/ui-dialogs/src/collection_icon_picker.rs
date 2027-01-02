//! Searchable icon picker popover supporting all 64 curated Lucide icons and
//! all 67 monochrome console icons, shared by collection, smart, and category
//! look editors.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Div, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Rems, Render, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, rems,
};
use irori_services::smart_categories::{console_icon_slug, console_icon_system};
use irori_ui::categories::{CategoryIcon, IconEntry, filter_icons};
use irori_ui::components::dialog_controls::{labeled_input, muted_xs, selectable_pill, text};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

type IconPickCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// One console entry shown in the collection icon picker.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ConsoleIconEntry {
    /// Stored slug (`"console:<system_id>"`).
    slug: String,
    /// Canonical `systems.json` id (`"snes"`, `"ps2"`, ...).
    system_id: &'static str,
}

/// All 67 bundled console icons in `assets/engines/systems.json` display order.
fn console_icon_catalog() -> Vec<ConsoleIconEntry> {
    irori_engines::systems::all()
        .iter()
        .filter_map(|sys| {
            let id = irori_engines::console_icons::id(&sys.id)?;
            Some(ConsoleIconEntry {
                slug: console_icon_slug(id),
                system_id: id,
            })
        })
        .collect()
}

/// Filter console icons by a free-text query matching system id, short label,
/// full name, maker, folder aliases, or generic console terms.
fn filter_console_icons(query: &str) -> Vec<ConsoleIconEntry> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return console_icon_catalog();
    }
    let terms: Vec<&str> = needle.split_whitespace().collect();
    irori_engines::systems::all()
        .iter()
        .filter_map(|sys| {
            let id = irori_engines::console_icons::id(&sys.id)?;
            let id_lower = sys.id.to_lowercase();
            let short_lower = sys.short.to_lowercase();
            let name_lower = sys.name.to_lowercase();
            let maker_lower = sys.maker.to_lowercase();
            let matches_all = terms.iter().all(|term| {
                *term == "console"
                    || *term == "consoles"
                    || *term == "emulator"
                    || *term == "retro"
                    || id_lower.contains(term)
                    || short_lower.contains(term)
                    || name_lower.contains(term)
                    || maker_lower.contains(term)
                    || sys
                        .folders
                        .iter()
                        .any(|folder| folder.to_lowercase().contains(term))
            });
            matches_all.then(|| ConsoleIconEntry {
                slug: console_icon_slug(id),
                system_id: id,
            })
        })
        .collect()
}

/// Human-readable tooltip for a `"console:<system_id>"` slug (the full console name).
fn console_icon_tooltip(slug: &str) -> Option<SharedString> {
    let sys_id = console_icon_system(slug)?;
    let sys = irori_engines::systems::get(sys_id)?;
    Some(SharedString::from(sys.name.clone()))
}

#[derive(Clone, Copy)]
enum IconGroupKind {
    All,
    Lucide(usize, usize),
    Consoles,
}

const ICON_GROUPS: [(&str, &str, IconGroupKind); 8] = [
    (
        "all",
        "library.collection.icon_group.all",
        IconGroupKind::All,
    ),
    (
        "consoles",
        "library.collection.icon_group.consoles",
        IconGroupKind::Consoles,
    ),
    (
        "action",
        "library.collection.icon_group.action",
        IconGroupKind::Lucide(0, 9),
    ),
    (
        "fantasy",
        "library.collection.icon_group.fantasy",
        IconGroupKind::Lucide(9, 19),
    ),
    (
        "strategy",
        "library.collection.icon_group.strategy",
        IconGroupKind::Lucide(19, 29),
    ),
    (
        "media",
        "library.collection.icon_group.media",
        IconGroupKind::Lucide(29, 41),
    ),
    (
        "cozy",
        "library.collection.icon_group.cozy",
        IconGroupKind::Lucide(41, 52),
    ),
    (
        "awards",
        "library.collection.icon_group.awards",
        IconGroupKind::Lucide(52, 64),
    ),
];

/// Interactive tile with keyboard focus styling and a plain tooltip.
pub fn tip_tile(id: SharedString, tip: SharedString, cx: &App) -> Stateful<Div> {
    let dbg = id.clone();
    div()
        .id(id)
        .debug_selector(move || dbg.to_string())
        .cursor_pointer()
        .keyboard_focusable(cx)
        .flex()
        .items_center()
        .justify_center()
        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
}

fn icon_tooltip(slug: &str) -> SharedString {
    if let Some(name) = console_icon_tooltip(slug) {
        return name;
    }
    slug.chars()
        .enumerate()
        .flat_map(|(ix, ch)| match (ix, ch) {
            (_, '-') => vec![' '],
            (0, c) => c.to_uppercase().collect(),
            (_, c) => vec![c],
        })
        .collect::<String>()
        .into()
}

/// Selectable collection icon tile rendered in quick-pick rows and the picker grid.
pub fn icon_tile(
    id_prefix: &'static str,
    slug: &str,
    glyph: CategoryIcon,
    selected_tint: Option<Hsla>,
    size: Rems,
    round_full: bool,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let (idle_bg, hover_bg) = (c.secondary.opacity(0.32), c.secondary.opacity(0.75));
    let tile = tip_tile(format!("{id_prefix}-{slug}").into(), icon_tooltip(slug), cx)
        .size(size)
        .border_1()
        .when_some(selected_tint, |el, tint| {
            let fg = legible(tint, &[c.bg], TEXT_CONTRAST, cx);
            el.bg(tint.opacity(0.2)).border_color(tint).text_color(fg)
        })
        .when(selected_tint.is_none(), |el| {
            el.bg(idle_bg)
                .border_color(c.hairline)
                .text_color(c.muted)
                .hover(move |s| s.bg(hover_bg).text_color(c.fg))
        })
        .child(Icon::new(glyph).small());
    if round_full {
        tile.rounded_full()
    } else {
        tile.rounded(cx.theme().radius)
    }
}

struct PickerItem {
    slug: String,
    glyph: CategoryIcon,
}

fn lucide_item(entry: &IconEntry) -> PickerItem {
    PickerItem {
        slug: entry.slug.to_owned(),
        glyph: CategoryIcon::Lucide(entry.icon),
    }
}

fn console_item(entry: ConsoleIconEntry) -> PickerItem {
    PickerItem {
        slug: entry.slug,
        glyph: CategoryIcon::System(entry.system_id),
    }
}

/// Searchable popover displaying all 64 curated Lucide icons and 67 monochrome
/// console icons with category filter pills.
pub struct IconPickerPopover {
    search: Entity<InputState>,
    group: usize,
    selected_slug: String,
    tint_colour: Option<String>,
    on_pick: IconPickCallback,
    _subscriptions: Vec<Subscription>,
}

impl IconPickerPopover {
    pub fn new(
        selected_slug: Option<&str>,
        tint_colour: Option<String>,
        on_pick: impl Fn(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = labeled_input(
            t("library.collection.icon_search_placeholder"),
            None,
            window,
            cx,
        );
        let sub = cx.subscribe_in(&search, window, |_, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            search,
            group: 0,
            selected_slug: selected_slug.unwrap_or("sparkles").to_owned(),
            tint_colour,
            on_pick: Rc::new(on_pick),
            _subscriptions: vec![sub],
        }
    }

    pub fn sync(
        &mut self,
        selected_slug: Option<&str>,
        tint_colour: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.selected_slug = selected_slug.unwrap_or("sparkles").to_owned();
        self.tint_colour = tint_colour;
        cx.notify();
    }

    pub fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.group = 0;
        if !self.search.read(cx).value().is_empty() {
            self.search
                .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        }
    }

    fn collect_matches(&self, query: &str) -> Vec<PickerItem> {
        let searching = !query.trim().is_empty();
        if searching {
            let mut items: Vec<PickerItem> =
                filter_icons(query).into_iter().map(lucide_item).collect();
            items.extend(filter_console_icons(query).into_iter().map(console_item));
            return items;
        }
        let kind = ICON_GROUPS
            .get(self.group)
            .map_or(IconGroupKind::All, |g| g.2);
        match kind {
            IconGroupKind::All => {
                let mut items: Vec<PickerItem> = irori_ui::categories::ICON_CATALOG
                    .iter()
                    .map(lucide_item)
                    .collect();
                items.extend(console_icon_catalog().into_iter().map(console_item));
                items
            }
            IconGroupKind::Lucide(start, end) => {
                let cat = &irori_ui::categories::ICON_CATALOG;
                cat[start.min(cat.len())..end.min(cat.len())]
                    .iter()
                    .map(lucide_item)
                    .collect()
            }
            IconGroupKind::Consoles => console_icon_catalog()
                .into_iter()
                .map(console_item)
                .collect(),
        }
    }
}

impl Render for IconPickerPopover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = text(&self.search, cx);
        let searching = !query.trim().is_empty();
        let matches = self.collect_matches(&query);
        let c = UiColors::of(cx);
        let tint =
            irori_ui::categories::colour(self.tint_colour.as_deref(), cx).unwrap_or(c.primary);

        let group_chips = (!searching).then(|| {
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_1()
                .children(ICON_GROUPS.iter().enumerate().map(|(ix, (id, key, _))| {
                    selectable_pill(format!("icon-group-{id}"), t(key), ix == self.group, cx)
                        .debug_selector(move || format!("icon-group-{id}"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.group = ix;
                            cx.notify();
                        }))
                }))
        });

        v_flex()
            .id("collection-icon-popover-body")
            .debug_selector(|| "collection-icon-popover-body".into())
            .w(rems(21.5))
            .gap_2()
            .child(
                Input::new(&self.search)
                    .small()
                    .cleanable(true)
                    .prefix(Icon::new(IconName::Search).xsmall()),
            )
            .children(group_chips)
            .child(if matches.is_empty() {
                div()
                    .w_full()
                    .py_4()
                    .flex()
                    .justify_center()
                    .child(muted_xs(
                        t_args("library.collection.no_icons_match", &[("query", &query)]),
                        cx,
                    ))
                    .into_any_element()
            } else {
                let grid = v_flex()
                    .id("collection-icon-popover-grid")
                    .debug_selector(|| "collection-icon-popover-grid".into())
                    .size_full()
                    .overflow_y_scrollbar()
                    .pr_3()
                    .child(h_flex().w_full().flex_wrap().gap_1p5().children(
                        matches.into_iter().map(|entry| {
                            let on_pick = self.on_pick.clone();
                            let sel = (self.selected_slug == entry.slug).then_some(tint);
                            let pick_slug = entry.slug.clone();
                            icon_tile(
                                "collection-more-icon",
                                &entry.slug,
                                entry.glyph,
                                sel,
                                rems(1.9),
                                false,
                                cx,
                            )
                            .on_click(move |_, w, cx| on_pick(pick_slug.clone(), w, cx))
                        }),
                    ));
                v_flex()
                    .debug_selector(|| "collection-icon-popover-viewport".into())
                    .w_full()
                    .max_h(rems(13.5))
                    .child(
                        v_flex()
                            .flex_1()
                            .w_full()
                            .overflow_hidden()
                            .child(div().flex_1().w_full().overflow_hidden().child(grid)),
                    )
                    .into_any_element()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_catalog_search_and_tooltips_cover_all_67_systems() {
        assert_eq!(console_icon_catalog().len(), 67);
        assert_eq!(
            console_icon_tooltip("console:snes").as_deref(),
            Some("Super Nintendo")
        );
        assert_eq!(console_icon_tooltip("flame"), None);
        assert!(
            filter_console_icons("famicom")
                .iter()
                .any(|e| e.system_id == "nes")
        );
        assert!(
            filter_console_icons("sega")
                .iter()
                .any(|e| e.system_id == "dreamcast")
        );
        assert!(
            filter_console_icons("ps2")
                .iter()
                .any(|e| e.slug == "console:ps2")
        );
        assert!(filter_console_icons("xyznonexistent").is_empty());
    }
}
