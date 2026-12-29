//! A mini row opens a Steam conversation or offers the real actions supported
//! by the other stores. Friend IDs never come from the display name.
use std::ops::Range;

use super::super::{
    FriendsDialog, FriendsSource as Source, Load,
    actions::copy_tag,
    activity::{Key, Row},
    floating,
    person::{Person, compact_portrait},
};
use super::CONTACT_HEIGHT;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Styled as _, StyledImage as _, Window, div, linear_color_stop,
    linear_gradient, relative, rems,
};
use irori_ui::components::physical_width;
use irori_ui::i18n::t;
use irori_ui::style::{TEXT_CONTRAST, legible};

impl FriendsDialog {
    pub(in crate::friends) fn mini_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let width = physical_width(rems(7.), window);
        let focused = !self.filter_focus && self.focus.is_focused(window);
        range
            .filter_map(|i| {
                let row = self.activity.rows.get(i)?;
                let selected = focused && i == self.activity.selected;
                let person = match (
                    &row.key,
                    &self.steam_friends,
                    &self.xbox_friends,
                    &self.battlenet_friends,
                ) {
                    (Key::Group(source), ..) => {
                        return Some(self.mini_group(
                            *source,
                            self.activity.group(row)?,
                            selected,
                            cx,
                        ));
                    }
                    (Key::Offline(source), ..) => {
                        return Some(self.offline_view(
                            *source,
                            self.activity.offline_group(row)?,
                            cx,
                        ));
                    }
                    (Key::Steam(_), Load::Ready(data), _, _) => {
                        Self::steam_person(data.list.get(row.index)?, row.pinned, cx)
                    }
                    (Key::Xbox(_), _, Load::Ready(data), _) => {
                        Self::xbox_person(data.list.get(row.index)?, row.pinned, cx)
                    }
                    (Key::Battle(_), _, _, Load::Ready(data)) => {
                        Self::battlenet_person(data.list.get(row.index)?, row.pinned, cx)
                    }
                    _ => return None,
                };
                let image = person
                    .game
                    .and_then(|title| self.artwork.thumbnail(title, width, cx));
                Some(self.mini_contact(row, person, image, selected, window, cx))
            })
            .collect()
    }

    fn mini_contact(
        &self,
        row: &Row,
        person: Person<'_>,
        image: Option<gpui_kit::Img>,
        selected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let face = compact_portrait(
            &person.name,
            person.avatar,
            Some(person.color),
            2.2,
            window,
            cx,
        );
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let game = person.game.map(str::trim).filter(|s| !s.is_empty());
        let text = if game.is_some() {
            legible(
                person.color,
                &[theme.background, theme.secondary],
                TEXT_CONTRAST,
                cx,
            )
        } else {
            muted
        };
        let unread = person.steam.map_or(0, |id| floating::unread(id, cx));
        let status = game.unwrap_or(&person.status).to_owned();
        let action = if person.steam.is_some() {
            t("manage.friends.message")
        } else {
            t("ui.logs.more_actions")
        };
        let tip = if unread > 0 {
            format!(
                "{} · {} · {} ({unread}) · {action}",
                person.name,
                person.status,
                t("manage.friends.float.new")
            )
        } else {
            format!("{} · {} · {action}", person.name, person.status)
        };
        let detail = v_flex()
            .min_w_0()
            .flex_1()
            .line_height(rems(1.17))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child(person.name.clone()),
                    )
                    .when_some(person.brand, |d, source| {
                        d.child(source.mark(0.83, theme.info))
                    })
                    .when(person.favorite && !row.pinned, |d| {
                        d.child(
                            Icon::new(IconName::StarFill)
                                .xsmall()
                                .text_color(theme.warning),
                        )
                    }),
            )
            .child(
                h_flex()
                    .min_w_0()
                    .w_full()
                    .gap_1()
                    .items_center()
                    .text_size(rems(0.78))
                    .text_color(text)
                    .when(game.is_some(), |d| {
                        d.child(
                            Icon::new(IconName::Gamepad2)
                                .size(rems(0.89))
                                .flex_shrink_0(),
                        )
                    })
                    .child(div().min_w_0().truncate().child(status)),
            );
        let has_art = image.is_some();
        let body = h_flex()
            .relative()
            .size_full()
            .min_w_0()
            .gap_2p5()
            .px_2p5()
            .items_center()
            .rounded(theme.radius)
            .overflow_hidden()
            .when_some(image, |d, img| d.child(thumbnail(img, cx)))
            .child(face)
            .child(detail)
            .when(has_art, |d| {
                d.child(div().w(relative(0.25)).flex_shrink_0())
            })
            .when(unread > 0, |d| {
                d.child(
                    div()
                        .absolute()
                        .right_2()
                        .top_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .rounded_full()
                                .bg(theme.primary)
                                .text_color(theme.primary_foreground)
                                .px_1p5()
                                .py_0p5()
                                .text_xs()
                                .font_semibold()
                                .child(unread.to_string()),
                        ),
                )
            })
            .when(!has_art && unread == 0, |d| {
                d.child(
                    Icon::new(if person.steam.is_some() {
                        IconName::MessageSquare
                    } else {
                        IconName::Ellipsis
                    })
                    .small()
                    .text_color(muted),
                )
            });
        let selector = format!("mini-{}", person.selector);
        let button = Button::new(ElementId::Name(selector.clone().into()))
            .debug_selector(move || selector)
            .ghost()
            .w_full()
            .min_w_0()
            .h(rems(CONTACT_HEIGHT - 0.125))
            .p_0()
            .when(selected, |b| b.border_1().border_color(theme.primary))
            .accessibility_label(tip.clone())
            .tooltip(tip)
            .child(body);
        let key = row.key.clone();
        let epoch = self.epoch;
        let handle = cx.weak_entity();
        let menu = move |menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>| {
            if let Some(view) = handle.upgrade()
                && view.read(cx).epoch == epoch
            {
                return view.read(cx).mini_menu(menu, key.clone(), &view);
            }
            menu
        };
        if let Some(id) = person.steam {
            div()
                .id(("mini-steam", id))
                .w_full()
                .min_w_0()
                .child(button.on_click(cx.listener(move |this, _, w, cx| {
                    if this.epoch == epoch {
                        this.message(id, w, cx);
                    }
                })))
                .context_menu(menu)
                .into_any_element()
        } else {
            button.dropdown_menu(menu).into_any_element()
        }
    }

    /// Resolve menu actions from a fresh snapshot. Closing or switching
    /// accounts while a menu is up invalidates its owner-bound operations.
    fn mini_menu(&self, menu: PopupMenu, key: Key, view: &gpui_kit::Entity<Self>) -> PopupMenu {
        let epoch = self.epoch;
        let mut menu = menu;
        if self.can_favorite(&key) {
            let label = self.pin_label(&key);
            let target = key.clone();
            let view = view.downgrade();
            menu = menu.item(PopupMenuItem::new(label).icon(IconName::Pin).on_click(
                move |_, _, cx| {
                    view.update(cx, |this, cx| {
                        if !this.sync_accounts(cx) && this.epoch == epoch {
                            this.toggle_favorite(&target, cx);
                        }
                    })
                    .ok();
                },
            ));
        }
        let (tag, app) = match &key {
            Key::Steam(id) => {
                let id = *id;
                if let Load::Ready(snapshot) = &self.steam_friends
                    && let Some(friend) = snapshot.list.iter().find(|v| v.steamid == id)
                {
                    if let Some(link) = friend.join {
                        let view = view.downgrade();
                        menu = menu.item(
                            PopupMenuItem::new(t("manage.friends.join"))
                                .icon(IconName::Play)
                                .on_click(move |_, w, cx| {
                                    view.update(cx, |this, cx| {
                                        if this.epoch == epoch {
                                            this.join(id, link, w, cx);
                                        }
                                    })
                                    .ok();
                                }),
                        );
                    }
                    if let Some(url) = irori_ui::web_url(&friend.profile) {
                        menu = menu.item(
                            PopupMenuItem::new(t("manage.friends.profile"))
                                .icon(IconName::ExternalLink)
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        );
                    }
                }
                return menu;
            }
            Key::Xbox(xuid) => {
                let Load::Ready(state) = &self.xbox_friends else {
                    return menu;
                };
                let name = state
                    .list
                    .iter()
                    .find(|v| &v.xuid == xuid && v.gamertag != v.xuid)
                    .map(|v| v.gamertag.clone());
                (name, self.apps.xbox)
            }
            Key::Battle(id) => {
                let Load::Ready(state) = &self.battlenet_friends else {
                    return menu;
                };
                let name = state
                    .list
                    .iter()
                    .find(|v| v.account_id == *id)
                    .map(|v| v.battle_tag.clone());
                (name, self.apps.battle)
            }
            _ => return menu,
        };
        if let Some(tag) = tag.filter(|s| !s.trim().is_empty()) {
            let view = view.downgrade();
            menu = menu.item(
                PopupMenuItem::new(t("ui.logs.copy"))
                    .icon(IconName::Copy)
                    .on_click(move |_, w, cx| {
                        if view.upgrade().is_some_and(|v| v.read(cx).epoch == epoch) {
                            copy_tag(&tag, w, cx);
                        }
                    }),
            );
        }
        if app {
            let xbox = key.source() == Source::Xbox;
            let view = view.downgrade();
            menu = menu.item(
                PopupMenuItem::new(t("manage.launchers.open"))
                    .icon(IconName::ExternalLink)
                    .on_click(move |_, w, cx| {
                        view.update(cx, |this, cx| {
                            if this.epoch == epoch {
                                this.open_app(xbox, w, cx);
                            }
                        })
                        .ok();
                    }),
            );
        }
        menu
    }
}

pub(super) fn thumbnail(image: gpui_kit::Img, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let surface = theme.background;
    // The left edge dissolves into the row. Rounding both layers there
    // would let artwork show through the antialiased edge of the fade.
    let fade = linear_gradient(
        90.,
        linear_color_stop(surface, 0.04),
        linear_color_stop(surface.opacity(0.), 0.83),
    );
    div()
        .debug_selector(|| "mini-art".into())
        .absolute()
        .right_0()
        .top_0()
        .h_full()
        .w(relative(0.34))
        .rounded_r(theme.radius)
        .overflow_hidden()
        .child(image.size_full().object_fit(ObjectFit::Cover))
        .child(div().absolute().inset_0().bg(fade))
        .into_any_element()
}
