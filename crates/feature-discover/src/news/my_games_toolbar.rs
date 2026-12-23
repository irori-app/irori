//! Single-row toolbar and consolidated `Filter` popover for
//! `Stores -> News -> Updates` (`My games`).

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Icon, Side, Sizable as _, Size, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
};
use irori_core::{GameId, Runner};
use irori_services::CategoryRef;
use irori_services_discover::DiscoverServiceExt as _;
use irori_services_discover::{NewsKind, NewsScope};
use irori_ui::categories::{CategoryEntry, entries as category_entries};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::theme::UiColors;

use super::widgets::{dropdown_btn, menu_item, status_dot};
use super::{NewsSection, set_news_shown};
use crate::common::{
    backend_op, cap_icon_btn, row_between, segmented_pill, segmented_track, tonal_pill_surface,
};

impl NewsSection {
    fn muted_news_games(cx: &gpui_kit::App) -> Vec<(GameId, String)> {
        let lib = models(cx).library.read(cx);
        lib.user
            .news_muted
            .iter()
            .filter_map(|key| {
                let (r, app) = key.split_once(':')?;
                let id = GameId::new(Runner::from_id(r)?, app);
                let title = lib
                    .snapshot
                    .get(&id)
                    .map_or_else(|| app.to_string(), |g| g.title.clone());
                Some((id, title))
            })
            .collect()
    }

    pub(super) fn render_my_games_filter_btn(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted_games = Self::muted_news_games(cx);
        let (hide_promos, current_store) = (self.my_games.hide_promos, self.my_games.store_filter);
        let mut stores: Vec<Runner> = self
            .my_games
            .snapshot
            .entries
            .iter()
            .map(|e| e.store)
            .collect();
        stores.sort_by_key(|r| r.store_name());
        stores.dedup();

        let active_count = usize::from(hide_promos) + usize::from(current_store.is_some());
        let label = if active_count > 0 {
            t_args(
                "manage.news.filter_active_count",
                &[("count", &active_count.to_string())],
            )
        } else {
            t("manage.news.filter_button")
        };

        let view = cx.entity().downgrade();
        dropdown_btn("news-more-menu", IconName::SlidersHorizontal, label)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.check_side(Side::Right).item(menu_item(
                    t("manage.news.filter.hide_promos"),
                    None,
                    Some(hide_promos),
                    &view,
                    move |this, _, cx| {
                        let next = !hide_promos;
                        if this.my_games.hide_promos != next {
                            this.my_games.hide_promos = next;
                            this.my_games.sync_selection(&this.news_state);
                            backend_op(cx, move |b| {
                                b.settings.update_app(|s| s.news_hide_promos = next)
                            });
                            cx.notify();
                        }
                    },
                ));

                if stores.len() > 1 || current_store.is_some() {
                    menu = menu.separator().label(t("manage.news.filter.store_header"));
                    let store_items = std::iter::once((None, t("manage.news.filter.all_stores")))
                        .chain(
                            stores
                                .iter()
                                .map(|&s| (Some(s), SharedString::from(s.store_name()))),
                        );
                    for (target, item_label) in store_items {
                        menu = menu.item(menu_item(
                            item_label,
                            None,
                            Some(current_store == target),
                            &view,
                            move |this, _, cx| {
                                if this.my_games.store_filter != target {
                                    this.my_games.store_filter = target;
                                    this.my_games.sync_selection(&this.news_state);
                                    cx.notify();
                                }
                            },
                        ));
                    }
                }

                if !muted_games.is_empty() {
                    menu = menu.separator().label(t("manage.news.muted_header"));
                    for (id, title) in &muted_games {
                        let id_copy = id.clone();
                        let lbl = t_args("manage.news.unmute_game", &[("game", title.as_str())]);
                        menu = menu.item(menu_item(
                            lbl,
                            Some(IconName::Eye),
                            None,
                            &view,
                            move |this, window, cx| {
                                let id_inner = id_copy.clone();
                                backend_op(cx, move |b| b.mute_news(&id_inner, false));
                                this.reload_cached_my_games(window, cx);
                            },
                        ));
                    }
                }

                menu.separator().item(
                    PopupMenuItem::new(t("manage.news.hide_tab"))
                        .icon(IconName::EyeOff)
                        .on_click(move |_, window, cx| set_news_shown(false, window, cx)),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_my_games_toolbar(
        &self,
        unread_count: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (collections, has_favorites): (Vec<CategoryEntry>, bool) = {
            let lib = models(cx).library.read(cx);
            let has_fav = !lib.user.favourites.is_empty()
                && lib
                    .snapshot
                    .all_games()
                    .any(|g| lib.user.favourites.contains(&g.id().key()));
            (category_entries(&lib.user, &lib.categories), has_fav)
        };

        let scope = self.my_games.scope.clone();
        let (scope_icon, scope_name) = match &scope {
            NewsScope::Installed => (IconName::HardDrive, t("manage.news.scope.installed")),
            NewsScope::Favorites => (IconName::Heart, t("manage.news.scope.favorites")),
            NewsScope::Collection(cat) => (
                IconName::Folder,
                collections
                    .iter()
                    .find(|c| &c.category == cat)
                    .map(|c| SharedString::from(c.name.clone()))
                    .unwrap_or_else(|| match cat {
                        CategoryRef::Manual(n) | CategoryRef::Smart(n) => {
                            SharedString::from(n.clone())
                        }
                    }),
            ),
        };
        let total = self.my_games.snapshot.total_games;
        let scope_label: SharedString = if total > 0 {
            format!("{scope_name} ({total})").into()
        } else {
            scope_name
        };

        let view = cx.entity().downgrade();
        let scope_button = dropdown_btn("news-scope-dropdown", scope_icon, scope_label)
            .dropdown_menu(move |mut menu, _, _| {
                let add = |label: SharedString, icon, target: NewsScope| {
                    let checked = scope == target;
                    menu_item(
                        label,
                        Some(icon),
                        Some(checked),
                        &view,
                        move |this, w, cx| this.set_scope(target.clone(), w, cx),
                    )
                };
                menu = menu.check_side(Side::Right).item(add(
                    t("manage.news.scope.installed"),
                    IconName::HardDrive,
                    NewsScope::Installed,
                ));
                if has_favorites || scope == NewsScope::Favorites {
                    menu = menu.item(add(
                        t("manage.news.scope.favorites"),
                        IconName::Heart,
                        NewsScope::Favorites,
                    ));
                }
                if !collections.is_empty() {
                    menu = menu.separator().label(t("manage.news.scope.collections"));
                    for col in &collections {
                        menu = menu.item(add(
                            format!("{} ({})", col.name, col.count).into(),
                            IconName::Folder,
                            NewsScope::Collection(col.category.clone()),
                        ));
                    }
                }
                menu
            });

        let c = UiColors::of(cx);
        let active_kind = match self.my_games.kind_filter {
            Some(NewsKind::PatchNotes) => Some(NewsKind::PatchNotes),
            Some(NewsKind::News) => Some(NewsKind::News),
            None | Some(NewsKind::Promo) => None,
        };
        let kind_options = [
            (
                None,
                "news-kind-all",
                None,
                c.primary,
                t("manage.news.filter.all"),
            ),
            (
                Some(NewsKind::PatchNotes),
                "news-kind-patches",
                Some(IconName::Wrench),
                c.success,
                t("manage.news.filter.patches"),
            ),
            (
                Some(NewsKind::News),
                "news-kind-news",
                Some(IconName::Newspaper),
                c.info,
                t("manage.news.filter.news"),
            ),
        ];
        let kind_tabs = segmented_track(cx)
            .id("news-kind-tabs")
            .flex_wrap()
            .children(
                kind_options
                    .into_iter()
                    .map(|(target, id, icon, tone, label)| {
                        segmented_pill(id, active_kind == target, tone, cx)
                            .when_some(icon, |p, ic| p.child(Icon::new(ic).xsmall()))
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.my_games.kind_filter != target {
                                    this.my_games.kind_filter = target;
                                    this.my_games.sync_selection(&this.news_state);
                                    cx.notify();
                                }
                            }))
                    }),
            );

        let unread_label = if unread_count > 0 {
            t_args(
                "manage.news.unread_count",
                &[("count", &unread_count.to_string())],
            )
        } else {
            t("manage.news.unread")
        };
        let unread_pill = tonal_pill_surface(
            "news-unread-toggle",
            self.my_games.unread_only,
            c.primary,
            cx,
        )
        .px_2p5()
        .py_1()
        .gap_1p5()
        .when(unread_count > 0, |r| r.child(status_dot(6., c.primary)))
        .child(unread_label)
        .on_click(cx.listener(|this, _, _, cx| {
            this.my_games.unread_only = !this.my_games.unread_only;
            this.my_games.sync_selection(&this.news_state);
            cx.notify();
        }));

        let mark_all_btn = (unread_count > 0).then(|| {
            cap_icon_btn(
                "news-mark-all-read",
                Size::Small,
                IconName::CircleCheck,
                t("manage.news.mark_all_read"),
                cx.listener(|this, _, _, cx| this.mark_all_read(cx)),
            )
        });

        let left = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(scope_button)
            .child(kind_tabs)
            .child(unread_pill)
            .children(mark_all_btn);

        row_between()
            .debug_selector(|| "news-my-games-toolbar".into())
            .flex_wrap()
            .gap_2()
            .child(left)
            .children(
                self.embedded
                    .then(|| self.render_trailing_controls(window, cx)),
            )
            .into_any_element()
    }
}
