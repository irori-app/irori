//! Only expose options supported by the active engine. Presets never touch the FPS cap.
use super::{Control::Generation, DrawerItem, I, OverlayDrawerView, Spec};
use gpui_kit::{Context, SharedString};
use irori_settings_schema::{LSFG_MODEL_4_0, LsfgSettings};
use irori_ui::i18n::t;
use irori_ui_dialogs::perf::{
    MakoQuality as Grade,
    perf_domain::{
        AFMF_MIN_FPS, AFMF_SEARCH, FrameGenMethod as Method, active_frame_gen_method, step_slice,
        step_str_slice,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Engine {
    Quality,
    Max,
    MatchHz,
    AutoCap,
    Recovery,
    Scale,
    Factor,
    Sharpness,
    SuperSample,
    Gpu,
    Fp16,
    Hdr,
    Space,
    Transfer,
    Present,
    Preserve,
    Mailbox,
    Search,
    Pacing,
    MinFps,
    Protect,
    Async,
    Governor,
}
use Engine::*;

pub(in super::super) fn grades() -> [SharedString; 3] {
    [
        t("settings.framegen.afmf.mode_quality"),
        t("settings.framegen.mako.mode_balanced"),
        t("settings.framegen.afmf.mode_performance"),
    ]
}
const LEVELS: [Grade; 3] = [Grade::Quality, Grade::Balanced, Grade::Performance];

fn lsfg_level(f: &LsfgSettings) -> Option<Grade> {
    let boost = f.performance_mode && f.normalized_lsfg_model() != LSFG_MODEL_4_0;
    match f.flow_scale {
        100 if !boost => Some(Grade::Quality),
        75 if !boost => Some(Grade::Balanced),
        50 if boost || f.normalized_lsfg_model() == LSFG_MODEL_4_0 => Some(Grade::Performance),
        _ => None,
    }
}

pub(in super::super) fn quality(view: &OverlayDrawerView) -> Option<usize> {
    let gs = &view.game_settings;
    let level = match view.engine_method() {
        Method::LsfgVk => lsfg_level(&gs.lsfg)?,
        Method::Mako => Grade::from_settings(&gs.lsfg),
        _ => return None,
    };
    LEVELS.iter().position(|g| *g == level)
}

fn transfers(f: &LsfgSettings) -> &'static [&'static str] {
    match f.normalized_color_space() {
        "scrgb" => &["linear", "scrgbnl"],
        "hdr10" => &["pq", "hlg", "linear"],
        "dcip3" => &["dcip3", "linear"],
        _ => &["", "linear"],
    }
}

impl OverlayDrawerView {
    pub(in super::super) fn engine_method(&self) -> Method {
        let gs = &self.game_settings;
        active_frame_gen_method(&gs.lsfg, &gs.afmf, gs.smooth_motion)
    }

    pub(in super::super) fn engine_name(&self) -> Option<&'static str> {
        self.engine_method().brand_name()
    }

    pub(super) fn engine_items(&self) -> Vec<DrawerItem> {
        let f = &self.game_settings.lsfg;
        let mut controls = vec![];
        match self.engine_method() {
            Method::LsfgVk => controls.extend([Space, Transfer, Present, Preserve]),
            Method::Mako => {
                if f.adaptive_mode {
                    controls.extend([Max, MatchHz, AutoCap]);
                }
                controls.extend([Recovery, Scale]);
                if !f.scaling_method.is_empty() {
                    if f.scaling_method != "native" {
                        controls.push(Factor)
                    }
                    controls.push(Sharpness);
                    if f.scaling_method != "native" {
                        controls.push(SuperSample)
                    }
                }
                controls.extend([Hdr, Fp16, Preserve, Mailbox]);
                if self.sample.adapters.len() > 1 || !f.target_gpu.is_empty() {
                    controls.push(Gpu)
                }
            }
            Method::Afmf => controls.extend([Search, Pacing, MinFps, Protect, Async, Governor]),
            _ => {}
        }
        controls.into_iter().map(|e| Generation(e).item()).collect()
    }

    pub(super) fn engine_spec(&self, e: Engine) -> Spec {
        let f = &self.game_settings.lsfg;
        let a = &self.game_settings.afmf;
        let id = format!("ov-fg-{e:?}");
        let toggle = |key, v| Spec::toggle(id.clone(), I::Gauge, t(key), v);
        let choice =
            |key, v: SharedString| Spec::stepper(id.clone(), I::SlidersHorizontal, t(key), v);
        match e {
            Quality => choice(
                "settings.framegen.mako.quality_mode",
                quality(self)
                    .and_then(|i| grades().get(i).cloned())
                    .unwrap_or_else(|| t("settings.hud.preset.custom")),
            ),
            Max => choice(
                "settings.framegen.mako.max_multiplier",
                format!("{}×", f.adaptive_max_multiplier.clamp(2, 5)).into(),
            ),
            MatchHz => toggle(
                "settings.framegen.mako.match_refresh",
                f.adaptive_target_refresh_rate,
            ),
            AutoCap => toggle(
                "settings.framegen.mako.steady_base_cap",
                f.adaptive_auto_base_fps_cap,
            ),
            Recovery => toggle(
                "settings.framegen.mako.dynamic_recovery",
                f.dynamic_cadence_recovery,
            ),
            Scale => choice(
                "settings.framegen.mako.spatial_scaling",
                match f.scaling_method.as_str() {
                    "native" => t("bigpicture.perf.native_frames"),
                    "mako" => "MAKO".into(),
                    "ls1" => "LS1".into(),
                    "ls1-performance" => "LS1 Perf".into(),
                    _ => t("bigpicture.perf.inactive"),
                },
            ),
            Factor => choice(
                "settings.framegen.mako.scaling_factor",
                format!("{}%", f.scaling_factor).into(),
            ),
            Sharpness => choice(
                "settings.framegen.mako.sharpness",
                format!("{}%", f.scaling_sharpness).into(),
            ),
            SuperSample => toggle(
                "settings.framegen.mako.supersampling",
                f.scaling_supersampling,
            ),
            Gpu => choice(
                "settings.framegen.mako.target_gpu",
                if f.target_gpu.is_empty() {
                    t("bigpicture.perf.auto")
                } else {
                    self.sample
                        .adapters
                        .iter()
                        .find(|(slot, _)| *slot == f.target_gpu)
                        .map_or_else(|| f.target_gpu.clone(), |(_, name)| name.clone())
                        .into()
                },
            ),
            Fp16 => toggle("settings.framegen.mako.fp16", f.fp16_acceleration),
            Hdr => choice(
                "settings.framegen.mako.hdr_quality",
                t(match f.hdr_quality.as_str() {
                    "quality" => "settings.framegen.afmf.mode_quality",
                    "balanced" => "settings.framegen.mako.mode_balanced",
                    _ => "settings.framegen.afmf.mode_performance",
                }),
            ),
            Space => choice(
                "settings.framegen.lsfg.color_space",
                match f.normalized_color_space() {
                    "scrgb" => "scRGB",
                    "hdr10" => "HDR10",
                    "dcip3" => "DCI-P3",
                    _ => "sRGB",
                }
                .into(),
            ),
            Transfer => choice(
                "settings.framegen.lsfg.transfer_function",
                match f.normalized_transfer_function() {
                    "pq" => "PQ".into(),
                    "hlg" => "HLG".into(),
                    "dcip3" => "Gamma 2.6".into(),
                    "scrgbnl" => "scRGB-nl".into(),
                    "linear" => t("settings.framegen.lsfg.transfer_linear"),
                    _ => t("settings.framegen.lsfg.transfer_nonlinear"),
                },
            ),
            Present => toggle(
                "settings.framegen.lsfg.override_present",
                f.override_present_mode,
            ),
            Preserve => toggle(
                "settings.framegen.lsfg.preserve_swapchain",
                f.preserve_swapchain_image_count,
            ),
            Mailbox => toggle(
                "settings.framegen.mako.mailbox_compat",
                f.mailbox_presentation_compat,
            ),
            Search => choice(
                "settings.framegen.afmf.search_mode",
                t(match a.search_mode.as_str() {
                    "high" => "settings.framegen.afmf.search_high",
                    "standard" => "settings.framegen.afmf.search_standard",
                    _ => "bigpicture.perf.auto",
                }),
            ),
            Pacing => toggle("settings.framegen.afmf.frame_pacing", a.frame_pacing),
            MinFps => choice(
                "settings.framegen.afmf.min_fps",
                if a.min_fps == 0 {
                    t("bigpicture.perf.auto")
                } else {
                    format!("{} FPS", a.min_fps).into()
                },
            ),
            Protect => toggle("settings.framegen.afmf.hud_detect", a.hud_detect),
            Async => toggle("settings.framegen.afmf.async_compute", a.async_compute),
            Governor => toggle("settings.framegen.afmf.gpu_governor", a.gpu_governor),
        }
    }

    pub(super) fn edit_engine(&mut self, e: Engine, step: isize, cx: &mut Context<Self>) {
        let method = self.engine_method();
        let selected = quality(self).and_then(|i| LEVELS.get(i).copied());
        let gpu = (e == Gpu).then(|| {
            let slots: Vec<_> = std::iter::once("")
                .chain(self.sample.adapters.iter().map(|(s, _)| s.as_str()))
                .collect();
            step_str_slice(&slots, &self.game_settings.lsfg.target_gpu, step).to_owned()
        });
        self.mutate_drawer_game_perf(
            false,
            move |gs| {
                let f = &mut gs.lsfg;
                let a = &mut gs.afmf;
                match e {
                    Quality => {
                        let next = step_slice(&LEVELS, selected.unwrap_or(Grade::Quality), step);
                        apply_grade(method, next, f)
                    }
                    Max => {
                        f.adaptive_max_multiplier =
                            step_slice(&[2, 3, 4, 5], f.adaptive_max_multiplier, step)
                    }
                    MatchHz => f.adaptive_target_refresh_rate = !f.adaptive_target_refresh_rate,
                    AutoCap => f.adaptive_auto_base_fps_cap = !f.adaptive_auto_base_fps_cap,
                    Recovery => {
                        f.dynamic_cadence_recovery = !f.dynamic_cadence_recovery;
                        if f.dynamic_cadence_recovery {
                            f.gpu_headroom_percent = 0;
                        }
                    }
                    Scale => {
                        f.scaling_method = step_str_slice(
                            &["", "mako", "ls1", "ls1-performance", "native"],
                            &f.scaling_method,
                            step,
                        )
                        .into()
                    }
                    Factor => {
                        f.scaling_factor =
                            (f.scaling_factor as isize + step * 5).clamp(100, 200) as u16
                    }
                    Sharpness => {
                        f.scaling_sharpness =
                            (f.scaling_sharpness as isize + step * 5).clamp(0, 100) as u8
                    }
                    SuperSample => f.scaling_supersampling = !f.scaling_supersampling,
                    Gpu => {
                        if let Some(slot) = gpu {
                            f.target_gpu = slot
                        }
                    }
                    Fp16 => f.fp16_acceleration = !f.fp16_acceleration,
                    Hdr => {
                        f.hdr_quality =
                            step_str_slice(&["quality", "balanced", ""], &f.hdr_quality, step)
                                .into()
                    }
                    Space => {
                        let next = step_str_slice(
                            &["", "scrgb", "hdr10", "dcip3"],
                            f.normalized_color_space(),
                            step,
                        );
                        f.color_space = next.into();
                        f.transfer_function =
                            LsfgSettings::default_transfer_for_color_space(next).into();
                    }
                    Transfer => {
                        f.transfer_function =
                            step_str_slice(transfers(f), f.normalized_transfer_function(), step)
                                .into()
                    }
                    Present => f.override_present_mode = !f.override_present_mode,
                    Preserve => {
                        f.preserve_swapchain_image_count = !f.preserve_swapchain_image_count
                    }
                    Mailbox => f.mailbox_presentation_compat = !f.mailbox_presentation_compat,
                    Search => {
                        a.search_mode = step_str_slice(&AFMF_SEARCH, &a.search_mode, step).into()
                    }
                    Pacing => a.frame_pacing = !a.frame_pacing,
                    MinFps => a.min_fps = step_slice(&AFMF_MIN_FPS, a.min_fps, step),
                    Protect => a.hud_detect = !a.hud_detect,
                    Async => a.async_compute = !a.async_compute,
                    Governor => a.gpu_governor = !a.gpu_governor,
                }
            },
            cx,
        )
    }
}

pub(in super::super) fn apply_grade(method: Method, next: Grade, f: &mut LsfgSettings) {
    if method == Method::Mako {
        next.apply(f)
    } else if method == Method::LsfgVk {
        f.flow_scale = match next {
            Grade::Quality => 100,
            Grade::Balanced => 75,
            _ => 50,
        };
        if f.normalized_lsfg_model() != LSFG_MODEL_4_0 {
            f.performance_mode = next == Grade::Performance;
        }
    }
}
