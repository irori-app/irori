mod chips;
mod colors;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::SelectItem;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, Hsla, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div, rems, rgb,
};
use irori_core::hud::{DEFAULT_TOGGLE_HUD, resolve_effective_hud, sanitize_hex6};
use irori_core::{
    GameHudMode, GameHudSettings, GlobalHudMode, GlobalHudSettings, GpuSelection, HudBackend,
    HudColorPalette, MangoHudProfile, MetalHudSettings, ResolvedHud, ThemeHudColors,
};
use irori_runtime::hud::hardware_linux::{LinuxHudEnv, default_gpu_vendor};
use irori_runtime::hud::mangohud_conf::{ConfRenderContext, resolve_effective_colors};
use irori_ui::backend;
use irori_ui::i18n::t_args;
use irori_ui::theme::theme_hud_colors;

use crate::hud::color_wheel::wcag_contrast_ratio;
use crate::hud::shortcut_recorder::format_shortcut_display;
use crate::widgets::{CAPSULE_RADIUS, RowState, field_row, group_heading, group_panel};

use super::HudPanelScope;
use super::labels::HudLabels;

#[derive(Debug, Clone)]
pub(super) struct HudOption {
    key: SharedString,
    label: SharedString,
}

impl HudOption {
    fn new(key: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
        }
    }
}

impl SelectItem for HudOption {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &SharedString {
        &self.key
    }
}

pub(super) use chips::{
    active_accent_variant, choice_button, info_button, locked_metric_chip, metric_chip,
    palette_dots,
};
pub(super) use colors::COLOR_SLOTS;
pub(crate) use colors::ColorSlot;

pub(super) struct CachedDisplay {
    pub(super) round_corners: SharedString,
    pub(super) font_scale: SharedString,
    pub(super) background_alpha: SharedString,
    pub(super) alpha: SharedString,
    pub(super) inherit_summary: SharedString,
    pub(super) user_config_note: SharedString,
    pub(super) steam_snippet: Option<SharedString>,
    pub(super) custom_swatches: [Hsla; 10],
    /// `(enabled, total)` counts per metric band (GPU, CPU, FPS, runtime).
    pub(super) band_counts: [(usize, usize); 4],
    /// Compact `on/total` badges per metric band (GPU, CPU, FPS, runtime).
    pub(super) band_count_badges: [SharedString; 4],
    /// Total active metrics summary for the Metrics tab header (e.g. `10 active`).
    pub(super) metrics_total_active: SharedString,
    /// Active HUD palette color dots for each metric band header (GPU, CPU, FPS, runtime).
    pub(super) band_dots: [Hsla; 4],
    /// Compact summary of how many presets are in the in-game cycle (e.g. `5 in cycle`).
    pub(super) in_cycle_summary: SharedString,
    /// Start-hidden help line referencing the active toggle shortcut.
    pub(super) start_hidden_help: SharedString,
    /// FPS threshold summary line (e.g. `Red <= 30, yellow 31-60, green > 60 FPS.`).
    pub(super) fps_threshold_summary: SharedString,
    /// Start of the middle FPS color range (`low + 1`).
    pub(super) fps_mid_start: SharedString,
    /// Upper FPS color cutoff formatted for the `> {high} FPS` badge.
    pub(super) fps_high_value: SharedString,
    /// WCAG contrast ratio between custom Text and Background colors.
    pub(super) wcag_ratio: f32,
    /// Formatted WCAG contrast ratio (e.g. `20.6:1`).
    pub(super) wcag_ratio_label: SharedString,
    /// Inline contrast warning when custom Text and Background colors have low contrast.
    pub(super) low_contrast_notice: Option<SharedString>,
    /// GPU, CPU and RAM sample colors for each palette button, in the order
    /// hardware, Irori theme, monochrome, custom.
    pub(super) palette_dots: [[Hsla; 3]; 4],
    /// Formatted display path for benchmark CSV logging folder.
    pub(super) log_output_display: SharedString,
}

/// Effective global HUD mode for `hud_backend`, accounting for the legacy toggle.
pub(super) fn effective_global_mode(
    global: &GlobalHudSettings,
    legacy_on: bool,
    hud_backend: HudBackend,
) -> GlobalHudMode {
    match global.mode {
        GlobalHudMode::IroriProfile => GlobalHudMode::IroriProfile,
        GlobalHudMode::MangoHudUserConfig if hud_backend == HudBackend::MangoHud => {
            GlobalHudMode::MangoHudUserConfig
        }
        GlobalHudMode::Off | GlobalHudMode::MangoHudUserConfig if legacy_on => {
            GlobalHudMode::IroriProfile
        }
        GlobalHudMode::Off | GlobalHudMode::MangoHudUserConfig => GlobalHudMode::Off,
    }
}

fn format_user_mangohud_config_path() -> String {
    let host = irori_runtime::env::HostEnv::current();
    let Some(path) = irori_runtime::hud::launch_env::user_mangohud_config_path(&host) else {
        return "~/.config/MangoHud/MangoHud.conf".to_string();
    };
    if let Some(home) = host.get("HOME").filter(|h| !h.is_empty())
        && let Ok(rel) = path.strip_prefix(home)
    {
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

pub(super) fn color_pair_hex(slot: ColorSlot, colors: &ThemeHudColors) -> Option<String> {
    match slot {
        ColorSlot::Background => Some(sanitize_hex6(
            ColorSlot::Text.get(colors),
            ColorSlot::Text.fallback(),
        )),
        ColorSlot::Text => Some(sanitize_hex6(
            ColorSlot::Background.get(colors),
            ColorSlot::Background.fallback(),
        )),
        _ => None,
    }
}

/// Legacy HUD toggle for `scope`: `showMangohud` on Linux, `showFps` on macOS.
pub(super) fn legacy_hud_toggle(scope: &HudPanelScope, hud_backend: HudBackend, cx: &App) -> bool {
    let settings = &backend(cx).settings;
    let (show_mangohud, show_fps) = match scope {
        HudPanelScope::Global => {
            let app = settings.app();
            (app.game.show_mangohud, app.game.show_fps)
        }
        HudPanelScope::PerGame { id, .. } => {
            let g = settings.game(id);
            (g.show_mangohud, g.show_fps)
        }
    };
    match hud_backend {
        HudBackend::MangoHud => show_mangohud,
        HudBackend::MetalHud => show_fps,
        HudBackend::Rtss | HudBackend::Unsupported => false,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn compact_slider_cell(
    label: SharedString,
    value_label: SharedString,
    state: &Entity<SliderState>,
    is_default: bool,
    reset_id: &'static str,
    reset_tooltip: SharedString,
    on_reset: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> gpui_kit::Div {
    let (muted_fg, mono_font) = {
        let theme = cx.theme();
        (theme.muted_foreground, theme.mono_font_family.clone())
    };
    v_flex()
        .flex_1()
        .min_w(rems(12.))
        .gap_1()
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .truncate()
                        .child(label.clone()),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .child(
                            div()
                                .text_xs()
                                .font_family(mono_font)
                                .text_color(muted_fg)
                                .child(value_label),
                        )
                        .when(!is_default, |row| {
                            row.child(
                                Button::new(reset_id)
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::RotateCcw)
                                    .accessibility_label(reset_tooltip.clone())
                                    .tooltip(reset_tooltip)
                                    .on_click(on_reset),
                            )
                        }),
                ),
        )
        .child(Slider::new(state).accessibility_label(label))
}

pub(super) fn metric_switch_row(
    id: &'static str,
    tip_id: &'static str,
    label: SharedString,
    help: SharedString,
    checked: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> gpui_kit::Div {
    field_row(
        RowState {
            label: label.clone(),
            tooltip: Some((SharedString::new_static(tip_id), help)),
            ..Default::default()
        },
        Switch::new(id)
            .checked(checked)
            .accessibility_label(label)
            .on_change(on_change)
            .into_any_element(),
        cx,
    )
}

pub(super) fn render_divided_group<const N: usize>(
    heading: SharedString,
    rows: [gpui_kit::Div; N],
    border: Hsla,
    cx: &App,
) -> AnyElement {
    let mut panel = group_panel(cx);
    for (ix, row) in rows.into_iter().enumerate() {
        panel = panel.child(
            div()
                .when(ix > 0, |d| d.border_t_1().border_color(border))
                .child(row),
        );
    }
    v_flex()
        .w_full()
        .child(group_heading(heading, cx))
        .child(panel)
        .into_any_element()
}

pub(super) fn slider_event_value(event: &SliderEvent) -> (f32, bool) {
    match event {
        SliderEvent::Change(v) => (v.start(), false),
        SliderEvent::Release(v) => (v.start(), true),
    }
}

pub(super) fn read_hud_settings(
    scope: &HudPanelScope,
    cx: &App,
) -> (GlobalHudSettings, GameHudSettings) {
    let settings = &backend(cx).settings;
    let mut global = settings.app().hud.clone();
    let mut mangohud = global.mangohud.clone();
    global.hydrate_profile(&mut mangohud);
    global.mangohud = mangohud;
    let mut game = match scope {
        HudPanelScope::Global => GameHudSettings::default(),
        HudPanelScope::PerGame { id, .. } => settings.game(id).game_hud.clone(),
    };
    if let Some(profile) = game.custom_mangohud.as_mut() {
        global.hydrate_profile(profile);
    }
    (global, game)
}

pub(super) fn effective_mangohud_profile(
    scope: &HudPanelScope,
    global: &GlobalHudSettings,
    game: &GameHudSettings,
) -> MangoHudProfile {
    let mut profile = match scope {
        HudPanelScope::PerGame { .. } if game.mode == GameHudMode::Custom => game
            .custom_mangohud
            .clone()
            .unwrap_or_else(|| global.mangohud.clone()),
        _ => global.mangohud.clone(),
    };
    global.hydrate_profile(&mut profile);
    profile
}

pub(super) fn effective_metal_settings(
    scope: &HudPanelScope,
    global: &GlobalHudSettings,
    game: &GameHudSettings,
) -> MetalHudSettings {
    match scope {
        HudPanelScope::PerGame { .. } if game.mode == GameHudMode::Custom => game
            .custom_metal
            .clone()
            .unwrap_or_else(|| global.metal.clone()),
        _ => global.metal.clone(),
    }
}

pub(super) fn resolve_hud_for_scope(
    scope: &HudPanelScope,
    hud_backend: HudBackend,
    global: &GlobalHudSettings,
    game: &GameHudSettings,
    cx: &App,
) -> ResolvedHud {
    let (legacy_mangohud, legacy_fps) = match scope {
        HudPanelScope::Global => {
            let app = backend(cx).settings.app();
            (app.game.show_mangohud, app.game.show_fps)
        }
        HudPanelScope::PerGame { id, .. } => {
            let g = backend(cx).settings.game(id);
            (g.show_mangohud, g.show_fps)
        }
    };
    resolve_effective_hud(global, game, legacy_mangohud, legacy_fps, hud_backend)
}

pub(super) fn hud_conf_name(scope: &HudPanelScope, game: &GameHudSettings) -> String {
    match scope {
        HudPanelScope::PerGame { id, .. } if game.mode == GameHudMode::Custom => {
            format!("{}_{}", id.runner.id(), id.app_name)
        }
        _ => "global".to_string(),
    }
}

pub(super) fn build_gpu_options(
    labels: &HudLabels,
    env: &LinuxHudEnv,
    selection: &GpuSelection,
) -> Vec<HudOption> {
    let mut items = vec![
        HudOption::new("auto", labels.gpu_selection_auto.clone()),
        HudOption::new("all", labels.gpu_selection_all.clone()),
    ];
    let mut matched = !matches!(selection, GpuSelection::ByHardwareId { .. });
    for (ix, gpu) in env.gpus.iter().enumerate() {
        let key = format!("gpu:{ix}");
        if let GpuSelection::ByHardwareId {
            vendor_id,
            device_id,
            subvendor_id,
            subdevice_id,
        } = selection
            && &gpu.vendor_id == vendor_id
            && &gpu.device_id == device_id
            && &gpu.subvendor_id == subvendor_id
            && &gpu.subdevice_id == subdevice_id
        {
            matched = true;
        }
        items.push(HudOption::new(key, gpu.display_name.clone()));
    }
    if !matched
        && let GpuSelection::ByHardwareId {
            vendor_id,
            device_id,
            ..
        } = selection
    {
        items.push(HudOption::new(
            format!("hw:{vendor_id}:{device_id}"),
            format!("GPU ({vendor_id}:{device_id})"),
        ));
    }
    items
}

pub(super) fn gpu_selection_key(selection: &GpuSelection, env: &LinuxHudEnv) -> SharedString {
    match selection {
        GpuSelection::AutoDedicated => SharedString::new_static("auto"),
        GpuSelection::AllGpus => SharedString::new_static("all"),
        GpuSelection::ByHardwareId {
            vendor_id,
            device_id,
            subvendor_id,
            subdevice_id,
        } => {
            for (ix, gpu) in env.gpus.iter().enumerate() {
                if &gpu.vendor_id == vendor_id
                    && &gpu.device_id == device_id
                    && &gpu.subvendor_id == subvendor_id
                    && &gpu.subdevice_id == subdevice_id
                {
                    return SharedString::from(format!("gpu:{ix}"));
                }
            }
            SharedString::from(format!("hw:{vendor_id}:{device_id}"))
        }
    }
}

pub(super) fn parse_gpu_selection_key(key: &str, env: &LinuxHudEnv) -> GpuSelection {
    if key == "all" {
        return GpuSelection::AllGpus;
    }
    if let Some(rest) = key.strip_prefix("gpu:")
        && let Ok(ix) = rest.parse::<usize>()
        && let Some(gpu) = env.gpus.get(ix)
    {
        return GpuSelection::ByHardwareId {
            vendor_id: gpu.vendor_id.clone(),
            device_id: gpu.device_id.clone(),
            subvendor_id: gpu.subvendor_id.clone(),
            subdevice_id: gpu.subdevice_id.clone(),
        };
    }
    GpuSelection::AutoDedicated
}

/// Panel state that [`build_cached_display`] reads.
pub(super) struct DisplayInputs<'a> {
    pub(super) scope: &'a HudPanelScope,
    pub(super) hud_backend: HudBackend,
    pub(super) global: &'a GlobalHudSettings,
    pub(super) game: &'a GameHudSettings,
    pub(super) legacy_on: bool,
    pub(super) env: &'a LinuxHudEnv,
    pub(super) extra_steam_args: &'a [String],
    pub(super) labels: &'a HudLabels,
}

pub(super) fn build_cached_display(inputs: DisplayInputs<'_>, cx: &App) -> CachedDisplay {
    let DisplayInputs {
        scope,
        hud_backend,
        global,
        game,
        legacy_on,
        env,
        extra_steam_args,
        labels,
    } = inputs;
    let profile = effective_mangohud_profile(scope, global, game);
    let global_mode_label = match effective_global_mode(global, legacy_on, hud_backend) {
        GlobalHudMode::IroriProfile => {
            if hud_backend == HudBackend::MangoHud {
                labels.mode_irori_profile_linux.as_ref()
            } else {
                labels.mode_irori_profile.as_ref()
            }
        }
        GlobalHudMode::MangoHudUserConfig => labels.mode_user_config.as_ref(),
        GlobalHudMode::Off => labels.mode_off.as_ref(),
    };
    let inherit_summary = t_args(
        "settings.hud.mode.inherit_summary",
        &[("mode", global_mode_label)],
    );
    let user_config_path = format_user_mangohud_config_path();
    let user_config_note = t_args(
        "settings.hud.mode.user_config_note",
        &[("path", user_config_path.as_str())],
    );

    let steam_snippet = if hud_backend != HudBackend::Rtss
        && matches!(
            scope,
            HudPanelScope::Global | HudPanelScope::PerGame { is_steam: true, .. }
        ) {
        let steam_scope = match scope {
            HudPanelScope::PerGame { id, .. } => {
                irori_services::steam_launch_compose::SteamLaunchScope::PerGame(id.clone())
            }
            HudPanelScope::Global => irori_services::steam_launch_compose::SteamLaunchScope::Global,
        };
        let has_mangohud_bin = env.mangohud_bin_path.is_some();
        let app_for_compose = {
            let mut a = (*backend(cx).settings.app()).clone();
            a.hud = global.clone();
            a
        };
        let game_for_compose = match scope {
            HudPanelScope::PerGame { id, .. } => {
                let mut g = backend(cx).settings.game(id);
                g.game_hud = game.clone();
                g
            }
            HudPanelScope::Global => app_for_compose.game.clone(),
        };
        let comp =
            irori_services::steam_launch_compose::compose_steam_launch_for_settings_with_backend(
                &app_for_compose,
                &game_for_compose,
                &steam_scope,
                hud_backend,
                has_mangohud_bin,
                crate::steam_launch_bar::cached_mako_bin(),
                extra_steam_args,
            );
        comp.command.map(SharedString::from)
    } else {
        None
    };

    let custom_swatches = std::array::from_fn(|ix| {
        let slot = COLOR_SLOTS[ix];
        let hex = sanitize_hex6(slot.get(&profile.custom_colors), slot.fallback());
        let val = u32::from_str_radix(&hex, 16).unwrap_or(0xFFFFFF);
        rgb(val).into()
    });

    let p = &profile;
    let is_rtss = hud_backend == HudBackend::Rtss;
    let show_wine = !is_rtss
        && !matches!(
            scope,
            HudPanelScope::PerGame {
                is_native_linux: true,
                ..
            }
        );
    let mut runtime_flags = Vec::with_capacity(10);
    runtime_flags.extend_from_slice(&[
        p.resolution,
        p.refresh_rate,
        p.hdr,
        p.throttling_status,
        p.gamepad_battery,
    ]);
    if !is_rtss {
        runtime_flags.push(p.fsr);
        runtime_flags.push(p.gamemode);
        if show_wine || p.wine {
            runtime_flags.push(p.wine);
        }
        if show_wine || p.winesync {
            runtime_flags.push(p.winesync);
        }
    }
    if env.has_battery || p.device_battery {
        runtime_flags.push(p.device_battery);
    }
    let mut fps_flags = vec![
        p.fps,
        p.fps_avg,
        p.fps_1_low,
        p.fps_0_1_low,
        p.frametime,
        p.frame_timing,
        p.histogram,
    ];
    if !is_rtss {
        fps_flags.push(p.present_mode);
    }
    let counts = [
        tally(&[
            p.effective_gpu_stats(),
            p.gpu_temp,
            p.gpu_junction_temp,
            p.gpu_mem_temp,
            p.gpu_core_clock,
            p.gpu_mem_clock,
            p.gpu_power,
            p.gpu_fan,
            p.vram,
        ]),
        tally(&[
            p.effective_cpu_stats(),
            p.core_load,
            p.cpu_temp,
            p.cpu_mhz,
            p.cpu_power,
            p.ram,
        ]),
        tally(&fps_flags),
        tally(&runtime_flags),
    ];
    let band_count_badges = std::array::from_fn(|ix| {
        let (on, total) = counts[ix];
        SharedString::from(format!("{on}/{total}"))
    });
    let total_active: usize = counts.iter().map(|(on, _)| *on).sum();
    let total_active_str = total_active.to_string();
    let metrics_total_active = t_args(
        "settings.hud.metrics.active_count",
        &[("count", total_active_str.as_str())],
    );

    let ctx = ConfRenderContext {
        gpu_vendor: default_gpu_vendor(&profile.gpu_selection, &env.gpus),
        cpu_vendor: env.cpu_vendor,
        theme_colors: Some(theme_hud_colors(cx.theme())),
        ..Default::default()
    };
    let active_colors = resolve_effective_colors(&profile, &ctx).unwrap_or_default();
    let d = ThemeHudColors::default();
    let band_dots = [
        hex_hsla(&active_colors.gpu_color, &d.gpu_color),
        hex_hsla(&active_colors.cpu_color, &d.cpu_color),
        hex_hsla(&active_colors.engine_color, &d.engine_color),
        hex_hsla(&active_colors.accent_color, &d.accent_color),
    ];

    let cycle_count = profile.preset_cycle().len().to_string();
    let in_cycle_summary = t_args(
        "settings.hud.presets.in_cycle",
        &[("count", cycle_count.as_str())],
    );

    let toggle_key_raw = if profile.toggle_hud.trim().is_empty() {
        DEFAULT_TOGGLE_HUD
    } else {
        profile.toggle_hud.trim()
    };
    let toggle_key_display = format_shortcut_display(toggle_key_raw);
    let start_hidden_help = t_args(
        "settings.hud.no_display.help_with_key",
        &[("key", toggle_key_display.as_str())],
    );

    let (fps_low, fps_high) = profile.effective_fps_color_thresholds();
    let fps_low_str = fps_low.to_string();
    let fps_mid_str = (fps_low + 1).to_string();
    let fps_high_str = fps_high.to_string();
    let fps_threshold_summary = t_args(
        "settings.hud.fps_color_change.summary",
        &[
            ("low", fps_low_str.as_str()),
            ("mid", fps_mid_str.as_str()),
            ("high", fps_high_str.as_str()),
        ],
    );
    let fps_mid_start = SharedString::from(fps_mid_str);
    let fps_high_value = SharedString::from(fps_high_str);

    let wcag_ratio = wcag_contrast_ratio(
        &profile.custom_colors.text_color,
        &profile.custom_colors.background_color,
    );
    let wcag_ratio_label = SharedString::from(format!("{wcag_ratio:.1}:1"));

    let low_contrast_notice =
        if profile.palette == HudColorPalette::Custom && profile.background_alpha >= 0.30 {
            (wcag_ratio < 4.5).then(|| {
                let ratio_str = format!("{wcag_ratio:.1}");
                t_args(
                    "settings.hud.color.low_contrast",
                    &[("ratio", ratio_str.as_str())],
                )
            })
        } else {
            None
        };

    let mut sample = profile.clone();
    let palette_dots = [
        HudColorPalette::MangoHudDefault,
        HudColorPalette::SyncIroriTheme,
        HudColorPalette::Monochrome,
        HudColorPalette::Custom,
    ]
    .map(|palette| {
        sample.palette = palette;
        let colors = resolve_effective_colors(&sample, &ctx).unwrap_or_default();
        [
            hex_hsla(&colors.gpu_color, &d.gpu_color),
            hex_hsla(&colors.cpu_color, &d.cpu_color),
            hex_hsla(&colors.ram_color, &d.ram_color),
        ]
    });

    let log_output_display = if profile.log_output_folder.trim().is_empty() {
        labels.logging_folder_default.clone()
    } else {
        SharedString::from(profile.log_output_folder.clone())
    };

    CachedDisplay {
        round_corners: SharedString::from(format!("{} px", profile.round_corners)),
        font_scale: SharedString::from(format!("{}%", (profile.font_scale * 100.0).round() as u32)),
        background_alpha: SharedString::from(format!(
            "{}%",
            (profile.background_alpha * 100.0).round() as u32
        )),
        alpha: SharedString::from(format!("{}%", (profile.alpha * 100.0).round() as u32)),
        inherit_summary,
        user_config_note,
        steam_snippet,
        custom_swatches,
        band_counts: counts,
        band_count_badges,
        metrics_total_active,
        band_dots,
        in_cycle_summary,
        start_hidden_help,
        fps_threshold_summary,
        fps_mid_start,
        fps_high_value,
        wcag_ratio,
        wcag_ratio_label,
        low_contrast_notice,
        palette_dots,
        log_output_display,
    }
}

/// Count of enabled flags and the total, for a metric band title.
fn tally(flags: &[bool]) -> (usize, usize) {
    (flags.iter().filter(|&&f| f).count(), flags.len())
}

fn hex_hsla(hex: &str, fallback: &str) -> Hsla {
    let clean = sanitize_hex6(hex, fallback);
    rgb(u32::from_str_radix(&clean, 16).unwrap_or(0xFFFFFF)).into()
}
