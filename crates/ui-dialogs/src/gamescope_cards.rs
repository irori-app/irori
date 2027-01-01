//! Shared Gamescope Studio UI cards and controls: Handheld gaming session
//! configuration (`session.conf`), display refresh rate picker, and sharpness
//! slider.

mod helpers;
pub use helpers::{
    GamescopeStatus, aspect_tag, format_scale_factor, gamescope_status, resolution_presets,
};

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Div, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    Window, div, rems,
};
use irori_core_io::session_config::{
    MAX_GAMESCOPE_REFRESH_HZ, MIN_GAMESCOPE_REFRESH_HZ, SessionConfig,
};
use irori_runtime::perf_domain::GAMESCOPE_REFRESH_RATES;
use irori_settings_schema::GamescopeSettings;
use irori_ui::components::{SegmentSpec, divided_stack, segmented_rail};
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
    let mut rows = Vec::new();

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

struct SharpnessSlider {
    slider: Entity<SliderState>,
    _events: Subscription,
}

/// Render the FSR/NIS sharpness slider and preset menu row.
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
