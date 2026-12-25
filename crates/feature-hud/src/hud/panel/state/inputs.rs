//! Inputs for the performance overlay.
use super::*;
pub(in crate::hud::panel) fn make_shortcut_recorder(
    id: &'static str,
    default_combo: &'static str,
    initial: String,
    set_field: fn(&mut MangoHudProfile, String),
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> Entity<ShortcutRecorder> {
    let weak = cx.entity().downgrade();
    cx.new(|cx| {
        ShortcutRecorder::with_options(
            id,
            default_combo,
            initial,
            false,
            move |combo, w, cx| {
                if let Some(panel) = weak.upgrade() {
                    panel.update(cx, |this, cx| {
                        this.edit_mangohud(w, cx, |p| set_field(p, combo.to_string()));
                    });
                }
            },
            window,
            cx,
        )
    })
}

pub(in crate::hud::panel) fn init_label_input(
    placeholder: String,
    profile: &MangoHudProfile,
    get: fn(&MangoHudProfile) -> &str,
    set: fn(&mut MangoHudProfile, String),
    subs: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> Entity<InputState> {
    make_committed_input(
        placeholder,
        get(profile).to_string(),
        subs,
        window,
        cx,
        move |this, state, w, cx| {
            let clean = sanitize_hud_label(state.read(cx).value().as_ref());
            set_input_if_changed(state, clean.clone(), w, cx);
            if clean != get(this.active_mangohud()) {
                this.edit_mangohud(w, cx, |p| set(p, clean));
            }
        },
    )
}

pub(in crate::hud::panel) fn init_fps_cap_input(
    scope: &HudPanelScope,
    subs: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> Entity<InputState> {
    let initial = {
        let b = backend(cx);
        let gs = match scope {
            HudPanelScope::PerGame { id, .. } => b.settings.game(id),
            HudPanelScope::Global => b.settings.app().game.clone(),
        };
        if gs.enable_dxvk_fps_limit {
            irori_runtime::frame_limit::parse_fps(&gs.dxvk_fps_cap)
                .map(|v| v.to_string())
                .unwrap_or_default()
        } else {
            String::new()
        }
    };
    make_committed_input(
        "FPS".into(),
        initial,
        subs,
        window,
        cx,
        |this, state, w, cx| {
            let raw = state.read(cx).value().trim().to_string();
            let next = if raw.is_empty() || raw == "0" {
                None
            } else {
                irori_runtime::frame_limit::parse_fps(&raw)
            };
            if next.is_some() || raw.is_empty() || raw == "0" {
                this.apply_rtss_fps_cap(next, w, cx);
            } else {
                let cur = this
                    .read_rtss_fps_cap(cx)
                    .0
                    .map(|v| v.to_string())
                    .unwrap_or_default();
                this.syncing_controls = true;
                state.update(cx, |s, cx| s.set_value(cur, w, cx));
                this.syncing_controls = false;
            }
        },
    )
}

pub(in crate::hud::panel) fn init_fps_threshold_input(
    default: u32,
    initial: u32,
    is_low: bool,
    subs: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> Entity<InputState> {
    make_committed_input(
        default.to_string(),
        initial.to_string(),
        subs,
        window,
        cx,
        move |this, state, w, cx| {
            let (cur_low, cur_high) = this.active_mangohud().effective_fps_color_thresholds();
            let parsed = state.read(cx).value().trim().parse::<u32>().ok();
            let (next_low, next_high, display) = if is_low {
                let low = parsed
                    .map(|v| v.clamp(MIN_FPS_COLOR_THRESHOLD, MAX_FPS_COLOR_THRESHOLD - 1))
                    .unwrap_or(cur_low);
                (low, cur_high.max(low + 1), low.to_string())
            } else {
                let high = parsed
                    .map(|v| v.clamp(cur_low + 1, MAX_FPS_COLOR_THRESHOLD))
                    .unwrap_or(cur_high);
                (cur_low, high, high.to_string())
            };
            set_input_if_changed(state, display, w, cx);
            if (next_low, next_high) != (cur_low, cur_high) {
                this.edit_mangohud(w, cx, |p| p.set_fps_color_thresholds(next_low, next_high));
            }
        },
    )
}

pub(in crate::hud::panel) fn init_sliders(
    profile: &MangoHudProfile,
    subs: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> [Entity<SliderState>; 4] {
    SLIDER_DEFS.map(|((min, max, step, scale), get, set)| {
        let slider = cx.new(|_| {
            SliderState::new()
                .min(min)
                .max(max)
                .step(step)
                .default_value(get(profile).clamp(min, max))
        });
        subs.push(
            cx.subscribe_in(&slider, window, move |this, _, ev: &SliderEvent, w, cx| {
                if this.syncing_controls {
                    return;
                }
                let (v, released) = match ev {
                    SliderEvent::Change(v) => (v.start(), false),
                    SliderEvent::Release(v) => (v.start(), true),
                };
                let q = ((v.clamp(min, max) * scale).round()) / scale;
                if (q - get(this.active_mangohud())).abs() > 0.001 {
                    this.edit_mangohud_slider(released, w, cx, |p| set(p, q));
                }
            }),
        );
        slider
    })
}

pub(in crate::hud::panel) fn init_color_inputs(
    profile: &MangoHudProfile,
    subs: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<HudPanel>,
) -> [Entity<InputState>; 10] {
    COLOR_SLOTS.map(|slot| {
        let initial = sanitize_hex6(slot.get(&profile.custom_colors), slot.fallback());
        make_committed_input(
            slot.fallback().to_string(),
            initial,
            subs,
            window,
            cx,
            move |this, state, w, cx| {
                let hex = sanitize_hex6(state.read(cx).value().as_ref(), slot.fallback());
                set_input_if_changed(state, hex.clone(), w, cx);
                let cur = sanitize_hex6(
                    slot.get(&this.active_mangohud().custom_colors),
                    slot.fallback(),
                );
                if hex != cur {
                    this.edit_mangohud(w, cx, |p| slot.set(&mut p.custom_colors, hex.clone()));
                }
                if this.open_color_slot == Some(slot) {
                    let (_, pair) = color_wheel_args(slot, &this.active_mangohud().custom_colors);
                    this.color_wheel.update(cx, |wheel, cx| {
                        wheel.set_hex_if_slot(slot, &hex, pair.as_deref(), w, cx);
                    });
                }
            },
        )
    })
}
