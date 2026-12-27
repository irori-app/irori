//! One-click runtimes and reviewable component profiles.
use super::*;

impl WinetricksPanel {
    pub(super) fn quick_components(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let busy = self.busy(cx);
        let c = UiColors::of(cx);
        let mut quick = group_panel(cx)
            .debug_selector(|| "winetricks-quick-runtimes".into())
            .child(
                div()
                    .p_2()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("settings.winetricks.quick.label")),
            );
        for (code, key) in QUICK_VERBS {
            let selected = self.selected.iter().any(|s| s == code);
            quick = quick.child(
                h_flex()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(Icon::new(IconName::Package).small())
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().font_medium().child(t(key)))
                            .child(div().text_xs().text_color(c.muted).child(code)),
                    )
                    .child(if self.installed.iter().any(|s| s == code) {
                        Pill::tonal(t("settings.winetricks.installed"), PillTone::Success)
                            .icon(IconName::Check)
                            .into_any_element()
                    } else {
                        Button::new(ElementId::Name(format!("winetricks-quick-{code}").into()))
                            .outline()
                            .small()
                            .rounded_full()
                            .icon(if selected {
                                IconName::Check
                            } else if self.selecting {
                                IconName::Plus
                            } else {
                                IconName::Download
                            })
                            .loading(self.installing.as_deref() == Some(code))
                            .disabled(busy)
                            .label(t(if selected {
                                "settings.common.remove"
                            } else if self.selecting {
                                "settings.common.add"
                            } else {
                                "settings.common.install"
                            }))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.install(code.to_string(), w, cx)
                            }))
                            .into_any_element()
                    }),
            );
        }
        quick
    }
}
