//! Store disclosures and their local loading, account and retry states.
use super::{FriendsDialog, FriendsSource as Source, activity::Group};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    spinner::Spinner,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::steam::FriendLink;
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, legible};
use irori_ui::surface::hairline_color;

const HEADING: f32 = 3.25;
const DETAILS: f32 = 5.25;

impl Group {
    fn details(&self) -> bool {
        self.expanded && self.shown == 0
    }

    pub fn height(&self) -> f32 {
        if self.details() {
            HEADING + DETAILS
        } else {
            HEADING
        }
    }

    pub fn action(&self) -> SharedString {
        disclosure_action(self.expanded)
    }
}

pub(super) fn disclosure_action(expanded: bool) -> SharedString {
    if expanded {
        t("manage.steam.aurelia.collapse")
    } else {
        t("manage.mod_store.config.expand")
    }
}

pub(super) fn summary(online: usize, total: usize) -> SharedString {
    t_args(
        "manage.friends.summary",
        &[
            ("online", &online.to_string()),
            ("count", &total.to_string()),
        ],
    )
}

impl FriendsDialog {
    pub(super) fn offline_view(
        &self,
        source: Source,
        group: &Group,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let color = cx.theme().muted_foreground;
        h_flex()
            .id(("friends-offline", source as usize))
            .debug_selector(move || format!("friends-offline-{source:?}"))
            .keyboard_focusable(cx)
            .w_full()
            .h(rems(super::ROW_REMS))
            .pl_4()
            .gap_2()
            .items_center()
            .cursor_pointer()
            .text_sm()
            .text_color(color)
            .on_click(cx.listener(move |this, _, w, cx| {
                this.toggle_offline(source, cx);
                this.focus.focus(w, cx);
            }))
            .child(
                Icon::new(if group.offline_expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .small(),
            )
            .child(t("manage.friends.offline"))
            .child(
                div()
                    .rounded_full()
                    .px_2()
                    .bg(color.opacity(0.10))
                    .child(group.offline_count.to_string()),
            )
            .into_any_element()
    }

    fn error_for(&self, source: Source) -> Option<SharedString> {
        match source {
            Source::Steam => self.steam_friends.failure(),
            Source::Xbox => self.xbox_friends.failure(),
            Source::BattleNet => self.battlenet_friends.failure(),
            _ => None,
        }
    }

    fn empty_body(&self, source: Source, cx: &mut Context<Self>) -> AnyElement {
        let account = self.owners.connected().contains(&source);
        let error = self.error_for(source);
        let busy = self.refreshing.contains(&source);
        let label = match (source, account) {
            (_, _) if self.owners.offline => t("manage.accounts.offline"),
            (_, true) if error.is_some() => error.clone().unwrap_or_default(),
            (Source::Steam, false) => t("manage.friends.signed_out"),
            (Source::Xbox, false) => t("manage.friends.xbox.signed_out"),
            (Source::BattleNet, false) => t("manage.friends.battlenet.signed_out"),
            (Source::Steam, _) if self.steam_game.is_some() => t("manage.friends.no_players"),
            (Source::Steam, _) => t("manage.friends.empty"),
            (Source::Xbox, _) => t("manage.friends.xbox.empty"),
            (Source::BattleNet, _) => t("manage.friends.battlenet.empty"),
            _ => t("manage.friends.none"),
        };
        h_flex()
            .h(rems(DETAILS))
            .gap_3()
            .items_center()
            .px_3()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .when_else(
                busy,
                |d| d.justify_center().child(Spinner::new()),
                |d| {
                    d.child(div().flex_1().min_w_0().child(label))
                        .when(account && error.is_some() && !self.owners.offline, |d| {
                            d.child(
                                Button::new(("friends-retry", source as usize))
                                    .outline()
                                    .rounded_full()
                                    .icon(IconName::RefreshCw)
                                    .tooltip(t("manage.friends.refresh"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.reload(source, true, cx)
                                    })),
                            )
                        })
                        .when(!account && self.page && self.filters_available(), |d| {
                            d.child(
                                Button::new(("friends-stores", source as usize))
                                    .outline()
                                    .rounded_full()
                                    .label(t("manage.found.stores.title"))
                                    .on_click(|_, _, cx| {
                                        irori_ui::navigate(irori_ui::Route::Stores, cx)
                                    }),
                            )
                        })
                },
            )
            .into_any_element()
    }

    pub(super) fn group_view(
        &self,
        source: Source,
        group: &Group,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (name, logo, color, hint) = match source {
            Source::All => (
                "Pinned",
                Icon::new(IconName::Pin),
                theme.primary,
                t("manage.friends.pinned_hint"),
            ),
            Source::Steam => (
                "Steam",
                StoreLogo::Steam.icon(),
                theme.info,
                t("manage.friends.invite_hint"),
            ),
            Source::Xbox => (
                "Xbox",
                Icon::new(IconName::Gamepad2),
                theme.success,
                t("manage.friends.xbox.hint"),
            ),
            Source::BattleNet => (
                "Battle.net",
                StoreLogo::BattleNet.icon(),
                theme.info,
                t("manage.friends.battlenet.hint"),
            ),
            _ => return div().into_any_element(),
        };
        let label = if group.total > 0 {
            summary(group.online, group.total)
        } else if !self.filters_available() {
            // The shared toolbar already explains the common account state.
            SharedString::default()
        } else if !self.owners.connected().contains(&source) {
            t("manage.launchers.state.signed_out")
        } else if self.error_for(source).is_some() {
            t("manage.friends.unknown")
        } else {
            SharedString::default()
        };
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let bg = theme.secondary;
        let accent = theme.primary;
        let positive = theme.success;
        let radius = theme.radius_lg;
        let line = hairline_color(cx);
        let hover = fg.opacity(0.06);
        let icon = legible(color, &[bg.blend(color.opacity(0.13))], ICON_CONTRAST, cx);
        let arrow = if group.expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        let can_open =
            source == Source::Steam && self.owners.steam.is_some() && !self.owners.offline;
        let head =
            h_flex()
                .id(("friends-section", source as usize))
                .debug_selector(move || format!("friends-group-{name}"))
                .keyboard_focusable(cx)
                .cursor_pointer()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .gap_3()
                .px_3()
                .rounded(radius)
                .hover(move |s| s.bg(hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.toggle_group(source, cx);
                    this.focus.focus(window, cx);
                }))
                .child(
                    h_flex()
                        .id(("store-tip", source as usize))
                        .tooltip(move |w, cx| irori_ui::tooltip::plain(hint.clone(), w, cx))
                        .flex_shrink_0()
                        .justify_center()
                        .items_center()
                        .size(rems(1.96))
                        .rounded_full()
                        .bg(color.opacity(0.13))
                        .child(logo.size(rems(1.14)).text_color(icon)),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(div().font_semibold().flex_shrink_0().child(
                            if source == Source::All {
                                t("manage.friends.pinned")
                            } else {
                                name.into()
                            },
                        ))
                        .when(can_open, |d| {
                            d.child(
                                Button::new("friends-steam-open")
                                    .small()
                                    .ghost()
                                    .rounded_full()
                                    .icon(IconName::ExternalLink)
                                    .tooltip(t("manage.friends.open_steam"))
                                    .accessibility_label(t("manage.friends.open_steam"))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        cx.stop_propagation();
                                        this.open_steam_link(FriendLink::FriendsList, w, cx);
                                    })),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .min_w_0()
                        .flex_1()
                        .justify_end()
                        .items_center()
                        .gap_1p5()
                        .when(self.refreshing.contains(&source), |d| {
                            d.child(Spinner::new().small())
                        })
                        .when(group.online > 0, |d| {
                            d.child(div().size_2().flex_shrink_0().rounded_full().bg(positive))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .text_color(muted)
                                .child(label),
                        ),
                )
                .child(
                    Icon::new(arrow)
                        .small()
                        .flex_shrink_0()
                        .text_color(if selected { accent } else { muted }),
                );
        let bar = h_flex()
            .w_full()
            .h(rems(HEADING - 0.5))
            .flex_shrink_0()
            .border_1()
            .border_color(if selected { accent } else { line })
            .rounded(radius)
            .bg(if selected {
                bg.blend(accent.opacity(0.09))
            } else {
                bg
            })
            .child(head);
        v_flex()
            .w_full()
            .py_1()
            .h(rems(group.height()))
            .child(bar)
            .when(group.details(), |d| d.child(self.empty_body(source, cx)))
            .into_any_element()
    }
}
