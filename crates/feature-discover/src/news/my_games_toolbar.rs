//! Inbox controls and consolidated `Filter` popover for
//! `Stores -> News -> Updates` (`My games`).

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{Icon, Side, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::{GameId, Runner};
use irori_services::CategoryRef;
use irori_services_discover::DiscoverServiceExt as _;
use irori_services_discover::{NewsKind, NewsScope};
use irori_ui::categories::{CategoryEntry, entries as category_entries};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;

use super::NewsSection;
use super::widgets::{dropdown_btn, icon_btn, menu_item};
use crate::common::{
    backend_op, capsule_input, row_between, segmented_pill, segmented_track, tonal_pill_surface,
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
        let (hide_promos, current_store) = (
            self.my_games.hide_promos,
            self.my_games.store_filter.clone(),
        );
        let mut stores: Vec<Runner> = self
            .my_games
            .snapshot
            .entries
            .iter()
            .map(|e| e.store.clone())
            .collect();
        stores.sort_by(|a, b| a.store_name().cmp(b.store_name()));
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

        let has_store_filter = stores.len() > 1 || current_store.is_some();
        let mut actions = vec![t("manage.news.filter.hide_promos")];
        if has_store_filter {
            actions.push(t("manage.news.filter.store_header"));
        }
        if !muted_games.is_empty() {
            actions.push(t("manage.news.muted_header"));
        }
        let view = cx.entity().downgrade();
        super::widgets::active_control(
            dropdown_btn("news-more-menu", IconName::SlidersHorizontal, label),
            active_count > 0,
            cx,
        )
        .debug_selector(|| "news-more-menu".into())
        .tooltip(actions.join(" · "))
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

            if has_store_filter {
                menu = menu.separator().label(t("manage.news.filter.store_header"));
                let store_items = std::iter::once((None, t("manage.news.filter.all_stores")))
                    .chain(stores.iter().map(|s| {
                        (
                            Some(s.clone()),
                            SharedString::from(s.store_name().to_string()),
                        )
                    }));
                for (target, item_label) in store_items {
                    menu = menu.item(menu_item(
                        item_label,
                        None,
                        Some(current_store == target),
                        &view,
                        move |this, _, cx| {
                            if this.my_games.store_filter != target {
                                this.my_games.store_filter = target.clone();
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

            menu
        })
        .into_any_element()
    }

    fn scope_button(&self, cx: &mut Context<Self>) -> AnyElement {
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
            NewsScope::All => (IconName::Gamepad2, t("manage.mod_store.all_games")),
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
            scope_name.clone()
        };

        let view = cx.entity().downgrade();
        let scope_button = dropdown_btn("news-scope-dropdown", scope_icon, scope_name.clone())
            .accessibility_label(scope_label.clone())
            .tooltip(scope_label)
            .when(total > 0, |b| {
                b.child(super::widgets::count_badge(total, true, cx))
            })
            .max_w(rems(14.))
            .min_w_0()
            .debug_selector(|| "news-scope-dropdown".into())
            .dropdown_menu(move |mut menu, window, _| {
                menu = menu.min_w(window.rem_size() * 12.).scrollable(true);
                let add = |label: SharedString, icon, target: NewsScope| {
                    let checked = scope == target;
                    let view = view.clone();
                    gpui_kit::component::menu::PopupMenuItem::element(move |_, cx| {
                        let c = UiColors::of(cx);
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .px_2()
                            .py_1p5()
                            .rounded_md()
                            .when(checked, |r| {
                                r.bg(c.primary.opacity(0.13)).font_semibold().text_color(
                                    irori_ui::style::legible(
                                        c.primary,
                                        &[c.bg, c.secondary],
                                        irori_ui::style::TEXT_CONTRAST,
                                        cx,
                                    ),
                                )
                            })
                            .child(Icon::new(icon).small())
                            .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                    })
                    .checked(checked)
                    .on_click(move |_, w, cx| {
                        if !checked
                            && let Err(error) =
                                view.update(cx, |this, cx| this.set_scope(target.clone(), w, cx))
                        {
                            tracing::debug!("News closed: {error}");
                        }
                    })
                };
                menu = menu.check_side(Side::Right).item(add(
                    t("manage.news.scope.installed"),
                    IconName::HardDrive,
                    NewsScope::Installed,
                ));
                menu = menu.item(add(
                    t("manage.mod_store.all_games"),
                    IconName::Gamepad2,
                    NewsScope::All,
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

        scope_button.into_any_element()
    }

    pub(super) fn render_my_games_toolbar(
        &self,
        unread_count: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scope_button = self.scope_button(cx);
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
                c.primary,
                t("manage.news.filter.all"),
            ),
            (
                Some(NewsKind::PatchNotes),
                "news-kind-patches",
                c.success,
                t("manage.news.filter.patches"),
            ),
            (
                Some(NewsKind::News),
                "news-kind-news",
                c.info,
                t("manage.news.filter.news"),
            ),
        ];
        let kind_tabs = segmented_track(cx)
            .id("news-kind-tabs")
            .min_w_0()
            .flex_wrap()
            .children(kind_options.into_iter().map(|(target, id, tone, label)| {
                segmented_pill(id, active_kind == target, tone, cx)
                    .keyboard_focusable(cx)
                    .px_2()
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.my_games.kind_filter != target {
                            this.my_games.kind_filter = target;
                            this.my_games.sync_selection(&this.news_state);
                            cx.notify();
                        }
                    }))
            }));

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
        .keyboard_focusable(cx)
        .debug_selector(|| "news-unread-toggle".into())
        .px_2()
        .py_1()
        .gap_1p5()
        .child(unread_label)
        .on_click(cx.listener(|this, _, _, cx| {
            this.my_games.reading_unread = None;
            this.my_games.unread_only = !this.my_games.unread_only;
            this.my_games.sync_selection(&this.news_state);
            cx.notify();
        }));

        let mark_all_btn = (unread_count > 0).then(|| {
            icon_btn(
                "news-mark-all-read",
                IconName::CircleCheck,
                t("manage.news.mark_all_read"),
            )
            .debug_selector(|| "news-mark-all-read".into())
            .on_click(cx.listener(|this, _, window, cx| this.mark_matching_read(window, cx)))
        });
        let title = row_between()
            .gap_1()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_lg()
                    .font_bold()
                    .child(t("manage.updates.section.games")),
            )
            .child(
                h_flex()
                    .gap_1()
                    .children(mark_all_btn)
                    .child(self.refresh_button(cx)),
            );
        let search = capsule_input(
            &self.search,
            Some(
                Icon::new(IconName::Search)
                    .small()
                    .text_color(c.muted)
                    .into_any_element(),
            ),
            true,
            true,
            window,
            cx,
        );
        v_flex()
            .debug_selector(|| "news-my-games-toolbar".into())
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .p_1()
            .child(title)
            .child(search)
            .child(
                row_between()
                    .gap_1()
                    .flex_wrap()
                    .child(scope_button)
                    .child(self.render_my_games_filter_btn(cx)),
            )
            .child(
                row_between()
                    .gap_1()
                    .flex_wrap()
                    .child(kind_tabs)
                    .child(unread_pill),
            )
            .into_any_element()
    }
}

impl NewsSection {
    fn mark_matching_read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::button::Button;
        use irori_ui::toast::Toast;
        let batch: Vec<_> = self
            .my_games
            .cached_filtered
            .iter()
            .filter_map(|&i| self.my_games.snapshot.entries.get(i))
            .filter(|entry| {
                self.news_state
                    .is_update_unread(entry.item.date, &entry.item.gid)
            })
            .map(|entry| (entry.item.gid.clone(), entry.item.date))
            .collect();
        if batch.is_empty() {
            return;
        }
        let previous_unread = self.my_games.unread_only;
        self.my_games.unread_only = false;
        self.my_games.reading_unread = None;
        self.apply_matching_read(batch.clone(), true, cx);
        let weak = cx.entity().downgrade();
        Toast::info(t("manage.news.marked_read"))
            .action(move |_, _, cx| {
                let (weak, posts, note) = (weak.clone(), batch.clone(), cx.entity().downgrade());
                Button::new("news-undo-read")
                    .small()
                    .outline()
                    .label(t("manage.news.undo"))
                    .debug_selector(|| "news-undo-read".into())
                    .on_click(move |_, window, cx| {
                        if weak
                            .update(cx, |this, cx| {
                                if previous_unread {
                                    this.my_games.unread_only = true;
                                }
                                this.apply_matching_read(posts.clone(), false, cx);
                            })
                            .is_err()
                        {
                            let undo = posts.clone();
                            backend_op(cx, move |b| b.set_matching_updates_read(&undo, false));
                        }
                        if let Some(note) = note.upgrade() {
                            note.update(cx, |n, cx| n.dismiss(window, cx));
                        }
                    })
            })
            .push(window, cx);
    }

    fn apply_matching_read(
        &mut self,
        posts: Vec<(String, u64)>,
        read: bool,
        cx: &mut Context<Self>,
    ) {
        self.news_state.set_matching_read(&posts, read);
        self.my_games.sync_selection(&self.news_state);
        backend_op(cx, move |b| b.set_matching_updates_read(&posts, read));
        cx.notify();
    }
}
