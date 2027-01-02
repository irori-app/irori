//! Game scope selection (`Installed`, `All games`, or a user/smart collection)
//! for [`ModStoreSection`].

use irori_services_mods::ModsServiceExt as _;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use irori_core::GameInfo;
use irori_services::CategoryRef;
use irori_ui::i18n::t;
use irori_ui::{backend, models};

use crate::common::tonal_secondary_btn;

use super::{CatalogLoad, ModStoreSection};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) enum GameScope {
    #[default]
    InstalledOnly,
    AllGames,
    Collection(CategoryRef),
}

impl ModStoreSection {
    pub(super) fn games_for_scope(&mut self, cx: &App) -> Vec<Arc<GameInfo>> {
        match &self.scope {
            GameScope::InstalledOnly => backend(cx).moddable_games(true),
            GameScope::AllGames => backend(cx).moddable_games(false),
            GameScope::Collection(cat) => {
                let lib = models(cx).library.read(cx);
                if lib.user.category_name(cat).is_none() {
                    self.scope = GameScope::InstalledOnly;
                    return backend(cx).moddable_games(true);
                }
                let cat = cat.clone();
                let mut games = backend(cx).moddable_games(false);
                games.retain(|g| {
                    irori_ui::categories::in_entry(
                        &cat,
                        g,
                        &lib.snapshot,
                        &lib.user,
                        &lib.categories,
                    )
                });
                games
            }
        }
    }

    pub(super) fn set_scope(
        &mut self,
        scope: GameScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config_raw_dirty && self.scope != scope {
            self.guard_editor(move |s, w, c| s.set_scope(scope, w, c), cx);
            return;
        }
        if self.scope != scope {
            self.scope = scope;
            self.refresh_games(window, cx);
        }
    }

    pub(super) fn refresh_games(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.games = self.games_for_scope(cx);
        self.rebuild_rail_games();
        if self
            .selected_game
            .as_ref()
            .is_none_or(|id| !self.games.iter().any(|g| g.id() == *id))
        {
            if let Some(first) = self.games.first().map(|g| g.id()) {
                self.select_game(first, window, cx);
                return;
            }
            self.selected_game = None;
            self.catalog = CatalogLoad::Idle;
            self.mods_view = None;
            self.recomp_hint = None;
            self.recomp_hint_gen = self.recomp_hint_gen.wrapping_add(1);
            self.updates.clear();
            self.clear_config_state();
        }
        self.sync_game_mod_counts(window, cx);
        cx.notify();
    }

    pub(super) fn render_scope_toggle(&self, cx: &mut Context<Self>) -> AnyElement {
        let (scope_label, scope_icon): (SharedString, irori_ui::categories::CategoryIcon) =
            match &self.scope {
                GameScope::InstalledOnly => (
                    t("manage.mod_store.installed_games_only"),
                    IconName::HardDrive.into(),
                ),
                GameScope::AllGames => (t("manage.mod_store.all_games"), IconName::Gamepad2.into()),
                GameScope::Collection(cat) => {
                    let lib = models(cx).library.read(cx);
                    let name = lib
                        .user
                        .category_name(cat)
                        .map(SharedString::from)
                        .unwrap_or_else(|| t("manage.mod_store.collections"));
                    let look = lib.user.category_look(cat);
                    let icon = irori_ui::categories::icon_for(cat, look.icon.as_deref());
                    (name, icon)
                }
            };

        let scope_label = SharedString::from(format!("{scope_label} ({})", self.games.len()));
        let sec = cx.entity().downgrade();
        let active_scope = self.scope.clone();

        div()
            .id("mod-store-scope")
            .w_full()
            .flex()
            .child(
                tonal_secondary_btn(
                    "mod-store-scope-collections",
                    IconName::Tag,
                    scope_label,
                    1.0,
                    cx,
                )
                .icon(scope_icon)
                .w_full()
                .h_auto()
                .px_3()
                .py_1()
                .font_medium()
                .cursor_pointer()
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, cx| {
                    let scope_item = |label: String, icon: Icon, target: GameScope| {
                        let checked = active_scope == target;
                        let sec = sec.clone();
                        PopupMenuItem::new(label)
                            .icon(icon)
                            .checked(checked)
                            .on_click(move |_, w, cx| {
                                let target = target.clone();
                                let _ = sec.update(cx, |this, cx| this.set_scope(target, w, cx));
                            })
                    };
                    menu = menu
                        .check_side(gpui_kit::component::Side::Right)
                        .scrollable(true)
                        .max_h(cx.theme().font_size * 18.0);
                    let installed_count = backend(cx).moddable_games(true).len();
                    menu = menu.item(scope_item(
                        format!(
                            "{} ({installed_count})",
                            t("manage.mod_store.installed_games_only")
                        ),
                        Icon::new(IconName::HardDrive),
                        GameScope::InstalledOnly,
                    ));

                    let all_games = backend(cx).moddable_games(false);
                    if active_scope == GameScope::AllGames || all_games.len() != installed_count {
                        menu = menu.item(scope_item(
                            format!("{} ({})", t("manage.mod_store.all_games"), all_games.len()),
                            Icon::new(IconName::Gamepad2),
                            GameScope::AllGames,
                        ));
                    }

                    let lib = models(cx).library.read(cx);
                    let entries = irori_ui::categories::entries(&lib.user, &lib.categories);
                    menu = menu.separator().label(t("manage.mod_store.collections"));
                    if entries.is_empty() {
                        return menu.label(t("manage.mod_store.no_collections"));
                    }
                    for entry in entries {
                        let count = all_games
                            .iter()
                            .filter(|g| {
                                irori_ui::categories::in_entry(
                                    &entry.category,
                                    g,
                                    &lib.snapshot,
                                    &lib.user,
                                    &lib.categories,
                                )
                            })
                            .count();
                        let icon_name =
                            irori_ui::categories::icon_for(&entry.category, entry.icon.as_deref());
                        let icon = Icon::new(icon_name).when_some(
                            irori_ui::categories::colour(entry.colour.as_deref(), cx),
                            |el, c| el.text_color(c),
                        );
                        menu = menu.item(scope_item(
                            format!("{} ({count})", entry.name),
                            icon,
                            GameScope::Collection(entry.category),
                        ));
                    }
                    menu
                }),
            )
            .into_any_element()
    }
}
