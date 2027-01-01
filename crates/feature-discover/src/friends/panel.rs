//! One scrollable roster on both the desktop and Big Screen.
use super::{
    FriendsDialog, FriendsSource as Source, Load, ROW_REMS,
    activity::{Key, Presence},
    groups::summary,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    ScrollStrategy, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems, size,
};
use irori_ui::components::{CapsuleTab, CapsuleTabs, PageHeader, icon_capsule};
use irori_ui::focus_zones::{ZoneSlot, register_zone};
use irori_ui::i18n::t;
use std::ops::Range;
use std::rc::Rc;

impl FriendsDialog {
    /// Match the breakpoint for the activity rail. A conversation can use
    /// this column even if nobody has shared an in-game presence.
    pub(super) fn has_side_column(&self, window: &Window) -> bool {
        self.page && irori_ui::style::visible_size(window).width / window.rem_size() >= 68.
    }

    fn render_rows(
        &self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        range
            .filter_map(|i| {
                let row = self.activity.rows.get(i)?;
                let chatting = matches!(&row.key, Key::Steam(id)
                    if self.chat.as_ref().is_some_and(|chat| chat.friend == *id));
                let selected = !self.filter_focus
                    && i == self.activity.selected
                    && (!self.page || self.focus.is_focused(window));
                let body = match &row.key {
                    Key::Group(source) => {
                        return Some(self.group_view(
                            *source,
                            self.activity.group(row)?,
                            selected,
                            cx,
                        ));
                    }
                    Key::Offline(source) => {
                        let group = self.activity.offline_group(row)?;
                        self.offline_view(*source, group, cx)
                    }
                    Key::Steam(_) => {
                        let Load::Ready(data) = &self.steam_friends else {
                            return None;
                        };
                        self.render_steam_row(data.list.get(row.index)?, row.pinned, window, cx)
                    }
                    Key::Xbox(_) => {
                        let Load::Ready(data) = &self.xbox_friends else {
                            return None;
                        };
                        self.render_xbox_row(data.list.get(row.index)?, row.pinned, window, cx)
                    }
                    Key::Battle(_) => {
                        let Load::Ready(data) = &self.battlenet_friends else {
                            return None;
                        };
                        self.render_battlenet_row(data.list.get(row.index)?, row.pinned, window, cx)
                    }
                };
                let body = self.with_pin(row, body, cx);
                let theme = cx.theme();
                let hover = theme.foreground.opacity(0.055);
                Some(
                    div()
                        .id(("friends-slot", i))
                        .w_full()
                        .min_w_0()
                        .rounded(theme.radius)
                        .when(chatting, |d| d.border_l_2().border_color(theme.primary))
                        .when_else(
                            selected,
                            |d| {
                                d.bg(theme.primary.opacity(0.13))
                                    .border_1()
                                    .border_color(theme.primary)
                            },
                            |d| {
                                d.when(chatting, |d| d.bg(theme.primary.opacity(0.10)))
                                    .hover(move |s| s.bg(hover))
                            },
                        )
                        .child(body)
                        .into_any_element(),
                )
            })
            .collect()
    }

    pub(super) fn show_info(&mut self, show: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.social.open = false;
        self.info = show;
        self.focus.focus(window, cx);
        if !show {
            self.scroll
                .scroll_to_item(self.activity.selected, ScrollStrategy::Center);
        }
        cx.notify();
    }

    pub(super) fn rail_width(window: &Window) -> f32 {
        // Account for the shell sidebar and page gutters. Keep the list and
        // its actions stable when a conversation replaces game activity.
        let width = irori_ui::style::visible_size(window).width / window.rem_size();
        ((width - 17.) * 0.40).clamp(20., 32.)
    }

    fn utilities(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = !self.refreshing.is_empty();
        let (fold_icon, fold_label) = if self.activity.any_open() {
            (IconName::ChevronsUp, t("manage.mod_store.picker.collapse"))
        } else {
            (IconName::ChevronsDown, t("manage.mod_store.picker.expand"))
        };
        let tools = h_flex().items_center().gap_1().flex_shrink_0();
        tools
            .when(
                self.page && self.owners.steam.is_some() && !self.owners.offline,
                |d| {
                    d.child(
                        Button::new("friends-social")
                            .debug_selector(|| "friends-social".into())
                            .ghost()
                            .rounded_full()
                            .icon(IconName::Settings)
                            .tooltip(t("manage.friends.social.title"))
                            .accessibility_label(t("manage.friends.social.title"))
                            .on_click(cx.listener(|v, _, w, cx| v.toggle_social(w, cx))),
                    )
                },
            )
            .when(self.page && super::floating::available(cx), |d| {
                d.child(super::floating::toggle_button(cx))
            })
            .when(self.filters_available(), |d| {
                d.child(
                    Button::new("friends-fold-all")
                        .ghost()
                        .rounded_full()
                        .icon(fold_icon)
                        .tooltip(fold_label.clone())
                        .accessibility_label(fold_label)
                        .disabled(self.activity.rows.is_empty())
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.toggle_all(cx);
                            this.focus.focus(w, cx);
                        })),
                )
                .child(
                    Button::new("friends-refresh")
                        .ghost()
                        .rounded_full()
                        .icon(IconName::RefreshCw)
                        .tooltip(t("manage.friends.refresh"))
                        .accessibility_label(t("manage.friends.refresh"))
                        .loading(busy)
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.reload_visible(true, cx))),
                )
            })
            .child(
                Button::new("friends-other")
                    .ghost()
                    .rounded_full()
                    .icon(IconName::Info)
                    .tooltip(t("manage.friends.other.tab"))
                    .accessibility_label(t("manage.friends.other.tab"))
                    .on_click(cx.listener(|this, _, w, cx| this.show_info(true, w, cx))),
            )
            .into_any_element()
    }

    fn toolbar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let tools = h_flex()
            .debug_selector(|| "friends-toolbar".into())
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .flex_wrap()
            .flex_shrink_0();
        if !self.filters_available() {
            return tools
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .when(self.owners.offline, |d| {
                            d.child(Icon::new(IconName::WifiOff).small())
                        })
                        .child(if self.owners.offline {
                            t("manage.friends.offline")
                        } else {
                            t("manage.friends.connect")
                        }),
                )
                .when(self.page, |d| {
                    d.child(
                        Button::new("friends-accounts")
                            .outline()
                            .rounded_full()
                            .label(t("manage.found.stores.title"))
                            .on_click(|_, _, cx| irori_ui::navigate(irori_ui::Route::Stores, cx)),
                    )
                })
                .when(!self.page, |d| d.child(self.utilities(cx)))
                .into_any_element();
        }
        let filters = CapsuleTabs::new("friends-presence")
            .selected_index(self.filter as usize)
            .child(CapsuleTab::new(t("manage.friends.all")))
            .child(CapsuleTab::new(t("manage.friends.online")).debug_selector("friends-online"))
            .child(CapsuleTab::new(t("ui.status.playing")).debug_selector("friends-playing"))
            .on_click(cx.listener(|this, ix: &usize, w, cx| {
                if let Some(&value) = Presence::OPTIONS.get(*ix) {
                    this.filter_focus = false;
                    this.set_filter(value, cx);
                    this.focus.focus(w, cx);
                }
            }));
        tools
            .child(div().min_w(rems(9.)).flex_1().child(icon_capsule(
                &self.search,
                IconName::Search,
                false,
                true,
                window,
                cx,
            )))
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .rounded_full()
                            .border_1()
                            .border_color(if self.filter_focus {
                                cx.theme().primary
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .child(filters),
                    )
                    .when(!self.page, |d| d.child(self.utilities(cx))),
            )
            .into_any_element()
    }

    fn heading(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let header = PageHeader::new(t("manage.friends.title"));
        if self.info || (self.chat.is_some() && !self.has_side_column(window)) {
            return header.into_any_element();
        }
        let theme = cx.theme();
        let count = h_flex()
            .items_center()
            .gap_2()
            .text_sm()
            .mr_2()
            .rounded_full()
            .bg(if self.activity.online > 0 {
                theme.success.opacity(0.09)
            } else {
                theme.secondary
            })
            .px_3()
            .py_1()
            .text_color(theme.foreground)
            .when(self.activity.online > 0, |d| {
                d.child(div().size_2().rounded_full().bg(theme.success))
            })
            .child(summary(self.activity.online, self.activity.total));
        header
            .when(self.activity.total > 0, |h| h.action(count))
            .action(self.utilities(cx))
            .into_any_element()
    }

    pub(super) fn row_height(&self) -> f32 {
        if self.mini {
            return super::mini::CONTACT_HEIGHT;
        }
        if self.compact_rows { 2.8 } else { ROW_REMS }
    }

    pub(super) fn list(
        &mut self,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.activity.rows.is_empty() {
            let filtered = self.filtering(cx);
            let label = if self.filter == Presence::Playing
                && self.search.read(cx).value().trim().is_empty()
            {
                t("manage.friends.no_players")
            } else if filtered {
                t("manage.deals.search_empty")
            } else {
                t("manage.friends.none")
            };
            return v_flex()
                .w_full()
                .py_4()
                .gap_2()
                .items_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(
                    Icon::new(if filtered {
                        IconName::Search
                    } else {
                        IconName::Users
                    })
                    .size(rems(1.5)),
                )
                .child(label)
                .when(filtered, |d| {
                    d.child(
                        Button::new("friends-reset")
                            .debug_selector(|| "friends-reset".into())
                            .outline()
                            .rounded_full()
                            .icon(IconName::X)
                            .label(t("manage.news.clear_filters"))
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.chosen_title = None;
                                this.search
                                    .update(cx, |input, cx| input.replace_all("", w, cx));
                                this.filter_focus = false;
                                this.set_filter(Presence::All, cx);
                                this.focus.focus(w, cx);
                            })),
                    )
                })
                .into_any_element();
        }
        let rem = window.rem_size();
        // Keep the last store within reach on shorter screens. The row
        // renderer and the virtual list must use exactly the same height.
        let compact = height < 36.;
        if self.sizes.is_empty() || self.sized_for != rem || self.compact_rows != compact {
            self.compact_rows = compact;
            self.sizes = Rc::new(
                self.activity
                    .rows
                    .iter()
                    .map(|row| {
                        let h = self
                            .activity
                            .group(row)
                            .map_or(self.row_height(), |g| self.group_height(g));
                        size(px(0.), rem * h)
                    })
                    .collect(),
            );
            self.sized_for = rem;
        }
        // A resizable mini window fills the gap between its header and footer.
        // The full-size surfaces start on a whole-row boundary.
        let list_height = if self.mini {
            height
        } else {
            let mut used = 0.;
            for item in self.sizes.iter() {
                let end = used + item.height / rem;
                if end > height + 0.001 {
                    if used < height * 0.75 {
                        used = height;
                    }
                    break;
                }
                used = end;
            }
            used
        };
        div()
            .relative()
            .w_full()
            .h(rems(list_height))
            .child(
                v_virtual_list(
                    cx.entity(),
                    "friends-list",
                    self.sizes.clone(),
                    |this, range, window, cx| {
                        if this.mini {
                            this.mini_rows(range, window, cx)
                        } else {
                            this.render_rows(range, window, cx)
                        }
                    },
                )
                .track_scroll(&self.scroll)
                .h(rems(list_height))
                .w_full(),
            )
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::vertical(&self.scroll)
                        .id("friends-scrollbar")
                        .viewport_from_layout(),
                ),
            )
            .into_any_element()
    }

    fn content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.social.open {
            return self.social_panel(cx);
        }
        if self.activity.games.is_empty() {
            self.artwork = Default::default();
        }
        let size = irori_ui::style::visible_size(window);
        let available = size.height / window.rem_size();
        let compact = size.width / window.rem_size() < 36.;
        let wide = self.has_side_column(window);
        if self.chat.is_some() && !wide && !self.info {
            return self.chat_view((available - 18.).clamp(ROW_REMS, 28.), window, cx);
        }
        let body = v_flex().w_full().min_w_0().gap_2();
        if self.info {
            return body
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .when(self.tab != Source::Other, |d| {
                            d.child(
                                Button::new("friends-info-back")
                                    .ghost()
                                    .rounded_full()
                                    .icon(IconName::ArrowLeft)
                                    .tooltip(t("ui.controller_hint.back"))
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.show_info(false, w, cx)),
                                    ),
                            )
                        })
                        .child(div().font_semibold().child(t("manage.friends.other.tab"))),
                )
                .child(
                    div()
                        .id("friends-explanations")
                        .overflow_y_scroll()
                        .max_h(rems((available - 16.).max(6.)))
                        .child(self.render_other_sources(cx)),
                )
                .into_any_element();
        }
        let reserve = if self.page {
            10.75
        } else if self.hub {
            15.0
        } else {
            12.0
        };
        let height = (available - reserve - if compact { 3. } else { 0. })
            .clamp(ROW_REMS, if self.page { 80. } else { 34. });
        let roster = v_flex()
            .min_w_0()
            .gap_2()
            .child(self.toolbar(window, cx))
            .child(self.list(height, window, cx));
        if wide && (self.chat.is_some() || !self.activity.games.is_empty()) {
            let rail = if self.chat.is_some() {
                self.chat_view(height + 3., window, cx)
            } else {
                self.playing_pane(height + 3., window, cx)
            };
            return h_flex()
                .w_full()
                .min_w_0()
                .gap_5()
                .items_start()
                .child(roster.flex_1())
                .child(rail)
                .into_any_element();
        }
        roster.w_full().into_any_element()
    }
}

impl Render for FriendsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            self.search.update(cx, |s, cx| {
                s.set_placeholder(t("manage.friends.search"), window, cx)
            });
        }
        if self.page {
            register_zone(ZoneSlot::Content, &self.focus, window, cx);
        }
        let mut panel = v_flex()
            .image_cache(self.images.clone())
            .id("friends-hub")
            .debug_selector(|| "friends-hub".into())
            .track_focus(&self.focus)
            .w_full()
            .min_w_0()
            .gap_3()
            .when(self.page, |d| {
                d.size_full().overflow_y_scroll().items_center().p_4()
            });
        if self.mini || self.detached {
            window.set_rem_size(cx.theme().font_size / irori_ui::theme::DESKTOP_INTERFACE_SCALE);
            let content = if self.chat.is_some() {
                self.mini_conversation(window, cx)
            } else if self.detached {
                let view = cx.weak_entity();
                window.defer(cx, move |w, cx| {
                    if view.upgrade().is_none_or(|v| v.read(cx).chat.is_none()) {
                        w.remove_window();
                    }
                });
                div().into_any_element()
            } else {
                self.mini_panel(window, cx)
            };
            return self.bind_controls(panel.size_full().overflow_hidden().child(content), cx);
        }
        let mut inner = v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .flex_shrink_0()
            .when(self.page, |d| {
                d.max_w(rems(
                    if !self.info
                        && self.has_side_column(window)
                        && (!self.activity.games.is_empty() || self.chat.is_some())
                    {
                        80.
                    } else {
                        56.
                    },
                ))
                .child(self.heading(window, cx))
            });
        if let Some(osk) = self.keyboard.as_deref() {
            inner = inner.child(self.keyboard_view(osk, window, cx));
        } else {
            inner = inner
                .child(self.content(window, cx))
                .when(!self.page && self.hub, |d| d.child(self.hints(cx)));
        }
        panel = panel.child(inner);
        self.bind_controls(panel, cx)
    }
}
