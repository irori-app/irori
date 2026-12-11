//! Card renderers for Xbox and third-party Wine launchers.

use gpui_kit::Hsla;
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, danger_menu_item, legible};
use irori_ui::surface::hairline_color;
#[cfg(not(target_os = "linux"))]
use irori_ui::surface::icon_halo;

use super::*;

/// Translucent tonal capsule badge for launcher status and sign-in state.
fn launcher_pill(label: SharedString, tone: Option<Hsla>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (bg, border, fg) = match tone {
        Some(t) => (
            t.opacity(0.16),
            t.opacity(0.45),
            legible(t, &[theme.background, theme.secondary], TEXT_CONTRAST, cx),
        ),
        None => (
            theme.muted.opacity(0.55),
            hairline_color(cx),
            theme.muted_foreground,
        ),
    };
    div()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .flex_shrink_0()
        .child(label)
        .into_any_element()
}

impl LaunchersSection {
    /// The Xbox account's part of the card: sign in, who is signed in, or
    /// that Microsoft no longer accepts the sign-in.
    #[cfg(not(target_os = "linux"))]
    pub(super) fn render_xbox_account(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let account = &self.xbox_account;
        if !account.available {
            return None;
        }
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let warning = theme.warning;
        let warning_fg = legible(
            warning,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let sign_in = |label: SharedString| {
            Button::new("launcher-xbox-sign-in")
                .debug_selector(|| "launcher-xbox-sign-in".to_string())
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::LogIn)
                .label(label)
                .on_click(|_, window, cx| {
                    ensure_third_party_launchers_enabled(cx);
                    crate::login::open_login_dialog(Runner::Launchers, window, cx)
                })
        };
        let body: AnyElement = match (&account.gamertag, &account.expired) {
            (None, _) => v_flex()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .text_xs()
                        .text_color(muted)
                        .child(t("manage.launchers.xbox.account.about")),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .child(sign_in(t("manage.launchers.xbox.account.sign_in"))),
                )
                .into_any_element(),
            (Some(_), Some(_)) => v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .id("launcher-xbox-expired")
                        .debug_selector(|| "launcher-xbox-expired".to_string())
                        .w_full()
                        .items_center()
                        .gap_2p5()
                        .px_3()
                        .py_2()
                        .rounded(theme.radius)
                        .bg(warning.opacity(0.10))
                        .border_1()
                        .border_color(warning.opacity(0.32))
                        .child(icon_halo(IconName::TriangleAlert, warning, rems(1.45), cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(warning_fg)
                                .child(t("manage.launchers.xbox.account.expired")),
                        ),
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
                            .child(div().text_xs().text_color(muted).truncate().child(played)),
                    )
                    .child(
                        Button::new("launcher-xbox-friends")
                            .debug_selector(|| "launcher-xbox-friends".to_string())
                            .ghost()
                            .small()
                            .rounded_full()
                            .icon(IconName::Users)
                            .label(t("manage.friends.button"))
                            .on_click(|_, window, cx| {
                                crate::friends::open_friends_dialog(
                                    crate::friends::FriendsSource::Xbox,
                                    window,
                                    cx,
                                )
                            }),
                    )
                    .child(
                        Button::new("launcher-xbox-sign-out")
                            .ghost()
                            .small()
                            .rounded_full()
                            .icon(IconName::LogOut)
                            .label(t("manage.launchers.xbox.account.sign_out"))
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
                .border_color(hairline_color(cx))
                .child(body)
                .into_any_element(),
        )
    }

    /// The Xbox app's card: its games on Windows, a note elsewhere.
    #[cfg(not(target_os = "linux"))]
    pub(super) fn render_xbox_card(
        &self,
        status: XboxStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let success = theme.success;
        let name = irori_launchers::XBOX_APP;
        let state = match (status.supported, status.app_installed, status.games) {
            (false, _, _) => launcher_pill(t("manage.launchers.state.windows_only"), None, cx),
            (true, _, 1) => launcher_pill(t("manage.launchers.state.games_one"), Some(success), cx),
            (true, _, n) if n > 1 => launcher_pill(
                t_args(
                    "manage.launchers.state.games_other",
                    &[("count", &n.to_string())],
                ),
                Some(success),
                cx,
            ),
            (true, true, _) => launcher_pill(t("manage.launchers.state.ready"), Some(success), cx),
            (true, false, _) => launcher_pill(t("manage.launchers.state.no_xbox_app"), None, cx),
        };
        // The note sits straight in the card, so it wraps at the card's
        // width; inside the buttons' row it kept its own length and ran
        // out of the card.
        let footer: AnyElement = if !status.supported {
            div()
                .debug_selector(|| "launcher-xbox-windows-only".to_string())
                .w_full()
                .min_w_0()
                .text_xs()
                .text_color(muted)
                .child(t("manage.launchers.xbox.windows_only"))
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("launcher-xbox-scan")
                        .ghost()
                        .small()
                        .rounded_full()
                        .icon(IconName::RefreshCw)
                        .label(t("manage.launchers.scan"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.xbox_act(false, window, cx)),
                        ),
                )
                .child(if status.app_installed {
                    Button::new("launcher-xbox-open")
                        .debug_selector(|| "launcher-xbox-open".to_string())
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::ExternalLink)
                        .label(t("manage.launchers.open"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.xbox_act(true, window, cx)),
                        )
                } else {
                    Button::new("launcher-xbox-get")
                        .primary()
                        .small()
                        .rounded_full()
                        .icon(IconName::ExternalLink)
                        .label(t("manage.launchers.xbox.get_app"))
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
                            .child(name),
                    )
                    .child(state),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .text_color(muted)
                    .child(t("manage.launchers.about.xbox")),
            )
            .child(footer)
            .children(self.render_xbox_account(cx))
            .into_any_element()
    }

    pub(super) fn render_card(
        &self,
        status: &LauncherStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let info = theme.info;
        let success = theme.success;
        let warning = theme.warning;
        let primary = theme.primary;
        let primary_icon = legible(
            primary,
            &[theme.background, theme.secondary],
            ICON_CONTRAST,
            cx,
        );
        let launcher = status.launcher;
        let name = launcher.display_name();
        let live = self
            .running
            .get(&launcher)
            .and_then(|l| l.lock().ok().map(|l| l.clone()));
        let state: AnyElement = match (&live, status.installed, status.games) {
            (Some(_), _, _) => {
                launcher_pill(t("manage.launchers.state.setting_up"), Some(info), cx)
            }
            (None, true, 0) => launcher_pill(t("manage.launchers.state.ready"), Some(success), cx),
            (None, true, n) => launcher_pill(
                if n == 1 {
                    t("manage.launchers.state.games_one")
                } else {
                    t_args(
                        "manage.launchers.state.games_other",
                        &[("count", &n.to_string())],
                    )
                },
                Some(success),
                cx,
            ),
            (None, false, _) => launcher_pill(t("manage.launchers.state.not_set_up"), None, cx),
        };
        let account: Option<AnyElement> = match (status.installed, status.sign_in) {
            (true, LauncherSignIn::SignedIn) => Some(
                div()
                    .debug_selector(move || format!("launcher-{}-signed-in", launcher.id()))
                    .child(launcher_pill(
                        t("manage.launchers.state.signed_in"),
                        Some(success),
                        cx,
                    ))
                    .into_any_element(),
            ),
            (true, LauncherSignIn::SignedOut) => Some(
                div()
                    .debug_selector(move || format!("launcher-{}-signed-out", launcher.id()))
                    .child(launcher_pill(
                        t("manage.launchers.state.signed_out"),
                        Some(warning),
                        cx,
                    ))
                    .into_any_element(),
            ),
            _ => None,
        };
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
        let actions: AnyElement = if let Some(live) = &live {
            let progress = live.progress.unwrap_or_default();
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
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(match live.step.as_deref() {
                            Some("Installing") => {
                                t_args("manage.launchers.installing", &[("launcher", name)])
                            }
                            Some("Creating Wine prefix") => t("manage.launchers.creating_prefix"),
                            _ => t("manage.launchers.downloading"),
                        }),
                )
                .into_any_element()
        } else if status.installed {
            h_flex()
                .flex_wrap()
                .justify_end()
                .gap_1p5()
                .children(remove)
                .child(
                    Button::new("launcher-scan")
                        .small()
                        .ghost()
                        .rounded_full()
                        .icon(IconName::RefreshCw)
                        .label(t("manage.launchers.scan"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(launcher, Action::Scan, window, cx)
                        })),
                )
                .child(
                    Button::new("launcher-close")
                        .debug_selector(move || format!("launcher-{}-close", launcher.id()))
                        .small()
                        .ghost()
                        .rounded_full()
                        .icon(IconName::Power)
                        .label(t("manage.launchers.close"))
                        .on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.close(launcher, window, cx)
                            }),
                        ),
                )
                .child(
                    Button::new("launcher-more")
                        .debug_selector(move || format!("launcher-{}-more", launcher.id()))
                        .small()
                        .ghost()
                        .rounded_full()
                        .icon(IconName::Ellipsis)
                        .accessibility_label(t("manage.launchers.more"))
                        .tooltip(t("manage.launchers.more"))
                        .dropdown_menu(move |menu, _, cx| {
                            let theme = cx.theme();
                            let info_icon =
                                legible(theme.info, &[theme.popover], ICON_CONTRAST, cx);
                            let success_icon =
                                legible(theme.success, &[theme.popover], ICON_CONTRAST, cx);
                            let danger_icon =
                                legible(theme.danger, &[theme.popover], ICON_CONTRAST, cx);
                            let menu = if wine_settings {
                                menu.item(
                                    PopupMenuItem::new(t("manage.launchers.wine_settings"))
                                        .icon(Icon::new(IconName::Wine).text_color(info_icon))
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
                                    .icon(Icon::new(IconName::Link).text_color(success_icon))
                                    .on_click(move |_, window, cx| {
                                        launcher_shortcut(launcher, true, window, cx)
                                    }),
                            )
                            .item(
                                danger_menu_item(
                                    t("manage.launchers.remove_shortcut"),
                                    Icon::new(IconName::Unlink).text_color(danger_icon),
                                    false,
                                )
                                .on_click(move |_, window, cx| {
                                    launcher_shortcut(launcher, false, window, cx)
                                }),
                            )
                        }),
                )
                .child(
                    Button::new("launcher-open")
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::ExternalLink)
                        .label(t("manage.launchers.open"))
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
                        Button::new("launcher-adopt")
                            .small()
                            .ghost()
                            .rounded_full()
                            .icon(IconName::FolderOpen)
                            .label(t("manage.launchers.adopt"))
                            .disabled(no_wine)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.adopt(launcher, window, cx)
                            })),
                    )
                })
                .child(
                    Button::new("launcher-setup")
                        .debug_selector(move || format!("launcher-{}-set-up", launcher.id()))
                        .small()
                        .primary()
                        .rounded_full()
                        .icon(IconName::Download)
                        .label(t("manage.launchers.set_up"))
                        .disabled(no_wine)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_up(launcher, window, cx)
                        })),
                )
                .into_any_element()
        };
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
                            div()
                                .size(rems(2.0))
                                .rounded_full()
                                .bg(if status.installed {
                                    primary.opacity(0.16)
                                } else {
                                    theme.muted.opacity(0.55)
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(logo.icon().small().text_color(if status.installed {
                                    primary_icon
                                } else {
                                    muted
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
                    .child(div().text_sm().text_color(muted).child(match launcher {
                        Launcher::BattleNet => t("manage.launchers.about.battlenet"),
                        Launcher::EaApp => t("manage.launchers.about.ea"),
                        Launcher::Ubisoft => t("manage.launchers.about.ubisoft"),
                        Launcher::Rockstar => t("manage.launchers.about.rockstar"),
                    }))
                    // Concise one-line note for launchers whose local data only lists installed games.
                    .when_some(installed_only_tooltip(launcher), |body, tip| {
                        let id = format!("launcher-{}-installed-only", launcher.id());
                        body.child(
                            h_flex()
                                .id(ElementId::Name(format!("{id}-tip").into()))
                                .debug_selector(move || id.clone())
                                .gap_1()
                                .items_center()
                                .text_xs()
                                .text_color(muted)
                                .tooltip(move |window, cx| wrapped_tooltip(tip.clone(), window, cx))
                                .child(t("manage.launchers.ea.installed_only"))
                                .child(Icon::new(IconName::Info).xsmall().flex_shrink_0()),
                        )
                    }),
            )
            .child(h_flex().justify_end().child(actions))
            .into_any_element()
    }
}
