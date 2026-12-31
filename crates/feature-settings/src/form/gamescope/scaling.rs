//! Window mode, output, render size and sharpness.
use super::{SettingsForm, editor::Editor, parse_dim, row};
use crate::form::wave_card;
use crate::widgets::muted;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, Div, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    Window,
};
use irori_services::displays::Display;
use irori_settings_schema::GamescopeSettings;
use irori_ui::i18n::t;
pub(super) use irori_ui_dialogs::gamescope_cards::resolution_presets as presets;
use std::rc::Rc;

/// The monitor, resolution, sharpness and idle menus all edit the same form.
pub(super) fn choice_menu<T: Clone + 'static>(
    button: Button,
    choices: impl IntoIterator<Item = (SharedString, T, bool)>,
    apply: impl Fn(&mut SettingsForm, T, &mut Window, &mut Context<SettingsForm>) + Copy + 'static,
    cx: &Context<SettingsForm>,
) -> AnyElement {
    let view = cx.weak_entity();
    let choices: Vec<_> = choices.into_iter().collect();
    button
        .dropdown_menu(move |mut menu, _, _| {
            for (label, value, checked) in &choices {
                let view = view.clone();
                let value = value.clone();
                let item = PopupMenuItem::new(label.clone()).checked(*checked);
                menu = menu.item(item.on_click(move |_, w, cx| {
                    if let Some(view) = view.upgrade() {
                        view.update(cx, |this, cx| apply(this, value.clone(), w, cx));
                    }
                }));
            }
            menu
        })
        .into_any_element()
}

impl SettingsForm {
    fn output_choice(&self, gs: &GamescopeSettings, cx: &Context<Self>) -> AnyElement {
        let current = gs.prefer_output.trim();
        let auto = t("settings.gamescope.auto_short");
        let mut choices = vec![(auto.clone(), String::new(), current.is_empty())];
        for d in self.displays.iter().flat_map(|r| &r.displays) {
            if d.enabled && !d.connector.is_empty() {
                let selected = d.connector.eq_ignore_ascii_case(current);
                let label = match d.name.as_deref() {
                    Some(name) if !name.trim().is_empty() => format!("{name} ({})", d.connector),
                    _ => d.connector.clone(),
                };
                choices.push((label.into(), d.connector.clone(), selected));
            }
        }
        let label = if current.is_empty() {
            auto
        } else {
            gs.prefer_output.clone().into()
        };
        let popup = choice_menu(
            Button::new("gs-output-menu")
                .small()
                .outline()
                .label(label)
                .dropdown_caret(true),
            choices,
            |this, connector, w, cx| {
                this.write_gamescope("gamescope.preferOutput", connector.into(), w, cx)
            },
            cx,
        );
        row(
            t("settings.field.gamescope_prefer_output.label"),
            t("settings.field.gamescope_prefer_output.tip"),
            None,
            popup,
            cx,
        )
    }

    fn resolution_row(
        &self,
        gs: &GamescopeSettings,
        display: Option<&Display>,
        output: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (editor, id, edit, tip, w, h) = if output {
            (
                Editor::Output,
                "gs-outres",
                "gs-out-edit",
                t("settings.pair.output_resolution.tip"),
                &gs.upscale_width,
                &gs.upscale_height,
            )
        } else {
            (
                Editor::Game,
                "gs-gameres",
                "gs-game-edit",
                t("settings.pair.game_resolution.tip"),
                &gs.game_width,
                &gs.game_height,
            )
        };
        let auto = t("settings.gamescope.auto_short");
        let selected = (parse_dim(w), parse_dim(h));
        let label = if selected == (None, None) {
            auto.clone()
        } else {
            let dim = |n: Option<u32>| n.map_or_else(|| auto.to_string(), |n| n.to_string());
            format!("{} × {}", dim(selected.0), dim(selected.1)).into()
        };
        let choices = std::iter::once((auto, (0, 0), selected == (None, None))).chain(
            presets(output, gs, display)
                .into_iter()
                .map(|(label, w, h)| (label, (w, h), selected == (Some(w), Some(h)))),
        );
        let menu = choice_menu(
            Button::new(id)
                .small()
                .outline()
                .label(label)
                .dropdown_caret(true),
            choices,
            move |this, (w, h), window, cx| {
                let dim = |n: u32| if n == 0 { String::new() } else { n.to_string() };
                editor.save(this, &dim(w), &dim(h), window, cx)
            },
            cx,
        );
        row(
            editor.title(),
            tip,
            (!output && !gs.enable_upscaling && (gs.sets_window() || !gs.is_enabled()))
                .then(|| t("settings.gamescope.unfiltered_size")),
            h_flex()
                .items_center()
                .gap_1()
                .child(menu)
                .child(
                    Button::new(edit)
                        .small()
                        .ghost()
                        .icon(IconName::Pencil)
                        .tooltip(t("settings.common.edit"))
                        .accessibility_label(editor.title())
                        .on_click(cx.listener(move |this, _, w, cx| editor.open(this, w, cx))),
                )
                .into_any_element(),
            cx,
        )
    }

    pub(super) fn render_gamescope_scaling_column(
        &self,
        gs: &GamescopeSettings,
        display: Option<&Display>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let rail = self.write_str_rail(
            "gs-win",
            "gamescope.windowType",
            &gs.window_type,
            [
                ("fullscreen", t("settings.option.window_type.fullscreen")),
                ("borderless", t("settings.option.window_type.borderless")),
                ("windowed", t("settings.option.window_type.windowed")),
            ]
            .map(|(id, label)| (id.into(), label, None, false)),
            false,
            cx,
        );
        let output = wave_card::card(
            t("settings.gamescope.group_scaling"),
            IconName::Monitor,
            true,
            vec![
                row(
                    t("settings.field.gamescope_window_type.label"),
                    t("settings.field.gamescope_window_type.tip"),
                    None,
                    rail,
                    cx,
                ),
                self.output_choice(gs, cx),
                self.resolution_row(gs, display, true, cx),
            ],
            cx,
        );
        let toggle = Switch::new("gs-upscale-switch")
            .checked(gs.enable_upscaling)
            .tooltip(t("settings.field.gamescope_enable_upscaling.tip"))
            .accessibility_label(t("settings.field.gamescope_enable_upscaling.label"))
            .on_click(cx.listener(|this, checked: &bool, w, cx| {
                this.write_gamescope("gamescope.enableUpscaling", (*checked).into(), w, cx)
            }));
        let mut rows = vec![];
        if gs.enable_upscaling || !gs.game_width.is_empty() || !gs.game_height.is_empty() {
            // Gamescope still receives -w/-h while its filter is off.
            rows.push(self.resolution_row(gs, display, false, cx));
        } else {
            rows.push(
                muted(t("settings.gamescope.stage_native"), cx)
                    .px_4()
                    .py_3()
                    .text_sm()
                    .into_any_element(),
            );
        }
        if gs.enable_upscaling {
            let show_sgsr = self
                .gamescope_probe
                .as_ref()
                .is_some_and(|p| p.supports_sgsr)
                || gs.upscale_method == "sgsr";
            let methods: Vec<&str> = if show_sgsr {
                vec!["fsr", "nis", "sgsr", "integer", "stretch"]
            } else {
                vec!["fsr", "nis", "integer", "stretch"]
            };
            let rail = self.write_str_rail(
                "gs-method",
                "gamescope.upscaleMethod",
                &gs.upscale_method,
                methods
                    .into_iter()
                    .map(|s| (s.into(), super::upscale_short_label(s).into(), None, false)),
                false,
                cx,
            );
            rows.push(row(
                t("settings.field.gamescope_upscale_method.label"),
                t("settings.field.gamescope_upscale_method.tip"),
                None,
                rail,
                cx,
            ));
            if matches!(gs.upscale_method.as_str(), "fsr" | "nis" | "sgsr") {
                let owner = cx.entity().downgrade();
                rows.push(irori_ui_dialogs::gamescope_cards::render_sharpness_row(
                    gs,
                    Rc::new(move |val, w, cx| {
                        if let Some(view) = owner.upgrade() {
                            let s = val.map(|n| n.to_string()).unwrap_or_default();
                            view.update(cx, |this, cx| {
                                this.write("gamescope.sharpness", s.into(), w, cx)
                            });
                        }
                    }),
                    window,
                    cx,
                ));
            }
        }
        let scaling = wave_card::card_with_action(
            t("settings.field.gamescope_enable_upscaling.label"),
            IconName::Scaling,
            true,
            rows,
            Some(toggle.into_any_element()),
            cx,
        );
        v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            .child(output)
            .child(scaling)
    }
}
