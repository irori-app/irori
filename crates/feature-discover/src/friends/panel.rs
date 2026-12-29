//! The same activity list renders as a desktop page and a bounded modal.
use super::{FriendsDialog, FriendsSource as Source, Load, ROW_REMS, activity::Key};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    spinner::Spinner,
    tab::{Tab, TabBar},
    v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems, size,
};
use irori_ui::components::PageHeader;
use irori_ui::focus_zones::{ZoneSlot, register_zone};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::steam::FriendLink;
use std::ops::Range;
use std::rc::Rc;

impl Source {
    fn label(self) -> SharedString {
        match self {
            Self::All => t("manage.friends.all"),
            Self::Steam => "Steam".into(),
            Self::Xbox => "Xbox".into(),
            Self::BattleNet => "Battle.net".into(),
            Self::Other => t("manage.friends.other.tab"),
        }
    }
}

impl FriendsDialog {
    fn render_rows(
        &self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        range
            .filter_map(|i| {
                let row = self.activity.rows.get(i)?;
                let body = match &row.key {
                    Key::Steam(_) => {
                        let Load::Ready(data) = &self.steam_friends else {
                            return None;
                        };
                        self.render_steam_row(data.list.get(row.index)?, window, cx)
                    }
                    Key::Xbox(_) => {
                        let Load::Ready(data) = &self.xbox_friends else {
                            return None;
                        };
                        self.render_xbox_row(data.list.get(row.index)?, window, cx)
                    }
                    Key::Battle(_) => {
                        let Load::Ready(data) = &self.battlenet_friends else {
                            return None;
                        };
                        self.render_battlenet_row(data.list.get(row.index)?, window, cx)
                    }
                };
                let selected =
                    i == self.activity.selected && (!self.page || self.focus.is_focused(window));
                let theme = cx.theme();
                Some(
                    h_flex()
                        .w_full()
                        .items_center()
                        .rounded(theme.radius)
                        .when(selected, |d| {
                            d.bg(theme.primary.opacity(0.13))
                                .border_1()
                                .border_color(theme.primary)
                        })
                        .when(self.tab == Source::All, |d| {
                            d.child(
                                div()
                                    .pl_2()
                                    .w(rems(5.75))
                                    .flex_shrink_0()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(theme.muted_foreground)
                                    .child(row.key.network()),
                            )
                        })
                        .child(div().flex_1().min_w_0().child(body))
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn tabs_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let selected = self
            .tabs
            .iter()
            .position(|s| *s == self.tab)
            .unwrap_or_default();
        TabBar::new("friends-sources")
            .segmented()
            .small()
            .selected_index(selected)
            .children(self.tabs.iter().map(|t| Tab::new().label(t.label())))
            .on_click(cx.listener(|this, ix: &usize, window, cx| {
                if let Some(tab) = this.tabs.get(*ix).copied() {
                    this.select(tab, cx);
                    this.focus.focus(window, cx);
                }
            }))
            .into_any_element()
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.tab;
        let busy =
            self.refreshing.contains(&tab) || (tab == Source::All && !self.refreshing.is_empty());
        h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.search).cleanable(true)),
            )
            .child(
                Button::new("friends-online")
                    .outline()
                    .selected(self.online)
                    .label(t("manage.friends.online"))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_online(cx))),
            )
            .child(
                Button::new("friends-refresh")
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .tooltip(t("manage.friends.refresh"))
                    .loading(busy)
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.reload(tab, true, cx))),
            )
            .when(tab == Source::Steam, |el| {
                el.child(
                    Button::new("friends-open-steam")
                        .outline()
                        .icon(IconName::Users)
                        .tooltip(t("manage.friends.open_steam"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_steam_link(FriendLink::FriendsList, window, cx)
                        })),
                )
            })
            .into_any_element()
    }

    fn failures(&self) -> Vec<(Source, SharedString)> {
        [
            (Source::Steam, self.steam_friends.failure()),
            (Source::Xbox, self.xbox_friends.failure()),
            (Source::BattleNet, self.battlenet_friends.failure()),
        ]
        .into_iter()
        .filter(|(s, _)| {
            self.tab == *s || (self.tab == Source::All && self.owners.connected().contains(s))
        })
        .filter_map(|(s, v)| Some((s, v?)))
        .collect()
    }

    fn list(&mut self, height: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let count = self.activity.rows.len();
        let row_h = window.rem_size() * ROW_REMS;
        if self.sized_for != (self.tab, count, row_h) {
            self.sizes = Rc::new(vec![size(px(0.), row_h); count]);
            self.sized_for = (self.tab, count, row_h);
        }
        if count == 0 {
            if !self.refreshing.is_empty() {
                return h_flex()
                    .h(rems(4.))
                    .justify_center()
                    .child(Spinner::new())
                    .into_any_element();
            }
            if !self.failures().is_empty() && self.activity.total == 0 {
                return div().into_any_element();
            }
            let label = if self.online || !self.search.read(cx).value().is_empty() {
                t("manage.deals.search_empty")
            } else {
                match self.tab {
                    Source::Xbox => t("manage.friends.xbox.empty"),
                    Source::BattleNet => t("manage.friends.battlenet.empty"),
                    Source::Steam => t("manage.friends.empty"),
                    _ => t("manage.friends.none"),
                }
            };
            return div()
                .py_3()
                .text_color(cx.theme().muted_foreground)
                .child(label)
                .into_any_element();
        }
        div()
            .image_cache(self.images.clone())
            .child(
                v_virtual_list(
                    cx.entity(),
                    "friends-list",
                    self.sizes.clone(),
                    |this, range, window, cx| this.render_rows(range, window, cx),
                )
                .track_scroll(&self.scroll)
                .h(rems(height.min(count as f32 * ROW_REMS)))
                .w_full(),
            )
            .into_any_element()
    }

    fn content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let available = irori_ui::style::visible_size(window).height / window.rem_size();
        let height = (available - if self.page { 17. } else { 18. })
            .clamp(ROW_REMS, if self.page { 60. } else { 28. });
        let muted = cx.theme().muted_foreground;
        if self.chat.is_some() {
            return self.chat_view(height, window, cx);
        }
        let container = v_flex()
            .w_full()
            .gap_2()
            .when(self.tabs.len() > 1, |v| v.child(self.tabs_bar(cx)));
        if self.tab == Source::Other {
            return container
                .child(self.render_other_sources(cx))
                .into_any_element();
        }
        if self.owners.offline {
            return container
                .child(
                    div()
                        .py_3()
                        .text_color(muted)
                        .child(t("manage.friends.offline")),
                )
                .into_any_element();
        }
        if self.tab == Source::All && self.owners.connected().is_empty() {
            return container
                .child(
                    v_flex()
                        .py_4()
                        .gap_3()
                        .items_center()
                        .child(t("manage.friends.connect"))
                        .when(self.page, |v| {
                            v.child(
                                Button::new("friends-accounts")
                                    .primary()
                                    .label(t("manage.found.stores.title"))
                                    .on_click(|_, _, cx| {
                                        irori_ui::navigate(irori_ui::Route::Stores, cx)
                                    }),
                            )
                        }),
                )
                .into_any_element();
        }
        let hint = match self.tab {
            Source::Steam => Some(t("manage.friends.invite_hint")),
            Source::Xbox => Some(t("manage.friends.xbox.hint")),
            Source::BattleNet => Some(t("manage.friends.battlenet.hint")),
            _ => None,
        };
        let failures = self.failures();
        let list_height = (height - failures.len() as f32 * 2.).max(ROW_REMS);
        let list = self.list(list_height, window, cx);
        container
            .child(self.toolbar(cx))
            .when(self.activity.total > 0, |v| {
                v.child(div().text_sm().text_color(muted).child(t_args(
                    "manage.friends.summary",
                    &[
                        ("online", &self.activity.online.to_string()),
                        ("count", &self.activity.total.to_string()),
                    ],
                )))
            })
            .children(failures.into_iter().map(|(source, message)| {
                h_flex()
                    .gap_2()
                    .text_sm()
                    .child(div().font_medium().child(source.label()))
                    .child(div().flex_1().min_w_0().text_color(muted).child(message))
                    .child(
                        Button::new(("friends-retry", source as usize))
                            .small()
                            .ghost()
                            .icon(IconName::RefreshCw)
                            .tooltip(t("manage.friends.refresh"))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.reload(source, true, cx)),
                            ),
                    )
            }))
            .child(list)
            .when_some(hint.filter(|_| self.page && available > 30.), |d, h| {
                d.child(div().text_sm().text_color(muted).child(h))
            })
            .into_any_element()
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
            .id("friends-hub")
            .debug_selector(|| "friends-hub".into())
            .track_focus(&self.focus)
            .w_full()
            .min_w_0()
            .gap_3()
            .when(self.page, |d| {
                d.size_full()
                    .overflow_y_scroll()
                    .p_4()
                    .child(PageHeader::new(t("manage.friends.title")))
            });
        if let Some(osk) = self.keyboard.as_deref() {
            panel = panel.child(self.keyboard_view(osk, window, cx));
        } else {
            panel = panel
                .child(self.content(window, cx))
                .when(!self.page && self.hub, |d| d.child(self.hints(cx)));
        }
        self.bind_controls(panel, cx)
    }
}
