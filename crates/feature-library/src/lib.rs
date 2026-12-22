//! The library screen: every game of every store in a virtualized cover grid
//! (a click opens a drawer about the game beside it), a list, or Focus (a
//! column of covers beside the selected game's page), with instant search, store switcher, filters, sorting, a
//! "Continue playing" row, keyboard navigation, per-game context menus,
//! categories (manual and smart), saved views, manually added apps and
//! per-game title/art overrides.
//!
//! # Wiring (shell)
//!
//! 1. Call [`init`] once at startup (binds the library's keys and registers
//!    its translations) and
//!    [`install_sideload_store`] with the same `Arc<SideloadStore>` handed to the
//!    backend, so the "Add game" and "Edit app" dialogs can reach it.
//! 2. Create the view with [`LibraryView::new`] and render it for
//!    [`irori_ui::Route::Library`].
//! 3. Subscribe to [`LibraryEvent`]s: the library asks the game feature to open
//!    its install sheet, uninstall confirmation and log viewer, which it does
//!    not own.
//!
//! Other features can open the library's dialogs directly:
//! [`open_add_game_dialog`], [`open_edit_game_dialog`] (a game page's
//! "Edit…") and [`open_categories_dialog`] (`Some(id)` for a game page's
//! "Categories…", `None` for the category manager).

mod availability;
mod categories;
mod chips;
mod commands;
mod compat_badges;
mod dialogs;
mod filter;
mod filters_panel;
pub mod format;
mod grid;
mod groups;
mod i18n;
mod launch;
mod launchbox;
mod layouts;
mod random;
mod selection;
mod sidebar_pins;
mod stats;
mod top;
mod value_search;
mod view;
mod views;

use std::sync::Arc;

use gpui_kit::{App, Global, KeyBinding, Window};
use irori_core::GameId;
use irori_ui::store_ports::sideload::SideloadPort;

pub use commands::{GameCommand, GameState};
pub use dialogs::categories::{export_categories, import_categories, open_categories_dialog};
pub use dialogs::collection::open_collection_dialog;
pub use dialogs::duplicates::open_duplicates_dialog;
pub use dialogs::edit_game::{EditTab, open_edit_game_dialog, open_edit_game_dialog_tab};
pub use dialogs::fields::open_fields_dialog;
pub use dialogs::folder::open_add_folder_dialog;
pub use dialogs::lutris::open_lutris_installer;
pub use dialogs::metadata::open_metadata_dialog;
pub use dialogs::metadata_fetch::open_metadata_fetch_dialog;
pub use dialogs::scrape::{download_media_for_game, open_scrape_dialog};
pub use dialogs::sideload::{
    open_add_emulated_game_dialog, open_add_game_dialog, open_play_as_pc_game_dialog,
    open_sideload_dialog_for_path,
};
pub use dialogs::smart::open_smart_category_editor;
pub use dialogs::steamgrid::open_art_picker_dialog;
pub use dialogs::views::{open_manage_views_dialog, open_save_view_dialog};
pub use filter::{CategoryFilter, GroupKind, Grouping, HiddenMode, InstallFilter, ViewFilter};
pub use filters_panel::active_filters;
pub use i18n::CATALOGS;
pub use launchbox::{download_launchbox, offers_launchbox};
pub use random::{
    Pool as RandomPool, open_random_game, pick_from as pick_random_from, pools as random_pools,
};
pub use sidebar_pins::{
    DraggedGame, PinnedSidebarEntry, SidebarPin, add_game_to_pin, any_sidebar_pin_active,
    can_add_game_to_pin, can_pin_game, can_pin_sidebar, is_sidebar_pin_active, is_sidebar_pinned,
    move_pinned_game, move_sidebar_pin, pinned_sidebar_entries, pinned_sidebar_menu,
    set_game_pinned, set_sidebar_pinned, show_sidebar_pin,
};
pub use stats::StatsView;
pub use stats::year_view::{YEAR_REVIEW_CONTEXT, YearReviewView};
pub use view::LibraryView;
pub use view::art_fetch::{find_library_artwork, find_picked_artwork};
pub use view::details::{
    edit_picked_metadata, link_picked_to_steam, picked_count, refresh_picked_details,
};
pub use view::quick::pinned_category_menu;
pub use view::remove::{removable_picks, remove_picked_from_library};
pub use view::tabs_manager::DraggedTab;
pub use views::{BuiltinView, active_view, apply_view, list as saved_view_list, saved_views};

/// Requests for actions owned by other features. The shell routes them (for
/// example to the game feature's install sheet).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryEvent {
    RequestInstall(GameId),
    RequestUninstall(GameId),
    RequestLogs(GameId),
    RequestLocate(GameId),
    RequestImportInstallers,
}

gpui_kit::actions!(
    library,
    [
        FocusSearch,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectFirst,
        SelectLast,
        SelectPageUp,
        SelectPageDown,
        ExtendLeft,
        ExtendRight,
        ExtendUp,
        ExtendDown,
        ExtendFirst,
        ExtendLast,
        ExtendPageUp,
        ExtendPageDown,
        PickFocused,
        OpenSelected,
        ActivateSelected,
        SelectAllGames,
        RemovePicked,
        EndSelection,
        ToggleStatusGroups,
        ToggleModeGroups,
        ToggleHiddenGames,
        ToggleAmbientMute,
        ShowGrid,
        ShowList,
        ShowFocus,
        NextLibraryView,
        ToggleDrawer,
        ArtPickerUp,
        ArtPickerDown,
        ArtPickerLeft,
        ArtPickerRight,
        UseArt,
        SearchArt,
        PrevArtSource,
        NextArtSource,
    ]
);

pub const LIBRARY_CONTEXT: &str = "Library";
pub(crate) const GRID_CONTEXT: &str = "LibraryGrid";

struct KeysBound;
impl Global for KeysBound {}

/// Register the library's translations and bind its keys. Idempotent;
/// [`LibraryView::new`] calls it too.
pub fn init(cx: &mut App) {
    i18n::register();
    if cx.has_global::<KeysBound>() {
        return;
    }
    cx.set_global(KeysBound);
    let (lib, grid, art) = (
        Some(LIBRARY_CONTEXT),
        Some(GRID_CONTEXT),
        Some(dialogs::steamgrid::ART_PICKER_CONTEXT),
    );
    cx.bind_keys([
        KeyBinding::new("ctrl-f", FocusSearch, lib),
        KeyBinding::new("ctrl-g", ToggleStatusGroups, lib),
        KeyBinding::new("ctrl-alt-g", ToggleModeGroups, lib),
        KeyBinding::new("ctrl-h", ToggleHiddenGames, lib),
        KeyBinding::new("ctrl-m", ToggleAmbientMute, lib),
        KeyBinding::new("alt-1", ShowGrid, lib),
        KeyBinding::new("alt-2", ShowList, lib),
        KeyBinding::new("alt-3", ShowFocus, lib),
        KeyBinding::new("ctrl-shift-v", NextLibraryView, lib),
        KeyBinding::new("/", FocusSearch, grid),
        KeyBinding::new("left", SelectLeft, grid),
        KeyBinding::new("right", SelectRight, grid),
        KeyBinding::new("up", SelectUp, grid),
        KeyBinding::new("down", SelectDown, grid),
        KeyBinding::new("home", SelectFirst, grid),
        KeyBinding::new("end", SelectLast, grid),
        KeyBinding::new("pageup", SelectPageUp, grid),
        KeyBinding::new("pagedown", SelectPageDown, grid),
        KeyBinding::new("shift-left", ExtendLeft, grid),
        KeyBinding::new("shift-right", ExtendRight, grid),
        KeyBinding::new("shift-up", ExtendUp, grid),
        KeyBinding::new("shift-down", ExtendDown, grid),
        KeyBinding::new("shift-home", ExtendFirst, grid),
        KeyBinding::new("shift-end", ExtendLast, grid),
        KeyBinding::new("shift-pageup", ExtendPageUp, grid),
        KeyBinding::new("shift-pagedown", ExtendPageDown, grid),
        KeyBinding::new("shift-space", PickFocused, grid),
        KeyBinding::new("ctrl-space", PickFocused, grid),
        KeyBinding::new("enter", OpenSelected, grid),
        KeyBinding::new("i", ToggleDrawer, grid),
        KeyBinding::new("space", ActivateSelected, grid),
        KeyBinding::new("ctrl-enter", ActivateSelected, grid),
        KeyBinding::new("ctrl-a", SelectAllGames, grid),
        KeyBinding::new("delete", RemovePicked, grid),
        KeyBinding::new("escape", EndSelection, grid),
        KeyBinding::new("up", ArtPickerUp, art),
        KeyBinding::new("down", ArtPickerDown, art),
        KeyBinding::new("left", ArtPickerLeft, art),
        KeyBinding::new("right", ArtPickerRight, art),
        KeyBinding::new("enter", UseArt, art),
        KeyBinding::new("ctrl-enter", SearchArt, art),
        KeyBinding::new("ctrl-f", SearchArt, art),
        KeyBinding::new("pageup", PrevArtSource, art),
        KeyBinding::new("pagedown", NextArtSource, art),
    ]);
}

pub fn install_sideload_store(store: Arc<dyn SideloadPort>, cx: &mut App) {
    irori_ui::store_ports::install_sideload_port(Some(store), cx);
}

pub(crate) fn sideload_store(cx: &App) -> Option<Arc<dyn SideloadPort>> {
    irori_ui::store_ports::sideload_port(cx)
}

pub fn install_emulation_store(
    store: Arc<dyn irori_ui::store_ports::emulation::EmulationPort>,
    cx: &mut App,
) {
    irori_ui::store_ports::install_emulation_port(Some(store), cx);
}

pub(crate) fn emulation_store(
    cx: &App,
) -> Option<Arc<dyn irori_ui::store_ports::emulation::EmulationPort>> {
    irori_ui::store_ports::emulation_port(cx)
}

fn read_filter<T>(cx: &App, f: impl FnOnce(&ViewFilter) -> T) -> Option<T> {
    Some(f(filters_panel::active_filters(cx)?.read(cx).filter()))
}

fn update_active_filter(cx: &mut App, f: impl FnOnce(&mut ViewFilter)) {
    if let Some(model) = filters_panel::active_filters(cx) {
        model.update(cx, |m, cx| m.update(f, cx));
    }
}

fn toggle_grouping(group: Grouping, on: bool, cx: &mut App) {
    set_grouping(if on { group } else { Grouping::None }, cx);
}

pub fn groups_by_status(cx: &App) -> Option<bool> {
    read_filter(cx, |f| f.group == Grouping::Status)
}

pub fn set_groups_by_status(on: bool, cx: &mut App) {
    toggle_grouping(Grouping::Status, on, cx);
}

pub fn install_filter(cx: &App) -> Option<InstallFilter> {
    read_filter(cx, |f| f.install)
}

pub fn set_install_filter(install: InstallFilter, cx: &mut App) {
    update_active_filter(cx, |f| f.install = install);
}

pub fn favourites_only(cx: &App) -> Option<bool> {
    read_filter(cx, |f| f.favourites_only)
}

pub fn set_favourites_only(on: bool, cx: &mut App) {
    update_active_filter(cx, |f| f.favourites_only = on);
}

pub fn hidden_mode(cx: &App) -> Option<HiddenMode> {
    let model = filters_panel::active_filters(cx)?;
    Some(if irori_ui::hidden_lock::locked(cx) {
        HiddenMode::Hide
    } else {
        model.read(cx).filter().hidden
    })
}

pub fn set_hidden_mode(mode: HiddenMode, window: &mut Window, cx: &mut App) {
    if let Some(model) = filters_panel::active_filters(cx) {
        apply_hidden_mode(model, mode, window, cx);
    }
}

pub(crate) fn toggle_hidden_mode(
    model: gpui_kit::Entity<filters_panel::FilterModel>,
    window: &mut Window,
    cx: &mut App,
) {
    let next = if irori_ui::hidden_lock::locked(cx)
        || model.read(cx).filter().hidden == HiddenMode::Hide
    {
        HiddenMode::Show
    } else {
        HiddenMode::Hide
    };
    apply_hidden_mode(model, next, window, cx);
}

pub(crate) fn apply_hidden_mode(
    model: gpui_kit::Entity<filters_panel::FilterModel>,
    mode: HiddenMode,
    window: &mut Window,
    cx: &mut App,
) {
    if mode == HiddenMode::Hide || !irori_ui::hidden_lock::locked(cx) {
        model.update(cx, |m, cx| m.update(move |f| f.hidden = mode, cx));
        return;
    }
    irori_ui::hidden_lock::open_unlock_dialog(
        std::rc::Rc::new(move |_, cx| {
            model.update(cx, |m, cx| m.update(move |f| f.hidden = mode, cx));
        }),
        window,
        cx,
    );
}

pub fn quick_controls(cx: &App) -> bool {
    irori_ui::models(cx)
        .settings
        .read(cx)
        .app
        .ui
        .library_quick_controls
}

pub fn set_quick_controls(on: bool, cx: &mut App) {
    let backend = irori_ui::backend(cx);
    irori_ui::state::run_infallible(cx, async move {
        backend
            .settings
            .update_app(|s| s.ui.library_quick_controls = on)
    })
    .detach();
}

pub fn groups_by_mode(cx: &App) -> Option<bool> {
    read_filter(cx, |f| f.group == Grouping::Mode)
}

pub fn set_groups_by_mode(on: bool, cx: &mut App) {
    toggle_grouping(Grouping::Mode, on, cx);
}

pub fn groups_by_genre(cx: &App) -> Option<bool> {
    read_filter(cx, |f| f.group == Grouping::Genre)
}

pub fn set_groups_by_genre(on: bool, cx: &mut App) {
    toggle_grouping(Grouping::Genre, on, cx);
}

pub fn groups_by_category(cx: &App) -> Option<bool> {
    read_filter(cx, |f| f.group == Grouping::Category)
}

pub fn set_groups_by_category(on: bool, cx: &mut App) {
    toggle_grouping(Grouping::Category, on, cx);
}

pub fn grouping(cx: &App) -> Option<Grouping> {
    read_filter(cx, |f| f.group)
}

pub fn set_grouping(group: Grouping, cx: &mut App) {
    update_active_filter(cx, |f| f.group = group);
}

pub fn category_list(cx: &App) -> Vec<irori_ui::categories::CategoryEntry> {
    let library = irori_ui::models(cx).library.read(cx);
    irori_ui::categories::entries(&library.user, &library.categories)
}

/// Whether `category` exists and is not yet pinned to the sidebar.
pub fn can_pin_category(category: &irori_services::CategoryRef, cx: &App) -> bool {
    let user = &irori_ui::models(cx).library.read(cx).user;
    user.category_name(category).is_some() && !user.category_look(category).pinned
}

pub fn set_category_pinned(category: &irori_services::CategoryRef, pinned: bool, cx: &mut App) {
    let mut look = irori_ui::models(cx)
        .library
        .read(cx)
        .user
        .category_look(category);
    if look.pinned == pinned {
        return;
    }
    look.pinned = pinned;
    let tab_key = SidebarPin::Category(category.clone()).to_tab_key();
    views::saved_views(cx).update(cx, |m, cx| {
        m.update(
            |v| {
                if pinned {
                    v.append_sidebar_pin(&tab_key);
                } else {
                    v.remove_sidebar_pin(&tab_key);
                }
            },
            cx,
        );
    });
    let (category, b) = (category.clone(), irori_ui::backend(cx));
    irori_ui::state::run_infallible(cx, async move {
        b.userdata.set_category_look(&category, look);
    })
    .detach();
}

pub fn show_category(category: irori_services::CategoryRef, cx: &mut App) {
    if let irori_services::CategoryRef::Smart(id) = &category
        && let Some(view) = view::remove::active_library(cx)
    {
        let id = id.clone();
        view.update(cx, |v, cx| v.apply_collection_tab(id, cx));
        irori_ui::navigate(irori_ui::Route::Library, cx);
        return;
    }
    filters_panel::change_filters(move |f| f.show_only(&category), cx);
    irori_ui::navigate(irori_ui::Route::Library, cx);
}

pub fn shows_only_category(category: &irori_services::CategoryRef, cx: &App) -> bool {
    let Some(filters) = filters_panel::active_filters(cx) else {
        return false;
    };
    let filter = filters.read(cx).filter();
    let mut only = filter.clone();
    only.show_only(category);
    only == *filter
}

fn show_reset_filter(f: impl FnOnce(&mut ViewFilter) + 'static, cx: &mut App) {
    filters_panel::change_filters(
        move |filter| {
            filter.reset_filters();
            f(filter);
        },
        cx,
    );
    irori_ui::navigate(irori_ui::Route::Library, cx);
}

pub fn show_game_mode(mode: irori_core::GameMode, cx: &mut App) {
    show_reset_filter(move |f| f.modes = [mode].into(), cx);
}

pub fn show_tag(tag: String, cx: &mut App) {
    show_reset_filter(move |f| f.tags = [tag].into(), cx);
}

pub fn select_focus_game(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(view) = view::remove::active_library(cx) {
        view.update(cx, |lib, cx| lib.select_game_in_focus(id, window, cx));
    } else {
        irori_ui::navigate(irori_ui::Route::Game(id), cx);
    }
}

pub fn library_layout(cx: &App) -> irori_core::settings::LibraryLayout {
    if let Some(view) = view::remove::active_library(cx) {
        return view.read(cx).current_layout();
    }
    irori_ui::models(cx).settings.read(cx).app.ui.library_layout
}

pub fn set_library_layout(layout: irori_core::settings::LibraryLayout, cx: &mut App) {
    if let Some(view) = view::remove::active_library(cx) {
        view.update(cx, |v, cx| v.set_layout(layout, cx));
        return;
    }
    let backend = irori_ui::backend(cx);
    irori_ui::state::run_infallible(cx, async move {
        backend
            .settings
            .update_app(|s| s.ui.library_layout = layout)
    })
    .detach();
}

struct PendingOpenLook(bool);
impl Global for PendingOpenLook {}

pub(crate) fn take_pending_open_look(cx: &mut App) -> bool {
    cx.has_global::<PendingOpenLook>()
        && std::mem::replace(&mut cx.global_mut::<PendingOpenLook>().0, false)
}

pub fn open_look(cx: &mut App) {
    if let Some(view) = view::remove::active_library(cx) {
        view.update(cx, |v, cx| v.open_look_popover(cx));
    } else {
        cx.set_global(PendingOpenLook(true));
    }
    irori_ui::navigate(irori_ui::Route::Library, cx);
}

struct PendingEmulatedFilter(Option<ViewFilter>);
impl Global for PendingEmulatedFilter {}

pub(crate) fn take_pending_emulated_filter(cx: &mut App) -> Option<ViewFilter> {
    cx.has_global::<PendingEmulatedFilter>()
        .then(|| cx.global_mut::<PendingEmulatedFilter>().0.take())
        .flatten()
}

pub fn open_emulated(system_id: Option<String>, cx: &mut App) {
    let mut filter = crate::chips::PresetChip::Emulated.filter();
    if let Some(sys) = system_id {
        filter.systems.insert(sys);
    }
    if let Some(filters) = active_filters(cx) {
        filters.update(cx, |m, cx| m.update(|f| *f = filter, cx));
    } else {
        cx.set_global(PendingEmulatedFilter(Some(filter)));
    }
    views::saved_views(cx).update(cx, |m, cx| {
        m.update(|v| v.set_active_tab(Some(views::TabKey::Emulated)), cx);
    });
    irori_ui::navigate(irori_ui::Route::Library, cx);
}

pub(crate) fn notify_error(
    title: impl Into<gpui_kit::SharedString>,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) {
    let title = title.into();
    if irori_ui::steam_switch_problem::resolve_with_title(title.clone(), error, window, cx) {
        return;
    }
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::component::notification::Notification;
    window.push_notification(Notification::error(format!("{error:#}")).title(title), cx);
}

#[cfg(test)]
mod pass2_ui_tests;
#[cfg(test)]
mod test_ports;
#[cfg(test)]
mod ui_tests;
