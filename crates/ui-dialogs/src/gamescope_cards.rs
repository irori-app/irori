//! Shared Gamescope Studio UI cards and controls: Handheld gaming session
//! configuration (`session.conf` + custom binary path), Anatase 2x frame
//! generation quality slider, and display refresh rate picker.

mod helpers;
pub use helpers::{
    GamescopeStatus, aspect_tag, format_frame_gen_quality, format_scale_factor, gamescope_status,
    resolution_presets,
};

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogButtonProps;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Div, Entity, Focusable as _, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, rems,
};
use irori_core_io::gamescope_caps::{
    MAX_GAMESCOPE_REFRESH_HZ, MIN_GAMESCOPE_REFRESH_HZ, is_safe_gamescope_bin_str,
};
use irori_core_io::session_config::SessionConfig;
use irori_runtime::perf_domain::GAMESCOPE_REFRESH_RATES;
use irori_settings_schema::{DEFAULT_FRAME_GEN_QUALITY, GamescopeSettings};
use irori_ui::components::{
    SegmentSpec, capsule_input_shell, clamped_modal_width, divided_stack, segmented_rail,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, icon_halo, surface_box};
use irori_ui::theme::UiColors;

/// Standard two-column row shared by Gamescope Studio cards.
pub fn gs_row(
    label: SharedString,
    tip: SharedString,
    hint: Option<SharedString>,
    control: AnyElement,
    cx: &App,
) -> AnyElement {
    let id = gpui_kit::ElementId::Name(format!("gs-tip-{label}").into());
    let muted_fg = UiColors::of(cx).muted;
    h_flex()
        .w_full()
        .gap_2()
        .px_4()
        .py_3()
        .min_h(rems(3.6))
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(
            v_flex()
                .id(id)
                .flex_1()
                .min_w(rems(6.))
                .gap_0p5()
                .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
                .child(div().text_sm().font_semibold().child(label))
                .when_some(hint, |d, hint| {
                    d.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(hint),
                    )
                }),
        )
        .child(control)
        .into_any_element()
}

/// Tonal section card matching Gamescope Studio's header halo and dividers.
fn gs_card(
    title: SharedString,
    icon: IconName,
    rows: Vec<AnyElement>,
    action: Option<AnyElement>,
    cx: &App,
) -> Div {
    let th = cx.theme();
    let tone = match icon {
        IconName::Activity => th.green,
        IconName::Monitor | IconName::Scaling => th.blue,
        IconName::Gamepad2 | IconName::Sparkles => th.cyan,
        _ => th.primary,
    };
    let header = h_flex()
        .w_full()
        .items_center()
        .gap_2p5()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(hairline_color(cx))
        .child(icon_halo(icon, tone, rems(2.), cx).flex_shrink_0())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_base()
                .font_semibold()
                .child(title),
        )
        .children(action);
    v_flex().w_full().min_w_0().child(
        surface_box(cx)
            .rounded_xl()
            .overflow_hidden()
            .child(header)
            .child(divided_stack(rows, cx)),
    )
}

/// Actions emitted by the Handheld Gaming Session card.
#[derive(Debug, Clone)]
pub enum HandheldSessionAction {
    SetBin(String),
    SetCompositor(&'static str),
    SetOverlayE(bool),
    SetSessionHdr(bool),
    SetSessionVrr(bool),
    SetSessionRefresh(Option<u32>),
}

/// Shared callback alias for Gamescope card controls.
pub type GsValueCb<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

/// Shared zero-argument callback alias for Gamescope card actions.
pub type GsActionCb = Rc<dyn Fn(&mut Window, &mut App)>;

/// Props and callbacks for the Global Defaults Handheld Gaming Session card.
pub struct HandheldSessionProps {
    pub gamescope_path: String,
    pub custom_path_missing: bool,
    pub session_config: SessionConfig,
    pub on_action: GsValueCb<HandheldSessionAction>,
}

const COMPOSITORS: [(&str, &str); 4] = [
    ("auto", "settings.gamescope.auto_short"),
    ("gamescope", "Gamescope"),
    ("kwin", "KWin"),
    ("sway", "Sway"),
];

/// Render the Handheld Gaming Session card shown in Global Defaults > Gamescope.
pub fn render_handheld_session_card(props: HandheldSessionProps, cx: &App) -> Div {
    let c = UiColors::of(cx);
    let trimmed_bin = props.gamescope_path.trim().to_owned();
    let has_custom_bin = !trimmed_bin.is_empty();
    let bin_display: SharedString = if has_custom_bin {
        trimmed_bin.clone().into()
    } else {
        t("settings.gamescope.session.bin_default")
    };
    let on_edit = Rc::clone(&props.on_action);
    let cur_bin = trimmed_bin.clone();
    let on_reset = Rc::clone(&props.on_action);
    let mut bin_controls = h_flex().items_center().gap_1p5().child(
        Button::new("gs-bin-edit")
            .small()
            .outline()
            .label(t("settings.common.edit"))
            .on_click(move |_, w, cx| {
                let on_save = Rc::clone(&on_edit);
                open_gamescope_bin_dialog(
                    cur_bin.clone(),
                    Rc::new(move |path, w, cx| {
                        on_save(HandheldSessionAction::SetBin(path), w, cx);
                    }),
                    w,
                    cx,
                );
            }),
    );
    if has_custom_bin {
        bin_controls = bin_controls.child(
            Button::new("gs-bin-reset")
                .small()
                .ghost()
                .icon(IconName::RotateCcw)
                .tooltip(t("settings.gamescope.session.bin_reset"))
                .accessibility_label(t("settings.gamescope.session.bin_reset"))
                .on_click(move |_, w, cx| {
                    on_reset(HandheldSessionAction::SetBin(String::new()), w, cx)
                }),
        );
    }

    let mut rows = vec![gs_row(
        t("settings.gamescope.session.bin_label"),
        t("settings.gamescope.session.bin_tip"),
        Some(bin_display),
        bin_controls.into_any_element(),
        cx,
    )];

    if props.custom_path_missing {
        rows.push(
            h_flex()
                .w_full()
                .px_4()
                .py_2()
                .gap_2()
                .items_center()
                .bg(c.danger.opacity(0.08))
                .child(
                    div()
                        .text_xs()
                        .text_color(c.danger_fg)
                        .child(t("settings.gamescope.session.bin_missing")),
                )
                .into_any_element(),
        );
    }

    let comp_specs: Vec<SegmentSpec> = COMPOSITORS
        .iter()
        .map(|&(id, label)| {
            let text = if id == "auto" {
                t(label)
            } else {
                SharedString::new_static(label)
            };
            SegmentSpec::new(text)
        })
        .collect();
    let active_comp = COMPOSITORS
        .iter()
        .position(|(id, _)| *id == props.session_config.compositor.as_str())
        .unwrap_or(0);
    let on_comp = Rc::clone(&props.on_action);
    let comp_rail = div().w(rems(18.)).max_w_full().child(segmented_rail(
        "gs-session-compositor",
        &comp_specs,
        active_comp,
        false,
        Rc::new(move |ix, w, cx| {
            if let Some(&(id, _)) = COMPOSITORS.get(ix) {
                on_comp(HandheldSessionAction::SetCompositor(id), w, cx);
            }
        }),
        cx,
    ));
    rows.push(gs_row(
        t("settings.gamescope.session.compositor_label"),
        t("settings.gamescope.session.compositor_tip"),
        None,
        comp_rail.into_any_element(),
        cx,
    ));

    let on_overlay = Rc::clone(&props.on_action);
    rows.push(gs_row(
        t("settings.gamescope.session.overlay_label"),
        t("settings.field.gamescope_steam_integration.tip"),
        None,
        Switch::new("gs-session-overlay")
            .checked(props.session_config.gamescope_integration)
            .accessibility_label(t("settings.gamescope.session.overlay_label"))
            .on_click(move |on, w, cx| on_overlay(HandheldSessionAction::SetOverlayE(*on), w, cx))
            .into_any_element(),
        cx,
    ));

    let on_hdr = Rc::clone(&props.on_action);
    rows.push(gs_row(
        t("settings.gamescope.session.hdr_label"),
        t("settings.gamescope.session.hdr_tip"),
        None,
        Switch::new("gs-session-hdr")
            .checked(props.session_config.gamescope_hdr)
            .accessibility_label(t("settings.gamescope.session.hdr_label"))
            .on_click(move |on, w, cx| on_hdr(HandheldSessionAction::SetSessionHdr(*on), w, cx))
            .into_any_element(),
        cx,
    ));

    let on_vrr = Rc::clone(&props.on_action);
    rows.push(gs_row(
        t("settings.gamescope.session.vrr_label"),
        t("settings.gamescope.session.vrr_tip"),
        None,
        Switch::new("gs-session-vrr")
            .checked(props.session_config.gamescope_vrr)
            .accessibility_label(t("settings.gamescope.session.vrr_label"))
            .on_click(move |on, w, cx| on_vrr(HandheldSessionAction::SetSessionVrr(*on), w, cx))
            .into_any_element(),
        cx,
    ));

    let sess_hz = props.session_config.gamescope_refresh;
    let sess_hz_label: SharedString = sess_hz.map_or_else(
        || t("settings.gamescope.auto_short"),
        |hz| format!("{hz} Hz").into(),
    );
    let on_sess_refresh = Rc::clone(&props.on_action);
    let sess_hz_menu = Button::new("gs-session-refresh")
        .small()
        .outline()
        .label(sess_hz_label)
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            let on_auto = Rc::clone(&on_sess_refresh);
            menu = menu.item(
                PopupMenuItem::new(t("settings.gamescope.auto_short"))
                    .checked(sess_hz.is_none())
                    .on_click(move |_, w, cx| {
                        on_auto(HandheldSessionAction::SetSessionRefresh(None), w, cx)
                    }),
            );
            for hz in GAMESCOPE_REFRESH_RATES.into_iter().flatten() {
                let on_pick = Rc::clone(&on_sess_refresh);
                menu = menu.item(
                    PopupMenuItem::new(format!("{hz} Hz"))
                        .checked(sess_hz == Some(hz))
                        .on_click(move |_, w, cx| {
                            on_pick(HandheldSessionAction::SetSessionRefresh(Some(hz)), w, cx)
                        }),
                );
            }
            menu
        });
    rows.push(gs_row(
        t("settings.gamescope.session.refresh_label"),
        t("settings.gamescope.session.refresh_tip"),
        None,
        sess_hz_menu.into_any_element(),
        cx,
    ));

    gs_card(
        t("settings.gamescope.session.title"),
        IconName::Gamepad2,
        rows,
        None,
        cx,
    )
}

/// Modal dialog to edit `iroriGamescopePath` (custom Gamescope/Anatase binary).
fn open_gamescope_bin_dialog(
    current: String,
    on_save: GsValueCb<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .default_value(current)
            .placeholder(t("settings.gamescope.session.bin_placeholder"))
    });
    let focus = Cell::new(true);
    let invalid = Rc::new(Cell::new(false));
    window.open_alert_dialog(cx, move |dialog, w, cx| {
        if focus.replace(false) {
            input.focus_handle(cx).focus(w, cx);
        }
        let mut body = v_flex()
            .gap_2()
            .child(
                capsule_input_shell(cx).w_full().child(
                    Input::new(&input)
                        .appearance(false)
                        .aria_label(t("settings.gamescope.session.bin_label")),
                ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(UiColors::of(cx).muted)
                    .child(t("settings.gamescope.session.bin_hint")),
            );
        if invalid.get() {
            body = body.child(
                div()
                    .text_sm()
                    .text_color(UiColors::of(cx).danger_fg)
                    .child(t("settings.gamescope.session.bin_invalid")),
            );
        }
        let input = input.clone();
        let invalid = Rc::clone(&invalid);
        let on_save = Rc::clone(&on_save);
        dialog
            .title(t("settings.gamescope.session.bin_label"))
            .width(clamped_modal_width(28., w))
            .child(body)
            .button_props(
                DialogButtonProps::default()
                    .show_cancel(true)
                    .cancel_text(t("settings.common.cancel"))
                    .ok_text(t("settings.common.save")),
            )
            .on_ok(move |_, w, cx| {
                let raw = input.read(cx).value().to_string();
                let trimmed = raw.trim();
                if !trimmed.is_empty() && !is_safe_gamescope_bin_str(&raw) {
                    invalid.set(true);
                    w.refresh();
                    return false;
                }
                on_save(trimmed.to_owned(), w, cx);
                true
            })
    });
}

/// Render the decoupled Refresh Rate row (`24..=500 Hz`) for the Pacing card.
pub fn render_refresh_rate_row(
    current_hz: Option<u32>,
    on_select: GsValueCb<Option<u32>>,
    on_custom: GsActionCb,
    cx: &App,
) -> AnyElement {
    let label: SharedString = current_hz.map_or_else(
        || t("settings.gamescope.auto_short"),
        |hz| format!("{hz} Hz").into(),
    );
    let menu = Button::new("gs-refresh-rate")
        .small()
        .outline()
        .label(label)
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            let on_auto = Rc::clone(&on_select);
            menu = menu.item(
                PopupMenuItem::new(t("settings.gamescope.auto_short"))
                    .checked(current_hz.is_none())
                    .on_click(move |_, w, cx| on_auto(None, w, cx)),
            );
            for hz in GAMESCOPE_REFRESH_RATES.into_iter().flatten() {
                let on_pick = Rc::clone(&on_select);
                menu = menu.item(
                    PopupMenuItem::new(format!("{hz} Hz"))
                        .checked(current_hz == Some(hz))
                        .on_click(move |_, w, cx| on_pick(Some(hz), w, cx)),
                );
            }
            let on_custom = Rc::clone(&on_custom);
            menu.item(
                PopupMenuItem::new(t("settings.frame_rate.custom_limit"))
                    .on_click(move |_, w, cx| on_custom(w, cx)),
            )
        });
    gs_row(
        t("settings.field.gamescope_refresh_rate.label"),
        t("settings.field.gamescope_refresh_rate.tip"),
        Some(t_args(
            "settings.gamescope.refresh_range_hint",
            &[
                ("min", &MIN_GAMESCOPE_REFRESH_HZ.to_string()),
                ("max", &MAX_GAMESCOPE_REFRESH_HZ.to_string()),
            ],
        )),
        menu.into_any_element(),
        cx,
    )
}

struct FrameGenQualitySlider {
    slider: Entity<SliderState>,
    _events: Subscription,
}

/// Render the Anatase Universal 2x Frame Generation card (Global & Per-Game).
pub fn render_frame_gen_card(
    gs: &GamescopeSettings,
    is_anatase: bool,
    on_toggle: GsValueCb<bool>,
    on_quality: GsValueCb<u8>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let toggle_disabled = !is_anatase && !gs.enable_frame_gen;
    let hint = if !is_anatase {
        Some(t("settings.gamescope.frame_gen_requires_anatase"))
    } else if gs.enable_frame_gen {
        Some(t("settings.gamescope.frame_gen_active_hint"))
    } else {
        None
    };
    let toggle = Switch::new("gs-frame-gen-switch")
        .checked(gs.enable_frame_gen)
        .disabled(toggle_disabled)
        .accessibility_label(t("settings.field.gamescope_frame_gen.label"))
        .on_click(move |on, w, cx| on_toggle(*on, w, cx));

    let mut rows = vec![gs_row(
        t("settings.field.gamescope_frame_gen.label"),
        t("settings.field.gamescope_frame_gen.tip"),
        hint,
        toggle.into_any_element(),
        cx,
    )];

    if gs.enable_frame_gen {
        let quality = gs.effective_frame_gen_quality();
        let on_release = Rc::clone(&on_quality);
        let state = window.use_keyed_state(("gs-fg-quality", usize::from(quality)), cx, |w, cx| {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(1.)
                    .max(10.)
                    .step(1.)
                    .default_value(f32::from(quality))
            });
            let events = cx.subscribe_in(&slider, w, move |_, _, event: &SliderEvent, w, cx| {
                if let SliderEvent::Release(v) = event {
                    let next = (v.start().round() as u8).clamp(1, 10);
                    on_release(next, w, cx);
                }
            });
            FrameGenQualitySlider {
                slider,
                _events: events,
            }
        });
        let slider = &state.read(cx).slider;
        let current = (slider.read(cx).value().start().round() as u8).clamp(1, 10);
        let lower = current.saturating_sub(1).max(1);
        let upper = (current + 1).min(10);
        let on_step_down = Rc::clone(&on_quality);
        let on_step_up = Rc::clone(&on_quality);
        let on_menu = Rc::clone(&on_quality);
        let on_reset = Rc::clone(&on_quality);
        let value_menu = Button::new("gs-fg-quality-menu")
            .small()
            .ghost()
            .label(format_frame_gen_quality(current))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for q in 1u8..=10 {
                    let cb = Rc::clone(&on_menu);
                    menu = menu.item(
                        PopupMenuItem::new(format_frame_gen_quality(q))
                            .checked(q == current)
                            .on_click(move |_, w, cx| cb(q, w, cx)),
                    );
                }
                menu
            });
        let mut controls = h_flex()
            .items_center()
            .gap_1()
            .child(
                Button::new("gs-fg-q-dec")
                    .small()
                    .ghost()
                    .icon(IconName::Minus)
                    .disabled(current <= 1)
                    .accessibility_label(format_frame_gen_quality(lower))
                    .on_click(move |_, w, cx| on_step_down(lower, w, cx)),
            )
            .child(
                Slider::new(slider)
                    .w(rems(7.))
                    .accessibility_label(t("settings.field.gamescope_frame_gen_quality.label")),
            )
            .child(
                Button::new("gs-fg-q-inc")
                    .small()
                    .ghost()
                    .icon(IconName::Plus)
                    .disabled(current >= 10)
                    .accessibility_label(format_frame_gen_quality(upper))
                    .on_click(move |_, w, cx| on_step_up(upper, w, cx)),
            )
            .child(value_menu);
        if quality != DEFAULT_FRAME_GEN_QUALITY {
            controls = controls.child(
                Button::new("gs-fg-q-reset")
                    .small()
                    .ghost()
                    .icon(IconName::RotateCcw)
                    .tooltip(t("settings.detail_rows.reset"))
                    .accessibility_label(t("settings.detail_rows.reset"))
                    .on_click(move |_, w, cx| on_reset(DEFAULT_FRAME_GEN_QUALITY, w, cx)),
            );
        }
        rows.push(gs_row(
            t("settings.field.gamescope_frame_gen_quality.label"),
            t("settings.field.gamescope_frame_gen_quality.tip"),
            Some(t("settings.gamescope.frame_gen_quality_hint")),
            controls.into_any_element(),
            cx,
        ));
    }

    gs_card(
        t("settings.gamescope.frame_gen_title"),
        IconName::Sparkles,
        rows,
        None,
        cx,
    )
}

struct SharpnessSlider {
    slider: Entity<SliderState>,
    _events: Subscription,
}

/// Render the FSR/NIS/SGSR sharpness slider and preset menu row.
pub fn render_sharpness_row(
    gs: &GamescopeSettings,
    on_change: GsValueCb<Option<u8>>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let saved = gs.sharpness.trim().parse::<u8>().ok().map(|v| v.min(20));
    let on_release = Rc::clone(&on_change);
    let state = window.use_keyed_state(
        ("gs-sharpness", usize::from(saved.unwrap_or(21))),
        cx,
        |w, cx| {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(20.)
                    .step(1.)
                    .default_value(f32::from(saved.unwrap_or(5)))
            });
            let events = cx.subscribe_in(&slider, w, move |_, _, event: &SliderEvent, w, cx| {
                if let SliderEvent::Release(v) = event {
                    on_release(Some((v.start().round() as u8).min(20)), w, cx);
                }
            });
            SharpnessSlider {
                slider,
                _events: events,
            }
        },
    );
    let slider = &state.read(cx).slider;
    let current = slider.read(cx).value().start().round() as u8;
    let descriptor = match current {
        0..=2 => t("settings.gamescope.sharp_sharpest"),
        3..=7 => t("settings.gamescope.sharp_sharp"),
        8..=13 => t("settings.gamescope.sharp_balanced"),
        14..=18 => t("settings.gamescope.sharp_soft"),
        _ => t("settings.gamescope.sharp_softest"),
    };
    let label = if saved.is_none() && current == 5 {
        t("settings.gamescope.sharp_default")
    } else {
        current.to_string().into()
    };
    let lower = current.saturating_sub(1);
    let upper = (current + 1).min(20);
    let choices = [
        (t("settings.gamescope.sharp_default"), None),
        (format!("−1 · {lower}").into(), Some(lower)),
        (format!("+1 · {upper}").into(), Some(upper)),
        (t("settings.gamescope.chip_sharpest"), Some(0)),
        (t("settings.gamescope.chip_sharp"), Some(5)),
        (t("settings.gamescope.chip_balanced"), Some(10)),
        (t("settings.gamescope.chip_soft"), Some(15)),
        (t("settings.gamescope.chip_softest"), Some(20)),
    ];
    let presets = Button::new("gs-sharp-values")
        .small()
        .ghost()
        .label(label)
        .tooltip(descriptor)
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            for (choice_label, val) in &choices {
                let cb = Rc::clone(&on_change);
                let val = *val;
                menu = menu.item(
                    PopupMenuItem::new(choice_label.clone())
                        .checked(saved == val)
                        .on_click(move |_, w, cx| cb(val, w, cx)),
                );
            }
            menu
        });
    gs_row(
        t("settings.gamescope.sharp_short"),
        t("settings.field.gamescope_sharpness.tip"),
        Some(t("settings.gamescope.sharp_hint")),
        h_flex()
            .items_center()
            .gap_1()
            .child(
                Slider::new(slider)
                    .w(rems(7.))
                    .accessibility_label(t("settings.field.gamescope_sharpness.label")),
            )
            .child(presets)
            .into_any_element(),
        cx,
    )
}
