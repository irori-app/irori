//! A shared layout for the editor, private cube and game injection.
use crate::hud::{
    hardware_linux::{
        LinuxHudEnv, cached_linux_hud_env_effective, default_gpu_short_label, default_gpu_vendor,
    },
    mangohud_conf::{ConfRenderContext, resolve_effective_colors},
};
use irori_core::{HudColorPalette, HudOrientation, MangoHudProfile as Profile, ThemeHudColors};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct Cell {
    pub id: u8,
    pub field: &'static str,
    pub sample: String,
    pub unit: &'static str,
    pub color: String,
    metric: Value,
}
pub struct Row {
    pub id: u8,
    pub label: String,
    pub color: String,
    pub cells: Vec<Cell>,
}
/// IDs are persisted. Never renumber existing entries.
pub fn metric_group(id: u8) -> u8 {
    match id {
        16..=21 => 0,
        22..=24 => 4,
        25..=28 => 1,
        29 => 5,
        30 | 31 => 2,
        _ => 3,
    }
}
fn order(p: &Profile) -> Vec<u8> {
    let mut ids = Vec::new();
    for &id in &p.next_order {
        if (16..=36).contains(&id) && !ids.contains(&id) {
            ids.push(id)
        }
    }
    for g in p.ordered_readings() {
        for id in 16..=36 {
            if metric_group(id) == g && !ids.contains(&id) {
                ids.push(id)
            }
        }
    }
    ids
}
pub fn move_metric(p: &mut Profile, from: u8, to: u8) {
    let mut ids = order(p);
    if let (Some(i), Some(j)) = (
        ids.iter().position(|v| *v == from),
        ids.iter().position(|v| *v == to),
    ) {
        ids.remove(i);
        ids.insert(j, from);
        p.next_order = ids;
    }
}
fn name(custom: &str, detected: &str, fallback: &str) -> String {
    [custom, detected]
        .into_iter()
        .map(|s| irori_core::hud::truncate_hud_label(&irori_core::hud::sanitize_hud_label(s)))
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}
pub fn layout(p: &Profile, env: &LinuxHudEnv, theme: Option<&ThemeHudColors>) -> Vec<Row> {
    let colors = resolve_effective_colors(
        p,
        &ConfRenderContext {
            gpu_vendor: default_gpu_vendor(&p.gpu_selection, &env.gpus),
            cpu_vendor: env.cpu_vendor,
            theme_colors: theme.cloned(),
            ..Default::default()
        },
    )
    .unwrap_or_default();
    let gpu = name(
        &p.gpu_label_override,
        &default_gpu_short_label(&p.gpu_selection, &env.gpus),
        "GPU",
    );
    let cpu = name(&p.cpu_label_override, &env.cpu_label, "CPU");
    let api = if p.fps_use_label { "FPS" } else { "VULKAN" };
    let fps = p.fps_limit.filter(|n| *n > 0).unwrap_or(120);
    let fps_s = fps.to_string();
    let ms = format!("{:.1}", 1000. / fps as f32);
    let specs = [
        (
            16,
            p.effective_gpu_stats(),
            gpu.as_str(),
            "LOAD",
            "gpu_stats",
            "62",
            "%",
        ),
        (17, p.gpu_temp, "GPU °C", "TEMP", "gpu_temp", "58", "°C"),
        (
            18,
            p.gpu_junction_temp,
            "Hotspot",
            "JUNCTION_TEMP",
            "gpu_junction_temp",
            "64",
            "°C Jnc",
        ),
        (
            19,
            p.gpu_core_clock,
            "GPU MHz",
            "CORE_CLOCK",
            "gpu_core_clock",
            "1886",
            "MHz",
        ),
        (20, p.gpu_power, "GPU W", "POWER", "gpu_power", "90", "W"),
        (21, p.gpu_fan, "Fan", "FAN_SPEED", "gpu_fan", "1200", "RPM"),
        (22, p.vram, "VRAM", "VRAM_USED", "vram", "4.9", "GiB"),
        (
            23,
            p.gpu_mem_temp,
            "VRAM °C",
            "VRAM_TEMP",
            "gpu_mem_temp",
            "60",
            "°C",
        ),
        (
            24,
            p.gpu_mem_clock,
            "VRAM MHz",
            "VRAM_CLOCK",
            "gpu_mem_clock",
            "950",
            "MHz",
        ),
        (
            25,
            p.cpu_stats || p.cpu_temp || p.cpu_mhz || p.cpu_power,
            cpu.as_str(),
            "LOAD",
            "cpu_stats",
            "15",
            "%",
        ),
        (26, p.cpu_temp, "CPU °C", "TEMP", "cpu_temp", "57", "°C"),
        (27, p.cpu_mhz, "CPU MHz", "FREQ", "cpu_mhz", "5400", "MHz"),
        (28, p.cpu_power, "CPU W", "POWER", "cpu_power", "83", "W"),
        (29, p.ram, "RAM", "USED", "ram", "10.5", "GiB"),
        (30, p.fps, api, "FPS", "fps", fps_s.as_str(), "FPS"),
        (
            31,
            p.frametime,
            "Frametime",
            "FRAMETIME",
            "frametime",
            ms.as_str(),
            "ms",
        ),
        (
            32,
            p.resolution,
            "Resolution",
            "RESOLUTION",
            "resolution",
            "1920×1080",
            "",
        ),
        (33, p.wine, "Wine", "WINE_VERSION", "wine", "Proton", ""),
        (34, p.gamemode, "GameMode", "GAMEMODE", "gamemode", "ON", ""),
        (35, p.hdr, "HDR", "HDR", "hdr", "ON", ""),
        (
            36, p.winesync, "WineSync", "WINESYNC", "winesync", "fsync", "",
        ),
    ];
    let mut rows: Vec<Row> = Vec::new();
    let ids = if p.ungrouped {
        order(p)
    } else {
        p.ordered_readings()
            .into_iter()
            .flat_map(|g| (16..=36).filter(move |id| metric_group(*id) == g))
            .collect()
    };
    for id in ids {
        let (_, enabled, label, key, field, sample, unit) = specs[usize::from(id - 16)];
        if !enabled {
            continue;
        }
        let group = metric_group(id);
        let metric = match group {
            0 | 4 => json!(["GPU", 0, key]),
            1 => json!(["CPU", key]),
            5 => json!(["RAM", key]),
            _ => json!(key),
        };
        let color = match group {
            0 => &colors.gpu_color,
            1 => &colors.cpu_color,
            4 => &colors.vram_color,
            5 => &colors.ram_color,
            _ => &colors.engine_color,
        };
        let value = p
            .value_colors
            .get(field)
            .filter(|_| p.palette == HudColorPalette::Custom)
            .map(|s| irori_core::hud::sanitize_hex6(s, &colors.text_color))
            .unwrap_or_else(|| colors.text_color.clone());
        let cell = Cell {
            id,
            field,
            sample: sample.into(),
            unit,
            color: value,
            metric,
        };
        let same = !p.ungrouped && group != 3 && rows.last().is_some_and(|r| r.id == group);
        if same
            && let Some(row) = rows.last_mut()
            && row.cells.len() < 2
        {
            row.cells.push(cell);
            continue;
        }
        rows.push(Row {
            id: if p.ungrouped { id } else { group },
            label: if same { String::new() } else { label.into() },
            color: color.clone(),
            cells: vec![cell],
        });
    }
    rows
}
static DISPLAY: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new((1920 << 32) | 1080);
pub fn set_display_size(width: u32, height: u32) {
    if width > 0 && height > 0 {
        DISPLAY.store(
            (u64::from(width) << 32) | u64::from(height),
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}
pub fn display_size() -> (u32, u32) {
    let size = DISPLAY.load(std::sync::atomic::Ordering::Relaxed);
    ((size >> 32) as u32, size as u32)
}

#[derive(Default)]
pub struct BarPlan {
    pub row_starts: Vec<usize>,
    pub block_starts: Vec<usize>,
    pub overflow: bool,
}

pub fn bar_plan(p: &Profile, rows: &[Row], width: u32) -> BarPlan {
    let mut plan = BarPlan::default();
    if p.orientation != HudOrientation::Horizontal || rows.is_empty() {
        return plan;
    }
    // Keep a component and its memory together, just like drag and drop.
    let group = |id| match id {
        4 | 5 if !p.ungrouped => id - 4,
        _ => id,
    };
    let mut blocks: Vec<(usize, Vec<f32>)> = Vec::new();
    let em = 16. * p.font_scale.clamp(0.68, 1.55) * 0.62;
    for (i, row) in rows.iter().enumerate() {
        if i == 0 || group(rows[i - 1].id) != group(row.id) {
            blocks.push((i, vec![]));
        }
        let Some((_, cols)) = blocks.last_mut() else {
            continue;
        };
        cols.push(row.label.chars().count() as f32 * em + 12.);
        for cell in &row.cells {
            let chars = cell.sample.chars().count().max(3) + cell.unit.chars().count();
            cols.push((chars + 1) as f32 * em + 12.);
        }
    }
    let available = (width as f32 - if p.hud_no_margin { 8. } else { 28. }).max(1.);
    let mut maxima = Vec::<f32>::new();
    let mut cursor = 0;
    for (idx, (start, block)) in blocks.iter().enumerate() {
        let merge = |offset: usize| {
            let mut widths = maxima.clone();
            widths.resize(widths.len().max(offset + block.len()), 0.);
            for (j, w) in block.iter().enumerate() {
                widths[offset + j] = widths[offset + j].max(*w);
            }
            widths
        };
        let mut candidate = merge(cursor);
        if p.next_auto_wrap && cursor > 0 && candidate.iter().sum::<f32>() > available {
            plan.row_starts.push(*start);
            plan.block_starts.push(idx);
            cursor = 0;
            candidate = merge(0);
        }
        cursor += block.len();
        maxima = candidate;
    }
    plan.overflow = maxima.iter().sum::<f32>() > available;
    plan
}
pub fn preview_config(p: &Profile, cap: Option<u32>) -> String {
    config_with_theme(p, cap, None)
}
pub fn config_with_theme(p: &Profile, cap: Option<u32>, theme: Option<&ThemeHudColors>) -> String {
    let env = cached_linux_hud_env_effective().unwrap_or_default();
    let mut rows = Vec::new();
    let layout = layout(p, &env, theme);
    let plan = bar_plan(p, &layout, display_size().0);
    for row in layout {
        let mut cells = vec![json!({"text":row.label,"color":row.color})];
        for cell in row.cells {
            let mut item = json!({"value":cell.metric,"color":cell.color,"align":"right"});
            if !cell.unit.is_empty() {
                item["unit"] = json!(cell.unit);
            }
            if cell.field == "fps" {
                item["precision"] = json!(0);
            }
            cells.push(item);
        }
        rows.push(cells);
    }
    if p.orientation == HudOrientation::Horizontal && !rows.is_empty() {
        let mut lines = vec![Vec::new()];
        for (i, cells) in rows.into_iter().enumerate() {
            if plan.row_starts.contains(&i) {
                lines.push(Vec::new());
            }
            if let Some(line) = lines.last_mut() {
                line.extend(cells);
            }
        }
        rows = lines;
    }
    if p.frame_timing {
        let cols = rows.iter().map(Vec::len).max().unwrap_or(1);
        rows.push(vec![json!({"graph":"FRAMETIMES","colspan":cols})]);
    }
    let padding = if p.hud_compact { 0 } else { 2 };
    let margin = if p.hud_no_margin { 0 } else { 10 };
    json!({"options":{"fps_limit":cap.unwrap_or(0),"no_display":p.no_display||rows.is_empty(),"output":"inject","font_size":(16.*p.font_scale.clamp(0.68,1.55)) as u32},"windows":[{"position":[margin,margin],"background":p.background_alpha>0.,"table":{"padding":padding,"row_gap":-2,"col_gap":12,"rows":rows}}]}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auto_wrap_preserves_group_boundaries_and_manual_bars_do_not_wrap() {
        let mut p = Profile {
            orientation: HudOrientation::Horizontal,
            gpu_stats: true,
            gpu_temp: true,
            vram: true,
            cpu_stats: true,
            ram: true,
            fps: true,
            frametime: true,
            frame_timing: true,
            ungrouped: false,
            ..Default::default()
        };
        let rows = layout(&p, &LinuxHudEnv::default(), None);
        let manual = bar_plan(&p, &rows, 350);
        assert!(manual.overflow);
        assert!(manual.row_starts.is_empty());
        let config: Value = serde_json::from_str(&preview_config(&p, None)).unwrap();
        let table = config["windows"][0]["table"]["rows"].as_array().unwrap();
        assert_eq!(table.len(), 2);
        assert_eq!(table[1][0]["colspan"], table[0].as_array().unwrap().len());
        p.next_auto_wrap = true;
        let narrow = bar_plan(&p, &rows, 350);
        assert!(!narrow.row_starts.is_empty());
        assert!(
            narrow
                .row_starts
                .iter()
                .all(|i| !matches!(rows[*i].id, 4 | 5))
        );
        assert!(bar_plan(&p, &rows, 8192).row_starts.is_empty());
    }
    #[test]
    fn next_groups_and_individual_readings_roundtrip() {
        let mut p = Profile {
            gpu_stats: true,
            gpu_junction_temp: true,
            gpu_mem_temp: true,
            gpu_temp: false,
            vram: true,
            fps: true,
            frametime: true,
            fps_use_label: false,
            frame_timing: true,
            ungrouped: false,
            ..Default::default()
        };
        let env = LinuxHudEnv::default();
        let rows = layout(&p, &env, None);
        assert!(
            rows.iter()
                .any(|r| r.cells.iter().map(|c| c.id).eq([16, 18]))
        );
        assert!(
            rows.iter()
                .any(|r| r.cells.iter().map(|c| c.id).eq([22, 23]))
        );
        assert!(
            rows.iter()
                .any(|r| r.label == "VULKAN" && r.cells.iter().map(|c| c.id).eq([30, 31]))
        );
        let doc: Value = serde_json::from_str(&preview_config(&p, None)).unwrap();
        let out = doc["windows"][0]["table"]["rows"].as_array().unwrap();
        assert_eq!(out.last().unwrap()[0]["colspan"], 3);
        p.ungrouped = true;
        move_metric(&mut p, 18, 16);
        assert_eq!(layout(&p, &env, None)[0].id, 18);
        p.ungrouped = false;
        assert_eq!(layout(&p, &env, None)[0].cells[0].id, 16);
        let mut p: Profile = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        p.ungrouped = true;
        assert_eq!(layout(&p, &env, None)[0].id, 18);
    }
}
