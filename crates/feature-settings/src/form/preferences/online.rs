//! Download speed, connection security and integration settings.
use super::super::render::{ChipSpec, selectable_chip};
use super::*;
use crate::widgets::{ConfirmDialogSpec, capsule_input_shell, open_confirm_dialog};
use gpui_kit::{AnyElement, SharedString, component::input::Input};
use serde_json::Value;

impl SettingsForm {
    pub(in crate::form) fn download_speed(
        &self,
        spec: &'static FieldSpec,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = spec.path;
        let Some(state) = self.texts.get(path) else {
            return div().into_any_element();
        };
        let current = self.value(path).and_then(Value::as_u64).unwrap_or(0);
        let muted_fg = cx.theme().muted_foreground;
        let presets: [(u64, SharedString); 5] = [
            (0, t("settings.download_speed.unlimited")),
            (5_120, "5 MB/s".into()),
            (15_360, "15 MB/s".into()),
            (30_720, "30 MB/s".into()),
            (51_200, "50 MB/s".into()),
        ];
        let options = presets
            .into_iter()
            .map(|(kbps, label)| {
                let id: SharedString = format!("speed-preset-{kbps}").into();
                selectable_chip(
                    ChipSpec {
                        id: id.clone(),
                        debug_id: Some(id),
                        label,
                        tooltip: None,
                        active: current == kbps,
                        show_check: false,
                        accent_border: false,
                        wide_padding: false,
                    },
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.errors.remove(path);
                        if let Some(input) = this.texts.get(path) {
                            input.update(cx, |s, cx| s.set_value(kbps.to_string(), window, cx));
                        }
                        this.write(path, Value::from(kbps), window, cx);
                    })),
                    cx,
                )
            })
            .collect::<Vec<_>>();
        v_flex()
            .w_full()
            .gap_3()
            .child(h_flex().w_full().flex_wrap().gap_1p5().children(options))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(t("settings.pref.custom_speed")))
                    .child(
                        capsule_input_shell(cx)
                            .debug_selector(|| "download-custom".into())
                            .w(rems(10.))
                            .child(
                                Input::new(state)
                                    .id("field-maxDownloadSpeed")
                                    .appearance(false)
                                    .aria_label(spec.label_text())
                                    .suffix(div().text_xs().text_color(muted_fg).child("KB/s")),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(in crate::form) fn toggle_preference(
        &mut self,
        path: &'static str,
        value: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if path != "downloadNoHttps" || !value {
            self.write(path, value.into(), window, cx);
            return;
        }
        let view = cx.entity().downgrade();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "downloads-http",
                icon: IconName::CircleAlert,
                title: t("settings.pref.http_title"),
                description: t("settings.pref.http_warning"),
                confirm_label: t("settings.field.download_no_https.label"),
                danger: true,
            },
            move |w, cx| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |this, cx| this.write(path, true.into(), w, cx));
                }
            },
            window,
            cx,
        );
    }
}
