//! In-game editors reuse the desktop catalog and the existing per-game write path.
mod engines;
use super::rows::{DrawerRowSpec as Spec, RowAccessory};
use super::{DrawerItem, DrawerRow, OverlayDrawerView};
pub(super) use engines::{Engine, apply_grade, grades, quality};
use gpui_kit::{App, Context, SharedString, assets::IconName as I};
use irori_settings_schema::{
    CustomPresetSnapshot, HudBackend, HudColorPalette as Palette, HudPreset, MangoHudProfile,
};
use irori_ui::i18n::t;
use irori_ui_dialogs::perf::{
    PerfSnapshot,
    hud_metrics::{BAND_SPECS, Metric, MetricGate, supported_metric},
    perf_domain::{mark_custom_preset, step_font_scale, step_slice},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Page {
    Metrics,
    Band(usize),
    Appearance,
    Advanced,
}
impl Page {
    pub(super) fn title(self) -> SharedString {
        match self {
            Self::Metrics => t("settings.hud.color.group_metrics"),
            Self::Band(ix) => t(BAND_SPECS
                .get(ix)
                .map_or("settings.hud.color.group_metrics", |b| b.0)),
            Self::Appearance => t("bigpicture.dock.appearance"),
            Self::Advanced => t("settings.section.advanced"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Control {
    Open(Page),
    Size,
    Compact,
    Colors,
    Dynamic,
    Low,
    High,
    Defaults,
    Sensor(Metric),
    Generation(Engine),
}

impl Control {
    pub(super) fn item(self) -> DrawerItem {
        DrawerItem::plain(DrawerRow::Studio(self))
    }
}

use Control::*;

const PALETTES: [Palette; 4] = [
    Palette::MangoHudDefault,
    Palette::SyncIroriTheme,
    Palette::Monochrome,
    Palette::Custom,
];
fn palette_label(p: Palette) -> SharedString {
    t(match p {
        Palette::MangoHudDefault => "settings.hud.palette.mangohud_default",
        Palette::SyncIroriTheme => "settings.hud.palette.sync_irori_theme",
        Palette::Monochrome => "settings.hud.palette.monochrome",
        Palette::Custom => "settings.hud.palette.custom",
    })
}

fn locked(m: Metric, p: &MangoHudProfile) -> bool {
    match m {
        Metric::GpuStats => p.gpu_stats_locked(),
        Metric::CpuStats => p.cpu_stats_locked(),
        _ => false,
    }
}

impl OverlayDrawerView {
    fn sensors(
        &self,
        band: Option<usize>,
        snap: &PerfSnapshot,
        cx: &App,
    ) -> impl Iterator<Item = Metric> {
        let rtss = HudBackend::current() == HudBackend::Rtss;
        let next = cfg!(target_os = "linux")
            && self
                .game_settings
                .game_hud
                .use_next
                .unwrap_or_else(|| irori_ui::models(cx).settings.read(cx).app.hud.use_next)
            && !snap.gamescope.is_enabled();
        let gamescope = snap.gamescope.is_enabled();
        BAND_SPECS
            .iter()
            .enumerate()
            .filter(move |(i, _)| band.is_none_or(|b| b == *i))
            .flat_map(move |(_, b)| b.3.iter().chain(b.4.iter().filter(move |_| gamescope)))
            .copied()
            .filter(move |m| {
                supported_metric(*m, next)
                    && !(rtss && matches!(m.gate(), MetricGate::Wine | MetricGate::MangoHudOnly))
            })
    }

    pub(super) fn metric_count(&self, band: Option<usize>, snap: &PerfSnapshot, cx: &App) -> usize {
        self.sensors(band, snap, cx)
            .filter(|m| m.get(&snap.hud_profile) || locked(*m, &snap.hud_profile))
            .count()
    }

    pub(super) fn studio_items(&self, page: Page, cx: &App) -> Vec<DrawerItem> {
        let snap = self.perf_snapshot(cx);
        match page {
            Page::Advanced => self.engine_items(),
            Page::Metrics => (0..BAND_SPECS.len())
                .map(|i| Open(Page::Band(i)).item())
                .collect(),
            Page::Band(i) => self
                .sensors(Some(i), &snap, cx)
                .map(|m| Sensor(m).item())
                .collect(),
            Page::Appearance => {
                let mut rows = vec![
                    DrawerItem::plain(DrawerRow::PerfHudOrientation),
                    Colors.item(),
                ];
                if cfg!(target_os = "linux") {
                    rows.extend([Compact.item(), Dynamic.item()]);
                    if snap.hud_profile.fps_color_change {
                        rows.extend([Low.item(), High.item()]);
                    }
                }
                rows.push(Defaults.item());
                rows
            }
        }
    }

    pub(super) fn studio_spec(&self, key: Control, cx: &App) -> Spec {
        let snap = self.perf_snapshot(cx);
        let p = &snap.hud_profile;
        let id = format!("ov-studio-{key:?}");
        match key {
            Open(page) => {
                let summary = match page {
                    Page::Metrics => Some(self.metric_count(None, &snap, cx).to_string().into()),
                    Page::Band(ix) => Some(
                        format!(
                            "{}/{}",
                            self.metric_count(Some(ix), &snap, cx),
                            self.sensors(Some(ix), &snap, cx).count()
                        )
                        .into(),
                    ),
                    Page::Appearance => Some(palette_label(p.palette)),
                    Page::Advanced => self.engine_name().map(SharedString::new_static),
                };
                let icon = match page {
                    Page::Appearance => I::Palette,
                    Page::Advanced => I::SlidersHorizontal,
                    _ => I::ChartColumn,
                };
                Spec::chevron(id, icon, page.title(), summary)
            }
            Size => Spec::stepper(
                id,
                I::SlidersHorizontal,
                t("bigpicture.perf.font_size"),
                format!("{:.0}%", p.font_scale * 100.).into(),
            ),
            Compact => Spec::toggle(
                id,
                I::Layers,
                t("settings.hud.hud_compact.label"),
                p.hud_compact,
            ),
            Colors => Spec::stepper(
                id,
                I::Palette,
                t("settings.hud.palette.label"),
                palette_label(p.palette),
            ),
            Dynamic => Spec::toggle(
                id,
                I::Gauge,
                t("settings.hud.fps_color_change.label"),
                p.fps_color_change,
            ),
            Low | High => {
                let (label, val) = if key == Low {
                    ("FPS ≤", p.fps_color_low)
                } else {
                    ("FPS >", p.fps_color_high)
                };
                Spec::stepper(
                    id,
                    I::Gauge,
                    SharedString::new_static(label),
                    val.to_string().into(),
                )
            }
            Defaults => Spec::plain(id, I::Palette, t("settings.hud.color.reset_all")),
            Sensor(m) => {
                let mut spec = Spec::toggle(id, I::ChartColumn, t(m.id_and_key().1), m.get(p));
                if locked(m, p) {
                    spec.accessory = RowAccessory::Badge(t("bigpicture.perf.active_now"));
                }
                spec
            }
            Generation(e) => self.engine_spec(e),
        }
    }

    pub(super) fn edit_studio(
        &mut self,
        key: Control,
        step: isize,
        snap: &PerfSnapshot,
        cx: &mut Context<Self>,
    ) {
        match key {
            Open(_) => return,
            Generation(engine) => return self.edit_engine(engine, step, cx),
            Sensor(m) if locked(m, &snap.hud_profile) => return,
            _ if !snap.hud_enabled => return,
            _ => {}
        }
        self.mutate_drawer_hud(
            None,
            false,
            move |p| match key {
                Size => p.font_scale = step_font_scale(p.font_scale, step),
                Compact => {
                    p.hud_compact = !p.hud_compact;
                    p.mark_custom();
                }
                Colors => p.palette = step_slice(&PALETTES, p.palette, step),
                Dynamic => p.fps_color_change = !p.fps_color_change,
                Low | High => {
                    let (low, high) = p.effective_fps_color_thresholds();
                    let shift = |n: u32| n.saturating_add_signed(step as i32 * 5);
                    if key == Low {
                        p.set_fps_color_thresholds(shift(low).min(high - 1), high);
                    } else {
                        p.set_fps_color_thresholds(low, shift(high));
                    }
                }
                Defaults => {
                    let defaults = MangoHudProfile::default();
                    p.palette = defaults.palette;
                    p.custom_colors = defaults.custom_colors;
                    p.value_colors.clear();
                    p.fps_color_change = defaults.fps_color_change;
                    p.fps_color_low = defaults.fps_color_low;
                    p.fps_color_high = defaults.fps_color_high;
                }
                Sensor(m) => {
                    m.set(p, !m.get(p));
                    mark_custom_preset(p);
                }
                _ => {}
            },
            cx,
        )
    }

    pub(super) fn sensor_tip(&self, m: Metric, cx: &App) -> SharedString {
        let p = self.perf_snapshot(cx).hud_profile;
        t(match m {
            Metric::GpuStats if locked(m, &p) => "settings.hud.metric.gpu_stats_locked",
            Metric::CpuStats if locked(m, &p) => "settings.hud.metric.cpu_stats_locked",
            _ => m.help_key(),
        })
    }
}

// The global custom slots update asynchronously. Keep the drawer's latest
// edits visible during rapid input, including across orientation switches.
#[derive(Default, Clone)]
pub(super) struct EditedSlots {
    vertical: Option<CustomPresetSnapshot>,
    horizontal: Option<CustomPresetSnapshot>,
}

impl EditedSlots {
    pub(super) fn remember(&mut self, p: &MangoHudProfile) {
        match p.preset {
            HudPreset::Custom => self.vertical = p.saved_custom.clone(),
            HudPreset::CustomHorizontal => self.horizontal = p.saved_custom_horizontal.clone(),
            _ => {}
        }
    }

    pub(super) fn apply(&self, p: &mut MangoHudProfile) {
        if let Some(s) = &self.vertical {
            if p.preset == HudPreset::Custom {
                p.restore_custom_snapshot(s);
            }
            p.saved_custom = Some(s.clone());
        }
        if let Some(s) = &self.horizontal {
            if p.preset == HudPreset::CustomHorizontal {
                p.restore_custom_snapshot(s);
            }
            p.saved_custom_horizontal = Some(s.clone());
        }
    }
}
