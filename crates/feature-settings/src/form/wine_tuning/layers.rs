//! Translation, synchronization and library settings share the same field
//! renderers as search, so pinning, validation and resets stay consistent.
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Styled as _, Window, div, rems,
};
use irori_runtime::DxTool;
use irori_ui::components::label_with_tooltip;
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use serde_json::Value;

use crate::form::{
    PrefixAction, SettingsForm,
    control_helpers::divided_card,
    wave_card::{card, card_with_action},
};
use crate::registry::FieldSpec;
use crate::widgets::{CAPSULE_RADIUS, disclosure_row};

pub(in crate::form) fn library_setting(path: &str) -> bool {
    matches!(
        path,
        "autoInstallDxvk"
            | "iroriDxvkVersion"
            | "autoInstallVkd3d"
            | "iroriVkd3dVersion"
            | "preferSystemLibs"
    )
}

impl SettingsForm {
    pub(in crate::form) fn wine_field_help(
        &self,
        spec: &FieldSpec,
    ) -> Option<gpui_kit::SharedString> {
        match spec.path {
            "iroriNoWine" if self.bool_value(spec.path) => Some(t("settings.tools.windows_only")),
            "iroriCncDdraw" if self.bool_value(spec.path) => Some(self.cnc_ddraw_help()),
            _ => None,
        }
    }

    /// Show the user override which wins over the default, never the whole environment.
    fn cnc_ddraw_help(&self) -> gpui_kit::SharedString {
        use irori_runtime::env::has_dll_override;

        if let Some((_, mode)) = self
            .value("iroriDllOverrides")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .rev()
            .filter_map(|entry| {
                irori_core::DllOverride::new(
                    entry.get("dll")?.as_str()?,
                    entry.get("mode")?.as_str()?,
                )?
                .wine_pair()
            })
            .find(|(dll, _)| has_dll_override(dll, "ddraw"))
        {
            return format!("{} · ddraw={mode}", t("settings.field.dll_overrides.label")).into();
        }
        if self
            .value("enviromentOptions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .rfind(|v| {
                v.get("key")
                    .and_then(Value::as_str)
                    .is_some_and(|key| key.trim().eq_ignore_ascii_case("WINEDLLOVERRIDES"))
            })
            .and_then(|v| v.get("value")?.as_str())
            .is_some_and(|v| has_dll_override(v, "ddraw"))
        {
            return "WINEDLLOVERRIDES · ddraw".into();
        }
        "cnc-ddraw · ddraw=n,b".into()
    }

    pub(super) fn render_wine_tuning_card(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let has = |path: &str| fields.iter().any(|f| f.path == path);
        let sync_paths: Vec<_> = ["iroriNtsync", "enableEsync", "enableFsync", "enableMsync"]
            .into_iter()
            .filter(|p| has(p))
            .collect();
        let (libraries, graphics): (Vec<_>, Vec<_>) = fields
            .iter()
            .copied()
            .filter(|f| f.group == "settings.group.graphics_translation")
            .partition(|f| library_setting(f.path));
        if sync_paths.is_empty() && graphics.is_empty() && libraries.is_empty() {
            return None;
        }
        let c = UiColors::of(cx);
        let graphics = (!graphics.is_empty()).then(|| {
            let rows = graphics
                .into_iter()
                .map(|f| self.render_field(f, true, window, cx))
                .collect();
            card(
                t("settings.group.graphics_translation"),
                IconName::Package,
                first_tight,
                rows,
                cx,
            )
            .debug_selector(|| "wine-graphics".into())
        });
        let sync = (!sync_paths.is_empty()).then(|| {
            let line = h_flex().w_full().flex_wrap().gap_2().p_3().children(
                sync_paths.iter().copied().filter_map(|path| {
                    let spec = crate::registry::find(path)?;
                    let tip = spec.tooltip_text();
                    let mut chip = h_flex()
                        .flex_1()
                        .min_w(rems(
                            if matches!(self.target, super::FormTarget::Defaults) {
                                8.
                            } else {
                                9.
                            },
                        ))
                        .items_center()
                        .gap_1p5()
                        .p_2p5()
                        .rounded_lg()
                        .border_1()
                        .border_color(c.hairline)
                        .bg(c.bg.opacity(0.45))
                        .child(
                            div().flex_1().text_sm().child(label_with_tooltip(
                                spec.label_text(),
                                (!tip.is_empty())
                                    .then(|| (gpui_kit::SharedString::new_static(path), tip)),
                                cx,
                            )),
                        )
                        .child(
                            Switch::new(ElementId::Name(format!("wine-sync-{path}").into()))
                                .checked(self.bool_value(path))
                                .disabled(self.disabled_reason(spec).is_some())
                                .on_click(cx.listener(move |this, val: &bool, w, cx| {
                                    this.write(path, Value::Bool(*val), w, cx)
                                })),
                        );
                    if self.is_overridden(spec) || self.is_changed_from_default(spec) {
                        chip = chip.child(self.reset_path_btn(path, cx));
                    } else if let Some(btn) = self.pin_menu(spec, cx) {
                        chip = chip.child(btn);
                    }
                    Some(chip)
                }),
            );
            card_with_action(
                t("settings.group.wine_sync"),
                IconName::Activity,
                first_tight && graphics.is_none(),
                vec![line.into_any_element()],
                self.group_reset("reset-wine-sync", sync_paths, cx),
                cx,
            )
            .debug_selector(|| "wine-sync".into())
        });

        let disclosure = (!libraries.is_empty()).then(|| self.libraries(&libraries, window, cx));
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .children(graphics)
                .children(sync)
                .children(disclosure),
        )
    }

    fn libraries(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = "wine-libraries";
        let expanded = self.pref_open.contains(key);
        let count = fields.iter().filter(|f| self.bool_value(f.path)).count();
        let heading = disclosure_row(
            key,
            Some(IconName::Layers),
            t("settings.compat.libraries"),
            (count > 0).then(|| count.to_string().into()),
            expanded,
            cx,
            cx.listener(move |this, _, _, cx| {
                if !this.pref_open.remove(key) {
                    this.pref_open.insert(key);
                }
                cx.notify();
            }),
        );
        let mut rows = vec![
            div()
                .w_full()
                .debug_selector(|| "wine-libraries".into())
                .child(heading)
                .into_any_element(),
        ];
        if expanded {
            for path in [
                "autoInstallDxvk",
                "iroriDxvkVersion",
                "autoInstallVkd3d",
                "iroriVkd3dVersion",
                "preferSystemLibs",
            ] {
                if let Some(field) = fields.iter().find(|f| f.path == path) {
                    rows.push(self.render_field(field, true, window, cx));
                }
            }
            rows.extend(self.dx_tools(cx));
        }
        div().w_full().pt_4().child(divided_card(rows, cx))
    }

    /// The same commands and pending state are used by Environment and Components.
    pub(crate) fn dx_tools(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !cfg!(target_os = "linux")
            || !self.prefix_actions
            || self.effective.wine_version.is_proton()
            || self.bool_value("iroriNoWine")
        {
            return None;
        }
        let rows = DxTool::ALL
            .into_iter()
            .map(|dx| {
                let active = self.running_dx.get(&dx);
                let action = |install: bool, cx: &mut Context<Self>| {
                    let (name, label) = if install {
                        ("dx-install-", "settings.common.install")
                    } else {
                        ("dx-remove-", "settings.common.remove")
                    };
                    let id = format!("{name}{}", dx.id());
                    let button = Button::new(ElementId::Name(id.clone().into()))
                        .debug_selector(move || id.clone())
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .label(t(label))
                        .loading(active == Some(&install))
                        .disabled(active.is_some())
                        .on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(PrefixAction::Dx(dx, install))),
                        );
                    if install {
                        button.outline()
                    } else {
                        button.ghost()
                    }
                };
                h_flex()
                    .w_full()
                    .items_center()
                    .flex_wrap()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .child(div().flex_1().text_sm().child(dx.label()))
                    .child(action(true, cx))
                    .child(action(false, cx))
                    .into_any_element()
            })
            .collect();
        Some(
            card(
                t("settings.tools.group.translation_layers"),
                IconName::Package,
                true,
                rows,
                cx,
            )
            .into_any_element(),
        )
    }
}
