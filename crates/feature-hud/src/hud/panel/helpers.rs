mod chips;
mod colors;

use gpui_kit::component::select::SelectItem;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _};
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Hsla, IntoElement as _, SharedString, Window, rgb,
};
use irori_runtime::hud::hardware_linux::{DetectedGpu, LinuxHudEnv, default_gpu_vendor};
use irori_runtime::hud::mangohud_conf::{ConfRenderContext, resolve_effective_colors};
use irori_services::steam_launch_compose::{
    SteamLaunchScope, compose_steam_launch_for_settings_with_backend,
};
use irori_settings_schema::{
    GameHudMode, GameHudSettings, GlobalHudMode, GlobalHudSettings, GpuSelection, HudBackend,
    HudColorPalette, MangoHudProfile, MetalHudSettings, ResolvedHud, ThemeHudColors,
    hud::{resolve_effective_hud, sanitize_hex6},
};
use irori_ui::backend;
use irori_ui::components::SettingRow;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::theme_hud_colors;

use crate::hud::color_wheel::wcag_contrast_ratio;
use irori_ui::settings_widgets::SegmentedOption;

use super::HudPanelScope;
use super::sections_metrics::compute_band_counts;

#[derive(Debug, Clone)]
pub(super) struct HudOption(SharedString, SharedString);

impl SelectItem for HudOption {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.1.clone()
    }

    fn value(&self) -> &SharedString {
        &self.0
    }
}

pub(super) use chips::{
    active_accent_variant, choice_button, info_button, locked_metric_chip, metric_chip, metric_tip,
    palette_dots, reset_icon_btn,
};
pub(super) use colors::COLOR_SLOTS;
pub(crate) use colors::ColorSlot;

pub(super) struct CachedDisplay {
    pub(super) inherit_summary: SharedString,
    pub(super) user_config_note: SharedString,
    pub(super) steam_snippet: Option<SharedString>,
    pub(super) band_counts: [(usize, usize); 4],
    pub(super) band_dots: [Hsla; 4],
    pub(super) fps_threshold_summary: SharedString,
    pub(super) wcag_ratio: f32,
    pub(super) low_contrast_notice: Option<SharedString>,
    pub(super) palette_dots: [[Hsla; 3]; 4],
}

pub(super) fn seg_opt(
    id: &'static str,
    label: SharedString,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> SegmentedOption {
    SegmentedOption {
        id: ElementId::Name(id.into()),
        debug_id: id.into(),
        label,
        tooltip: None,
        selected,
        on_click: Box::new(on_click),
    }
}

pub(super) fn effective_global_mode(
    global: &GlobalHudSettings,
    legacy_on: bool,
    hud_backend: HudBackend,
) -> GlobalHudMode {
    match global.mode {
        GlobalHudMode::IroriProfile => GlobalHudMode::IroriProfile,
        GlobalHudMode::MangoHudUserConfig if hud_backend.uses_rich_profile() => {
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

fn legacy_toggles(scope: &HudPanelScope, cx: &App) -> (bool, bool) {
    let settings = &backend(cx).settings;
    match scope {
        HudPanelScope::Global => {
            let a = settings.app();
            (a.game.show_mangohud, a.game.show_fps)
        }
        HudPanelScope::PerGame { id, .. } => {
            let g = settings.game(id);
            (g.show_mangohud, g.show_fps)
        }
    }
}

pub(super) fn legacy_hud_toggle(scope: &HudPanelScope, hud_backend: HudBackend, cx: &App) -> bool {
    let (mangohud, fps) = legacy_toggles(scope, cx);
    match hud_backend {
        HudBackend::MangoHud => mangohud,
        HudBackend::MetalHud => fps,
        HudBackend::Rtss | HudBackend::Unsupported => false,
    }
}

pub(super) fn metric_switch_row(
    id: &'static str,
    tip_id: &'static str,
    label: SharedString,
    help: SharedString,
    checked: bool,
    disabled: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    SettingRow::new(
        label.clone(),
        Switch::new(id)
            .checked(checked)
            .disabled(disabled)
            .accessibility_label(label)
            .on_change(on_change)
            .into_any_element(),
    )
    .tooltip(SharedString::new_static(tip_id), help)
    .into_any_element()
}

pub(super) fn read_hud_settings(
    scope: &HudPanelScope,
    cx: &App,
) -> (GlobalHudSettings, GameHudSettings) {
    let settings = &backend(cx).settings;
    let mut global = settings.app().hud.clone();
    let mut m = global.mangohud.clone();
    global.hydrate_profile(&mut m);
    global.mangohud = m;
    let mut game = match scope {
        HudPanelScope::Global => GameHudSettings::default(),
        HudPanelScope::PerGame { id, .. } => settings.game(id).game_hud.clone(),
    };
    // Older settings hide MangoHud outside the profile. Project the runtime
    // flag into this editor only. Opening the panel must not migrate any keys.
    let legacy_hidden = match scope {
        HudPanelScope::Global => settings.app().game.mangohud_hidden,
        HudPanelScope::PerGame { id, .. } => settings.game(id).mangohud_hidden,
    };
    if let Some(p) = game.custom_mangohud.as_mut() {
        global.hydrate_profile(p);
        p.no_display |= legacy_hidden;
    }
    global.mangohud.no_display |= legacy_hidden;
    (global, game)
}

pub(super) fn effective_mangohud_profile(
    scope: &HudPanelScope,
    global: &GlobalHudSettings,
    game: &GameHudSettings,
) -> MangoHudProfile {
    let mut p = match scope {
        HudPanelScope::PerGame { .. } if game.mode == GameHudMode::Custom => game
            .custom_mangohud
            .clone()
            .unwrap_or_else(|| global.mangohud.clone()),
        _ => global.mangohud.clone(),
    };
    global.hydrate_profile(&mut p);
    p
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
    let (mangohud, fps) = legacy_toggles(scope, cx);
    resolve_effective_hud(global, game, mangohud, fps, hud_backend)
}

pub(super) fn hud_conf_name(scope: &HudPanelScope, game: &GameHudSettings) -> String {
    match scope {
        HudPanelScope::PerGame { id, .. } if game.mode == GameHudMode::Custom => {
            format!("{}_{}", id.runner.id(), id.app_name)
        }
        _ => "global".to_string(),
    }
}

fn gpu_matches_hw(gpu: &DetectedGpu, selection: &GpuSelection) -> bool {
    matches!(
        selection,
        GpuSelection::ByHardwareId { vendor_id, device_id, subvendor_id, subdevice_id }
            if &gpu.vendor_id == vendor_id
                && &gpu.device_id == device_id
                && &gpu.subvendor_id == subvendor_id
                && &gpu.subdevice_id == subdevice_id
    )
}

pub(super) fn build_gpu_options(env: &LinuxHudEnv, selection: &GpuSelection) -> Vec<HudOption> {
    let mut items = vec![
        HudOption(
            "auto".into(),
            t("settings.hud.gpu_selection.auto_dedicated"),
        ),
        HudOption("all".into(), t("settings.hud.gpu_selection.all_gpus")),
    ];
    let mut matched = !matches!(selection, GpuSelection::ByHardwareId { .. });
    for (ix, gpu) in env.gpus.iter().enumerate() {
        matched |= gpu_matches_hw(gpu, selection);
        items.push(HudOption(
            format!("gpu:{ix}").into(),
            gpu.display_name.clone().into(),
        ));
    }
    if !matched
        && let GpuSelection::ByHardwareId {
            vendor_id,
            device_id,
            ..
        } = selection
    {
        items.push(HudOption(
            format!("hw:{vendor_id}:{device_id}").into(),
            format!("GPU ({vendor_id}:{device_id})").into(),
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
            ..
        } => env
            .gpus
            .iter()
            .position(|g| gpu_matches_hw(g, selection))
            .map(|ix| SharedString::from(format!("gpu:{ix}")))
            .unwrap_or_else(|| SharedString::from(format!("hw:{vendor_id}:{device_id}"))),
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

pub(super) struct DisplayInputs<'a> {
    pub(super) scope: &'a HudPanelScope,
    pub(super) hud_backend: HudBackend,
    pub(super) global: &'a GlobalHudSettings,
    pub(super) game: &'a GameHudSettings,
    pub(super) legacy_on: bool,
    pub(super) env: &'a LinuxHudEnv,
    pub(super) extra_steam_args: &'a [String],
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
    } = inputs;
    let p = effective_mangohud_profile(scope, global, game);
    let global_mode_label = t(
        match effective_global_mode(global, legacy_on, hud_backend) {
            GlobalHudMode::IroriProfile if hud_backend.uses_rich_profile() => {
                "settings.hud.mode.irori_profile_linux"
            }
            GlobalHudMode::IroriProfile => "settings.hud.mode.irori_profile",
            GlobalHudMode::MangoHudUserConfig => "settings.hud.mode.user_config",
            GlobalHudMode::Off => "settings.hud.mode.off",
        },
    );
    let inherit_summary = t_args(
        "settings.hud.mode.inherit_summary",
        &[("mode", global_mode_label.as_ref())],
    );
    let user_config_note = if hud_backend == HudBackend::Rtss {
        t("settings.hud.mode.user_config_note_rtss")
    } else {
        let cfg_path = format_user_mangohud_config_path();
        t_args("settings.hud.mode.user_config_note", &[("path", &cfg_path)])
    };

    let steam_snippet = if hud_backend == HudBackend::Rtss {
        None
    } else {
        match scope {
            HudPanelScope::Global | HudPanelScope::PerGame { is_steam: true, .. } => {
                let mut app = (*backend(cx).settings.app()).clone();
                app.hud = global.clone();
                let (steam_scope, game_cfg) = match scope {
                    HudPanelScope::PerGame { id, .. } => {
                        let mut g = backend(cx).settings.game(id);
                        g.game_hud = game.clone();
                        (SteamLaunchScope::PerGame(id.clone()), g)
                    }
                    HudPanelScope::Global => (SteamLaunchScope::Global, app.game.clone()),
                };
                compose_steam_launch_for_settings_with_backend(
                    &app,
                    &game_cfg,
                    &steam_scope,
                    hud_backend,
                    env.mangohud_bin_path.is_some(),
                    irori_ui_dialogs::perf::steam_launch_bar::cached_mako_bin(),
                    extra_steam_args,
                )
                .command
                .map(SharedString::from)
            }
            HudPanelScope::PerGame { .. } => None,
        }
    };

    let is_rtss = hud_backend == HudBackend::Rtss;
    let show_wine = !is_rtss
        && !matches!(
            scope,
            HudPanelScope::PerGame {
                is_native_linux: true,
                ..
            }
        );
    let band_counts = compute_band_counts(&p, show_wine, env.has_battery, is_rtss);

    let ctx = ConfRenderContext {
        gpu_vendor: default_gpu_vendor(&p.gpu_selection, &env.gpus),
        cpu_vendor: env.cpu_vendor,
        theme_colors: Some(theme_hud_colors(cx.theme())),
        ..Default::default()
    };
    let active_colors = resolve_effective_colors(&p, &ctx).unwrap_or_default();
    let d = ThemeHudColors::default();
    let band_dots = [
        hex_hsla(&active_colors.gpu_color, &d.gpu_color),
        hex_hsla(&active_colors.cpu_color, &d.cpu_color),
        hex_hsla(&active_colors.engine_color, &d.engine_color),
        hex_hsla(&active_colors.accent_color, &d.accent_color),
    ];

    let (lo, hi) = p.effective_fps_color_thresholds();
    let (lo_s, mid_s, hi_s) = (lo.to_string(), (lo + 1).to_string(), hi.to_string());
    let fps_threshold_summary = t_args(
        "settings.hud.fps_color_change.summary",
        &[("low", &lo_s), ("mid", &mid_s), ("high", &hi_s)],
    );

    let wcag_ratio = wcag_contrast_ratio(
        &p.custom_colors.text_color,
        &p.custom_colors.background_color,
    );
    let low_contrast_notice =
        (p.palette == HudColorPalette::Custom && p.background_alpha >= 0.30 && wcag_ratio < 4.5)
            .then(|| {
                t_args(
                    "settings.hud.color.low_contrast",
                    &[("ratio", &format!("{wcag_ratio:.1}"))],
                )
            });

    let mut sample = p;
    let palette_dots = [
        HudColorPalette::MangoHudDefault,
        HudColorPalette::SyncIroriTheme,
        HudColorPalette::Monochrome,
        HudColorPalette::Custom,
    ]
    .map(|palette| {
        sample.palette = palette;
        let c = resolve_effective_colors(&sample, &ctx).unwrap_or_default();
        [
            hex_hsla(&c.gpu_color, &d.gpu_color),
            hex_hsla(&c.cpu_color, &d.cpu_color),
            hex_hsla(&c.ram_color, &d.ram_color),
        ]
    });

    CachedDisplay {
        inherit_summary,
        user_config_note,
        steam_snippet,
        band_counts,
        band_dots,
        fps_threshold_summary,
        wcag_ratio,
        low_contrast_notice,
        palette_dots,
    }
}

pub(super) fn hex_hsla(hex: &str, fallback: &str) -> Hsla {
    let clean = sanitize_hex6(hex, fallback);
    rgb(u32::from_str_radix(&clean, 16).unwrap_or(0xFFFFFF)).into()
}
