//! Device actions stay separate from in-game profiles and Big Screen navigation.
use super::super::wizard;
use super::*;
use gpui_kit::component::{Icon, Sizable as _};
use irori_ui::gamepad::bindings::CALIBRATION_ORDER;

pub(in crate::controller_map) fn link(
    id: &'static str,
    title: &'static str,
    route: &'static str,
) -> AnyElement {
    btn_ic(
        id,
        CapsuleBtnVariant::Outline,
        Size::Small,
        IconName::ChevronRight,
        Some(t(title)),
        move |_, _, cx| {
            irori_ui::navigate(irori_ui::Route::Settings(route.into()), cx);
        },
    )
    .dbg(id)
    .into_any_element()
}

pub(in crate::controller_map) fn heading(
    icon: IconName,
    title: &'static str,
    cx: &App,
) -> gpui_kit::Div {
    row()
        .px_3p5()
        .py_3()
        .gap_2()
        .child(Icon::new(icon).small().text_color(UiColors::of(cx).primary))
        .child(div().text_sm().font_semibold().child(t(title)))
}

impl ButtonMapPanel {
    pub(super) fn device_overview(
        &mut self,
        prefs: &ControllerPrefs,
        shown: ControllerKind,
        available: (f32, f32),
        strip: AnyElement,
        controls: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let (width, height) = available;
        let wide = width >= 55.;
        let span = if wide { (width - 1.) / 2. } else { width };
        let preview = self.render_device_preview(prefs, shown, (span, height), cx);
        let buttons = panel_card(cx)
            .child(
                row_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .flex_wrap()
                    .child(
                        btn_ic(
                            "device-buttons-toggle",
                            CapsuleBtnVariant::Ghost,
                            Size::Small,
                            if self.button_list_open {
                                IconName::ChevronUp
                            } else {
                                IconName::ChevronDown
                            },
                            Some(t("settings.controller_map.overview.buttons_short")),
                            cx.listener(|this, _, _, cx| {
                                this.button_list_open = !this.button_list_open;
                                cx.notify();
                            }),
                        )
                        .dbg("device-buttons-toggle"),
                    )
                    .children(active_controller(cx).map(|target| {
                        btn_ic(
                            "device-calibrate",
                            CapsuleBtnVariant::Outline,
                            Size::Small,
                            IconName::Gamepad2,
                            Some(t("settings.controller_map.remap_with_controller")),
                            cx.listener(move |this, _, window, cx| {
                                this.stop_editing(cx);
                                let profile = Self::prefs(cx).active_game_profile_id().to_owned();
                                wizard::open_calibration_wizard_for_profile(
                                    target.clone(),
                                    Some(profile),
                                    window,
                                    cx,
                                );
                            }),
                        )
                        .dbg("device-calibrate")
                    })),
            )
            .when(self.button_list_open, |p| {
                p.child(
                    wrap_row()
                        .debug_selector(|| "device-buttons-list".into())
                        .gap_2()
                        .px_3()
                        .py_2()
                        .border_t_1()
                        .border_color(c.hairline)
                        .children(CALIBRATION_ORDER.into_iter().map(|button| {
                            let key = gpui_kit::ElementId::Name(
                                format!("device-key-{}", button.id()).into(),
                            );
                            btn_xs(
                                key,
                                if self.preview_button == Some(button) {
                                    CapsuleBtnVariant::Primary
                                } else {
                                    CapsuleBtnVariant::Outline
                                },
                                wizard::calibration_button_name(button, shown),
                                cx.listener(move |this, _, _, cx| {
                                    this.preview_button = Some(button);
                                    cx.notify();
                                }),
                            )
                        })),
                )
            });
        use irori_settings_schema::OverlayToggleTrigger;
        use irori_ui::gamepad::PadButton;
        let shortcut = match irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .overlay
            .effective_toggle_trigger(irori_core::platform::in_steam_game_mode())
        {
            OverlayToggleTrigger::Guide => shown.button_label(PadButton::Guide).to_string(),
            OverlayToggleTrigger::SelectStart => format!(
                "{} + {}",
                shown.button_label(PadButton::Select),
                shown.button_label(PadButton::Start)
            ),
        };
        let nav = panel_card(cx)
            .child(heading(
                IconName::SlidersHorizontal,
                "settings.big_screen.navigation",
                cx,
            ))
            .child(controls)
            .child(
                row_between()
                    .px_3p5()
                    .py_2()
                    .gap_2()
                    .flex_wrap()
                    .child(txt_xs_bold(shortcut, c.fg))
                    .child(link(
                        "device-overlay-shortcuts",
                        "settings.overlay.shortcuts_title",
                        "field:panel.overlay",
                    )),
            )
            .child(
                row_between()
                    .px_3p5()
                    .py_3()
                    .gap_2()
                    .flex_wrap()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(txt_xs_bold(t("settings.group.big_picture"), c.fg))
                    .child(link(
                        "open-big-screen-settings",
                        "settings.big_screen.controls",
                        "field:panel.big-screen-navigation",
                    )),
            );
        let profiles = panel_card(cx)
            .child(heading(
                IconName::Gamepad2,
                "settings.controller_map.games.profile_label",
                cx,
            ))
            .child(
                row_between()
                    .px_3p5()
                    .py_3()
                    .gap_2()
                    .flex_wrap()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(
                        txt_xs_bold(Self::active_profile_display_name(prefs), c.fg)
                            .min_w_0()
                            .truncate(),
                    )
                    .child(link(
                        "device-profiles",
                        "game.menu.manage",
                        "controller/in-game-remaps",
                    )),
            );
        let pane = || col().gap_3().when(wide, |d| d.flex_1());
        col()
            .track_focus(&self.focus)
            .gap_3()
            .child(strip)
            .child(
                col()
                    .gap_3()
                    .when(wide, |d| d.flex_row().items_start())
                    .child(pane().child(preview).child(buttons))
                    .child(pane().child(nav).child(profiles)),
            )
            .into_any_element()
    }
}
