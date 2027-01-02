//! Unified sidebar pin API across built-in library presets (`All`, `Installed`,
//! `Favorites`, `Emulated`, `Recently added`) and user collections (smart and
//! manual).

use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Pixels, Point, Render, SharedString, StatefulInteractiveElement,
    Styled as _, StyledImage as _, Window, div, px, rems,
};
use irori_core::{GameId, GameInfo};
use irori_services::CategoryRef;
use irori_services::smart_categories::matches_rules_only;
use irori_ui::art::LruImageCache;
use irori_ui::categories::CategoryIcon;
use irori_ui::components::art_img;
use irori_ui::i18n::{t, t_args};
use irori_ui::models::models;

use crate::chips::{self, PresetChip};
use crate::filters_panel;
use crate::view;
use crate::views::{self, TabKey};

/// A library tab or collection that can be pinned to the sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SidebarPin {
    All,
    Installed,
    Favorites,
    Emulated,
    RecentlyAdded,
    Category(CategoryRef),
}

impl SidebarPin {
    pub(crate) fn from_tab_key(key: &TabKey) -> Option<Self> {
        match key {
            TabKey::All => Some(Self::All),
            TabKey::Installed => Some(Self::Installed),
            TabKey::Favorites => Some(Self::Favorites),
            TabKey::Emulated => Some(Self::Emulated),
            TabKey::RecentlyAdded => Some(Self::RecentlyAdded),
            TabKey::Collection(id) => Some(Self::Category(CategoryRef::Smart(id.clone()))),
            TabKey::ManualCollection(name) => {
                Some(Self::Category(CategoryRef::Manual(name.clone())))
            }
            TabKey::View(_) => None,
        }
    }

    pub(crate) fn to_tab_key(&self) -> TabKey {
        match self {
            Self::All => TabKey::All,
            Self::Installed => TabKey::Installed,
            Self::Favorites => TabKey::Favorites,
            Self::Emulated => TabKey::Emulated,
            Self::RecentlyAdded => TabKey::RecentlyAdded,
            Self::Category(CategoryRef::Smart(id)) => TabKey::Collection(id.clone()),
            Self::Category(CategoryRef::Manual(name)) => TabKey::ManualCollection(name.clone()),
        }
    }

    pub(crate) fn preset_tab(&self) -> Option<(TabKey, PresetChip)> {
        match self {
            Self::All => Some((TabKey::All, PresetChip::All)),
            Self::Installed => Some((TabKey::Installed, PresetChip::Installed)),
            Self::Favorites => Some((TabKey::Favorites, PresetChip::Favourites)),
            Self::Emulated => Some((TabKey::Emulated, PresetChip::Emulated)),
            Self::RecentlyAdded => Some((TabKey::RecentlyAdded, PresetChip::RecentlyAdded)),
            Self::Category(_) => None,
        }
    }
}

/// Display metadata for one pinned library entry rendered in the sidebar.
#[derive(Debug, Clone)]
pub struct PinnedSidebarEntry {
    pub pin: SidebarPin,
    pub id: SharedString,
    pub name: SharedString,
    pub icon: CategoryIcon,
    pub colour: Option<String>,
}

fn pinned_category_tabs(cx: &App) -> Vec<TabKey> {
    crate::category_list(cx)
        .into_iter()
        .filter(|e| e.pinned)
        .map(|e| SidebarPin::Category(e.category).to_tab_key())
        .collect()
}

/// Every pinned library preset and collection in sidebar display order.
pub fn pinned_sidebar_entries(cx: &mut App) -> Vec<PinnedSidebarEntry> {
    let mut entries_by_key = HashMap::new();
    let pinned_presets = views::saved_views(cx)
        .read(cx)
        .views()
        .pinned_presets
        .clone();
    for tab in pinned_presets {
        if let Some(pin) = SidebarPin::from_tab_key(&tab)
            && let Some((_, preset)) = pin.preset_tab()
        {
            let icon = match pin {
                // Distinct from the top-level Library nav item's LibraryBig icon.
                SidebarPin::All => IconName::LayoutGrid,
                // Distinct from Big Picture's Gamepad2 icon at the bottom of the sidebar.
                SidebarPin::Emulated => IconName::Joystick,
                _ => preset.icon(),
            };
            entries_by_key.insert(
                tab.clone(),
                PinnedSidebarEntry {
                    pin,
                    id: SharedString::from(format!("pinned-preset:{}", tab.storage_key())),
                    name: preset.label(),
                    icon: CategoryIcon::Lucide(icon),
                    colour: None,
                },
            );
        }
    }
    let mut pinned_cat_tabs = Vec::new();
    for entry in crate::category_list(cx).into_iter().filter(|e| e.pinned) {
        let id: SharedString = match &entry.category {
            CategoryRef::Manual(name) => format!("pinned-category:{name}").into(),
            CategoryRef::Smart(id) => format!("pinned-smart-category:{id}").into(),
        };
        let icon = irori_ui::categories::icon_for(&entry.category, entry.icon.as_deref());
        let pin = SidebarPin::Category(entry.category);
        let tab_key = pin.to_tab_key();
        pinned_cat_tabs.push(tab_key.clone());
        entries_by_key.insert(
            tab_key,
            PinnedSidebarEntry {
                pin,
                id,
                name: SharedString::from(entry.name),
                icon,
                colour: entry.colour,
            },
        );
    }
    let ordered_keys = views::saved_views(cx)
        .read(cx)
        .views()
        .resolved_sidebar_pins(&pinned_cat_tabs);
    ordered_keys
        .into_iter()
        .filter_map(|key| entries_by_key.remove(&key))
        .collect()
}

/// Move pinned sidebar entry `from` to `to`'s slot in the unified sidebar order
/// (mixing presets, smart collections, and manual collections).
pub fn move_sidebar_pin(from: &SidebarPin, to: &SidebarPin, cx: &mut App) {
    let from_key = from.to_tab_key();
    let to_key = to.to_tab_key();
    let cat_tabs = pinned_category_tabs(cx);
    views::saved_views(cx).update(cx, |m, cx| {
        m.update(|v| v.move_sidebar_pin(&from_key, &to_key, &cat_tabs), cx);
    });
}

/// Whether `pin` is currently pinned to the sidebar.
pub fn is_sidebar_pinned(pin: &SidebarPin, cx: &mut App) -> bool {
    match pin {
        SidebarPin::Category(cat) => models(cx).library.read(cx).user.category_look(cat).pinned,
        _ => pin.preset_tab().is_some_and(|(tab, _)| {
            views::saved_views(cx)
                .read(cx)
                .views()
                .is_preset_pinned(&tab)
        }),
    }
}

/// Whether `pin` exists and is not yet pinned to the sidebar.
pub fn can_pin_sidebar(pin: &SidebarPin, cx: &mut App) -> bool {
    match pin {
        SidebarPin::Category(cat) => crate::can_pin_category(cat, cx),
        _ => !is_sidebar_pinned(pin, cx),
    }
}

/// Pin or unpin a built-in preset or user collection in the sidebar.
pub fn set_sidebar_pinned(pin: &SidebarPin, pinned: bool, cx: &mut App) {
    match pin {
        SidebarPin::Category(cat) => crate::set_category_pinned(cat, pinned, cx),
        _ => {
            if let Some((tab, _)) = pin.preset_tab() {
                views::saved_views(cx).update(cx, |m, cx| {
                    m.update(
                        |v| {
                            v.set_preset_pinned(&tab, pinned);
                        },
                        cx,
                    );
                });
            }
        }
    }
}

/// Open the library showing `pin` (preserving search text and per-tab visuals).
pub fn show_sidebar_pin(pin: SidebarPin, cx: &mut App) {
    match pin {
        SidebarPin::Category(cat) => crate::show_category(cat, cx),
        _ => {
            let Some((tab, preset)) = pin.preset_tab() else {
                return;
            };
            if let Some(view) = view::remove::active_library(cx) {
                view.update(cx, |v, cx| v.apply_tab(tab, None, cx));
                irori_ui::navigate(irori_ui::Route::Library, cx);
                return;
            }
            let filter = preset.filter();
            filters_panel::change_filters(
                move |f| {
                    *f = crate::ViewFilter {
                        query: std::mem::take(&mut f.query),
                        ..filter
                    };
                },
                cx,
            );
            views::saved_views(cx).update(cx, |m, cx| {
                m.update(|v| v.set_active_tab(Some(tab)), cx);
            });
            irori_ui::navigate(irori_ui::Route::Library, cx);
        }
    }
}

/// Whether the library is currently showing `pin`.
pub fn is_sidebar_pin_active(pin: &SidebarPin, cx: &mut App) -> bool {
    match pin {
        SidebarPin::Category(cat) => crate::shows_only_category(cat, cx),
        _ => {
            let Some((tab, _)) = pin.preset_tab() else {
                return false;
            };
            let Some(filters) = filters_panel::active_filters(cx) else {
                return false;
            };
            let filter = filters.read(cx).filter().clone();
            let col_tabs = views::all_collection_tabs(&models(cx).library.read(cx).user);
            let current = views::saved_views(cx).read(cx).views().active_tab.clone();
            chips::active_tab_for_collections(&filter, current.as_ref(), &col_tabs) == Some(tab)
        }
    }
}

/// Whether any pinned preset or collection is currently active in the library.
pub fn any_sidebar_pin_active(cx: &mut App) -> bool {
    let pinned_presets = views::saved_views(cx)
        .read(cx)
        .views()
        .pinned_presets
        .clone();
    for tab in pinned_presets {
        if let Some(pin) = SidebarPin::from_tab_key(&tab)
            && is_sidebar_pin_active(&pin, cx)
        {
            return true;
        }
    }
    let pinned_cats: Vec<CategoryRef> = crate::category_list(cx)
        .into_iter()
        .filter(|e| e.pinned)
        .map(|e| e.category)
        .collect();
    pinned_cats
        .iter()
        .any(|cat| crate::shows_only_category(cat, cx))
}

/// Floating drag preview while dragging a library game card or row onto a
/// collection tab, Favorites, or the sidebar.
#[derive(Clone)]
pub struct DraggedGame {
    id: GameId,
    title: SharedString,
    cover_url: Option<String>,
    images: Entity<LruImageCache>,
    cursor_offset: Point<Pixels>,
}

impl DraggedGame {
    pub(crate) fn new(game: &GameInfo, images: Entity<LruImageCache>) -> Self {
        Self {
            id: game.id(),
            title: SharedString::from(game.title.clone()),
            cover_url: game.cover_art().map(str::to_owned),
            images,
            cursor_offset: Point::default(),
        }
    }

    pub fn id(&self) -> &GameId {
        &self.id
    }

    pub fn title(&self) -> &str {
        self.title.as_ref()
    }

    /// Attach game drag behavior to `el` when `enabled`, anchoring the floating
    /// preview beside the cursor regardless of where on the card/row the drag began.
    pub(crate) fn attach<E: StatefulInteractiveElement>(
        el: E,
        enabled: bool,
        game: &GameInfo,
        images: &Entity<LruImageCache>,
    ) -> E {
        if !enabled {
            return el;
        }
        let dragged = Self::new(game, images.clone());
        el.on_drag(dragged, |d, cursor_offset, _, cx| {
            let mut preview = d.clone();
            preview.cursor_offset = cursor_offset;
            cx.new(|_| preview)
        })
    }
}

impl Render for DraggedGame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let thumb_width = irori_ui::components::physical_width(rems(1.5), window);
        let thumb = self
            .cover_url
            .as_deref()
            .and_then(|url| art_img(url, thumb_width, false, cx));
        let has_thumb = thumb.is_some();
        let theme = cx.theme();
        let primary = theme.primary;
        // GPUI lays out drag previews via `prepaint_as_root(mouse - cursor_offset)`.
        // Taffy ignores `relative` inset on a layout tree's root node, so wrap the
        // pill in a container div and offset the child directly beside the pointer
        // tip (vertically aligned with the pill body so `rounded_full` leaves no gap).
        div().child(
            h_flex()
                .debug_selector(|| "dragged-game-pill".into())
                .relative()
                .left(self.cursor_offset.x + px(12.))
                .top(self.cursor_offset.y - px(12.))
                .gap_2()
                .pl_1p5()
                .pr_3()
                .py_1()
                .rounded_full()
                .bg(theme.popover.opacity(0.94))
                .text_color(theme.popover_foreground)
                .border_1()
                .border_color(primary.opacity(0.65))
                .shadow_md()
                .text_xs()
                .font_semibold()
                .items_center()
                .child(
                    div()
                        .w(rems(1.15))
                        .h(rems(1.45))
                        .flex_shrink_0()
                        .rounded(rems(0.28))
                        .overflow_hidden()
                        .bg(theme.secondary)
                        .when_some(thumb, |d, img| {
                            d.child(
                                img.image_cache(&self.images)
                                    .size_full()
                                    .object_fit(ObjectFit::Cover),
                            )
                        })
                        .when(!has_thumb, |d| {
                            d.flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::Gamepad2).xsmall().text_color(primary))
                        }),
                )
                .child(div().max_w(rems(14.)).truncate().child(self.title.clone())),
        )
    }
}

fn game_in_category(id: &GameId, category: &CategoryRef, cx: &App) -> bool {
    let lib = models(cx).library.read(cx);
    let copies = lib.snapshot.copies_of(id);
    if copies.is_empty() {
        irori_ui::categories::contains(category, id, &lib.user, &lib.categories)
    } else {
        copies
            .iter()
            .any(|copy| irori_ui::categories::contains(category, copy, &lib.user, &lib.categories))
    }
}

/// Whether `id` can be added to `pin` via drag-and-drop (manual collection,
/// readable smart collection, or Favorites, when not already a member).
pub fn can_add_game_to_pin(id: &GameId, pin: &SidebarPin, cx: &App) -> bool {
    let lib = models(cx).library.read(cx);
    match pin {
        SidebarPin::Favorites => !lib.is_favourite(id),
        SidebarPin::Category(cat @ CategoryRef::Manual(name)) => {
            lib.user.categories.contains_key(name) && !game_in_category(id, cat, cx)
        }
        SidebarPin::Category(cat @ CategoryRef::Smart(sid)) => {
            lib.user
                .smart_categories
                .get(sid)
                .is_some_and(|c| !c.is_unreadable())
                && !game_in_category(id, cat, cx)
        }
        SidebarPin::All
        | SidebarPin::Installed
        | SidebarPin::Emulated
        | SidebarPin::RecentlyAdded => false,
    }
}

/// Add `id` to `pin` (Favorites, manual collection, or smart collection) and
/// surface a brief notification with Undo.
pub fn add_game_to_pin(
    id: &GameId,
    title: &str,
    pin: &SidebarPin,
    window: &mut Window,
    cx: &mut App,
) {
    if !can_add_game_to_pin(id, pin, cx) {
        return;
    }
    let b = irori_ui::backend(cx);
    let ids = vec![id.clone()];
    let before = b.userdata.capture(&ids);
    let target_name: SharedString = match pin {
        SidebarPin::Favorites => {
            let (b_run, gid) = (b.clone(), id.clone());
            irori_ui::state::run_infallible(cx, async move {
                b_run.userdata.set_favourite(&gid, true);
            })
            .detach();
            t("library.chips.favourites")
        }
        SidebarPin::Category(CategoryRef::Manual(name)) => {
            let (b_run, gid, cname) = (b.clone(), id.clone(), name.clone());
            irori_ui::state::run_infallible(cx, async move {
                b_run.userdata.set_category(&gid, &cname, true);
            })
            .detach();
            SharedString::from(name.clone())
        }
        SidebarPin::Category(CategoryRef::Smart(sid)) => {
            let lib = models(cx).library.read(cx);
            let inputs = b.category_inputs();
            let today = chrono::Local::now().date_naive();
            let (name, by_rules) = match lib.user.smart_categories.get(sid) {
                Some(cat) => (
                    SharedString::from(cat.name.clone()),
                    matches_rules_only(
                        cat,
                        &lib.snapshot,
                        &lib.user,
                        &inputs,
                        id,
                        today,
                        &chrono::Local,
                    ),
                ),
                None => return,
            };
            let (b_run, smart_id) = (b.clone(), sid.clone());
            irori_ui::state::run_infallible(cx, async move {
                b_run.add_to_smart_category_many(&smart_id, &ids, |_| !by_rules);
            })
            .detach();
            name
        }
        _ => return,
    };
    let msg = t_args(
        "library.collection.game_added",
        &[("title", title), ("name", target_name.as_ref())],
    );
    crate::view::bulk::push_undo_notification(
        "undo-drop-game-collection",
        Notification::info(msg),
        before,
        window,
        cx,
    );
}

/// Whether `id` can be pinned to the sidebar (not already pinned).
pub fn can_pin_game(id: &GameId, cx: &App) -> bool {
    let lib = models(cx).library.read(cx);
    !lib.user.is_game_pinned(id, lib.snapshot.copies_of(id))
}

/// Pin or unpin an individual game in the sidebar.
pub fn set_game_pinned(id: &GameId, pinned: bool, cx: &App) {
    let (id, backend) = (id.clone(), irori_ui::backend(cx));
    irori_ui::state::run_infallible(cx, async move {
        backend.userdata.set_game_pinned(&id, pinned);
    })
    .detach();
}

/// Move pinned game `from` to `to`'s slot in the sidebar's pinned games list.
pub fn move_pinned_game(from: &GameId, to: &GameId, cx: &App) {
    let (from, to, backend) = (from.clone(), to.clone(), irori_ui::backend(cx));
    irori_ui::state::run_infallible(cx, async move {
        backend.userdata.move_pinned_game(&from, &to);
    })
    .detach();
}

/// Context menu for any pinned entry in the sidebar.
pub fn pinned_sidebar_menu(menu: PopupMenu, pin: &SidebarPin, cx: &App) -> PopupMenu {
    match pin {
        SidebarPin::Category(cat) => crate::pinned_category_menu(menu, cat, cx),
        _ => {
            let unpin = pin.clone();
            menu.item(
                PopupMenuItem::new(t("library.categories.unpin"))
                    .icon(Icon::new(IconName::PinOff))
                    .on_click(move |_, _, cx| set_sidebar_pinned(&unpin, false, cx)),
            )
        }
    }
}
