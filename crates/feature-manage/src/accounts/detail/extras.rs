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
    ) -> Option<AnyElement> {
        match runner {
            Runner::Legendary => {
                let (eos, egl) = (self.eos_overlay.clone()?, self.egl_sync.clone()?);
                Some(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_stretch()
                        .gap_4()
                        .child(div().flex_1().min_w(rems(20.)).child(eos))
                        .child(div().flex_1().min_w(rems(20.)).child(egl))
                        .into_any_element(),
                )
            }
            Runner::Gog => Some(self.render_gog_settings_card(app, cx)),
            _ => None,
        }
    }

    fn render_gog_settings_card(
        &self,
        app: &irori_core::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let comet_on = app.comet_support;
        let presence_on = !app.disable_gog_presence;
        v_flex()
            .id("store-gog-settings")
            .debug_selector(|| "store-gog-settings".into())
            .w_full()
            .gap_2()
            .child(section_heading(t("manage.gog.section_title"), cx))
            .child(
                v_flex()
                    .w_full()
                    .overflow_hidden()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .bg(theme.secondary)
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
                    ),
            )
            .into_any_element()
    }
}
