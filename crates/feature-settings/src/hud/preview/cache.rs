//! Precomputed preview rows, colors, and cycle display for [`HudPreview`].

use gpui_kit::{Hsla, SharedString, rgb};
use irori_core::hud::{sanitize_hex6, sanitize_hud_label, truncate_hud_label};
use irori_core::{
    HardwareVendor, HudBackend, HudOrientation, HudPosition, HudPreset, MangoHudProfile,
    MetalHudAlignment, MetalHudSettings, ThemeHudColors,
};
use irori_runtime::hud::hardware_linux::{
    LinuxHudEnv, default_gpu_short_label, default_gpu_vendor,
};
use irori_runtime::hud::mangohud_conf::{ConfRenderContext, resolve_effective_colors};
use irori_ui::i18n::t_args;

use super::PreviewLabels;

pub(super) struct PreviewPalette {
    pub(super) bg: Hsla,
    pub(super) text: Hsla,
    pub(super) gpu: Hsla,
    pub(super) cpu: Hsla,
    pub(super) vram: Hsla,
    pub(super) ram: Hsla,
    pub(super) engine: Hsla,
    pub(super) frametime: Hsla,
    pub(super) battery: Hsla,
    pub(super) accent: Hsla,
}

/// One MangoHud metric cell rendered as a bold primary value plus an optional
/// tiny top-aligned superscript unit (`120` + `FPS`, `1886` + `MHz`, `42°C` + `Jnc`).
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

/// One row of MangoHud's 3-column `legacy_layout=false` vertical grid.
pub(super) struct PreviewGridRow {
    pub(super) label: SharedString,
    pub(super) label_color: Hsla,
    pub(super) col2: Option<PreviewCell>,
    pub(super) col3: Option<PreviewCell>,
}

/// One horizontal segment for `HudOrientation::Horizontal`.
pub(super) struct PreviewHorizontalSegment {
    pub(super) label: SharedString,
    pub(super) label_color: Hsla,
    pub(super) cells: Vec<PreviewCell>,
}

pub(super) struct CachedPreview {
    pub(super) palette: PreviewPalette,
    pub(super) grid_rows: Vec<PreviewGridRow>,
    pub(super) horizontal_segments: Vec<PreviewHorizontalSegment>,
    pub(super) extras: Vec<PreviewCell>,
    pub(super) minimal_fps_only: bool,
    /// No metric would be drawn, so the stage shows the empty message.
    pub(super) is_empty: bool,
    pub(super) fps_only_value: SharedString,
    pub(super) fps_only_color: Hsla,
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

pub(super) fn compute_cycle_display(
    profile: &MangoHudProfile,
    inspect_preset: Option<HudPreset>,
    labels: &PreviewLabels,
) -> (SharedString, Option<SharedString>) {
    let cycle = profile.preset_cycle();
    let total = cycle.len().max(1);
    let shown = inspect_preset.unwrap_or(profile.preset);
    let idx = cycle.iter().position(|&p| p == shown).unwrap_or(0);
    let counter = SharedString::from(format!("{}/{total}", idx + 1));
    let inspecting = inspect_preset
        .filter(|&p| p != profile.preset)
        .map(|preset| {
            let num = preset.mangohud_preset_id().to_string();
            let name = labels.preset_name(preset);
            t_args(
                "settings.hud.preview.inspecting",
                &[("num", num.as_str()), ("preset", name.as_ref())],
            )
        });
    (counter, inspecting)
}

pub(super) fn hex_to_hsla(hex: &str, fallback: &str, alpha: f32) -> Hsla {
    let clean = sanitize_hex6(hex, fallback);
    let val = u32::from_str_radix(&clean, 16).unwrap_or(0xFFFFFF);
    let mut color: Hsla = rgb(val).into();
    color.a = alpha.clamp(0.0, 1.0);
    color
}

pub(super) fn resolve_preview_palette(
    profile: &MangoHudProfile,
    gpu_vendor: HardwareVendor,
    cpu_vendor: HardwareVendor,
    theme_colors: &ThemeHudColors,
) -> PreviewPalette {
    let ctx = ConfRenderContext {
        gpu_vendor,
        cpu_vendor,
        theme_colors: Some(theme_colors.clone()),
        ..Default::default()
    };
    let colors = resolve_effective_colors(profile, &ctx).unwrap_or_default();
    let d = ThemeHudColors::default();
    PreviewPalette {
        bg: hex_to_hsla(
            &colors.background_color,
            &d.background_color,
            profile.background_alpha,
        ),
        text: hex_to_hsla(&colors.text_color, &d.text_color, 1.0),
        gpu: hex_to_hsla(&colors.gpu_color, &d.gpu_color, 1.0),
        cpu: hex_to_hsla(&colors.cpu_color, &d.cpu_color, 1.0),
        vram: hex_to_hsla(&colors.vram_color, &d.vram_color, 1.0),
        ram: hex_to_hsla(&colors.ram_color, &d.ram_color, 1.0),
        engine: hex_to_hsla(&colors.engine_color, &d.engine_color, 1.0),
        frametime: hex_to_hsla(&colors.frametime_color, &d.frametime_color, 1.0),
        battery: hex_to_hsla(&colors.battery_color, &d.battery_color, 1.0),
        accent: hex_to_hsla(&colors.accent_color, &d.accent_color, 1.0),
    }
}

pub(super) fn push_wrapped_grid_rows(
    grid_rows: &mut Vec<PreviewGridRow>,
    label: SharedString,
    label_color: Hsla,
    cells: Vec<PreviewCell>,
) {
    let mut iter = cells.into_iter();
    let mut first = true;
    while let Some(c2) = iter.next() {
        let c3 = iter.next();
        grid_rows.push(PreviewGridRow {
            label: if first {
                label.clone()
            } else {
                SharedString::new_static("")
            },
            label_color,
            col2: Some(c2),
            col3: c3,
        });
        first = false;
    }
}

pub(super) fn fps_value_color(
    sim_fps: u32,
    profile: &MangoHudProfile,
    palette: &PreviewPalette,
) -> Hsla {
    if !profile.fps_color_change {
        return palette.text;
    }
    let (low, high) = profile.effective_fps_color_thresholds();
    if sim_fps <= low {
        hex_to_hsla("B22222", "B22222", 1.0)
    } else if sim_fps <= high {
        hex_to_hsla("FDFD09", "FDFD09", 1.0)
    } else {
        hex_to_hsla("39F900", "39F900", 1.0)
    }
}

pub(super) fn build_cache(
    backend: HudBackend,
    profile: &MangoHudProfile,
    metal: &MetalHudSettings,
    env: &LinuxHudEnv,
    theme_colors: &ThemeHudColors,
) -> CachedPreview {
    let is_rtss = backend == HudBackend::Rtss;
    let gpu_vendor = default_gpu_vendor(&profile.gpu_selection, &env.gpus);
    let cpu_vendor = env.cpu_vendor;
    let palette = resolve_preview_palette(profile, gpu_vendor, cpu_vendor, theme_colors);
    let gpu_label: SharedString = {
        let custom = truncate_hud_label(&sanitize_hud_label(&profile.gpu_label_override));
        if !custom.is_empty() {
            custom.into()
        } else {
            let detected = truncate_hud_label(&sanitize_hud_label(&default_gpu_short_label(
                &profile.gpu_selection,
                &env.gpus,
            )));
            if detected.is_empty() {
                SharedString::new_static("GPU")
            } else {
                detected.into()
            }
        }
    };
    let cpu_label: SharedString = {
        let custom = truncate_hud_label(&sanitize_hud_label(&profile.cpu_label_override));
        if !custom.is_empty() {
            custom.into()
        } else {
            let detected = truncate_hud_label(&sanitize_hud_label(&env.cpu_label));
            if detected.is_empty() {
                SharedString::new_static("CPU")
            } else {
                detected.into()
            }
        }
    };

    let sim_fps = profile.fps_limit.filter(|&v| v > 0).unwrap_or(120);
    let sim_ms = 1000.0_f32 / (sim_fps as f32);
    let fps_color = fps_value_color(sim_fps, profile, &palette);
    let fps_num: SharedString = format!("{sim_fps}").into();
    let ms_num: SharedString = format!("{sim_ms:.1}").into();
    let frametime_minmax: SharedString = format!(
        "min: {:.1}ms, max: {:.1}ms",
        (sim_ms * 0.72).max(0.1),
        sim_ms * 1.38
    )
    .into();

    let mut grid_rows = Vec::new();
    let mut horizontal_segments = Vec::new();
    let mut extras = Vec::new();

    // GPU block (2 value columns per row, wrapping extra metrics onto continuation lines).
    if profile.effective_gpu_stats() {
        let mut cells = vec![PreviewCell::plain(
            SharedString::new_static("62%"),
            palette.text,
        )];
        if profile.gpu_temp {
            cells.push(PreviewCell::plain(
                SharedString::new_static("58°C"),
                palette.text,
            ));
        }
        if profile.gpu_junction_temp {
            cells.push(PreviewCell::with_unit(
                SharedString::new_static("64°C"),
                SharedString::new_static("Jnc"),
                palette.text,
            ));
        }
        if profile.gpu_mem_temp && !profile.vram {
            cells.push(PreviewCell::with_unit(
                SharedString::new_static("60°C"),
                SharedString::new_static("Mem"),
                palette.text,
            ));
        }
        if profile.gpu_core_clock {
            cells.push(PreviewCell::with_unit(
                SharedString::new_static("1886"),
                SharedString::new_static("MHz"),
                palette.text,
            ));
        }
        if profile.gpu_mem_clock && !profile.vram {
            cells.push(PreviewCell::with_unit(
                SharedString::new_static("1324"),
                SharedString::new_static("MHz"),
                palette.text,
            ));
        }
        if profile.gpu_power {
            cells.push(PreviewCell::with_unit(
                SharedString::new_static("89.7"),
                SharedString::new_static("W"),
                palette.text,
            ));
        }
        if profile.gpu_fan {
            cells.push(PreviewCell::with_unit(
                SharedString::new_static("1650"),
                SharedString::new_static("RPM"),
                palette.text,
            ));
        }
        let h_cells = cells.clone();
        push_wrapped_grid_rows(&mut grid_rows, gpu_label.clone(), palette.gpu, cells);
        horizontal_segments.push(PreviewHorizontalSegment {
            label: gpu_label,
            label_color: palette.gpu,
            cells: h_cells,
        });
    }

    // VRAM row (`VRAM  4.9 GiB  60°C`, followed by `1324 MHz` when `gpu_mem_clock` is on).
    if profile.vram {
        let mut cells = vec![PreviewCell::with_unit(
            SharedString::new_static("4.9"),
            SharedString::new_static("GiB"),
            palette.text,
        )];
        if profile.gpu_mem_temp {
            cells.push(PreviewCell::plain(
                SharedString::new_static("60°C"),
                palette.text,
            ));
        }
        if profile.gpu_mem_clock {
            // Ensure `gpu_mem_clock` lands on the continuation line below VRAM when temp is absent too.
            if !profile.gpu_mem_temp {
                let first = cells.remove(0);
                grid_rows.push(PreviewGridRow {
                    label: SharedString::new_static("VRAM"),
                    label_color: palette.vram,
                    col2: Some(first.clone()),
                    col3: None,
                });
                let clk = PreviewCell::with_unit(
                    SharedString::new_static("1324"),
                    SharedString::new_static("MHz"),
                    palette.text,
                );
                grid_rows.push(PreviewGridRow {
                    label: SharedString::new_static(""),
                    label_color: palette.vram,
                    col2: Some(clk.clone()),
                    col3: None,
                });
                horizontal_segments.push(PreviewHorizontalSegment {
                    label: SharedString::new_static("VRAM"),
                    label_color: palette.vram,
                    cells: vec![first, clk],
                });
            } else {
                cells.push(PreviewCell::with_unit(
                    SharedString::new_static("1324"),
                    SharedString::new_static("MHz"),
                    palette.text,
                ));
                let h_cells = cells.clone();
                push_wrapped_grid_rows(
                    &mut grid_rows,
                    SharedString::new_static("VRAM"),
                    palette.vram,
                    cells,
                );
                horizontal_segments.push(PreviewHorizontalSegment {
                    label: SharedString::new_static("VRAM"),
                    label_color: palette.vram,
                    cells: h_cells,
                });
            }
        } else {
            let h_cells = cells.clone();
            push_wrapped_grid_rows(
                &mut grid_rows,
                SharedString::new_static("VRAM"),
                palette.vram,
                cells,
            );
            horizontal_segments.push(PreviewHorizontalSegment {
                label: SharedString::new_static("VRAM"),
                label_color: palette.vram,
                cells: h_cells,
            });
        }
    }

    // CPU block (2 value columns per row, wrapping clock/power onto a continuation line).
    if profile.effective_cpu_stats() {
        let mut cells = vec![PreviewCell::plain(
            SharedString::new_static("15%"),
            palette.text,
        )];
        if profile.cpu_temp {
            cells.push(PreviewCell::plain(
                SharedString::new_static("57°C"),
                palette.text,
            ));
        }
        if profile.cpu_mhz {
            cells.push(PreviewCell::with_unit(
                SharedString::new_static("5400"),
                SharedString::new_static("MHz"),
                palette.text,
            ));
        }
        if profile.cpu_power {
            cells.push(PreviewCell::with_unit(
                SharedString::new_static("83.0"),
                SharedString::new_static("W"),
                palette.text,
            ));
        }
        let h_cells = cells.clone();
        push_wrapped_grid_rows(&mut grid_rows, cpu_label.clone(), palette.cpu, cells);
        horizontal_segments.push(PreviewHorizontalSegment {
            label: cpu_label,
            label_color: palette.cpu,
            cells: h_cells,
        });
        if profile.core_load {
            grid_rows.push(PreviewGridRow {
                label: SharedString::new_static("CPU0/1"),
                label_color: palette.cpu,
                col2: Some(PreviewCell::plain(
                    SharedString::new_static("24%"),
                    palette.text,
                )),
                col3: Some(PreviewCell::plain(
                    SharedString::new_static("18%"),
                    palette.text,
                )),
            });
            horizontal_segments.push(PreviewHorizontalSegment {
                label: SharedString::new_static("CORES"),
                label_color: palette.cpu,
                cells: vec![PreviewCell::plain(
                    SharedString::new_static("24% 18%"),
                    palette.text,
                )],
            });
        }
    }

    // RAM row.
    if profile.ram {
        let ram_cell = PreviewCell::with_unit(
            SharedString::new_static("10.5"),
            SharedString::new_static("GiB"),
            palette.text,
        );
        grid_rows.push(PreviewGridRow {
            label: SharedString::new_static("RAM"),
            label_color: palette.ram,
            col2: Some(ram_cell.clone()),
            col3: None,
        });
        horizontal_segments.push(PreviewHorizontalSegment {
            label: SharedString::new_static("RAM"),
            label_color: palette.ram,
            cells: vec![ram_cell],
        });
    }

    // FPS & Frametime block (keeps graphics API name on the left by default with small `FPS` next to numbers).
    if profile.fps || profile.frametime || (!is_rtss && profile.present_mode) {
        let mut cells = Vec::new();
        if profile.fps {
            cells.push(PreviewCell::with_unit(
                fps_num.clone(),
                SharedString::new_static("FPS"),
                fps_color,
            ));
        }
        if profile.frametime {
            cells.push(PreviewCell::with_unit(
                ms_num,
                SharedString::new_static("ms"),
                palette.text,
            ));
        }
        if !is_rtss && profile.present_mode {
            cells.push(PreviewCell::plain(
                SharedString::new_static("Mailbox"),
                palette.text,
            ));
        }
        let row_label = if profile.fps_use_label {
            SharedString::new_static("FPS")
        } else if is_rtss {
            SharedString::new_static("D3D12")
        } else {
            SharedString::new_static("VULKAN")
        };
        let h_cells = cells.clone();
        push_wrapped_grid_rows(&mut grid_rows, row_label.clone(), palette.engine, cells);
        horizontal_segments.push(PreviewHorizontalSegment {
            label: row_label,
            label_color: palette.engine,
            cells: h_cells,
        });
    }

    if profile.fps_avg || profile.fps_1_low || profile.fps_0_1_low {
        let avg_fps = ((sim_fps as f32) * 0.94).round().max(1.0) as u32;
        let low_1_fps = ((sim_fps as f32) * 0.78).round().max(1.0) as u32;
        let low_0_1_fps = ((sim_fps as f32) * 0.64).round().max(1.0) as u32;
        let mut h_cells = Vec::new();
        if profile.fps_avg {
            let avg_num: SharedString = format!("{avg_fps}").into();
            grid_rows.push(PreviewGridRow {
                label: SharedString::new_static("AVG"),
                label_color: palette.engine,
                col2: Some(PreviewCell::with_unit(
                    avg_num,
                    SharedString::new_static("FPS"),
                    palette.text,
                )),
                col3: None,
            });
            h_cells.push(PreviewCell::with_unit(
                format!("AVG {avg_fps}"),
                SharedString::new_static("FPS"),
                palette.text,
            ));
        }
        if profile.fps_1_low {
            let low_num: SharedString = format!("{low_1_fps}").into();
            grid_rows.push(PreviewGridRow {
                label: SharedString::new_static("1%"),
                label_color: palette.engine,
                col2: Some(PreviewCell::with_unit(
                    low_num,
                    SharedString::new_static("FPS"),
                    palette.text,
                )),
                col3: None,
            });
            h_cells.push(PreviewCell::with_unit(
                format!("1% {low_1_fps}"),
                SharedString::new_static("FPS"),
                palette.text,
            ));
        }
        if profile.fps_0_1_low {
            let low_num: SharedString = format!("{low_0_1_fps}").into();
            grid_rows.push(PreviewGridRow {
                label: SharedString::new_static("0.1%"),
                label_color: palette.engine,
                col2: Some(PreviewCell::with_unit(
                    low_num,
                    SharedString::new_static("FPS"),
                    palette.text,
                )),
                col3: None,
            });
            h_cells.push(PreviewCell::with_unit(
                format!("0.1% {low_0_1_fps}"),
                SharedString::new_static("FPS"),
                palette.text,
            ));
        }
        horizontal_segments.push(PreviewHorizontalSegment {
            label: SharedString::new_static(""),
            label_color: palette.engine,
            cells: h_cells,
        });
    }

    if profile.resolution {
        extras.push(PreviewCell::plain(
            SharedString::new_static("2560x1440"),
            palette.text,
        ));
    }
    if profile.refresh_rate {
        extras.push(PreviewCell::plain(
            SharedString::new_static("144Hz"),
            palette.text,
        ));
    }
    if !is_rtss && profile.wine {
        extras.push(PreviewCell::plain(
            SharedString::new_static("Proton 9.0"),
            palette.accent,
        ));
    }
    if !is_rtss && profile.winesync {
        extras.push(PreviewCell::plain(
            SharedString::new_static("NTSYNC"),
            palette.accent,
        ));
    }
    if !is_rtss && profile.fsr {
        extras.push(PreviewCell::plain(
            SharedString::new_static("FSR ON"),
            palette.gpu,
        ));
    }
    if profile.hdr {
        extras.push(PreviewCell::plain(
            SharedString::new_static("HDR ON"),
            palette.accent,
        ));
    }
    if !is_rtss && profile.gamemode {
        extras.push(PreviewCell::plain(
            SharedString::new_static("GAMEMODE ON"),
            palette.gpu,
        ));
    }
    if profile.throttling_status {
        extras.push(PreviewCell::plain(
            SharedString::new_static("THR: NO"),
            palette.text,
        ));
    }
    if profile.device_battery {
        extras.push(PreviewCell::plain(
            SharedString::new_static("BAT 82% · 18.4W"),
            palette.battery,
        ));
    }
    if profile.gamepad_battery {
        extras.push(PreviewCell::plain(
            SharedString::new_static("PAD 85%"),
            palette.battery,
        ));
    }

    let minimal_fps_only = profile.is_minimal_fps_only();
    let show_frametime_graph = profile.frame_timing && !minimal_fps_only;
    let is_empty = !minimal_fps_only
        && grid_rows.is_empty()
        && horizontal_segments.is_empty()
        && extras.is_empty()
        && !show_frametime_graph;

    CachedPreview {
        palette,
        grid_rows,
        horizontal_segments,
        extras,
        minimal_fps_only,
        is_empty,
        fps_only_value: fps_num,
        fps_only_color: fps_color,
        show_frametime_graph,
        show_histogram: profile.histogram,
        frametime_minmax,
        horizontal: profile.orientation == HudOrientation::Horizontal,
        position: profile.position,
        round_corners: profile.round_corners,
        hud_compact: profile.hud_compact,
        hud_no_margin: profile.hud_no_margin,
        font_scale: profile.font_scale.clamp(0.68, 1.55),
        alpha: profile.alpha.clamp(0.1, 1.0),
        no_display: profile.no_display,
        metal_alignment: metal.alignment,
    }
}
