//! Single-row toolbar and consolidated `Filter` popover for
//! `Stores -> News -> Updates` (`My games`).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Side, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use irori_core::{GameId, Runner};
use irori_services::{CategoryRef, NewsKind, NewsScope};
use irori_ui::categories::{CategoryEntry, entries as category_entries};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hover_wash};

use super::{NewsSection, set_news_shown};
use crate::common::{backend_op, segmented_pill, segmented_track};

impl NewsSection {
    fn muted_news_games(cx: &gpui_kit::App) -> Vec<(GameId, String)> {
        let lib = models(cx).library.read(cx);
        lib.user
            .news_muted
            .iter()
            .filter_map(|key| {
                let (r, app) = key.split_once(':')?;
                let runner = Runner::from_id(r)?;
                let id = GameId::new(runner, app);
                let title = lib
                    .snapshot
                    .get(&id)
                    .map(|g| g.title.clone())
                    .unwrap_or_else(|| app.to_string());
                Some((id, title))
            })
            .collect()
    }

    pub(super) fn render_my_games_filter_btn(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted_games = Self::muted_news_games(cx);
        let hide_promos = self.my_games.hide_promos;
        let current_store = self.my_games.store_filter;

        let mut stores: Vec<Runner> = Vec::new();
        for entry in &self.my_games.snapshot.entries {
            if !stores.contains(&entry.store) {
                stores.push(entry.store);
            }
        }
        stores.sort_by_key(|r| r.store_name());

        let active_count = usize::from(hide_promos) + usize::from(current_store.is_some());
        let label: SharedString = if active_count > 0 {
            t_args(
                "manage.news.filter_active_count",
                &[("count", &active_count.to_string())],
            )
        } else {
            t("manage.news.filter_button")
        };

        let view_more = cx.entity().downgrade();
        Button::new("news-more-menu")
            .small()
            .outline()
            .rounded_full()
            .icon(IconName::SlidersHorizontal)
            .dropdown_caret(true)
            .label(label)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.check_side(Side::Right);
                let v_promos = view_more.clone();
                menu = menu.item(
                    PopupMenuItem::new(t("manage.news.filter.hide_promos"))
                        .checked(hide_promos)
                        .on_click(move |_, _, cx| {
                            let next = !hide_promos;
                            let _ = v_promos.update(cx, |this, cx| {
                                if this.my_games.hide_promos != next {
                                    this.my_games.hide_promos = next;
                                    this.my_games.sync_selection(&this.news_state);
                                    backend_op(cx, move |b| {
                                        b.settings.update_app(|s| s.news_hide_promos = next);
                                    });
                                    cx.notify();
                                }
                            });
                        }),
                );

                if stores.len() > 1 || current_store.is_some() {
                    menu = menu.separator().label(t("manage.news.filter.store_header"));
                    let v_all = view_more.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t("manage.news.filter.all_stores"))
                            .checked(current_store.is_none())
                            .on_click(move |_, _, cx| {
                                let _ = v_all.update(cx, |this, cx| {
                                    if this.my_games.store_filter.is_some() {
                                        this.my_games.store_filter = None;
                                        this.my_games.sync_selection(&this.news_state);
                                        cx.notify();
                                    }
                                });
                            }),
                    );
                    for store in &stores {
                        let target = *store;
                        let v_st = view_more.clone();
                        menu = menu.item(
                            PopupMenuItem::new(target.store_name())
                                .checked(current_store == Some(target))
                                .on_click(move |_, _, cx| {
                                    let _ = v_st.update(cx, |this, cx| {
                                        if this.my_games.store_filter != Some(target) {
                                            this.my_games.store_filter = Some(target);
                                            this.my_games.sync_selection(&this.news_state);
                                            cx.notify();
                                        }
                                    });
                                }),
                        );
                    }
                }

                if !muted_games.is_empty() {
                    menu = menu.separator().label(t("manage.news.muted_header"));
                    for (id, title) in &muted_games {
                        let id_copy = id.clone();
                        let v_unmute = view_more.clone();
                        let label = t_args("manage.news.unmute_game", &[("game", title.as_str())]);
                        menu = menu.item(PopupMenuItem::new(label).icon(IconName::Eye).on_click(
                            move |_, window, cx| {
                                let id_inner = id_copy.clone();
                                backend_op(cx, move |b| b.mute_news(&id_inner, false));
                                let _ = v_unmute
                                    .update(cx, |this, cx| this.reload_cached_my_games(window, cx));
                            },
                        ));
                    }
                }

                menu = menu.separator().item(
                    PopupMenuItem::new(t("manage.news.hide_tab"))
                        .icon(IconName::EyeOff)
                        .on_click(move |_, window, cx| {
                            set_news_shown(false, window, cx);
                        }),
                );
                menu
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
        let (scope_icon, scope_name): (IconName, SharedString) = match &scope {
            NewsScope::Installed => (IconName::HardDrive, t("manage.news.scope.installed")),
            NewsScope::Favorites => (IconName::Heart, t("manage.news.scope.favorites")),
            NewsScope::Collection(cat) => (
                IconName::Folder,
                collections
                    .iter()
                    .find(|c| &c.category == cat)
                    .map(|c| SharedString::from(c.name.clone()))
                    .unwrap_or_else(|| match cat {
                        CategoryRef::Manual(name) => SharedString::from(name.clone()),
                        CategoryRef::Smart(id) => SharedString::from(id.clone()),
                    }),
            ),
        };
        let total_games = self.my_games.snapshot.total_games;
        let scope_button_label: SharedString = if total_games > 0 {
            format!("{scope_name} ({total_games})").into()
        } else {
            scope_name
        };

        let view = cx.entity().downgrade();
        let scope_menu_scope = scope.clone();
        let scope_button = Button::new("news-scope-dropdown")
            .small()
            .outline()
            .rounded_full()
            .icon(scope_icon)
            .dropdown_caret(true)
            .label(scope_button_label)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.check_side(Side::Right);
                let v_inst = view.clone();
                menu = menu.item(
                    PopupMenuItem::new(t("manage.news.scope.installed"))
                        .icon(IconName::HardDrive)
                        .checked(scope_menu_scope == NewsScope::Installed)
                        .on_click(move |_, window, cx| {
                            let _ = v_inst.update(cx, |this, cx| {
                                this.set_scope(NewsScope::Installed, window, cx)
                            });
                        }),
                );
                if has_favorites || scope_menu_scope == NewsScope::Favorites {
                    let v_fav = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t("manage.news.scope.favorites"))
                            .icon(IconName::Heart)
                            .checked(scope_menu_scope == NewsScope::Favorites)
                            .on_click(move |_, window, cx| {
                                let _ = v_fav.update(cx, |this, cx| {
                                    this.set_scope(NewsScope::Favorites, window, cx)
                                });
                            }),
                    );
                }
                if !collections.is_empty() {
                    menu = menu.separator().label(t("manage.news.scope.collections"));
                    for col in &collections {
                        let cat = col.category.clone();
                        let checked =
                            matches!(&scope_menu_scope, NewsScope::Collection(c) if c == &cat);
                        let v_col = view.clone();
                        let label = format!("{} ({})", col.name, col.count);
                        menu = menu.item(
                            PopupMenuItem::new(label)
                                .icon(IconName::Folder)
                                .checked(checked)
                                .on_click(move |_, window, cx| {
                                    let target = NewsScope::Collection(cat.clone());
                                    let _ = v_col
                                        .update(cx, |this, cx| this.set_scope(target, window, cx));
                                }),
                        );
                    }
                }
                menu
            });

        let theme = cx.theme();
        let primary = theme.primary;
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
                primary,
                t("manage.news.filter.all"),
            ),
            (
                Some(NewsKind::PatchNotes),
                "news-kind-patches",
                Some(IconName::Wrench),
                theme.success,
                t("manage.news.filter.patches"),
            ),
            (
                Some(NewsKind::News),
                "news-kind-news",
                Some(IconName::Newspaper),
                theme.info,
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

        let unread_active = self.my_games.unread_only;
        let unread_fg = if unread_active {
            legible(
                primary,
                &[theme.background, theme.secondary],
                TEXT_CONTRAST,
                cx,
            )
        } else {
            theme.foreground
        };
        let unread_bg = if unread_active {
            primary.opacity(0.15)
        } else {
            theme.secondary.opacity(0.55)
        };
        let unread_border = if unread_active {
            primary.opacity(0.55)
        } else {
            hairline_color(cx)
        };
        let hover_bg = hover_wash(cx);
        let unread_label: SharedString = if unread_count > 0 {
            t_args(
                "manage.news.unread_count",
                &[("count", &unread_count.to_string())],
            )
        } else {
            t("manage.news.unread")
        };
        let unread_pill = h_flex()
            .id("news-unread-toggle")
            .keyboard_focusable(cx)
            .cursor_pointer()
            .items_center()
            .gap_1p5()
            .px_2p5()
            .py_1()
            .rounded_full()
            .bg(unread_bg)
            .border_1()
            .border_color(unread_border)
            .text_xs()
            .font_medium()
            .text_color(unread_fg)
            .when(!unread_active, |el| el.hover(move |s| s.bg(hover_bg)))
            .when(unread_count > 0, |r| {
                r.child(
                    div()
                        .w(px(6.))
                        .h(px(6.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(primary),
                )
            })
            .child(unread_label)
            .on_click(cx.listener(|this, _, _, cx| {
                this.my_games.unread_only = !this.my_games.unread_only;
                this.my_games.sync_selection(&this.news_state);
                cx.notify();
            }));

        let mark_all_btn = (unread_count > 0).then(|| {
            Button::new("news-mark-all-read")
                .small()
                .ghost()
                .rounded_full()
                .icon(IconName::CircleCheck)
                .tooltip(t("manage.news.mark_all_read"))
                .accessibility_label(t("manage.news.mark_all_read"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.mark_all_read(cx);
                }))
        });

        let trailing = self
            .embedded
            .then(|| self.render_trailing_controls(window, cx));

        h_flex()
            .debug_selector(|| "news-my-games-toolbar".into())
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(scope_button)
                    .child(kind_tabs)
                    .child(unread_pill)
                    .children(mark_all_btn),
            )
            .children(trailing)
            .into_any_element()
    }
}
