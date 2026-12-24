//! Card renderers for Xbox and third-party Wine launchers.

use irori_ui::components::{Pill, PillTone};
use irori_ui::style::{ICON_CONTRAST, danger_menu_item, legible};
use irori_ui::theme::UiColors;

use super::*;

fn pill_btn(id: impl Into<ElementId>, icon: IconName, label: SharedString) -> Button {
    Button::new(id)
        .small()
        .rounded_full()
        .icon(icon)
        .label(label)
}

fn games_count_pill(games: usize) -> Pill {
    let label = match games {
        0 => t("manage.launchers.state.ready"),
        1 => t("manage.launchers.state.games_one"),
        n => t_args(
            "manage.launchers.state.games_other",
            &[("count", &n.to_string())],
        ),
    };
    Pill::tonal(label, PillTone::Success)
}

impl LaunchersSection {
    /// The Xbox account's part of the card: sign in, who is signed in, or
    /// that Microsoft no longer accepts the sign-in.
    pub(super) fn render_xbox_account(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let account = &self.xbox_account;
        if !account.available {
            return None;
        }
        let c = UiColors::of(cx);
        let sign_in = |label: SharedString| {
            pill_btn("launcher-xbox-sign-in", IconName::LogIn, label)
                .debug_selector(|| "launcher-xbox-sign-in".to_string())
                .outline()
                .on_click(|_, window, cx| {
                    ensure_third_party_launchers_enabled(cx);
                    crate::login::open_login_dialog(Runner::Launchers, window, cx)
                })
        };
        let body: AnyElement = match (&account.gamertag, &account.expired) {
            (None, _) => v_flex()
                .gap_2()
                .child(muted_xs(t("manage.launchers.xbox.account.about"), cx).min_w_0())
                .child(
                    h_flex()
                        .justify_end()
                        .child(sign_in(t("manage.launchers.xbox.account.sign_in"))),
                )
                .into_any_element(),
            (Some(_), Some(_)) => v_flex()
                .gap_2()
                .child(
                    div()
                        .debug_selector(|| "launcher-xbox-expired".to_string())
                        .child(crate::common::status_banner_card(
                            "launcher-xbox-expired",
                            IconName::TriangleAlert,
                            c.warning,
                            None,
                            t("manage.launchers.xbox.account.expired"),
                            None,
                            cx,
                        )),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .child(sign_in(t("manage.launchers.xbox.account.sign_in_again"))),
                )
                .into_any_element(),
            (Some(name), None) => {
                let played = match account.titles {
                    1 => t("manage.launchers.xbox.account.titles_one"),
                    n => t_args(
                        "manage.launchers.xbox.account.titles_other",
                        &[("count", &n.to_string())],
                    ),
                };
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .truncate()
                                    .debug_selector(|| "launcher-xbox-gamertag".to_string())
                                    .child(t_args(
                                        "manage.launchers.xbox.account.signed_in",
                                        &[("name", name)],
                                    )),
                            )
                            .child(muted_xs(played, cx).truncate()),
                    )
                    .child(
                        pill_btn(
                            "launcher-xbox-friends",
                            IconName::Users,
                            t("manage.friends.button"),
                        )
                        .debug_selector(|| "launcher-xbox-friends".to_string())
                        .ghost()
                        .on_click(|_, window, cx| {
                            irori_ui::hooks::open_friends_dialog(
                                irori_ui::hooks::FriendsSourceKind::Xbox,
                                window,
                                cx,
                            )
                        }),
                    )
                    .child(
                        pill_btn(
                            "launcher-xbox-sign-out",
                            IconName::LogOut,
                            t("manage.launchers.xbox.account.sign_out"),
                        )
                        .ghost()
                        .loading(self.signing_out)
                        .disabled(self.signing_out)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.xbox_sign_out(window, cx)),
                        ),
                    )
                    .into_any_element()
            }
        };
        Some(
            v_flex()
                .gap_2()
                .pt_3()
                .border_t_1()
                .border_color(c.hairline)
                .child(body)
                .into_any_element(),
        )
    }

    /// The Xbox app's card: its games on Windows, a note elsewhere.
    pub(super) fn render_xbox_card(
        &self,
        status: XboxStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = match (status.supported, status.app_installed, status.games) {
            (false, _, _) => Pill::neutral(t("manage.launchers.state.windows_only")),
            (true, _, n) if n > 0 => games_count_pill(n),
            (true, true, _) => Pill::tonal(t("manage.launchers.state.ready"), PillTone::Success),
            (true, false, _) => Pill::neutral(t("manage.launchers.state.no_xbox_app")),
        };
        // The note sits straight in the card, so it wraps at the card's
        // width; inside the buttons' row it kept its own length and ran
        // out of the card.
        let footer: AnyElement = if !status.supported {
            muted_xs(t("manage.launchers.xbox.windows_only"), cx)
                .debug_selector(|| "launcher-xbox-windows-only".to_string())
                .w_full()
                .min_w_0()
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .justify_end()
                .gap_2()
                .child(
                    pill_btn(
                        "launcher-xbox-scan",
                        IconName::RefreshCw,
                        t("manage.launchers.scan"),
                    )
                    .ghost()
                    .on_click(cx.listener(|this, _, window, cx| this.xbox_act(false, window, cx))),
                )
                .child(if status.app_installed {
                    pill_btn(
                        "launcher-xbox-open",
                        IconName::ExternalLink,
                        t("manage.launchers.open"),
                    )
                    .debug_selector(|| "launcher-xbox-open".to_string())
                    .outline()
                    .on_click(cx.listener(|this, _, window, cx| this.xbox_act(true, window, cx)))
                } else {
                    pill_btn(
                        "launcher-xbox-get",
                        IconName::ExternalLink,
                        t("manage.launchers.xbox.get_app"),
                    )
                    .primary()
                    .on_click(|_, _, cx| cx.open_url(XBOX_APP_PAGE))
                })
                .into_any_element()
        };
        card(cx)
            .id("launcher-xbox")
            .debug_selector(|| "launcher-xbox-card".to_string())
            .p_5()
            .gap_4()
            .child(
                h_flex()
                    .gap_2p5()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_base()
                            .font_semibold()
                            .truncate()
                            .child(irori_ui::store_ports::launchers::XBOX_APP),
                    )
                    .child(state),
            )
            .child(
                muted_sm(t("manage.launchers.about.xbox"), cx)
                    .flex_1()
                    .min_w_0(),
            )
            .child(footer)
            .children(self.render_xbox_account(cx))
            .into_any_element()
    }

    fn launcher_actions(
        &self,
        status: &LauncherStatus,
        live: Option<&Live>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let launcher = status.launcher;
        let name = launcher.display_name();
        let remove = (!cfg!(windows) && status.setup.is_some()).then(|| {
            Button::new("launcher-remove")
                .debug_selector(move || format!("launcher-{}-remove", launcher.id()))
                .small()
                .ghost()
                .rounded_full()
                .label(t("manage.launchers.remove"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(launcher, Action::Forget, window, cx)
                }))
        });
        // Windows runs the launchers natively.
        let wine_settings = !cfg!(windows) && status.setup.is_some();
        if let Some(live) = live {
            let progress = live.progress.unwrap_or_default();
            let step_label = match live.step.as_deref() {
                Some("Installing") => t_args("manage.launchers.installing", &[("launcher", name)]),
                Some("Creating Wine prefix") => t("manage.launchers.creating_prefix"),
                _ => t("manage.launchers.downloading"),
            };
            v_flex()
                .w(rems(14.))
                .gap_1()
                .child(
                    Progress::new(ElementId::Name(
                        format!("launcher-{}-progress", launcher.id()).into(),
                    ))
                    .value(progress.percent.unwrap_or(0.))
                    .loading(
                        progress.percent.is_none() || live.step.as_deref() != Some("Downloading"),
                    ),
                )
                .child(muted_xs(step_label, cx))
                .into_any_element()
        } else if status.installed {
            h_flex()
                .flex_wrap()
                .justify_end()
                .gap_1p5()
                .children(remove)
                .child(
                    pill_btn(
                        "launcher-scan",
                        IconName::RefreshCw,
                        t("manage.launchers.scan"),
                    )
                    .ghost()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(launcher, Action::Scan, window, cx)
                    })),
                )
                .child(
                    pill_btn(
                        "launcher-close",
                        IconName::Power,
                        t("manage.launchers.close"),
                    )
                    .debug_selector(move || format!("launcher-{}-close", launcher.id()))
                    .ghost()
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.close(launcher, window, cx)),
                    ),
                )
                .child(
                    Button::new("launcher-more")
                        .debug_selector(move || format!("launcher-{}-more", launcher.id()))
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::Ellipsis)
                        .accessibility_label(t("manage.launchers.more"))
                        .tooltip(t("manage.launchers.more"))
                        .dropdown_menu(move |menu, _, cx| {
                            let t_ref = cx.theme();
                            let icon_col =
                                |tone| legible(tone, &[t_ref.popover], ICON_CONTRAST, cx);
                            let menu = if wine_settings {
                                menu.item(
                                    PopupMenuItem::new(t("manage.launchers.wine_settings"))
                                        .icon(
                                            Icon::new(IconName::Wine)
                                                .text_color(icon_col(t_ref.info)),
                                        )
                                        .on_click(move |_, window, cx| {
                                            crate::launcher_wine::open_launcher_wine_dialog(
                                                launcher, window, cx,
                                            )
                                        }),
                                )
                            } else {
                                menu
                            };
                            menu.item(
                                PopupMenuItem::new(t("manage.launchers.add_shortcut"))
                                    .icon(
                                        Icon::new(IconName::Link)
                                            .text_color(icon_col(t_ref.success)),
                                    )
                                    .on_click(move |_, window, cx| {
                                        launcher_shortcut(launcher, true, window, cx)
                                    }),
                            )
                            .separator()
                            .item(
                                danger_menu_item(
                                    t("manage.launchers.remove_shortcut"),
                                    Icon::new(IconName::Unlink).text_color(icon_col(t_ref.danger)),
                                    false,
                                )
                                .on_click(move |_, window, cx| {
                                    launcher_shortcut(launcher, false, window, cx)
                                }),
                            )
                        }),
                )
                .child(
                    pill_btn(
                        "launcher-open",
                        IconName::ExternalLink,
                        t("manage.launchers.open"),
                    )
                    .primary()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(launcher, Action::Open, window, cx)
                    })),
                )
                .into_any_element()
        } else {
            let no_wine = !cfg!(windows) && self.wines.is_empty();
            h_flex()
                .flex_wrap()
                .justify_end()
                .gap_1p5()
                .children(remove)
                .when(!cfg!(windows), |d| {
                    d.child(
                        pill_btn(
                            "launcher-adopt",
                            IconName::FolderOpen,
                            t("manage.launchers.adopt"),
                        )
                        .ghost()
                        .disabled(no_wine)
                        .on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.adopt(launcher, window, cx)
                            }),
                        ),
                    )
                })
                .child(
                    pill_btn(
                        "launcher-setup",
                        IconName::Download,
                        t("manage.launchers.set_up"),
                    )
                    .debug_selector(move || format!("launcher-{}-set-up", launcher.id()))
                    .primary()
                    .disabled(no_wine)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.set_up(launcher, window, cx)),
                    ),
                )
                .into_any_element()
        }
    }

    pub(super) fn render_card(
        &self,
        status: &LauncherStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let primary_icon = legible(c.primary, &[c.bg, c.secondary], ICON_CONTRAST, cx);
        let launcher = status.launcher;
        let name = launcher.display_name();
        let live = self
            .running
            .get(&launcher)
            .and_then(|l| l.lock().ok().map(|l| l.clone()));
        let state = match (&live, status.installed, status.games) {
            (Some(_), _, _) => Pill::tonal(t("manage.launchers.state.setting_up"), PillTone::Info),
            (None, true, n) => games_count_pill(n),
            (None, false, _) => Pill::neutral(t("manage.launchers.state.not_set_up")),
        };
        let account = match (status.installed, status.sign_in) {
            (true, LauncherSignIn::SignedIn) => Some(
                div()
                    .debug_selector(move || format!("launcher-{}-signed-in", launcher.id()))
                    .child(Pill::tonal(
                        t("manage.launchers.state.signed_in"),
                        PillTone::Success,
                    )),
            ),
            (true, LauncherSignIn::SignedOut) => Some(
                div()
                    .debug_selector(move || format!("launcher-{}-signed-out", launcher.id()))
                    .child(Pill::tonal(
                        t("manage.launchers.state.signed_out"),
                        PillTone::Warning,
                    )),
            ),
            _ => None,
        };
        let actions = self.launcher_actions(status, live.as_ref(), cx);
        let installed_note = installed_only_tooltip(launcher).map(|tip| {
            let id = format!("launcher-{}-installed-only", launcher.id());
            h_flex()
                .id(ElementId::Name(format!("{id}-tip").into()))
                .debug_selector(move || id.clone())
                .gap_1()
                .items_center()
                .text_xs()
                .text_color(c.muted)
                .tooltip(move |window, cx| wrapped_tooltip(tip.clone(), window, cx))
                .child(t("manage.launchers.ea.installed_only"))
                .child(Icon::new(IconName::Info).xsmall().flex_shrink_0())
        });
        if self.focused == Some(LauncherFocus::Launcher(launcher)) {
            let icon = || {
                irori_ui::components::StoreLogo::of_launcher(launcher.id())
                    .map(|l| l.icon())
                    .unwrap_or_else(|| Icon::new(IconName::Rocket))
            };
            let (backdrop, caption) = crate::accounts::activity_layers(
                icon(),
                c.primary,
                self.recent.as_ref().filter(|_| status.installed),
                cx,
            );
            return crate::accounts::render_source_hero(
                crate::accounts::SourceHeroSpec {
                    id: format!("launcher-detail-hero-{}", launcher.id()).into(),
                    debug_id: format!("launcher-detail-{}", launcher.id()).into(),
                    icon: icon(),
                    title: name.into(),
                    accent: c.primary,
                    is_connected: status.installed,
                    state_pill: h_flex()
                        .flex_wrap()
                        .gap_2()
                        .children(account)
                        .child(state)
                        .into_any_element(),
                    tip_id: None,
                    blurb: about_launcher(launcher),
                    actions: vec![actions],
                    backdrop,
                    caption,
                    caps_row: installed_note.map(IntoElement::into_any_element),
                    kpi_cells: None,
                },
                cx,
            );
        }
        card(cx)
            .id(ElementId::Name(
                format!("launcher-{}", launcher.id()).into(),
            ))
            .p_5()
            .gap_4()
            .child(
                h_flex()
                    .gap_2p5()
                    .items_center()
                    .children(
                        irori_ui::components::StoreLogo::of_launcher(launcher.id()).map(|logo| {
                            h_flex()
                                .size(rems(2.0))
                                .rounded_full()
                                .bg(if status.installed {
                                    c.primary.opacity(0.16)
                                } else {
                                    c.muted_bg.opacity(0.55)
                                })
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(logo.icon().small().text_color(if status.installed {
                                    primary_icon
                                } else {
                                    c.muted
                                }))
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_base()
                            .font_semibold()
                            .truncate()
                            .child(name),
                    )
                    .children(account)
                    .child(state),
            )
            .child(
                v_flex()
                    .flex_1()
                    .gap_1p5()
                    .child(muted_sm(about_launcher(launcher), cx))
                    .children(installed_note),
            )
            .child(h_flex().justify_end().child(actions))
            .into_any_element()
    }
}
