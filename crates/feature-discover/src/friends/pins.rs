//! Pinning is local. Stars beside the name still describe store favorites.
use super::{
    FriendsDialog, FriendsSource as Source,
    activity::{Key, Row},
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, div,
};
use irori_ui::components::StoreLogo;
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
        if !self.can_favorite(&row.key) {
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
        let button = Button::new("friends-pin")
            .ghost()
            .small()
            .rounded_full()
            .icon(Icon::new(IconName::Pin).text_color(tint))
            .tooltip(label.clone())
            .accessibility_label(label)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_favorite(&key, cx)));
        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .pr_1()
            .when(row.pinned, |d| {
                let (logo, color) = match row.key.source() {
                    Source::Steam => (StoreLogo::Steam.icon(), theme.info),
                    Source::Xbox => (Icon::new(IconName::Gamepad2), theme.success),
                    Source::BattleNet => (StoreLogo::BattleNet.icon(), theme.info),
                    _ => return d,
                };
                d.child(
                    div()
                        .flex()
                        .pl_3()
                        .flex_shrink_0()
                        .child(logo.small().text_color(color)),
                )
            })
            .child(div().min_w_0().flex_1().child(body))
            .child(button)
            .into_any_element()
    }
}
