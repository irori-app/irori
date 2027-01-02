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
use gpui_kit::{div, rems};
use irori_services::CategoryRef;
use irori_ui::categories::CategoryIcon;
use irori_ui::components::context_game::menu_banner;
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
    pub(super) icon: CategoryIcon,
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
) -> Option<(CategoryIcon, SharedString)> {
    if let Some(preset) = preset_for_tab(key) {
        return Some((CategoryIcon::Lucide(preset.icon()), preset.label()));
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
    let hidden: Vec<(TabKey, CategoryIcon, SharedString)> = hidden_tab_keys(&saved, &col_tabs)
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
    use crate::dialogs::collection::{banner::Banner, match_count_label};
    let lib = models(cx).library.read(cx);
    let Some(cat) = lib.user.smart_categories.get(&id).cloned() else {
        return menu;
    };
    let pinned = cat.look.pinned;
    let category = CategoryRef::Smart(id.clone());
    let games =
        irori_ui::categories::games_in(&category, &lib.snapshot, &lib.user, &lib.categories);
    let count = match_count_label(games.len());
    let mut banner = Banner::new(&cat);
    banner.refresh(games, &lib.user);
    let glyph = irori_ui::categories::icon_for(&category, cat.look.icon.as_deref());
    let tint =
        irori_ui::categories::colour(cat.look.colour.as_deref(), cx).unwrap_or(cx.theme().primary);
    let title = cat.name.clone();
    let width = window.rem_size() * 20.;
    menu = menu
        .min_w(width)
        .max_w(width)
        .item(
            PopupMenuItem::element(move |window, cx| {
                menu_banner(width, window, cx)
                    .debug_selector(|| "collection-context-banner".into())
                    .items_center()
                    .gap_2()
                    .p_2()
                    .child(banner.backdrop(tint, cx))
                    .child(
                        h_flex()
                            .items_center()
                            .justify_center()
                            .flex_none()
                            .size(rems(2.25))
                            .rounded(rems(0.65))
                            .bg(tint.opacity(0.18))
                            .child(Icon::new(glyph).text_color(tint)),
                    )
                    .child(
                        gpui_kit::component::v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .overflow_hidden()
                                    .line_clamp(2)
                                    .child(title.clone()),
                            )
                            .child(div().text_xs().child(count.clone())),
                    )
            })
            .disabled(true),
        )
        .separator();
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
    if !cat.is_unreadable() {
        menu = menu.item(
            PopupMenuItem::new(t("library.collection.duplicate"))
                .icon(IconName::Copy)
                .on_click(move |_, window, cx| {
                    let mut copy = cat.clone();
                    copy.name = format!("{} (2)", copy.name);
                    copy.look.pinned = false;
                    if is_simple {
                        crate::dialogs::collection::open_collection_draft(
                            None,
                            copy,
                            vec![],
                            window,
                            cx,
                        )
                    } else {
                        crate::dialogs::smart::open_smart_category_editor(
                            None,
                            Some(copy),
                            window,
                            cx,
                        )
                    }
                }),
        );
    }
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
    if let Some((icon, label)) = tab_icon_and_label(&key, &models(cx).library.read(cx).user) {
        let width = window.rem_size() * 17.;
        menu = menu
            .min_w(width)
            .max_w(width)
            .item(
                PopupMenuItem::element(move |window, cx| {
                    let tint = cx.theme().primary;
                    menu_banner(width, window, cx)
                        .bg(tint.opacity(0.06))
                        .gap_2()
                        .p_2()
                        .items_center()
                        .child(
                            h_flex()
                                .size(rems(1.9))
                                .rounded_full()
                                .items_center()
                                .justify_center()
                                .bg(tint.opacity(0.14))
                                .child(Icon::new(icon).small().text_color(tint)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .line_clamp(2)
                                .font_semibold()
                                .child(label.clone()),
                        )
                })
                .disabled(true),
            )
            .separator();
    }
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
            icon: CategoryIcon::Lucide(IconName::Folder),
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
