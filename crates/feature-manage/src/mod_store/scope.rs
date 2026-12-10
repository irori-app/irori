//! Game scope selection (`Installed`, `All games`, or a user/smart collection)
//! for [`ModStoreSection`].

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::GameInfo;
use irori_services::CategoryRef;
use irori_ui::i18n::t;
use irori_ui::{backend, models};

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
        if self.scope != scope {
            self.scope = scope;
            self.refresh_games(window, cx);
        }
    }

    pub(super) fn refresh_games(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.games = self.games_for_scope(cx);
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
            self.updates.clear();
            self.config_files.clear();
            self.selected_config = None;
            self.config_doc = None;
        }
        self.sync_game_select(window, cx);
        cx.notify();
    }

    pub(super) fn render_scope_toggle(
        &self,
        has_backdrop: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let track = if has_backdrop {
            theme.background.opacity(0.6)
        } else {
            theme.secondary
        };
        let border = irori_ui::surface::hairline_color(cx);
        let fg = theme.foreground;

        let (scope_label, scope_icon): (SharedString, IconName) = match &self.scope {
            GameScope::InstalledOnly => (
                t("manage.mod_store.installed_games_only"),
                IconName::HardDrive,
            ),
            GameScope::AllGames => (t("manage.mod_store.all_games"), IconName::Gamepad2),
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

        let sec = cx.entity().downgrade();
        let active_scope = self.scope.clone();
        let variant = ButtonCustomVariant::new(cx)
            .color(track)
            .foreground(fg)
            .hover(theme.secondary_hover)
            .active(theme.secondary_active);

        div()
            .id("mod-store-scope")
            .flex()
            .child(
                Button::new("mod-store-scope-collections")
                    .small()
                    .custom(variant)
                    .when(!has_backdrop, |b| b.border_1().border_color(border))
                    .h_auto()
                    .px_3()
                    .py_1()
                    .max_w(rems(15.0))
                    .rounded_full()
                    .font_medium()
                    .cursor_pointer()
                    .icon(scope_icon)
                    .label(scope_label)
                    .dropdown_caret(true)
                    .dropdown_menu(move |mut menu, _, cx| {
                        menu = menu.scrollable(true).max_h(gpui_kit::px(320.0));
                        let installed_count = backend(cx).moddable_games(true).len();
                        let sec_inst = sec.clone();
                        menu = menu.item(
                            PopupMenuItem::new(format!(
                                "{} ({installed_count})",
                                t("manage.mod_store.installed_games_only")
                            ))
                            .icon(Icon::new(IconName::HardDrive))
                            .checked(active_scope == GameScope::InstalledOnly)
                            .on_click(move |_, w, cx| {
                                let _ = sec_inst.update(cx, |this, cx| {
                                    this.set_scope(GameScope::InstalledOnly, w, cx);
                                });
                            }),
                        );

                        let all_games = backend(cx).moddable_games(false);
                        let all_count = all_games.len();
                        let sec_all = sec.clone();
                        menu = menu.item(
                            PopupMenuItem::new(format!(
                                "{} ({all_count})",
                                t("manage.mod_store.all_games")
                            ))
                            .icon(Icon::new(IconName::Gamepad2))
                            .checked(active_scope == GameScope::AllGames)
                            .on_click(move |_, w, cx| {
                                let _ = sec_all.update(cx, |this, cx| {
                                    this.set_scope(GameScope::AllGames, w, cx);
                                });
                            }),
                        );

                        let lib = models(cx).library.read(cx);
                        let entries = irori_ui::categories::entries(&lib.user, &lib.categories);
                        if entries.is_empty() {
                            menu = menu.separator().label(t("manage.mod_store.no_collections"));
                        } else {
                            menu = menu.separator();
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
                                let icon_name = irori_ui::categories::icon_for(
                                    &entry.category,
                                    entry.icon.as_deref(),
                                );
                                let icon_color =
                                    irori_ui::categories::colour(entry.colour.as_deref(), cx);
                                let icon = Icon::new(icon_name)
                                    .when_some(icon_color, |el, c| el.text_color(c));
                                let target = GameScope::Collection(entry.category);
                                let checked = active_scope == target;
                                let sec_col = sec.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(format!("{} ({count})", entry.name))
                                        .icon(icon)
                                        .checked(checked)
                                        .on_click(move |_, w, cx| {
                                            let target = target.clone();
                                            let _ = sec_col.update(cx, |this, cx| {
                                                this.set_scope(target, w, cx);
                                            });
                                        }),
                                );
                            }
                        }
                        menu
                    }),
            )
            .into_any_element()
    }
}
