//! Drag-and-drop preview and context-menu helpers for library tabs.
//!
//! Tabs are reordered directly in the strip by dragging one tab onto another,
//! and hidden tabs can be restored or new collections created from any tab's
//! context menu.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, WeakEntity, Window,
};
use irori_services::CategoryRef;
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::{ICON_CONTRAST, legible};

use super::LibraryView;
use crate::chips::PresetChip;
use crate::dialogs::collection::{delete_collection_with_undo, open_collection_dialog};
use crate::views::{self, TabKey};

/// Floating drag preview while reordering tabs in the tab strip or dragging a
/// collection tab onto the sidebar to pin it.
#[derive(Clone)]
pub struct DraggedTab {
    pub(super) key: TabKey,
    pub(super) icon: IconName,
    pub(super) tint: Option<Hsla>,
    pub(super) label: SharedString,
}

impl DraggedTab {
    /// The sidebar pin target represented by this tab (any built-in preset,
    /// smart collection, or manual collection), or `None` for legacy views.
    pub fn sidebar_pin(&self) -> Option<crate::SidebarPin> {
        crate::SidebarPin::from_tab_key(&self.key)
    }
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let tone = self.tint.unwrap_or(theme.primary);
        let tone_fg = legible(tone, &[theme.popover], ICON_CONTRAST, cx);
        h_flex()
            .gap_2()
            .px_3()
            .py_1p5()
            .rounded_full()
            .bg(theme.popover.opacity(0.92))
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(tone.opacity(0.65))
            .shadow_md()
            .text_xs()
            .font_semibold()
            .child(Icon::new(self.icon).xsmall().text_color(tone_fg))
            .child(self.label.clone())
    }
}

/// Resolve a built-in [`TabKey`] to its [`PresetChip`], if any.
pub(super) fn preset_for_tab(key: &TabKey) -> Option<PresetChip> {
    match key {
        TabKey::All => Some(PresetChip::All),
        TabKey::Installed => Some(PresetChip::Installed),
        TabKey::Favorites => Some(PresetChip::Favourites),
        TabKey::Emulated => Some(PresetChip::Emulated),
        TabKey::RecentlyAdded => Some(PresetChip::RecentlyAdded),
        _ => None,
    }
}

/// Resolve the icon and display label for any tab key (returns `None` if a
/// collection was deleted or the key is a legacy saved view).
fn tab_icon_and_label(
    key: &TabKey,
    user: &irori_services::UserData,
) -> Option<(IconName, SharedString)> {
    if let Some(preset) = preset_for_tab(key) {
        return Some((preset.icon(), preset.label()));
    }
    match key {
        TabKey::Collection(id) => {
            let cat = user.smart_categories.get(id)?;
            let icon = irori_ui::categories::icon_for(
                &CategoryRef::Smart(id.clone()),
                cat.look.icon.as_deref(),
            );
            Some((icon, cat.name.clone().into()))
        }
        TabKey::ManualCollection(name) => {
            if !user.categories.contains_key(name) {
                return None;
            }
            let cat_ref = CategoryRef::Manual(name.clone());
            let look = user.category_look(&cat_ref);
            let icon = irori_ui::categories::icon_for(&cat_ref, look.icon.as_deref());
            Some((icon, name.clone().into()))
        }
        _ => None,
    }
}

/// Hidden tabs eligible to restore from the `Hidden tabs` submenu, including
/// `TabKey::Emulated` if the user hid it while emulated games were present.
fn hidden_tab_keys(saved: &views::SavedViews, col_tabs: &[TabKey]) -> Vec<TabKey> {
    let mut keys: Vec<TabKey> = saved
        .resolved_tabs_all(col_tabs)
        .into_iter()
        .filter(|k| saved.is_tab_hidden(k))
        .collect();
    if saved.is_tab_hidden(&TabKey::Emulated) && !keys.contains(&TabKey::Emulated) {
        keys.push(TabKey::Emulated);
    }
    keys
}

/// Append a collapsible `Hidden tabs ›` submenu (when any tabs are hidden) and a
/// direct `New collection` action to a tab's context or overflow menu.
pub(super) fn append_tab_management_items(
    mut menu: PopupMenu,
    has_prior_items: bool,
    view: WeakEntity<LibraryView>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let saved = views::saved_views(cx).read(cx).views().clone();
    let user = models(cx).library.read(cx).user.clone();
    let col_tabs = views::all_collection_tabs(&user);
    let hidden: Vec<(TabKey, IconName, SharedString)> = hidden_tab_keys(&saved, &col_tabs)
        .into_iter()
        .filter_map(|k| tab_icon_and_label(&k, &user).map(|(icon, label)| (k, icon, label)))
        .collect();

    let mut need_separator = has_prior_items;
    if !hidden.is_empty() {
        if need_separator {
            menu = menu.separator();
        }
        let show_cols = col_tabs;
        menu = menu.submenu_with_icon(
            Some(Icon::new(IconName::EyeOff)),
            t("library.tabs.hidden_section"),
            window,
            cx,
            move |mut sub, _, _| {
                for (key, icon, label) in &hidden {
                    let k = key.clone();
                    let v = view.clone();
                    sub = sub.item(
                        PopupMenuItem::new(label.clone())
                            .icon(Icon::new(*icon))
                            .on_click(move |_, window, cx| {
                                let _ = v.update(cx, |this, cx| {
                                    this.set_tab_hidden_and_sync(&k, false, Some(window), cx);
                                });
                            }),
                    );
                }
                if hidden.len() > 1 {
                    let all_keys: Vec<TabKey> = hidden.iter().map(|(k, _, _)| k.clone()).collect();
                    let cols = show_cols.clone();
                    sub = sub.separator().item(
                        PopupMenuItem::new(t("library.tabs.show_all"))
                            .icon(Icon::new(IconName::Eye))
                            .on_click(move |_, _, cx| {
                                let keys = all_keys.clone();
                                let cols = cols.clone();
                                views::saved_views(cx).update(cx, |m, cx| {
                                    m.update(
                                        |v| {
                                            for k in &keys {
                                                v.set_tab_hidden_all(k, false, &cols);
                                            }
                                        },
                                        cx,
                                    )
                                });
                            }),
                    );
                }
                sub
            },
        );
        need_separator = true;
    }

    if need_separator {
        menu = menu.separator();
    }
    menu.item(
        PopupMenuItem::new(t("library.collection.new_button"))
            .icon(Icon::new(IconName::Plus))
            .on_click(|_, window, cx| open_collection_dialog(None, window, cx)),
    )
}

fn hide_tab_item(key: TabKey, view: WeakEntity<LibraryView>) -> PopupMenuItem {
    PopupMenuItem::new(t("library.tabs.hide"))
        .icon(Icon::new(IconName::EyeOff))
        .on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| {
                this.set_tab_hidden_and_sync(&key, true, Some(window), cx);
            });
        })
}

/// Context and "⋯" menu for a dynamic collection tab.
pub(super) fn collection_tab_menu(
    mut menu: PopupMenu,
    id: String,
    is_simple: bool,
    can_hide: bool,
    view: WeakEntity<LibraryView>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let pinned = models(cx)
        .library
        .read(cx)
        .user
        .smart_categories
        .get(&id)
        .is_some_and(|cat| cat.look.pinned);
    let hide_key = TabKey::Collection(id.clone());
    let pin_cat = CategoryRef::Smart(id.clone());

    if is_simple {
        let edit_id = id.clone();
        menu = menu.item(
            PopupMenuItem::new(t("library.collection.edit"))
                .icon(Icon::new(IconName::Pencil))
                .on_click(move |_, window, cx| {
                    open_collection_dialog(Some(edit_id.clone()), window, cx)
                }),
        );
    }
    let rules_id = id.clone();
    menu = menu
        .item(
            PopupMenuItem::new(t("library.categories.edit_rules"))
                .icon(Icon::new(IconName::Settings2))
                .on_click(move |_, window, cx| {
                    crate::dialogs::smart::open_smart_category_editor(
                        Some(rules_id.clone()),
                        None,
                        window,
                        cx,
                    )
                }),
        )
        .item(
            PopupMenuItem::new(t(if pinned {
                "library.categories.unpin"
            } else {
                "library.categories.pin"
            }))
            .icon(Icon::new(if pinned {
                IconName::PinOff
            } else {
                IconName::Pin
            }))
            .on_click(move |_, _, cx| crate::set_category_pinned(&pin_cat, !pinned, cx)),
        );
    let scrape_cat = CategoryRef::Smart(id.clone());
    menu = menu.item(
        PopupMenuItem::new(t("library.scrape.button"))
            .icon(Icon::new(IconName::Download))
            .on_click(move |_, window, cx| {
                crate::dialogs::scrape::download_media_for_category(&scrape_cat, window, cx)
            }),
    );
    if can_hide {
        menu = menu.item(hide_tab_item(hide_key, view.clone()));
    }
    menu = append_tab_management_items(menu, true, view, window, cx);
    let del_selector = format!("collection-tab-delete:{id}");
    menu.separator().item(
        PopupMenuItem::element(move |_, cx| {
            let sel = del_selector.clone();
            h_flex()
                .debug_selector(move || sel.clone())
                .items_center()
                .text_color(cx.theme().danger)
                .font_medium()
                .child(t("library.views.delete"))
        })
        .icon(Icon::new(IconName::Trash))
        .on_click(move |_, window, cx| delete_collection_with_undo(id.clone(), window, cx)),
    )
}

/// Context menu for a built-in preset or manual collection tab.
pub(super) fn simple_tab_menu(
    mut menu: PopupMenu,
    key: TabKey,
    can_hide: bool,
    view: WeakEntity<LibraryView>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let mut has_prior = false;
    if let Some(pin) = crate::SidebarPin::from_tab_key(&key) {
        let pinned = crate::is_sidebar_pinned(&pin, cx);
        menu = menu.item(
            PopupMenuItem::new(t(if pinned {
                "library.categories.unpin"
            } else {
                "library.categories.pin"
            }))
            .icon(Icon::new(if pinned {
                IconName::PinOff
            } else {
                IconName::Pin
            }))
            .on_click(move |_, _, cx| crate::set_sidebar_pinned(&pin, !pinned, cx)),
        );
        has_prior = true;
    }
    if let TabKey::ManualCollection(ref name) = key {
        let scrape_cat = CategoryRef::Manual(name.clone());
        menu = menu.item(
            PopupMenuItem::new(t("library.scrape.button"))
                .icon(Icon::new(IconName::Download))
                .on_click(move |_, window, cx| {
                    crate::dialogs::scrape::download_media_for_category(&scrape_cat, window, cx)
                }),
        );
        has_prior = true;
    }
    if can_hide {
        menu = menu.item(hide_tab_item(key, view.clone()));
        has_prior = true;
    }
    append_tab_management_items(menu, has_prior, view, window, cx)
}

/// Default filter criteria for a tab before per-tab sort/group overrides.
pub(super) fn tab_default_filter(tab: &TabKey) -> crate::ViewFilter {
    if let Some(preset) = preset_for_tab(tab) {
        return preset.filter();
    }
    match tab {
        TabKey::Collection(id) => crate::chips::collection_filter(id),
        TabKey::ManualCollection(name) => crate::chips::manual_collection_filter(name),
        _ => PresetChip::All.filter(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_tab_keys_includes_hidden_emulated_tab() {
        let mut saved = views::SavedViews::default();
        assert!(hidden_tab_keys(&saved, &[]).is_empty());

        assert!(saved.set_tab_hidden_all(&TabKey::Emulated, true, &[]));
        assert_eq!(hidden_tab_keys(&saved, &[]), vec![TabKey::Emulated]);

        assert!(saved.set_tab_hidden_all(&TabKey::Emulated, false, &[]));
        assert!(hidden_tab_keys(&saved, &[]).is_empty());
    }

    #[test]
    fn dragged_tab_sidebar_pin_resolves_presets_and_collections() {
        let dragged = |key: TabKey| DraggedTab {
            key,
            icon: IconName::Folder,
            tint: None,
            label: "Tab".into(),
        };
        assert_eq!(
            dragged(TabKey::All).sidebar_pin(),
            Some(crate::SidebarPin::All)
        );
        assert_eq!(
            dragged(TabKey::Installed).sidebar_pin(),
            Some(crate::SidebarPin::Installed)
        );
        assert_eq!(
            dragged(TabKey::Favorites).sidebar_pin(),
            Some(crate::SidebarPin::Favorites)
        );
        assert_eq!(
            dragged(TabKey::Emulated).sidebar_pin(),
            Some(crate::SidebarPin::Emulated)
        );
        assert_eq!(
            dragged(TabKey::RecentlyAdded).sidebar_pin(),
            Some(crate::SidebarPin::RecentlyAdded)
        );
        assert_eq!(
            dragged(TabKey::Collection("smart-1".into())).sidebar_pin(),
            Some(crate::SidebarPin::Category(CategoryRef::Smart(
                "smart-1".into()
            )))
        );
        assert_eq!(
            dragged(TabKey::ManualCollection("RPG".into())).sidebar_pin(),
            Some(crate::SidebarPin::Category(CategoryRef::Manual(
                "RPG".into()
            )))
        );
        assert_eq!(dragged(TabKey::View(1)).sidebar_pin(), None);
    }
}
