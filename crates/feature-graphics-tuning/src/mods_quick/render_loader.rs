//! Context-aware Mod Loader card for [`ModsQuickPanel`]:
//! - Elder Scrolls / Fallout / Bethesda: Script Extender `Switch`
//! - Unity games: equal-width `Off | BepInEx | MelonLoader` segmented rail
//! - Other games: returns `None` (zero extra chrome)

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems, transparent_black,
};
use irori_services_mods::{ModsView, ScriptExtender, UnityLoader, UnityModLoader};
use irori_ui::UiColors;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::settings_widgets::{RowState, field_row, group_panel, label_with_tooltip};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_strong, icon_halo};

use super::ModsQuickPanel;

pub(super) fn unity_loader_name(loader: UnityModLoader) -> &'static str {
    match loader {
        UnityModLoader::Off => "",
        UnityModLoader::BepInEx => "BepInEx",
        UnityModLoader::MelonLoader => "MelonLoader",
    }
}

impl ModsQuickPanel {
    pub(super) fn render_loader_card(
        &self,
        view: &ModsView,
        running: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(se) = &view.script_extender {
            return Some(self.render_script_extender_card(se, running, cx));
        }
        if let Some(ul) = &view.unity_loader {
            return Some(self.render_unity_loader_card(ul, running, cx));
        }
        None
    }

    fn render_script_extender_card(
        &self,
        se: &ScriptExtender,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let pill = if se.in_use {
            Some(Pill::tonal(
                t_args("settings.mods_quick.extender_active", &[("name", se.name)]),
                PillTone::Success,
            ))
        } else if se.available {
            Some(Pill::tonal(
                t_args("settings.mods_quick.extender_ready", &[("name", se.name)]),
                PillTone::Primary,
            ))
        } else {
            None
        };
        let help: SharedString = if se.steam {
            t_args("settings.mods_quick.extender_steam", &[("name", se.name)])
        } else if !se.available && !se.in_use {
            t_args(
                "settings.mods_quick.extender_missing",
                &[("loader", &se.loader)],
            )
        } else {
            se.loader.clone().into()
        };
        let se_switch = Switch::new("mq-script-extender")
            .checked(se.in_use)
            .disabled(running || se.steam || (!se.available && !se.in_use))
            .on_click(cx.listener(|this, checked: &bool, w, cx| {
                this.set_script_extender(*checked, w, cx);
            }))
            .into_any_element();

        group_panel(cx)
            .debug_selector(|| "mq-loader-card".into())
            .overflow_hidden()
            .child(
                h_flex()
                    .p_3()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(icon_halo(IconName::Cpu, c.primary, rems(1.8), cx))
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("settings.mods_quick.loader_title")),
                            ),
                    )
                    .children(pill),
            )
            .child(
                div()
                    .debug_selector(|| "mq-script-extender-row".into())
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(field_row(
                        RowState {
                            label: t_args(
                                "settings.mods_quick.extender_label",
                                &[("name", se.name)],
                            ),
                            help,
                            tooltip: Some((
                                "mq-script-extender-tip".into(),
                                t_args(
                                    "settings.mods_quick.extender_tip",
                                    &[("loader", &se.loader)],
                                ),
                            )),
                            ..Default::default()
                        },
                        se_switch,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_unity_loader_card(
        &self,
        ul: &UnityLoader,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let pill = match ul.active {
            UnityModLoader::Off => None,
            UnityModLoader::BepInEx => Some(Pill::tonal(
                SharedString::new_static("BepInEx"),
                if ul.bepinex_installed {
                    PillTone::Success
                } else {
                    PillTone::Warning
                },
            )),
            UnityModLoader::MelonLoader => Some(Pill::tonal(
                SharedString::new_static("MelonLoader"),
                if ul.melonloader_installed {
                    PillTone::Success
                } else {
                    PillTone::Warning
                },
            )),
        };

        let status_note: Option<SharedString> = match ul.active {
            UnityModLoader::BepInEx if !ul.bepinex_installed => Some(t_args(
                "settings.mods_quick.unity_loader_missing",
                &[("name", "BepInEx")],
            )),
            UnityModLoader::MelonLoader if !ul.melonloader_installed => Some(t_args(
                "settings.mods_quick.unity_loader_missing",
                &[("name", "MelonLoader")],
            )),
            UnityModLoader::Off
                if cfg!(windows) && (ul.bepinex_in_game_dir || ul.melonloader_in_game_dir) =>
            {
                let name = match (ul.bepinex_in_game_dir, ul.melonloader_in_game_dir) {
                    (true, true) => "BepInEx / MelonLoader",
                    (true, false) => "BepInEx",
                    (false, true) => "MelonLoader",
                    (false, false) => "",
                };
                Some(t_args(
                    "settings.mods_quick.unity_loader_unmanaged_win",
                    &[("name", name)],
                ))
            }
            _ => match (ul.bepinex_installed, ul.melonloader_installed) {
                (true, true) => Some(t_args(
                    "settings.mods_quick.unity_loader_detected",
                    &[("name", "BepInEx · MelonLoader")],
                )),
                (true, false) => Some(t_args(
                    "settings.mods_quick.unity_loader_detected",
                    &[("name", "BepInEx")],
                )),
                (false, true) => Some(t_args(
                    "settings.mods_quick.unity_loader_detected",
                    &[("name", "MelonLoader")],
                )),
                (false, false) => None,
            },
        };

        let disabled = running || self.mutating;
        let rail = self.render_unity_segmented_rail(ul.active, disabled, cx);

        group_panel(cx)
            .debug_selector(|| "mq-loader-card".into())
            .overflow_hidden()
            .child(
                h_flex()
                    .p_3()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(icon_halo(IconName::Cpu, c.primary, rems(1.8), cx))
                            .child(label_with_tooltip(
                                t("settings.mods_quick.unity_loader_label"),
                                Some((
                                    "mq-unity-loader-tip".into(),
                                    t("settings.mods_quick.unity_loader_tip"),
                                )),
                                c.muted,
                            )),
                    )
                    .children(pill),
            )
            .child(
                v_flex()
                    .debug_selector(|| "mq-unity-loader-row".into())
                    .w_full()
                    .gap_2()
                    .px_3()
                    .py_2p5()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(rail)
                    .when_some(status_note, |col, note| {
                        col.child(div().text_xs().text_color(c.muted).child(note))
                    }),
            )
            .into_any_element()
    }

    fn render_unity_segmented_rail(
        &self,
        active: UnityModLoader,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = cx.theme();
        let (bg, secondary, fg, muted_fg, primary, hover_bg) = (
            th.background,
            th.secondary,
            th.foreground,
            th.muted_foreground,
            th.primary,
            th.secondary_hover,
        );
        let border = hairline_strong(cx);
        let active_fg = legible(primary, &[bg, secondary], TEXT_CONTRAST, cx);

        let options: [(&'static str, SharedString, UnityModLoader); 3] = [
            (
                "mq-unity-loader-off",
                t("settings.mods_quick.unity_loader_off"),
                UnityModLoader::Off,
            ),
            (
                "mq-unity-loader-bepinex",
                SharedString::new_static("BepInEx"),
                UnityModLoader::BepInEx,
            ),
            (
                "mq-unity-loader-melonloader",
                SharedString::new_static("MelonLoader"),
                UnityModLoader::MelonLoader,
            ),
        ];

        h_flex()
            .w_full()
            .min_w_0()
            .p_1()
            .rounded_full()
            .gap_1()
            .bg(bg)
            .border_1()
            .border_color(border)
            .when(disabled, |d| d.opacity(0.5))
            .children(options.into_iter().map(move |(id, label, choice)| {
                let selected = active == choice;
                h_flex()
                    .id(ElementId::Name(id.into()))
                    .debug_selector(move || id.into())
                    .flex_1()
                    .w_0()
                    .min_w_0()
                    .min_h(rems(1.75))
                    .items_center()
                    .justify_center()
                    .px_2()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .text_xs()
                    .when(!disabled, |d| d.cursor_pointer().keyboard_focusable(cx))
                    .when(selected, |d| {
                        d.bg(primary.opacity(0.18))
                            .border_color(primary)
                            .text_color(active_fg)
                            .font_semibold()
                    })
                    .when(!selected, |d| {
                        d.border_color(transparent_black())
                            .text_color(muted_fg)
                            .when(!disabled, |d| {
                                d.hover(move |s| s.bg(hover_bg).text_color(fg))
                            })
                    })
                    .child(div().min_w_0().truncate().child(label))
                    .when(!disabled, |d| {
                        d.on_click(cx.listener(move |this, _, w, cx| {
                            if !selected {
                                this.set_unity_mod_loader(choice, w, cx);
                            }
                        }))
                    })
            }))
            .into_any_element()
    }
}
