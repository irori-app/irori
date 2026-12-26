//! Reflect the wrapper actually requested, including retained render dimensions
//! when the filter is switched off, and the backend's automatic FPS selection.
use super::{FormTarget, SettingsForm, aspect_tag, parse_dim, upscale_short_label};
use crate::form::render::capsule_btn;
use crate::widgets::{group_panel, muted};
use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    ClipboardItem, Context, Div, InteractiveElement as _, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, rems,
};
use irori_core::{GameSettings, GamescopeSettings};
use irori_runtime::frame_limit::{self, FrameLimit, LimitContext, Limiter};
use irori_services::displays::Display;
use irori_ui::{
    backend,
    components::{CapsuleBtnVariant, art_img_cover},
    i18n::t,
    theme::UiColors,
};
use std::sync::{Arc, LazyLock};

pub(super) fn limit(game: &GameSettings, native: bool) -> Option<FrameLimit> {
    frame_limit::resolve(
        game,
        LimitContext {
            linux: true,
            gamescope: true,
            wine: !native,
            ..Default::default()
        },
    )
}

pub(super) fn command(gs: &GamescopeSettings, limit: Option<FrameLimit>, hud: bool) -> String {
    let mut gs = gs.clone();
    gs.enabled = Some(true);
    gs.fps_limiter = limit
        .filter(|l| l.limiter == Limiter::Gamescope)
        .map(|l| l.fps.to_string())
        .unwrap_or_default();
    gs.enable_limiter =
        !gs.fps_limiter.is_empty() || frame_limit::parse_fps(&gs.fps_limiter_no_focus).is_some();
    let args = irori_runtime::wrappers::gamescope_args(&gs, hud, true);
    format!("gamescope {}", irori_runtime::wrappers::shell_join(&args))
}

pub(super) struct Preview {
    input: (u32, u32),
    output: (u32, u32),
}
impl Preview {
    pub(super) fn new(gs: &GamescopeSettings, display: Option<&Display>) -> Self {
        let native = display
            .and_then(|d| d.current)
            .map(|m| (m.width, m.height))
            .unwrap_or_default();
        let output = (
            parse_dim(&gs.upscale_width).unwrap_or(native.0),
            parse_dim(&gs.upscale_height).unwrap_or(native.1),
        );
        let input = (
            parse_dim(&gs.game_width).unwrap_or(output.0),
            parse_dim(&gs.game_height).unwrap_or(output.1),
        );
        Self { input, output }
    }
    pub(super) fn adjusted_output(&self, scale: bool) -> Option<(u32, u32)> {
        let ((w, h), (ow, oh)) = (self.input, self.output);
        if !scale
            || [w, h, ow, oh].contains(&0)
            || ((w as f64 / h as f64) - (ow as f64 / oh as f64)).abs() <= 0.01
        {
            return None;
        }
        let height = (ow as f64 * h as f64 / w as f64).round() as u32;
        (ow <= 16384 && (1..=16384).contains(&height)).then_some((ow, height))
    }
}
fn resolution((w, h): (u32, u32)) -> SharedString {
    if w > 0 && h > 0 {
        format!("{w} × {h}").into()
    } else {
        t("settings.gamescope.auto_short")
    }
}

impl SettingsForm {
    pub(super) fn pipeline(
        &self,
        gs: &GamescopeSettings,
        preview: Preview,
        display: Option<&Display>,
        command: String,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        static SUNSET: LazyLock<Arc<gpui_kit::Image>> = LazyLock::new(|| {
            Arc::new(gpui_kit::Image::from_bytes(
                gpui_kit::ImageFormat::Svg,
                include_bytes!("../../../../../assets/brand/settings-sunset.svg").to_vec(),
            ))
        });
        let art = match &self.target {
            FormTarget::Game(id) => backend(cx)
                .game(id)
                .and_then(|g| g.hero_art().map(str::to_owned)),
            _ => None,
        };
        let compact = width < 70.;
        let c = UiColors::of(cx);
        let mut screen = |out: bool, label: SharedString, dims: (u32, u32), hint: SharedString| {
            let image = art
                .as_deref()
                .and_then(|url| art_img_cover(url, 240, 135, false, cx))
                .unwrap_or_else(|| gpui_kit::img(SUNSET.clone()));
            let size = if out {
                if compact { 4.6 } else { 6. }
            } else {
                4.1
            };
            let monitor = v_flex()
                .items_center()
                .gap_0p5()
                .flex_shrink_0()
                .child(
                    div()
                        .w(rems(size))
                        .h(rems(size * 0.57))
                        .bg(c.bg)
                        .p_0p5()
                        .rounded_md()
                        .border_1()
                        .border_color(c.muted.opacity(0.6))
                        .overflow_hidden()
                        .child(image.size_full().object_fit(ObjectFit::Cover)),
                )
                .when(out, |d| {
                    d.child(div().rounded_full().w(rems(2.)).h(rems(0.13)).bg(c.muted))
                });
            let ratio = aspect_tag(dims.0, dims.1);
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_center()
                .gap_2()
                .when(compact, |d| d.flex_col())
                .child(monitor)
                .child(
                    v_flex()
                        .min_w_0()
                        .gap_0p5()
                        .id(if out { "gs-output" } else { "gs-game" })
                        .tooltip(move |w, cx| irori_ui::tooltip::plain(ratio.clone(), w, cx))
                        .when(compact, |d| d.items_center())
                        .child(muted(label.to_uppercase(), cx).text_xs().font_semibold())
                        .child(
                            div()
                                .truncate()
                                .font_semibold()
                                .when(compact, |d| d.text_base())
                                .when(!compact, |d| d.text_xl())
                                .child(resolution(dims)),
                        )
                        .child(muted(hint, cx).text_xs().truncate()),
                )
        };
        let input = screen(
            false,
            t("settings.gamescope.stage_game"),
            preview.input,
            if gs.enable_upscaling || preview.input != preview.output {
                t("settings.pair.game_resolution")
            } else {
                t("settings.gamescope.stage_native")
            },
        );
        let output_hint = display
            .map(|d| {
                let name = if d.connector.is_empty() {
                    d.label()
                } else {
                    d.connector.clone()
                };
                d.current
                    .and_then(|m| m.refresh_text())
                    .map(|hz| format!("{name} · {hz} Hz"))
                    .unwrap_or(name)
                    .into()
            })
            .unwrap_or_else(|| t("settings.gamescope.auto_short"));
        let output = screen(
            true,
            t("settings.gamescope.stage_output"),
            preview.output,
            output_hint,
        );
        let method = if gs.enable_upscaling {
            upscale_short_label(&gs.upscale_method).into()
        } else if preview.input != preview.output {
            t("settings.gamescope.no_filter")
        } else {
            t("settings.replay.res_short.native")
        };
        let factor = scale_factor(&preview);
        let bridge = v_flex()
            .w(rems(if compact { 5. } else { 10. }))
            .items_center()
            .text_sm()
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .font_semibold()
                    .text_color(c.warn_fg)
                    .child(Icon::new(IconName::Scaling).small())
                    .child(method),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .child(div().flex_1().h(gpui_kit::px(1.)).bg(c.muted.opacity(0.55)))
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .small()
                            .text_color(c.warn_fg),
                    ),
            )
            .child(muted(factor, cx).text_xs());
        let copy = command.clone();
        let mut button = capsule_btn(
            "gs-copy-cli",
            CapsuleBtnVariant::Ghost,
            Size::Small,
            Some(IconName::Copy),
            Some(t("settings.common.copy")),
            Box::new(move |_, w, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                w.push_notification(Notification::success(t("settings.common.copied")), cx);
            }),
        );
        button.tooltip = Some(t("settings.gamescope.copy_cli_tip"));
        let tip = command.clone();
        group_panel(cx)
            .rounded_xl()
            .bg(c.info.opacity(0.075))
            .border_color(c.info.opacity(0.25))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .px_3()
                    .when(compact, |d| d.py_2())
                    .when(!compact, |d| d.py_5())
                    .gap_2()
                    .child(input)
                    .child(bridge)
                    .child(output),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(c.hairline)
                    .bg(c.bg.opacity(0.28))
                    .child(Icon::new(IconName::Terminal).small())
                    .child(
                        div()
                            .id("gs-command")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(c.muted)
                            .font_family(irori_ui::theme::MONO_FONT_FAMILY)
                            .child(command)
                            .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx)),
                    )
                    .child(button),
            )
    }
}

fn scale_factor(preview: &Preview) -> String {
    if preview.input.0 > 0 && preview.output.0 > 0 {
        let mut n = format!("{:.2}", preview.output.0 as f64 / preview.input.0 as f64);
        if matches!(
            irori_ui::i18n::language().as_str(),
            "pt_BR"
                | "pt"
                | "fr"
                | "es"
                | "de"
                | "it"
                | "nl"
                | "cs"
                | "sv"
                | "tr"
                | "pl"
                | "ru"
                | "uk"
                | "ro"
        ) {
            n = n.replace('.', ",");
        }
        format!("{}×", n.trim_end_matches('0').trim_end_matches(['.', ',']))
    } else {
        t("settings.gamescope.auto_short").to_string()
    }
}
