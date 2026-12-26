//! Unified tactile "Frame rate & VSync" card rendered inside `SettingsForm`
//! for both Global defaults (`Settings -> Game defaults -> Performance`) and
//! Per-Game settings (`Game Settings -> Display & Performance`).
//!
//! Consolidates FPS cap presets + custom value, Linux limiter backend
//! (`Auto | Gamescope | MangoHud | DXVK`), contextual `Frame pacing`
//! (MangoHud `Late | Early`), plus `VSync` into one coherent surface while
//! keeping every underlying registry field searchable and individually
//! inspectable in `Changed`.

use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use gpui_kit::{
    AppContext as _, Entity, Focusable as _, StatefulInteractiveElement as _, Subscription, rems,
};
use irori_ui::backend;
use irori_ui::components::{Pill, PillTone, divided_stack, label_with_tooltip};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use serde_json::Value;

use crate::widgets::{SegmentedOption, capsule_choice, capsule_input_shell, group_panel, muted};

use super::render::reset_icon_btn;
use super::{FormTarget, SettingsForm};

/// Adaptive VRR frame-rate cap (`hz - max(3, round(hz² / 3600))`), matching
/// NVIDIA Reflex / Special K headroom across 60 Hz..480 Hz displays.
pub(super) fn vrr_fps_cap(hz: u32) -> u32 {
    let hz_u64 = u64::from(hz);
    let margin = ((hz_u64 * hz_u64 + 1800) / 3600).max(3) as u32;
    hz.saturating_sub(margin).max(1)
}

const FPS_CHIPS: [u32; 6] = [30, 40, 60, 90, 120, 144];
fn recommend_vrr(capable: Option<bool>) -> bool {
    capable != Some(false)
}
fn visible_caps(active: Option<u32>, vrr: Option<u32>, width: f32) -> Vec<u32> {
    // Reserve the full editor width even while collapsed.
    let available = width - 7.0 - if vrr.is_some() { 5.5 } else { 0. };
    let count = ((available / 2.75).floor() as usize).saturating_sub(1);
    let mut values = Vec::new();
    for n in active.into_iter().chain([60, 120, 90, 30, 144, 40]) {
        if Some(n) != vrr && !values.contains(&n) && (values.len() < count || Some(n) == active) {
            values.push(n);
        }
    }
    values.sort_unstable();
    values
}

pub(super) struct CapDraft {
    input: Entity<InputState>,
    _events: Subscription,
}

impl SettingsForm {
    pub(crate) fn selected_fps_cap(&self) -> Option<u32> {
        self.bool_value("enableDXVKFpsLimit")
            .then(|| irori_runtime::frame_limit::parse_fps(&self.string_value("DXVKFpsCap")))
            .flatten()
    }

    pub(crate) fn fps_gamescope_on(&self) -> bool {
        cfg!(target_os = "linux")
            && !irori_runtime::locations::is_gamescope_session()
            && self.bool_value("gamescope.iroriEnabled")
    }
    fn finish_cap(&mut self, save: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.cap_draft.take() else {
            return;
        };
        let text = draft.input.read(cx).value();
        let text = text.trim();
        if save
            && text.bytes().all(|b| b.is_ascii_digit())
            && let Ok(n @ 1..=999) = text.parse::<u32>()
        {
            self.apply_fps_cap(Some(n), w, cx);
        } else if save && !text.is_empty() {
            self.cap_error = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(4))
                    .await;
                if let Some(view) = this.upgrade() {
                    view.update(cx, |this, cx| {
                        this.cap_error = None;
                        cx.notify();
                    });
                }
            }));
        }
        cx.notify();
    }
    fn start_cap(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.cap_error = None;
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("FPS"));
        let events = cx.subscribe_in(&input, w, |this, _, ev: &InputEvent, w, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.finish_cap(true, w, cx);
            }
        });
        input.focus_handle(cx).focus(w, cx);
        self.cap_draft = Some(CapDraft {
            input,
            _events: events,
        });
        cx.notify();
    }
    fn cap_editor(&self, cx: &Context<Self>) -> AnyElement {
        let Some(d) = &self.cap_draft else {
            return div()
                .debug_selector(|| "cap-plus".into())
                .child(
                    Button::new("fps-more-caps")
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(gpui_kit::assets::IconName::Plus)
                        .tooltip(t("settings.frame_rate.custom_limit"))
                        .on_click(cx.listener(|this, _, w, cx| this.start_cap(w, cx))),
                )
                .into_any_element();
        };
        h_flex()
            .debug_selector(|| "cap-inline".into())
            .gap_1()
            .items_center()
            .capture_key_down(cx.listener(|this, e: &gpui_kit::KeyDownEvent, w, cx| {
                if e.keystroke.key == "tab" {
                    this.finish_cap(true, w, cx);
                } else if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.finish_cap(false, w, cx);
                }
            }))
            .child(
                capsule_input_shell(cx).w(rems(3.5)).child(
                    Input::new(&d.input)
                        .id("cap-inline-value")
                        .appearance(false)
                        .small()
                        .aria_label(t("settings.frame_rate.custom_limit")),
                ),
            )
            .child(
                Button::new("cap-confirm")
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(gpui_kit::assets::IconName::Check)
                    .tooltip(t("settings.frame_rate.custom_limit"))
                    .on_click(cx.listener(|this, _, w, cx| this.finish_cap(true, w, cx))),
            )
            .into_any_element()
    }
}

const GROUP_PATHS: [&str; 5] = [
    "enableDXVKFpsLimit",
    "DXVKFpsCap",
    "iroriFpsLimiter",
    "iroriFpsLimitMethod",
    "iroriVsync",
];

use irori_core::settings::FpsLimiter;
use irori_runtime::frame_limit::{LimitContext, Limiter, select_limiter};

fn resolve_backend(chosen: &str, gamescope: bool, mangohud: bool, native: bool) -> Option<Limiter> {
    let requested = match chosen {
        "gamescope" => FpsLimiter::Gamescope,
        "mangohud" => FpsLimiter::MangoHud,
        "dxvk" => FpsLimiter::Dxvk,
        _ => FpsLimiter::Auto,
    };
    select_limiter(
        requested,
        LimitContext {
            linux: true,
            gamescope,
            mangohud,
            wine: !native,
            ..LimitContext::default()
        },
    )
}

fn active_cap_badge(
    is_linux: bool,
    limiter_str: &str,
    resolved: Option<Limiter>,
    active_cap: Option<u32>,
) -> Option<Pill> {
    let label = match resolved {
        Some(Limiter::Gamescope) => "Gamescope",
        Some(Limiter::MangoHud) => "MangoHud",
        Some(Limiter::Dxvk) => "DXVK",
        None if is_linux => return None,
        None => "RTSS",
    };
    ((is_linux || cfg!(target_os = "windows")) && active_cap.is_some()).then(|| {
        let text: SharedString = if cfg!(target_os = "windows") {
            SharedString::new_static("RTSS")
        } else if limiter_str == "auto" {
            t_args("settings.frame_rate.using_auto", &[("limiter", label)])
        } else {
            SharedString::new_static(label)
        };
        Pill::tonal(text, PillTone::Primary).mono()
    })
}

impl SettingsForm {
    /// Persist a frame-rate cap change (`None` = Off, `Some(fps)` = On + cap)
    /// and mirror it to a running MangoHud-limited session when applicable.
    pub(super) fn apply_fps_cap(
        &mut self,
        cap: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match cap {
            Some(fps) => {
                self.write("enableDXVKFpsLimit", Value::Bool(true), window, cx);
                self.write("DXVKFpsCap", Value::String(fps.to_string()), window, cx);
            }
            None => {
                self.write("enableDXVKFpsLimit", Value::Bool(false), window, cx);
                if cfg!(target_os = "linux") {
                    self.write("DXVKFpsCap", Value::String("0".into()), window, cx);
                }
            }
        }
        if self.gamescope_draft.is_none() {
            self.mirror_fps_cap(cap, cx);
        }
    }

    pub(super) fn mirror_fps_cap(&self, cap: Option<u32>, cx: &Context<Self>) {
        if cfg!(any(target_os = "linux", target_os = "windows")) {
            let b = backend(cx);
            match self.target.clone() {
                FormTarget::Game(id) => {
                    irori_ui::state::run_infallible(cx, async move {
                        if let Some(mut state) = b.mangohud(&id).await
                            && state.limits
                        {
                            state.fps_limit = cap;
                            let _ = b.set_mangohud(&id, state).await;
                        }
                    })
                    .detach();
                }
                FormTarget::Defaults => {
                    b.schedule_global_mangohud_live(Some(cap), None);
                }
                FormTarget::App => {}
            }
        }
    }

    fn reset_frame_rate_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.target {
            FormTarget::Game(_) => {
                for path in GROUP_PATHS {
                    if let Some(spec) = crate::registry::find(path)
                        && self.is_overridden(spec)
                    {
                        self.reset_field(path, window, cx);
                    }
                }
            }
            FormTarget::App | FormTarget::Defaults => {
                backend(cx).settings.update_app(|s| {
                    for path in GROUP_PATHS {
                        crate::changed_defaults::reset_app_field(s, path);
                    }
                });
                for path in GROUP_PATHS {
                    self.errors.remove(path);
                }
                if cfg!(any(target_os = "linux", target_os = "windows"))
                    && matches!(self.target, FormTarget::Defaults)
                {
                    backend(cx).schedule_global_mangohud_live(Some(None), None);
                }
                self.reload(window, cx);
            }
        }
    }

    fn hud_available(&self, cx: &gpui_kit::App) -> bool {
        let hud_on = cfg!(target_os = "linux") && {
            let b = backend(cx);
            let app = b.settings.app();
            match &self.target {
                FormTarget::Game(id) => {
                    let g = b.settings.game(id);
                    matches!(
                        irori_core::hud::resolve_effective_hud(
                            &app.hud,
                            &g.game_hud,
                            g.show_mangohud,
                            g.show_fps,
                            irori_core::HudBackend::MangoHud,
                        ),
                        irori_core::ResolvedHud::MangoHudProfile(_)
                            | irori_core::ResolvedHud::MangoHudUserConfig
                    )
                }
                _ => matches!(
                    app.hud.mode,
                    irori_core::GlobalHudMode::IroriProfile
                        | irori_core::GlobalHudMode::MangoHudUserConfig
                ),
            }
        };
        hud_on
            || irori_runtime::hud::hardware_linux::cached_linux_hud_env_effective()
                .is_some_and(|env| env.mangohud_bin_path.is_some() || env.has_vulkan_layer)
    }
    fn vrr_hz(&self) -> Option<u32> {
        let display = self.selected_display()?;
        if cfg!(target_os = "linux") && !recommend_vrr(display.vrr_capable) {
            return None;
        }
        self.display_hz()
    }
    pub(crate) fn display_hz(&self) -> Option<u32> {
        self.selected_display()
            .and_then(|d| d.current)
            .and_then(|m| m.refresh_mhz)
            .map(|mhz| (mhz + 500) / 1000)
            .filter(|&hz| hz >= 48)
    }
    fn restore_frame_rate_button(&self, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
        let groups = [
            (
                "settings.field.enable_dxvk_fps_limit.label",
                &GROUP_PATHS[..2],
            ),
            ("settings.field.fps_limiter.label", &GROUP_PATHS[2..3]),
            ("settings.hud.fps_limit_method.pacing", &GROUP_PATHS[3..4]),
            ("settings.hud.vsync.label", &GROUP_PATHS[4..]),
        ];
        let overrides: Vec<_> = groups
            .into_iter()
            .filter(|(_, paths)| {
                paths
                    .iter()
                    .any(|path| crate::registry::find(path).is_some_and(|s| self.is_overridden(s)))
            })
            .collect();
        if !matches!(self.target, FormTarget::Game(_)) || overrides.len() < 2 {
            return reset_icon_btn(
                "fr-reset-all",
                Some(SharedString::new_static("reset-frame-rate-group")),
                Box::new(cx.listener(|this, _, w, cx| this.reset_frame_rate_group(w, cx))),
            );
        }
        let view = cx.entity().downgrade();
        Button::new("fr-restore-menu")
            .ghost()
            .xsmall()
            .rounded_full()
            .icon(gpui_kit::assets::IconName::RotateCcw)
            .tooltip(t("settings.hud.mode.inherit_global"))
            .dropdown_menu(move |mut menu, _, _| {
                for &(key, paths) in &overrides {
                    let v = view.clone();
                    menu = menu.item(PopupMenuItem::new(t(key)).on_click(move |_, w, cx| {
                        v.update(cx, |this, cx| {
                            for path in paths {
                                if crate::registry::find(path)
                                    .is_some_and(|s| this.is_overridden(s))
                                {
                                    this.reset_field(path, w, cx);
                                }
                            }
                        })
                        .ok();
                    }));
                }
                let all = view.clone();
                menu.separator().item(
                    PopupMenuItem::new(t("settings.game.changed.reset_section_tip")).on_click(
                        move |_, w, cx| {
                            all.update(cx, |this, cx| this.reset_frame_rate_group(w, cx))
                                .ok();
                        },
                    ),
                )
            })
            .into_any_element()
    }

    pub(crate) fn focus_limiter(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(spec) = crate::registry::find(path) {
            self.highlighted_field = Some(spec.path);
        }
        cx.notify();
    }
    pub(super) fn frame_rate_entry(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if cfg!(target_os = "linux")
            && matches!(self.target, FormTarget::Game(_) | FormTarget::Defaults)
            && let Some(spec) = crate::registry::find("panel.performance-hud")
        {
            let cap = self
                .bool_value("enableDXVKFpsLimit")
                .then(|| self.string_value("DXVKFpsCap"))
                .filter(|s| !s.is_empty());
            let label = cap.map_or_else(
                || t("settings.hud.fps_cap_off"),
                |fps| t_args("settings.hud.fps_cap_on", &[("fps", &fps)]),
            );
            return group_panel(cx).p_3().child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(label)
                    .child(irori_ui::components::CapsuleBtn {
                        icon: Some(gpui_kit::assets::IconName::ChevronRight),
                        on_click: Some(Box::new(
                            cx.listener(move |_, _, _, cx| cx.emit(super::JumpToField(spec))),
                        )),
                        ..irori_ui::components::CapsuleBtn::outline(
                            "open-fps-studio",
                            t("settings.page.performance_hud"),
                        )
                    }),
            );
        }
        self.render_frame_rate_card(window, cx)
    }
}
mod choices;
impl SettingsForm {
    pub(crate) fn render_frame_rate_card(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_linux = cfg!(target_os = "linux");
        let c = UiColors::of(cx);
        let active_cap = self.selected_fps_cap();
        let limiter_str = self
            .value("iroriFpsLimiter")
            .and_then(Value::as_str)
            .unwrap_or("auto");
        let gamescope_on = self.fps_gamescope_on();
        let available = self.hud_available(cx);
        let resolved = resolve_backend(limiter_str, gamescope_on, available, self.native);

        let any_overridden = matches!(self.target, FormTarget::Game(_))
            && GROUP_PATHS
                .iter()
                .filter_map(|p| crate::registry::find(p))
                .any(|spec| self.is_overridden(spec));
        let any_highlighted = self
            .highlighted_field
            .is_some_and(|p| GROUP_PATHS.contains(&p));
        let any_changed_default = self.highlight_changed
            && (any_overridden
                || (matches!(self.target, FormTarget::App | FormTarget::Defaults)
                    && GROUP_PATHS
                        .iter()
                        .any(|p| self.changed_app_fields.contains(p))));

        let (cap_pills, input) = self.cap_controls(active_cap, cx);
        let active_badge = if is_linux {
            active_cap.map(|_| self.limiter_menu(limiter_str, gamescope_on, resolved, cx))
        } else {
            active_cap_badge(is_linux, limiter_str, resolved, active_cap)
                .map(|b| b.into_any_element())
        };
        let reset_btn =
            (any_overridden || any_changed_default).then(|| self.restore_frame_rate_button(cx));
        let overridden_pill = any_overridden.then(|| {
            let default_cap = if self
                .defaults_json
                .get("enableDXVKFpsLimit")
                .and_then(Value::as_bool)
                == Some(true)
            {
                self.defaults_json
                    .get("DXVKFpsCap")
                    .and_then(Value::as_str)
                    .and_then(irori_runtime::frame_limit::parse_fps)
            } else {
                None
            };
            let text = if self.overridden.contains("DXVKFpsCap")
                || self.overridden.contains("enableDXVKFpsLimit")
            {
                if active_cap == default_cap {
                    t("settings.game.pinned")
                } else {
                    let value = default_cap.map_or_else(
                        || t("settings.hud.fps_limit.off").to_string(),
                        |n| format!("{n} FPS"),
                    );
                    t_args("settings.game.changed.default_val", &[("value", &value)])
                }
            } else {
                t("settings.field.overridden")
            };
            Pill::tonal(text, PillTone::Info)
        });
        let mut rows: Vec<AnyElement> = vec![
            v_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_2()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .p_1p5()
                                        .rounded_lg()
                                        .bg(c.primary.opacity(0.10))
                                        .child(
                                            gpui_kit::component::Icon::new(
                                                gpui_kit::assets::IconName::Gauge,
                                            )
                                            .small()
                                            .text_color(c.primary),
                                        ),
                                )
                                .child(label_with_tooltip(
                                    t("settings.hud.limit_title"),
                                    Some((
                                        SharedString::new_static("fr-limit"),
                                        t("settings.field.enable_dxvk_fps_limit.tip"),
                                    )),
                                    cx,
                                ))
                                .children(overridden_pill),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .children(active_badge)
                                .children(reset_btn),
                        ),
                )
                .child(cap_pills)
                .children(input)
                .children(self.cap_hint(cx))
                .into_any_element(),
        ];

        if is_linux {
            let vsync_choice = self.vsync_menu(cx);
            rows.push(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .child(label_with_tooltip(
                        t("settings.hud.vsync.label"),
                        Some((
                            SharedString::new_static("fr-vsync"),
                            t("settings.hud.vsync.help"),
                        )),
                        cx,
                    ))
                    .child(vsync_choice)
                    .into_any_element(),
            );

            if active_cap.is_some() && resolved == Some(Limiter::MangoHud) {
                if self.hud_next_active(cx) {
                    rows.push(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .px_4()
                            .py_3()
                            .justify_between()
                            .text_sm()
                            .child(label_with_tooltip(
                                t("settings.hud.fps_limit_method.pacing"),
                                Some(("next-pacing".into(), t("manage.next.pacing_help"))),
                                cx,
                            ))
                            .child(muted(t("settings.option.fps_limiter.auto"), cx))
                            .into_any_element(),
                    );
                } else {
                    rows.push(self.classic_pacing(cx));
                }
            }
        }
        group_panel(cx)
            .rounded(gpui_kit::rems(1.))
            .debug_selector(|| "frame-rate-unified-card".into())
            .when(any_highlighted, |d| {
                d.bg(c.primary.opacity(0.14))
                    .border_color(c.primary.opacity(0.45))
            })
            .when(!any_highlighted && any_changed_default, |d| {
                d.bg(c.warning.opacity(0.08))
                    .border_color(c.warning.opacity(0.55))
            })
            .child(divided_stack(rows, cx))
    }
}

#[cfg(test)]
mod tests;
