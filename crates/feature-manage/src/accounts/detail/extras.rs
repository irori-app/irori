//! Store-specific settings cards (Epic tools and GOG Galaxy).

use super::*;

impl AccountsView {
    /// Store-specific settings and tool cards shown inside a store's detail page
    /// (Epic EOS overlay + EGL sync; GOG Galaxy Comet + online status).
    pub(super) fn render_store_extras(
        &self,
        runner: Runner,
        app: &irori_core::AppSettings,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        match runner {
            Runner::Legendary => match (self.eos_overlay.clone(), self.egl_sync.clone()) {
                (Some(eos), Some(egl)) => vec![eos.into_any_element(), egl.into_any_element()],
                _ => Vec::new(),
            },
            Runner::Gog => vec![self.render_gog_settings_card(app, cx)],
            Runner::GameJolt => vec![self.render_gamejolt_settings_card(app, cx)],
            _ => Vec::new(),
        }
    }

    fn render_gog_settings_card(
        &self,
        app: &irori_core::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let comet_on = app.comet_support;
        let presence_on = !app.disable_gog_presence;
        let galaxy_launch_on = app.gog_launch_via_galaxy;
        card(cx)
            .id("store-gog-settings")
            .debug_selector(|| "store-gog-settings".into())
            .h_full()
            .p_4()
            .gap_3()
            .child(
                h_flex().w_full().min_h(rems(1.6)).items_center().child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .child(t("manage.gog.section_title")),
                ),
            )
            .child(
                v_flex()
                    .w_full()
                    .flex_1()
                    .overflow_hidden()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .bg(theme.background)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_3p5()
                            .py_3()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(t("manage.gog.comet.label")),
                                    )
                                    .child(info_tip(
                                        "gog-comet-tip",
                                        t("manage.gog.comet.tip"),
                                        cx,
                                    )),
                            )
                            .child(Switch::new("gog-comet-switch").checked(comet_on).on_click(
                                |checked: &bool, _, cx| {
                                    let on = *checked;
                                    backend_op(cx, move |b| {
                                        b.settings.update_app(|s| s.comet_support = on);
                                    });
                                },
                            )),
                    )
                    .child(irori_ui::surface::hairline(cx))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_3p5()
                            .py_3()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(t("manage.gog.presence.label")),
                                    )
                                    .child(info_tip(
                                        "gog-presence-tip",
                                        t("manage.gog.presence.tip"),
                                        cx,
                                    )),
                            )
                            .child(
                                Switch::new("gog-presence-switch")
                                    .checked(presence_on)
                                    .on_click(|checked: &bool, _, cx| {
                                        let disable = !*checked;
                                        backend_op(cx, move |b| {
                                            b.settings
                                                .update_app(|s| s.disable_gog_presence = disable);
                                        });
                                    }),
                            ),
                    )
                    .when(cfg!(windows), |el| {
                        el.child(irori_ui::surface::hairline(cx)).child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .px_3p5()
                                .py_3()
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_medium()
                                                .child(t("manage.gog.galaxy_launch.label")),
                                        )
                                        .child(info_tip(
                                            "gog-galaxy-launch-tip",
                                            t("manage.gog.galaxy_launch.tip"),
                                            cx,
                                        )),
                                )
                                .child(
                                    Switch::new("gog-galaxy-launch-switch")
                                        .checked(galaxy_launch_on)
                                        .on_click(|checked: &bool, _, cx| {
                                            let on = *checked;
                                            backend_op(cx, move |b| {
                                                b.settings.update_app(|s| {
                                                    s.gog_launch_via_galaxy = on;
                                                });
                                            });
                                        }),
                                ),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_gamejolt_settings_card(
        &self,
        app: &irori_core::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let followed_on = app.game_jolt_include_followed;
        let playlists_on = app.game_jolt_include_playlists;
        let browser_on = app.game_jolt_show_browser_only;
        card(cx)
            .id("store-gamejolt-settings")
            .debug_selector(|| "store-gamejolt-settings".into())
            .h_full()
            .p_4()
            .gap_3()
            .child(
                h_flex().w_full().min_h(rems(1.6)).items_center().child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .child(t("manage.gamejolt.section_title")),
                ),
            )
            .child(
                v_flex()
                    .w_full()
                    .flex_1()
                    .overflow_hidden()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .bg(theme.background)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_3p5()
                            .py_3()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(t("manage.gamejolt.followed.label")),
                                    )
                                    .child(info_tip(
                                        "gamejolt-followed-tip",
                                        t("manage.gamejolt.followed.tip"),
                                        cx,
                                    )),
                            )
                            .child(
                                Switch::new("gamejolt-followed-switch")
                                    .checked(followed_on)
                                    .on_click(|checked: &bool, _, cx| {
                                        let on = *checked;
                                        backend_op(cx, move |b| {
                                            b.settings
                                                .update_app(|s| s.game_jolt_include_followed = on);
                                            let b = b.clone();
                                            b.clone().spawn(async move {
                                                let _ =
                                                    b.refresh_store(Runner::GameJolt, false).await;
                                            });
                                        });
                                    }),
                            ),
                    )
                    .child(irori_ui::surface::hairline(cx))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_3p5()
                            .py_3()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(t("manage.gamejolt.playlists.label")),
                                    )
                                    .child(info_tip(
                                        "gamejolt-playlists-tip",
                                        t("manage.gamejolt.playlists.tip"),
                                        cx,
                                    )),
                            )
                            .child(
                                Switch::new("gamejolt-playlists-switch")
                                    .checked(playlists_on)
                                    .on_click(|checked: &bool, _, cx| {
                                        let on = *checked;
                                        backend_op(cx, move |b| {
                                            b.settings
                                                .update_app(|s| s.game_jolt_include_playlists = on);
                                            let b = b.clone();
                                            b.clone().spawn(async move {
                                                let _ =
                                                    b.refresh_store(Runner::GameJolt, false).await;
                                            });
                                        });
                                    }),
                            ),
                    )
                    .child(irori_ui::surface::hairline(cx))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_3p5()
                            .py_3()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(t("manage.gamejolt.browser_only.label")),
                                    )
                                    .child(info_tip(
                                        "gamejolt-browser-only-tip",
                                        t("manage.gamejolt.browser_only.tip"),
                                        cx,
                                    )),
                            )
                            .child(
                                Switch::new("gamejolt-browser-only-switch")
                                    .checked(browser_on)
                                    .on_click(|checked: &bool, _, cx| {
                                        let on = *checked;
                                        backend_op(cx, move |b| {
                                            b.settings
                                                .update_app(|s| s.game_jolt_show_browser_only = on);
                                        });
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }
}
