//! Shared performance previews and quick choices. Sample data lives only in each view.
mod choices;
mod hud_stage;
mod readiness;
pub use readiness::Readiness;

pub use choices::{QuickChoice, edit_text_color, text_color};
pub use hud_stage::render_hud_preview_stage;

use crate::Colors;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, Styled as _, StyledImage as _, Window, div, linear_color_stop, linear_gradient,
    rems,
};
use irori_core::GameId;
use irori_ui::{components::art_img, i18n::t};
use irori_ui_dialogs::perf::{
    PerfSnapshot,
    frame_preview::{FramePreview, rendered_frame},
};

pub const SAMPLE_RATES: [u32; 5] = [30, 45, 60, 90, 120];
pub const LSFG_MODELS: [&str; 3] = [
    "",
    irori_settings_schema::LSFG_MODEL_4_0,
    irori_settings_schema::LSFG_MODEL_3_1,
];

pub fn lsfg_model_label(raw: &str) -> SharedString {
    match raw {
        irori_settings_schema::LSFG_MODEL_4_0 => SharedString::new_static("LSFG 4.0"),
        irori_settings_schema::LSFG_MODEL_3_1 => SharedString::new_static("LSFG 3.1"),
        _ => t("bigpicture.perf.auto"),
    }
}

pub fn display_hz(window: &Window, cx: &App) -> Option<u32> {
    window
        .refresh_interval(cx)
        .filter(|period| !period.is_zero())
        .map(|period| period.as_secs_f64().recip().round() as u32)
        .filter(|&hz| hz > 0)
}

/// Backdrop shared by the full studio and compact in-game cards.
pub fn scene(id: Option<&GameId>, c: Colors, radius: f32, cx: &mut App) -> Div {
    let art = id
        .and_then(|id| {
            irori_ui::models(cx)
                .library
                .read(cx)
                .snapshot
                .get(id)
                .cloned()
        })
        .and_then(|game| game.hero_art().and_then(|url| art_img(url, 640, false, cx)));
    div()
        .absolute()
        .inset_0()
        .rounded(rems(radius))
        .size_full()
        .bg(linear_gradient(
            135.,
            linear_color_stop(c.background.blend(c.blue.opacity(0.35)), 0.),
            linear_color_stop(c.background.blend(c.primary.opacity(0.48)), 1.),
        ))
        .when_some(art, |d, img| {
            d.child(
                img.size_full()
                    .rounded(rems(radius))
                    .object_fit(ObjectFit::Cover),
            )
        })
}

/// The launch profile is the source of the simulation, never a stream of measured FPS.
pub fn cadence_preview(snap: &PerfSnapshot, base: u32, hz: Option<u32>, c: Colors) -> AnyElement {
    // With generation disabled the diagram is opt-in. Use a hypothetical
    // fixed 4× example without changing the saved engine or multiplier.
    let example;
    let lsfg = if snap.lsfg.enabled || snap.afmf.enabled || snap.smooth_motion {
        &snap.lsfg
    } else {
        example = irori_settings_schema::LsfgSettings {
            enabled: true,
            multiplier: 4,
            ..Default::default()
        };
        &example
    };
    let FramePreview {
        output,
        adaptive,
        multiplier,
    } = FramePreview::new(lsfg, &snap.afmf, snap.smooth_motion, base, hz);
    let level = if adaptive { "≤" } else { "" };
    let theoretical = base.saturating_mul(multiplier);
    let mut title = t("bigpicture.perf.preview").to_string();
    if multiplier > 1 {
        title.push_str(&format!(" · {level}{multiplier}×"));
        if theoretical > output {
            title.push_str(&format!(" ({theoretical} FPS)"));
        }
    }
    if let Some(rate) = hz {
        title.push_str(&format!(" · {rate} Hz"));
    }
    let actual = c.blue;
    let extra = c.primary;
    let rate = |n: String, color| {
        h_flex()
            .items_baseline()
            .gap_1()
            .text_color(color)
            .child(div().text_size(rems(1.65)).font_bold().child(n))
            .child(div().text_size(rems(0.8125)).font_semibold().child("FPS"))
    };
    let legend = |label, ink| {
        h_flex()
            .gap_1p5()
            .child(div().size(rems(0.55)).rounded_full().bg(ink))
            .child(
                div()
                    .text_size(rems(0.8125))
                    .font_semibold()
                    .child(t(label)),
            )
    };
    v_flex()
        .debug_selector(|| "bp-frame-sample".into())
        .flex_shrink_0()
        .w_full()
        .min_w_0()
        .gap_2()
        .p_3()
        .rounded(rems(0.8))
        .bg(c.background.opacity(0.92))
        .child(
            div()
                .text_size(rems(0.8125))
                .text_color(c.muted_foreground)
                .child(title),
        )
        .child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .items_center()
                .child(rate(base.to_string(), actual))
                .child(div().text_color(c.muted_foreground).text_lg().child("→"))
                .child(rate(
                    format!("{level}{output}"),
                    if output > base { extra } else { actual },
                )),
        )
        .child(
            h_flex()
                .w_full()
                .gap_1()
                .items_center()
                .children((0..24).map(|i| {
                    let native = rendered_frame(i, base, output);
                    div()
                        .flex_1()
                        .rounded(rems(0.15))
                        .h(rems(if native { 1.55 } else { 1.0 }))
                        .bg(if native { actual } else { extra })
                })),
        )
        .child(
            h_flex()
                .gap_4()
                .flex_wrap()
                .child(legend("bigpicture.perf.native_frames", actual))
                .when(output > base, |d| {
                    d.child(legend("bigpicture.perf.generated_frames", extra))
                }),
        )
        .into_any_element()
}

pub fn frame_stage(
    id: Option<&GameId>,
    snap: &PerfSnapshot,
    base: u32,
    hz: Option<u32>,
    c: Colors,
    cx: &mut App,
) -> AnyElement {
    div()
        .relative()
        .flex_shrink_0()
        .w_full()
        .overflow_hidden()
        .rounded(rems(0.9))
        .child(scene(id, c, 0.9, cx))
        .child(
            div()
                .relative()
                .w_full()
                .p_3()
                .pt(rems(if id.is_some() { 4.5 } else { 0.75 }))
                .child(cadence_preview(snap, base, hz, c)),
        )
        .into_any_element()
}
