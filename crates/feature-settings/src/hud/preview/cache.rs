//! Precomputed preview rows, colors, and cycle display for [`HudPreview`].

use gpui_kit::{Hsla, SharedString, rgb};
use irori_core::hud::{sanitize_hex6, sanitize_hud_label, truncate_hud_label};
use irori_core::{
    HudBackend, HudOrientation, HudPosition, HudPreset, MangoHudProfile, MetalHudAlignment,
    MetalHudSettings, ThemeHudColors,
};
use irori_runtime::hud::hardware_linux::{
    LinuxHudEnv, default_gpu_short_label, default_gpu_vendor,
};
use irori_runtime::hud::mangohud_conf::{ConfRenderContext, resolve_effective_colors};
use irori_ui::i18n::t_args;

use super::preset_name;

#[derive(Clone)]
pub(super) struct PreviewCell {
    pub(super) value: SharedString,
    pub(super) unit: Option<SharedString>,
    pub(super) color: Hsla,
}

impl PreviewCell {
    pub(super) fn plain(value: impl Into<SharedString>, color: Hsla) -> Self {
        Self {
            value: value.into(),
            unit: None,
            color,
        }
    }

    pub(super) fn with_unit(
        value: impl Into<SharedString>,
        unit: impl Into<SharedString>,
        color: Hsla,
    ) -> Self {
        Self {
            value: value.into(),
            unit: Some(unit.into()),
            color,
        }
    }
}

pub(super) struct PreviewGridRow {
    pub(super) label: SharedString,
    pub(super) label_color: Hsla,
    pub(super) col2: Option<PreviewCell>,
    pub(super) col3: Option<PreviewCell>,
}

pub(super) struct PreviewHorizontalSegment {
    pub(super) label: SharedString,
    pub(super) label_color: Hsla,
    pub(super) cells: Vec<PreviewCell>,
}

pub(super) struct CachedPreview {
    pub(super) bg_color: Hsla,
    pub(super) text_color: Hsla,
    pub(super) engine_color: Hsla,
    pub(super) frametime_color: Hsla,
    pub(super) grid_rows: Vec<PreviewGridRow>,
    pub(super) horizontal_segments: Vec<PreviewHorizontalSegment>,
    pub(super) extras: Vec<PreviewCell>,
    pub(super) minimal_fps_only: bool,
    pub(super) minimal_fps_frametime: bool,
    pub(super) is_empty: bool,
    pub(super) fps_only_value: SharedString,
    pub(super) fps_only_color: Hsla,
    pub(super) frametime_value: SharedString,
    pub(super) show_frametime_graph: bool,
    pub(super) show_histogram: bool,
    pub(super) frametime_minmax: SharedString,
    pub(super) horizontal: bool,
    pub(super) position: HudPosition,
    pub(super) round_corners: u8,
    pub(super) hud_compact: bool,
    pub(super) hud_no_margin: bool,
    pub(super) font_scale: f32,
    pub(super) alpha: f32,
    pub(super) no_display: bool,
    pub(super) metal_alignment: MetalHudAlignment,
}

pub(super) fn inspecting_badge(
    profile: &MangoHudProfile,
    inspect_preset: Option<HudPreset>,
) -> Option<SharedString> {
    inspect_preset
        .filter(|&p| p != profile.preset)
        .map(|preset| {
            let num = preset.mangohud_preset_id().to_string();
            let name = preset_name(preset);
            t_args(
                "settings.hud.preview.inspecting",
                &[("num", &num), ("preset", name.as_ref())],
            )
        })
}

fn hex_to_hsla(hex: &str, fallback: &str, alpha: f32) -> Hsla {
    let clean = sanitize_hex6(hex, fallback);
    let mut color: Hsla = rgb(u32::from_str_radix(&clean, 16).unwrap_or(0xFFFFFF)).into();
    color.a = alpha.clamp(0.0, 1.0);
    color
}

struct Sections {
    grid: Vec<PreviewGridRow>,
    horiz: Vec<PreviewHorizontalSegment>,
}

impl Sections {
    fn push(&mut self, label: impl Into<SharedString>, label_color: Hsla, cells: Vec<PreviewCell>) {
        let label = label.into();
        self.horiz.push(PreviewHorizontalSegment {
            label: label.clone(),
            label_color,
            cells: cells.clone(),
        });
        let mut iter = cells.into_iter();
        let mut first = true;
        while let Some(c2) = iter.next() {
            self.grid.push(PreviewGridRow {
                label: if first {
                    label.clone()
                } else {
                    SharedString::new_static("")
                },
                label_color,
                col2: Some(c2),
                col3: iter.next(),
            });
            first = false;
        }
    }
}

fn opt_cells(
    color: Hsla,
    entries: &[(bool, &'static str, Option<&'static str>)],
) -> Vec<PreviewCell> {
    entries
        .iter()
        .filter(|&&(on, _, _)| on)
        .map(|&(_, val, unit)| match unit {
            Some(u) => PreviewCell::with_unit(val, u, color),
            None => PreviewCell::plain(val, color),
        })
        .collect()
}

fn resolved_label(override_raw: &str, detected_raw: &str, fallback: &'static str) -> SharedString {
    for raw in [override_raw, detected_raw] {
        let clean = truncate_hud_label(&sanitize_hud_label(raw));
        if !clean.is_empty() {
            return clean.into();
        }
    }
    SharedString::new_static(fallback)
}

fn fps_value_color(sim_fps: u32, profile: &MangoHudProfile, text: Hsla) -> Hsla {
    if !profile.fps_color_change {
        return text;
    }
    let (low, high) = profile.effective_fps_color_thresholds();
    let hex = if sim_fps <= low {
        "B22222"
    } else if sim_fps <= high {
        "FDFD09"
    } else {
        "39F900"
    };
    hex_to_hsla(hex, hex, 1.0)
}

fn build_preview_extras(
    is_rtss: bool,
    p: &MangoHudProfile,
    text: Hsla,
    gpu: Hsla,
    battery: Hsla,
    accent: Hsla,
) -> Vec<PreviewCell> {
    [
        (p.resolution, "2560x1440", text),
        (p.refresh_rate, "144Hz", text),
        (!is_rtss && p.wine, "Proton 9.0", accent),
        (!is_rtss && p.winesync, "NTSYNC", accent),
        (!is_rtss && p.fsr, "FSR ON", gpu),
        (p.hdr, "HDR ON", accent),
        (!is_rtss && p.gamemode, "GAMEMODE ON", gpu),
        (p.throttling_status, "THR: NO", text),
        (p.device_battery, "BAT 82% · 18.4W", battery),
        (p.gamepad_battery, "PAD 85%", battery),
    ]
    .into_iter()
    .filter(|&(on, _, _)| on)
    .map(|(_, txt, col)| PreviewCell::plain(txt, col))
    .collect()
}

fn push_fps_lows(s: &mut Sections, p: &MangoHudProfile, sim_fps: u32, engine: Hsla, text: Hsla) {
    if !(p.fps_avg || p.fps_1_low || p.fps_0_1_low) {
        return;
    }
    let mut h_cells = Vec::new();
    for (tag, enabled, factor) in [
        ("AVG", p.fps_avg, 0.94_f32),
        ("1%", p.fps_1_low, 0.78),
        ("0.1%", p.fps_0_1_low, 0.64),
    ] {
        if enabled {
            let val = ((sim_fps as f32) * factor).round().max(1.0) as u32;
            s.grid.push(PreviewGridRow {
                label: SharedString::new_static(tag),
                label_color: engine,
                col2: Some(PreviewCell::with_unit(format!("{val}"), "FPS", text)),
                col3: None,
            });
            h_cells.push(PreviewCell::with_unit(format!("{tag} {val}"), "FPS", text));
        }
    }
    s.horiz.push(PreviewHorizontalSegment {
        label: SharedString::new_static(""),
        label_color: engine,
        cells: h_cells,
    });
}

pub(super) fn build_cache(
    backend: HudBackend,
    p: &MangoHudProfile,
    metal: &MetalHudSettings,
    env: &LinuxHudEnv,
    theme_colors: &ThemeHudColors,
) -> CachedPreview {
    let is_rtss = backend == HudBackend::Rtss;
    let ctx = ConfRenderContext {
        gpu_vendor: default_gpu_vendor(&p.gpu_selection, &env.gpus),
        cpu_vendor: env.cpu_vendor,
        theme_colors: Some(theme_colors.clone()),
        ..Default::default()
    };
    let c = resolve_effective_colors(p, &ctx).unwrap_or_default();
    let d = ThemeHudColors::default();
    let solid = |h, f| hex_to_hsla(h, f, 1.0);
    let bg_color = hex_to_hsla(&c.background_color, &d.background_color, p.background_alpha);
    let text = solid(&c.text_color, &d.text_color);
    let gpu = solid(&c.gpu_color, &d.gpu_color);
    let cpu = solid(&c.cpu_color, &d.cpu_color);
    let vram = solid(&c.vram_color, &d.vram_color);
    let ram = solid(&c.ram_color, &d.ram_color);
    let engine = solid(&c.engine_color, &d.engine_color);
    let frametime_color = solid(&c.frametime_color, &d.frametime_color);
    let battery = solid(&c.battery_color, &d.battery_color);
    let accent = solid(&c.accent_color, &d.accent_color);
    let gpu_label = resolved_label(
        &p.gpu_label_override,
        &default_gpu_short_label(&p.gpu_selection, &env.gpus),
        "GPU",
    );
    let cpu_label = resolved_label(&p.cpu_label_override, &env.cpu_label, "CPU");

    let sim_fps = p.fps_limit.filter(|&v| v > 0).unwrap_or(120);
    let sim_ms = 1000.0_f32 / (sim_fps as f32);
    let fps_color = fps_value_color(sim_fps, p, text);
    let fps_num: SharedString = format!("{sim_fps}").into();
    let ms_num: SharedString = format!("{sim_ms:.1}").into();
    let frametime_minmax: SharedString = format!(
        "min: {:.1}ms, max: {:.1}ms",
        (sim_ms * 0.72).max(0.1),
        sim_ms * 1.38
    )
    .into();

    let mut s = Sections {
        grid: Vec::new(),
        horiz: Vec::new(),
    };

    if p.effective_gpu_stats() {
        let cells = opt_cells(
            text,
            &[
                (true, "62%", None),
                (p.gpu_temp, "58°C", None),
                (p.gpu_junction_temp, "64°C", Some("Jnc")),
                (p.gpu_mem_temp && !p.vram, "60°C", Some("Mem")),
                (p.gpu_core_clock, "1886", Some("MHz")),
                (p.gpu_mem_clock && !p.vram, "1324", Some("MHz")),
                (p.gpu_power, "89.7", Some("W")),
                (p.gpu_fan, "1650", Some("RPM")),
            ],
        );
        s.push(gpu_label, gpu, cells);
    }

    if p.vram {
        let first = PreviewCell::with_unit("4.9", "GiB", text);
        let clk = PreviewCell::with_unit("1324", "MHz", text);
        if p.gpu_mem_clock && !p.gpu_mem_temp {
            for (lbl, cell) in [("VRAM", first.clone()), ("", clk.clone())] {
                s.grid.push(PreviewGridRow {
                    label: SharedString::new_static(lbl),
                    label_color: vram,
                    col2: Some(cell),
                    col3: None,
                });
            }
            s.horiz.push(PreviewHorizontalSegment {
                label: SharedString::new_static("VRAM"),
                label_color: vram,
                cells: vec![first, clk],
            });
        } else {
            let cells = opt_cells(
                text,
                &[
                    (true, "4.9", Some("GiB")),
                    (p.gpu_mem_temp, "60°C", None),
                    (p.gpu_mem_clock, "1324", Some("MHz")),
                ],
            );
            s.push("VRAM", vram, cells);
        }
    }

    if p.effective_cpu_stats() {
        let cells = opt_cells(
            text,
            &[
                (true, "15%", None),
                (p.cpu_temp, "57°C", None),
                (p.cpu_mhz, "5400", Some("MHz")),
                (p.cpu_power, "83.0", Some("W")),
            ],
        );
        s.push(cpu_label, cpu, cells);
        if p.core_load {
            s.grid.push(PreviewGridRow {
                label: SharedString::new_static("CPU0/1"),
                label_color: cpu,
                col2: Some(PreviewCell::plain("24%", text)),
                col3: Some(PreviewCell::plain("18%", text)),
            });
            s.horiz.push(PreviewHorizontalSegment {
                label: SharedString::new_static("CORES"),
                label_color: cpu,
                cells: vec![PreviewCell::plain("24% 18%", text)],
            });
        }
    }

    if p.ram {
        s.push(
            "RAM",
            ram,
            vec![PreviewCell::with_unit("10.5", "GiB", text)],
        );
    }

    if p.fps || p.frametime || (!is_rtss && p.present_mode) {
        let mut cells = Vec::new();
        if p.fps {
            cells.push(PreviewCell::with_unit(fps_num.clone(), "FPS", fps_color));
        }
        if p.frametime {
            cells.push(PreviewCell::with_unit(ms_num.clone(), "ms", text));
        }
        if !is_rtss && p.present_mode {
            cells.push(PreviewCell::plain("Mailbox", text));
        }
        s.push(
            if p.fps_use_label {
                "FPS"
            } else if is_rtss {
                "D3D12"
            } else {
                "VULKAN"
            },
            engine,
            cells,
        );
    }

    push_fps_lows(&mut s, p, sim_fps, engine, text);

    let extras = build_preview_extras(is_rtss, p, text, gpu, battery, accent);

    let (minimal_fps_only, minimal_fps_frametime) =
        (p.is_minimal_fps_only(), p.is_minimal_fps_frametime());
    let show_frametime_graph = p.frame_timing && !minimal_fps_only && !minimal_fps_frametime;
    let is_empty = !minimal_fps_only
        && !minimal_fps_frametime
        && s.grid.is_empty()
        && s.horiz.is_empty()
        && extras.is_empty()
        && !show_frametime_graph;

    CachedPreview {
        bg_color,
        text_color: text,
        engine_color: engine,
        frametime_color,
        grid_rows: s.grid,
        horizontal_segments: s.horiz,
        extras,
        minimal_fps_only,
        minimal_fps_frametime,
        is_empty,
        fps_only_value: fps_num,
        fps_only_color: fps_color,
        frametime_value: ms_num,
        show_frametime_graph,
        show_histogram: p.histogram,
        frametime_minmax,
        horizontal: p.orientation == HudOrientation::Horizontal,
        position: p.position,
        round_corners: p.round_corners,
        hud_compact: p.hud_compact,
        hud_no_margin: p.hud_no_margin,
        font_scale: p.font_scale.clamp(0.68, 1.55),
        alpha: p.alpha.clamp(0.1, 1.0),
        no_display: p.no_display,
        metal_alignment: metal.alignment,
    }
}
