//! Pinning is local. Stars beside the name still describe store favorites.
use super::{
    FriendsDialog,
    activity::{Key, Row},
};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
};

use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, div,
};

use irori_ui::i18n::t;

impl FriendsDialog {
    pub(super) fn pin_label(&self, key: &Key) -> SharedString {
        t(if self.is_favorite(key) {
            "manage.friends.unpin"
        } else {
            "manage.friends.pin"
        })
    }

    pub(super) fn with_pin(
        &self,
        row: &Row,
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let profile =
            if let (Key::Steam(id), super::Load::Ready(data)) = (&row.key, &self.steam_friends) {
                data.list
                    .get(row.index)
                    .filter(|f| f.steamid == *id)
                    .and_then(|f| irori_ui::web_url(&f.profile))
            } else {
                None
            };
        let can_pin = self.can_favorite(&row.key);
        if !can_pin && profile.is_none() {
            return body;
        }
        let key = row.key.clone();
        let pinned = self.is_favorite(&key);
        let label = self.pin_label(&key);
        let theme = cx.theme();
        let tint = if pinned {
            theme.primary
        } else {
            theme.muted_foreground
        };
        let button = Button::new("friends-pin").ghost().small().rounded_full();
        let actions = if let Some(url) = profile {
            let view = cx.weak_entity();
            let owner = self.owners.steam;
            button
                .icon(Icon::new(IconName::Ellipsis).text_color(theme.muted_foreground))
                .tooltip(t("ui.logs.more_actions"))
                .accessibility_label(t("ui.logs.more_actions"))
                .dropdown_menu_with_anchor(gpui_kit::Anchor::TopRight, move |mut menu, _, _| {
                    if can_pin {
                        let view = view.clone();
                        let key = key.clone();
                        menu = menu.item(
                            PopupMenuItem::new(label.clone())
                                .icon(IconName::Pin)
                                .on_click(move |_, _, cx| {
                                    view.update(cx, |this, cx| {
                                        if this.owners.steam == owner {
                                            this.toggle_favorite(&key, cx);
                                        }
                                    })
                                    .ok();
                                }),
                        );
                    }
                    let dest = url.clone();
                    menu.item(
                        PopupMenuItem::new(t("manage.friends.profile"))
                            .icon(IconName::ExternalLink)
                            .on_click(move |_, _, cx| cx.open_url(&dest)),
                    )
                })
                .into_any_element()
        } else {
            button
                .icon(Icon::new(IconName::Pin).text_color(tint))
                .tooltip(label.clone())
                .accessibility_label(label)
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_favorite(&key, cx)))
                .into_any_element()
        };
        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .pr_1()
            .child(div().min_w_0().flex_1().child(body))
            .child(actions)
            .into_any_element()
    }
}
