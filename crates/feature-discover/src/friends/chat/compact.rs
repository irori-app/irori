//! Header, presence artwork and composer treatment for the desktop mini windows.
use super::FriendsDialog;
use crate::friends::{
    FriendsSource, activity::Game, artwork::AppId, floating, mini, person, scenery::Scene,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window, div, relative, rems,
};
use irori_ui::i18n::t;
use irori_ui::style::{TEXT_CONTRAST, legible, visible_size};

impl FriendsDialog {
    pub(in crate::friends) fn mini_conversation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.chat_view(visible_size(window).height / window.rem_size(), window, cx)
    }

    pub(super) fn mini_chat_header(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(chat) = &self.chat else {
            return div().into_any_element();
        };
        let peer = self.contact(chat.friend);
        let avatar = peer.map(|row| row.avatar.as_str()).unwrap_or_default();
        let dot = peer.map(|row| Self::steam_presence(row, cx));
        let face = person::compact_portrait(&chat.name, avatar, dot, 2.25, window, cx);
        let playing = peer
            .and_then(|row| row.playing.clone())
            .filter(|(_, title)| !title.trim().is_empty());
        let badge = FriendsSource::Steam.mark(0.81, cx.theme().info);
        let identity = mini::draggable(
            h_flex()
                .h_full()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(face)
                .child(
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .truncate()
                                .font_bold()
                                .text_size(rems(0.92))
                                .child(chat.name.clone()),
                        )
                        .child(
                            h_flex()
                                .min_w_0()
                                .items_center()
                                .gap_1()
                                .child(badge)
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(rems(0.76))
                                        .text_color(cx.theme().muted_foreground)
                                        .child(if chat.typing.is_some() {
                                            t("manage.friends.chat.typing")
                                        } else {
                                            t("manage.news.source_steam")
                                        }),
                                ),
                        ),
                ),
        );
        let back = mini::action(
            "friends-return",
            IconName::ArrowLeft,
            t("ui.controller_hint.back"),
            cx,
        )
        .on_click(cx.listener(|this, _, w, cx| this.close_chat(w, cx)));
        let (icon, label) = if self.detached {
            (IconName::X, t("manage.deals.close"))
        } else {
            (IconName::Minus, t("manage.friends.float.collapse"))
        };
        let close = mini::action("friends-mini-collapse-chat", icon, label, cx).on_click(
            cx.listener(|this, _, w, cx| {
                if this.detached {
                    this.close_chat(w, cx)
                } else {
                    floating::minimize(w, cx)
                }
            }),
        );
        let top = h_flex()
            .debug_selector(|| "friends-mini-chat-header".into())
            .w_full()
            .min_w_0()
            .h(rems(3.6))
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .child(back)
            .child(identity)
            .when(self.detached || floating::can_detach(cx), |d| {
                d.child(Self::dock_chat_button(self.detached, cx))
            })
            .child(close);
        v_flex()
            .w_full()
            .flex_shrink_0()
            .child(top)
            .when_some(
                playing.filter(|_| visible_size(window).height / window.rem_size() > 24.),
                |d, (app, title)| d.child(self.mini_game(app, title, window, cx)),
            )
            .into_any_element()
    }

    fn mini_game(
        &mut self,
        app: u32,
        title: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut steam = AppId::Unknown;
        steam.note(Some(app));
        // A specific conversation always resolves that player's own game, even
        // if the roster is filtered or more than eight friends are playing.
        self.artwork.sync(
            &[Game {
                title: title.clone(),
                steam,
                count: 1,
                names: Vec::new(),
                stores: vec![FriendsSource::Steam],
            }],
            cx,
        );
        let scene = Scene::new(&title, cx);
        let width = irori_ui::components::physical_width(
            rems((visible_size(window).width / window.rem_size()).max(1.)),
            window,
        );
        let image = self.artwork.background(0, width, scene, cx);
        let live = legible(cx.theme().success, &[scene.paper], TEXT_CONTRAST, cx);
        v_flex()
            .debug_selector(|| "friends-mini-chat-game".into())
            .w_full()
            .h(rems(4.85))
            .flex_shrink_0()
            .min_w_0()
            .relative()
            .overflow_hidden()
            .rounded(cx.theme().radius_lg)
            .justify_center()
            .px_3()
            .gap_1()
            .child(image)
            .child(
                h_flex()
                    .items_center()
                    .min_w_0()
                    .w(relative(0.66))
                    .gap_1()
                    .text_color(live)
                    .child(Icon::new(IconName::Gamepad2).size(rems(0.85)))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_size(rems(0.75))
                            .child(t("manage.friends.now_playing")),
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .w(relative(0.65))
                    .truncate()
                    .font_bold()
                    .text_size(rems(1.08))
                    .child(title),
            )
            .into_any_element()
    }

    pub(super) fn mini_transport(cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .w_full()
            .gap_1()
            .text_color(cx.theme().muted_foreground)
            .child(FriendsSource::Steam.mark(0.8, cx.theme().info))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(rems(0.72))
                    .child(t("manage.friends.chat.via")),
            )
            .into_any_element()
    }
}
