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
    StatefulInteractiveElement as _, Styled as _, div, linear_color_stop, linear_gradient, rems,
};
use irori_ui::components::{StoreLogo, SystemLogo};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::steam::FriendLink;
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, legible};

const HEADING: f32 = 2.75;
const DETAILS: f32 = 5.25;

impl Source {
    pub(super) fn mark(self, side: f32, ink: gpui_kit::Hsla) -> AnyElement {
        let size = rems(side);
        let icon = match self {
            Source::Steam => StoreLogo::Steam.icon(),
            Source::BattleNet => StoreLogo::BattleNet.icon(),
            Source::Xbox => {
                if let Some(logo) = SystemLogo::of("xbox", size, size) {
                    return logo.into_any_element();
                }
                Icon::new(IconName::Gamepad2)
            }
            Source::All => Icon::new(IconName::Pin),
            Source::Other => Icon::new(IconName::Info),
        };
        icon.size(size).text_color(ink).into_any_element()
    }
}

impl Group {
    pub(super) fn details(&self) -> bool {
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
            .h(rems(self.row_height()))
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

    pub(super) fn detail_height(&self) -> f32 {
        if self.mini { 7.5 } else { DETAILS }
    }

    pub(super) fn empty_body(&self, source: Source, cx: &mut Context<Self>) -> AnyElement {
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
            .h(rems(self.detail_height()))
            .gap_3()
            .items_center()
            .px_3()
            .text_sm()
            .when(self.mini, |d| {
                d.text_size(rems(0.8125))
                    .line_height(rems(1.12))
                    .px_2()
                    .gap_2()
            })
            .text_color(cx.theme().muted_foreground)
            .when_else(
                busy,
                |d| d.justify_center().child(Spinner::new()),
                |d| {
                    d.child(
                        div()
                            .id(("friends-details", source as usize))
                            .flex_1()
                            .min_w_0()
                            .when(self.mini, |d| {
                                d.max_h(rems(self.detail_height())).overflow_y_scroll()
                            })
                            .child(label),
                    )
                    .when(account && error.is_some() && !self.owners.offline, |d| {
                        d.child(
                            Button::new(("friends-retry", source as usize))
                                .outline()
                                .rounded_full()
                                .icon(IconName::RefreshCw)
                                .tooltip(t("manage.friends.refresh"))
                                .on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.reload(source, true, cx)
                                    }),
                                ),
                        )
                    })
                    .when(
                        !account && self.page && self.filters_available(),
                        |d| {
                            d.child(
                                Button::new(("friends-stores", source as usize))
                                    .outline()
                                    .rounded_full()
                                    .label(t("manage.found.stores.title"))
                                    .on_click(|_, _, cx| {
                                        irori_ui::navigate(irori_ui::Route::Stores, cx)
                                    }),
                            )
                        },
                    )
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
        let (name, color, hint) = match source {
            Source::All => ("Pinned", theme.primary, t("manage.friends.pinned_hint")),
            Source::Steam => ("Steam", theme.info, t("manage.friends.invite_hint")),
            Source::Xbox => ("Xbox", theme.success, t("manage.friends.xbox.hint")),
            Source::BattleNet => ("Battle.net", theme.info, t("manage.friends.battlenet.hint")),
            _ => return div().into_any_element(),
        };
        let filtered = self.filtering(cx);
        let label = if filtered {
            t_args(
                "manage.friends.matches",
                &[("count", &group.shown.to_string())],
            )
        } else if group.total > 0 {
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
        let muted = theme.muted_foreground;
        let accent = theme.primary;
        let hover = theme.foreground.opacity(0.055);
        let band = linear_gradient(
            90.,
            linear_color_stop(color.opacity(0.12), 0.),
            linear_color_stop(theme.foreground.opacity(0.035), 1.),
        );
        let icon = legible(
            color,
            &[theme.background, theme.secondary],
            ICON_CONTRAST,
            cx,
        );
        let open = group.expanded;
        let can_open =
            source == Source::Steam && self.owners.steam.is_some() && !self.owners.offline;
        let display = if source == Source::All {
            t("manage.friends.pinned")
        } else {
            name.into()
        };
        let head = h_flex()
            .id(("friends-section", source as usize))
            .debug_selector(move || format!("friends-group-{name}"))
            .keyboard_focusable(cx)
            .aria_label(format!("{display} · {label} · {}", group.action()))
            .cursor_pointer()
            .w_full()
            .h(rems(HEADING - 0.5))
            .flex_shrink_0()
            .items_center()
            .gap_3()
            .px_3()
            .bg(band)
            .rounded(theme.radius)
            .when_else(
                selected,
                |d| d.border_1().border_color(accent).bg(accent.opacity(0.10)),
                |d| d.hover(move |s| s.bg(hover)),
            )
            .on_click(cx.listener(move |this, _, w, cx| {
                this.toggle_group(source, cx);
                this.focus.focus(w, cx);
            }))
            .child(
                h_flex()
                    .id(("store-tip", source as usize))
                    .tooltip(move |w, cx| irori_ui::tooltip::plain(hint.clone(), w, cx))
                    .flex_shrink_0()
                    .items_center()
                    .w(rems(super::AVATAR_REMS))
                    .justify_center()
                    .child(source.mark(1.2, icon)),
            )
            .child(div().min_w_0().truncate().font_semibold().child(display))
            .when(can_open, |d| {
                d.child(
                    Button::new("friends-steam-open")
                        .small()
                        .ghost()
                        .rounded_full()
                        .icon(Icon::new(IconName::ExternalLink).text_color(muted))
                        .tooltip(t("manage.friends.open_steam"))
                        .accessibility_label(t("manage.friends.open_steam"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            cx.stop_propagation();
                            this.open_steam_link(FriendLink::FriendsList, w, cx);
                        })),
                )
            })
            .child(div().min_w_0().flex_1())
            .when(self.refreshing.contains(&source), |d| {
                d.child(Spinner::new().small())
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(muted)
                    .when(filtered, |d| {
                        d.debug_selector(move || format!("friends-matches-{name}"))
                    })
                    .child(label),
            )
            .child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .small()
                .flex_shrink_0()
                .text_color(if selected { accent } else { muted }),
            );
        v_flex()
            .w_full()
            .h(rems(group.height()))
            .py_1()
            .child(head)
            .when(group.details(), |d| d.child(self.empty_body(source, cx)))
            .into_any_element()
    }
}
