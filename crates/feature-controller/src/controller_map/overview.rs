//! Unified `Settings -> Controller -> Overview` screen.

pub(super) mod devices;
mod diagram_stage;

#[cfg(test)]
pub(super) use diagram_stage::{arrange_pill_tops, stage_height_for_pills};

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Size, StyledExt as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rgb,
};
use irori_settings_schema::controller_prefs::{ConfirmButton, ControllerPrefs};
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::gamepad::bindings::{ButtonMap, REBINDABLE};
use irori_ui::gamepad::drawing::{self, Part, Shape};
use irori_ui::gamepad::{self, ControllerInfo, ControllerKind, GamepadInput, PadButton};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::theme::UiColors;

use crate::controllers::{
    ControllerStripSpec, active_controller, connected_controllers, render_controller_strip,
};
use irori_ui::settings_widgets::{CAPSULE_RADIUS, label_with_tooltip};

use super::{
    ButtonMapPanel, CapBtnExt as _, Job, btn_ic, btn_xs, capsule_dropdown, card_box, col,
    confirm_label, dot, menu_choice, notify_refresh, panel_card, render_glyph_dropdown, row,
    row_between, stage_viewport_rems, txt_xs, txt_xs_bold, wrap_row,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HoveredShortcut {
    SwitchTop,
    Nav(Job),
}

pub(super) fn select_start_label(shown: ControllerKind) -> SharedString {
    format!(
        "{} + {}",
        shown.button_label(PadButton::Select),
        shown.button_label(PadButton::Start)
    )
    .into()
}

const MIN_STAGE_W_REM: f32 = 49.0;
pub(super) const SETTINGS_CHROME_W_REM: f32 = 25.0;

#[derive(Debug, Clone, Copy)]
pub(super) struct StageMetrics {
    pub(super) stage_w: f32,
    pub(super) svg_w: f32,
    pub(super) svg_h: f32,
    pub(super) svg_x: f32,
    pub(super) svg_y: f32,
    pub(super) stage_h: f32,
    pub(super) pill_w: f32,
    pub(super) pill_h: f32,
    pub(super) right_pill_x: f32,
    pub(super) top_pill_w: f32,
    pub(super) top_pill_y: f32,
}

impl StageMetrics {
    pub(super) fn compute(avail_w_rem: f32, vis_h_rem: f32) -> Self {
        let stage_w = avail_w_rem.clamp(MIN_STAGE_W_REM, 114.0);
        let pill_w = (stage_w * 0.23).clamp(13.8, 22.0);
        let leader_gap = (stage_w * 0.045).clamp(2.2, 5.2);
        let max_svg_w = (stage_w - 2.0 * (pill_w + leader_gap)).max(20.0);
        let max_svg_h = (vis_h_rem - 23.0).clamp(15.0, 34.0) * drawing::WIDTH / drawing::HEIGHT;
        let svg_w = max_svg_w.min(max_svg_h).clamp(21.0, 44.0);
        let svg_h = svg_w * drawing::HEIGHT / drawing::WIDTH;
        let svg_y = (3.15 + (svg_w - 22.0) * 0.032).clamp(3.0, 3.85);
        Self {
            stage_w,
            svg_w,
            svg_h,
            svg_x: (stage_w - svg_w) * 0.5,
            svg_y,
            stage_h: svg_y + svg_h + 0.90,
            pill_w,
            pill_h: (2.35 + (svg_w - 22.0) * 0.028).clamp(2.30, 2.95),
            right_pill_x: stage_w - pill_w,
            top_pill_w: (svg_w * 0.96).clamp(24.0, 34.0),
            top_pill_y: 0.30,
        }
    }
}

fn face_button_accent(button: PadButton, shown: ControllerKind) -> Option<(Hsla, Hsla)> {
    let (dark, light): (Hsla, Hsla) = (rgb(0x0b1016).into(), rgb(0xf8fafc).into());
    let (hex, fg) = match (Shape::of(shown), button) {
        (Shape::Offset | Shape::SteamController, PadButton::South) => (0x22c55e, dark),
        (Shape::Offset | Shape::SteamController, PadButton::East) => (0xef4444, light),
        (Shape::Offset | Shape::SteamController, PadButton::West) => (0x3b82f6, light),
        (Shape::Offset | Shape::SteamController, PadButton::North) => (0xeab308, dark),
        (Shape::PlayStation, PadButton::South) => (0x60a5fa, dark),
        (Shape::PlayStation, PadButton::East) => (0xf87171, dark),
        (Shape::PlayStation, PadButton::West) => (0xe879f9, dark),
        (Shape::PlayStation, PadButton::North) => (0x34d399, dark),
        _ => return None,
    };
    Some((rgb(hex).into(), fg))
}

fn badge_shell(bg: Hsla, bd: Hsla, fg: Hsla, label: SharedString) -> gpui_kit::Div {
    card_box(CAPSULE_RADIUS, bg, bd)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .text_xs()
        .text_color(fg)
        .child(label)
}

pub(crate) fn render_button_badge(
    button: PadButton,
    shown: ControllerKind,
    cx: &App,
) -> AnyElement {
    let label = shown.button_label(button);
    if matches!(
        button,
        PadButton::South | PadButton::East | PadButton::West | PadButton::North
    ) {
        let c = UiColors::of(cx);
        let (bg, fg, bd) = face_button_accent(button, shown)
            .map(|(bg, fg)| (bg, fg, bg))
            .unwrap_or((c.secondary, c.fg, c.border));
        return badge_shell(bg, bd, fg, label.into())
            .size_5()
            .font_bold()
            .into_any_element();
    }
    irori_ui_dialogs::controller_ui::render_text_keycap(label, cx)
}

fn preset_confirm_pair(
    choice: ConfirmButton,
    display_kind: ControllerKind,
) -> (PadButton, PadButton) {
    let swapped = match choice {
        ConfirmButton::Auto => display_kind.swaps_face_buttons(),
        ConfirmButton::South => false,
        ConfirmButton::East => true,
    };
    if swapped {
        (PadButton::East, PadButton::South)
    } else {
        (PadButton::South, PadButton::East)
    }
}

pub(in crate::controller_map) fn is_custom_confirm(
    prefs: &ControllerPrefs,
    map: &ButtonMap,
    actual: ControllerKind,
) -> bool {
    let (exp_c, exp_b) = preset_confirm_pair(prefs.confirm_button, map.display_kind(actual));
    map.button_for(GamepadInput::Confirm, actual) != Some(exp_c)
        || map.button_for(GamepadInput::Back, actual) != Some(exp_b)
}

pub(in crate::controller_map) fn apply_confirm_choice(
    prefs: &ControllerPrefs,
    choice: ConfirmButton,
    actual: ControllerKind,
) -> ControllerPrefs {
    let mut next = prefs.clone();
    next.confirm_button = choice;
    let (c_btn, b_btn) =
        preset_confirm_pair(choice, ButtonMap::from_prefs(&next).display_kind(actual));
    for (input, btn) in [(GamepadInput::Confirm, c_btn), (GamepadInput::Back, b_btn)] {
        if let Some(updated) = ButtonMap::assigning(&next, input, btn, actual) {
            next = updated;
        }
    }
    next
}

pub(super) type NavRow = (&'static str, Job, &'static str, bool);

use GamepadInput as G;
use Job::Input as I;
pub(super) const BIG_PICTURE_NAV_ROWS: &[NavRow] = &[
    (
        "prev-collection",
        I(G::PrevTrigger),
        "settings.controller_map.job.prev_collection",
        true,
    ),
    (
        "prev-page",
        I(G::PrevPage),
        "settings.controller_map.job.prev",
        false,
    ),
    ("move", Job::Move, "settings.controller_map.job.move", true),
    (
        "next-collection",
        I(G::NextTrigger),
        "settings.controller_map.job.next_collection",
        true,
    ),
    (
        "next-page",
        I(G::NextPage),
        "settings.controller_map.job.next",
        false,
    ),
    (
        "search",
        I(G::Search),
        "settings.controller_map.job.search",
        false,
    ),
    ("alt", I(G::Alt), "settings.controller_map.job.alt", false),
    (
        "back",
        I(G::Back),
        "settings.controller_map.job.back",
        false,
    ),
    (
        "confirm",
        I(G::Confirm),
        "settings.controller_map.job.confirm",
        false,
    ),
    (
        "menu",
        I(G::Menu),
        "settings.controller_map.job.menu",
        false,
    ),
];

impl ButtonMapPanel {
    pub(super) fn resolved_overview_hover(
        &self,
        map: &ButtonMap,
        actual: ControllerKind,
    ) -> Option<HoveredShortcut> {
        if let Some(editing) = self.editing_nav_input {
            return Some(HoveredShortcut::Nav(Job::Input(editing)));
        }
        if self.hovered_shortcut.is_some() {
            return self.hovered_shortcut;
        }
        let part = self.hovered_part?;
        for &(_, job, _, _) in BIG_PICTURE_NAV_ROWS {
            let matched = match job {
                Job::Move => matches!(
                    part,
                    Part::LeftStick
                        | Part::Button(
                            PadButton::DPadUp
                                | PadButton::DPadDown
                                | PadButton::DPadLeft
                                | PadButton::DPadRight
                        )
                ),
                Job::Input(input) => {
                    map.button_for(input, actual)
                        == match part {
                            Part::Button(b) => Some(b),
                            _ => None,
                        }
                }
            };
            if matched {
                return Some(HoveredShortcut::Nav(job));
            }
        }
        (part == Part::Button(PadButton::Select)).then_some(HoveredShortcut::SwitchTop)
    }

    pub(in crate::controller_map) fn on_overview_svg_button_click(
        &mut self,
        button: PadButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let actual = Self::actual_kind(cx);
        if let Some(editing) = self.editing_nav_input {
            if REBINDABLE.contains(&button) {
                self.assign_nav_and_stop(editing, button, actual, window, cx);
            }
            return;
        }
        let map = ButtonMap::from_prefs(&Self::prefs(cx));
        for &(_, job, _, fixed) in BIG_PICTURE_NAV_ROWS {
            if !fixed
                && let Job::Input(input) = job
                && map.button_for(input, actual) == Some(button)
            {
                self.start_editing_nav(input, window, cx);
                return;
            }
        }
    }

    pub(in crate::controller_map) fn assign_nav_and_stop(
        &mut self,
        input: GamepadInput,
        button: PadButton,
        actual: ControllerKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ButtonMap::assigning(&Self::prefs(cx), input, button, actual) {
            Some(next) => Self::save(next, cx),
            None => window.push_notification(
                Notification::error(t("settings.controller_map.stranded"))
                    .title(t("settings.controller_map.not_changed")),
                cx,
            ),
        }
        self.stop_editing(cx);
    }

    fn render_overview_top_card(
        &self,
        prefs: &ControllerPrefs,
        map: &ButtonMap,
        controllers: &[ControllerInfo],
        actual: ControllerKind,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let muted = UiColors::of(cx).muted;
        let rumble_btn = active_controller(cx)
            .is_some_and(|p| p.rumble_supported)
            .then(|| {
                let lbl = t(if self.is_overview_rumbling() {
                    "settings.controller_map.cal.rumble_vibrating"
                } else {
                    "settings.controller_map.overview.test_rumble"
                });
                btn_ic(
                    "overview-test-rumble",
                    CapsuleBtnVariant::Outline,
                    Size::XSmall,
                    IconName::Vibrate,
                    Some(lbl),
                    cx.listener(|this, _, _, cx| this.trigger_overview_rumble(cx)),
                )
                .dbg("overview-test-rumble")
                .into_any_element()
            });

        let resolved_btn = map
            .button_for(GamepadInput::Confirm, actual)
            .unwrap_or(PadButton::South);
        let custom_confirm = is_custom_confirm(prefs, map, actual);
        let confirm_pos = t(if resolved_btn == PadButton::East {
            "settings.controller_map.overview.position_east"
        } else {
            "settings.controller_map.overview.position_south"
        });
        let confirm_text = if custom_confirm {
            t("settings.controller_map.overview.custom_confirm")
        } else if prefs.confirm_button == ConfirmButton::Auto {
            t_args(
                "settings.controller_map.overview.automatic_resolved",
                &[("value", confirm_pos.as_ref())],
            )
        } else {
            confirm_label(prefs.confirm_button)
        };
        let cur_confirm = (!custom_confirm).then_some(prefs.confirm_button);
        let confirm_dropdown = capsule_dropdown("overview-confirm", Size::Small)
            .child(
                row()
                    .gap_1p5()
                    .child(render_button_badge(resolved_btn, shown, cx))
                    .child(div().text_xs().font_medium().child(confirm_text)),
            )
            .dropdown_menu(move |mut menu, _, _| {
                for choice in [
                    ConfirmButton::Auto,
                    ConfirmButton::South,
                    ConfirmButton::East,
                ] {
                    menu = menu.item(menu_choice(
                        confirm_label(choice),
                        cur_confirm == Some(choice),
                        move |cx| {
                            let cur = ButtonMapPanel::prefs(cx);
                            ButtonMapPanel::save(apply_confirm_choice(&cur, choice, actual), cx);
                        },
                    ));
                }
                menu
            })
            .into_any_element();

        let picker = |key: &'static str, lbl: &'static str, tip: &'static str, ctrl: AnyElement| {
            row()
                .when(self.devices_only, |d| {
                    d.w_full()
                        .justify_between()
                        .flex_wrap()
                        .px_3p5()
                        .py_3()
                        .border_t_1()
                        .border_color(UiColors::of(cx).hairline)
                })
                .gap_1p5()
                .child(label_with_tooltip(
                    t(lbl),
                    Some((SharedString::new_static(key), t(tip))),
                    muted,
                ))
                .child(ctrl)
        };
        let reset_btn = (!self.devices_only && !prefs.buttons.is_empty()).then(|| {
            btn_ic(
                "overview-nav-reset",
                CapsuleBtnVariant::Outline,
                Size::XSmall,
                IconName::RotateCcw,
                Some(t("settings.controller_map.reset")),
                cx.listener(|this, _, _, cx| {
                    ButtonMapPanel::save(ButtonMap::reset(&ButtonMapPanel::prefs(cx)), cx);
                    this.stop_editing(cx);
                }),
            )
            .dbg("overview-nav-reset")
        });
        let desktop_nav_switch = div()
            .debug_selector(|| "overview-desktop-navigation".into())
            .child(
                Switch::new("overview-desktop-navigation")
                    .checked(prefs.desktop_navigation)
                    .accessibility_label(t("settings.controller_map.overview.desktop_nav"))
                    .on_change(|on: &bool, _, cx| {
                        let enabled = *on;
                        irori_ui::backend(cx)
                            .settings
                            .update_app(|s| s.controller.desktop_navigation = enabled);
                    }),
            )
            .into_any_element();
        let pickers = wrap_row()
            .when(self.devices_only, |r| r.w_full().min_w_0())
            .when(!self.devices_only, |r| r.gap_4())
            .child(picker(
                "overview-glyphs",
                "settings.controller_map.overview.icons_short",
                "settings.controller_map.overview.buttons_drawn_as_desc",
                render_glyph_dropdown("overview-glyphs", Size::Small, None, prefs, shown),
            ))
            .child(picker(
                "overview-confirm",
                "settings.controller_map.overview.confirm_short",
                "settings.controller_map.overview.confirm_button_desc",
                confirm_dropdown,
            ))
            .child(picker(
                "overview-desktop-nav",
                "settings.controller_map.overview.desktop_nav",
                "settings.controller_map.overview.desktop_nav_desc",
                desktop_nav_switch,
            ));
        let footer = if self.devices_only {
            pickers.into_any_element()
        } else {
            row_between()
                .px_3p5()
                .py_2()
                .gap_3()
                .flex_wrap()
                .child(pickers)
                .children(reset_btn)
                .into_any_element()
        };
        let strip = render_controller_strip(
            controllers,
            ControllerStripSpec {
                id_prefix: "overview-controllers",
                extra_action: rumble_btn,
                footer: None,
            },
            Some(notify_refresh(cx)),
            cx,
        );
        (strip, footer)
    }

    fn render_overview_dock_and_footer(
        &self,
        map: &ButtonMap,
        actual: ControllerKind,
        shown: ControllerKind,
        has_controller: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let edit_dock = self.editing_nav_input.map(|editing_input| {
            let job_label = BIG_PICTURE_NAV_ROWS
                .iter()
                .find(|r| r.1 == Job::Input(editing_input))
                .map(|r| t(r.2))
                .unwrap_or_default();
            let cur_btn = map.button_for(editing_input, actual);
            let picks = REBINDABLE.into_iter().enumerate().map(|(ix, btn)| {
                let v = if cur_btn == Some(btn) {
                    CapsuleBtnVariant::Primary
                } else {
                    CapsuleBtnVariant::Outline
                };
                btn_xs(
                    ("overview-nav-pick", ix),
                    v,
                    shown.button_label(btn).into(),
                    cx.listener(move |this, _, w, cx| {
                        this.assign_nav_and_stop(editing_input, btn, actual, w, cx)
                    }),
                )
                .dbg(format!("overview-nav-pick-{}", btn.id()))
            });
            let cancel = btn_xs(
                "overview-nav-cancel",
                CapsuleBtnVariant::Ghost,
                t("settings.common.cancel"),
                cx.listener(|this, _, _, cx| this.stop_editing(cx)),
            )
            .dbg("overview-nav-cancel");
            let prompt = txt_xs_bold(
                t_args(
                    "settings.controller_map.overview.remapping_short",
                    &[("job", job_label.as_ref())],
                ),
                c.fg,
            )
            .min_w_0();
            row_between()
                .debug_selector(|| "overview-remap-dock".into())
                .px_3p5()
                .py_2p5()
                .gap_2p5()
                .flex_wrap()
                .border_t_1()
                .border_color(c.primary.opacity(0.45))
                .bg(c.primary.opacity(0.10))
                .child(
                    row()
                        .gap_2()
                        .min_w_0()
                        .child(dot(0.5, c.primary))
                        .child(prompt),
                )
                .child(wrap_row().gap_1().children(picks).child(cancel))
        });

        let footer_text = t(if has_controller {
            "settings.controller_map.overview.connected_hint"
        } else {
            "settings.controller_map.overview.click_to_remap_hint"
        });
        let footer = row()
            .debug_selector(|| "overview-stage-footer".into())
            .w_full()
            .min_w_0()
            .px_3p5()
            .py_2()
            .gap_2()
            .border_t_1()
            .border_color(c.hairline)
            .bg(c.muted_bg.opacity(0.65))
            .when(has_controller, |r| r.child(dot(0.5, c.success)))
            .child(txt_xs(footer_text, c.muted).flex_1().min_w_0())
            .when(
                self.navigation_only && !Self::prefs(cx).buttons.is_empty(),
                |d| {
                    d.child(
                        btn_ic(
                            "overview-nav-reset",
                            CapsuleBtnVariant::Outline,
                            Size::XSmall,
                            IconName::RotateCcw,
                            Some(t("settings.controller_map.reset")),
                            cx.listener(|this, _, _, cx| {
                                Self::save(ButtonMap::reset(&Self::prefs(cx)), cx);
                                this.stop_editing(cx);
                            }),
                        )
                        .dbg("overview-nav-reset"),
                    )
                },
            );

        col().children(edit_dock).child(footer).into_any_element()
    }

    pub(super) fn render_overview(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (avail_w_rem, vis_h_rem) = stage_viewport_rems(window, 0.0);
        // The embedded Big Screen card has a narrower content column than Controller.
        let avail_w_rem = if self.navigation_only {
            (avail_w_rem - 2.0).min(59.0)
        } else {
            avail_w_rem
        };
        let compact_stage = avail_w_rem < MIN_STAGE_W_REM;
        let metrics = StageMetrics::compute(avail_w_rem, vis_h_rem);
        let app_settings = models(cx).settings.read(cx).app.clone();
        let prefs = &app_settings.controller;
        let map = ButtonMap::from_prefs(prefs);
        let actual = Self::actual_kind(cx);
        let shown = map.display_kind(actual);
        let controllers = connected_controllers(cx);
        let live_snap = gamepad::model(cx)
            .map(|m| m.read(cx).telemetry().clone())
            .unwrap_or_default();

        let top_card = if self.navigation_only {
            None
        } else {
            let (strip, controls) =
                self.render_overview_top_card(prefs, &map, &controllers, actual, shown, cx);
            if self.devices_only {
                return self.device_overview(
                    prefs,
                    shown,
                    (avail_w_rem, vis_h_rem),
                    strip,
                    controls,
                    cx,
                );
            }
            Some(col().child(strip).child(controls))
        };
        let stage_el = self.render_nav_diagram(
            &map,
            (actual, shown),
            &live_snap,
            compact_stage,
            metrics,
            cx,
        );
        let dock =
            self.render_overview_dock_and_footer(&map, actual, shown, !controllers.is_empty(), cx);
        let editing = self.editing_nav_input.is_some();
        let hero_card = panel_card(cx)
            .debug_selector(|| "overview-stage-card".into())
            .overflow_hidden()
            .when(editing, |d| d.border_color(UiColors::of(cx).primary))
            .child(div().w_full().min_w_0().px_3p5().py_3().child(stage_el))
            .child(dock);

        col()
            .gap_3()
            .track_focus(&self.focus)
            .when(editing, |el| {
                el.capture_key_down(cx.listener(Self::on_key_down))
            })
            .children(top_card)
            .child(hero_card)
            .into_any_element()
    }
}
