//! Active engine summary card and reactive frame cadence wireframe (`Real`,
//! `Generated`, and `Adaptive` bars; 0% idle CPU) for [`FrameGenPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, div,
    rems,
};
use irori_core::{AfmfSettings, LsfgSettings};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_strong;

use crate::widgets::{CAPSULE_RADIUS, group_panel, neutral_pill_tag, semantic_pill_tag};

use super::hero::method_display_name;
use super::logos::{afmf_logo, logo_img_sized, lsfg_logo, mako_logo, nvidia_logo};
use super::{FrameGenPanel, Method};

impl FrameGenPanel {
    pub(super) fn render_summary_card(
        &self,
        method: Method,
        lsfg: &LsfgSettings,
        afmf: &AfmfSettings,
        smooth_queue: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (primary, fg, muted_fg, secondary) = (
            theme.primary,
            theme.foreground,
            theme.muted_foreground,
            theme.secondary,
        );

        if method == Method::Off {
            let subtitle: SharedString = self
                .ready_engines_summary()
                .unwrap_or_else(|| t("settings.framegen.status.none_ready"));
            return group_panel(cx)
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_3()
                        .px_4()
                        .py_3p5()
                        .child(
                            div()
                                .size(rems(2.5))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(secondary)
                                .border_1()
                                .border_color(hairline_strong(cx))
                                .text_color(muted_fg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::Power).small()),
                        )
                        .child(
                            v_flex()
                                .min_w_0()
                                .flex_1()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .child(t("settings.framegen.method.none")),
                                )
                                .child(div().text_xs().text_color(muted_fg).child(subtitle)),
                        ),
                )
                .into_any_element();
        }

        let logo: AnyElement = match method {
            Method::Off => div().into_any_element(),
            Method::LsfgVk => logo_img_sized(lsfg_logo(), rems(2.5)).into_any_element(),
            Method::Mako => logo_img_sized(mako_logo(), rems(2.5)).into_any_element(),
            Method::Afmf => logo_img_sized(afmf_logo(), rems(2.5)).into_any_element(),
            Method::SmoothMotion => logo_img_sized(nvidia_logo(), rems(2.5)).into_any_element(),
        };

        let ready = self.method_ready(method).unwrap_or(true);
        let summary_pill = Self::active_summary(method, lsfg, afmf, smooth_queue).map(|text| {
            if ready {
                semantic_pill_tag(text, primary, cx).into_any_element()
            } else {
                neutral_pill_tag(text, cx).into_any_element()
            }
        });
        let reset_btn = Self::method_is_modified(method, lsfg, afmf, smooth_queue).then(|| {
            Button::new("fg-reset-method")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .label(t("settings.framegen.reset"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.reset_current_method(method, cx);
                }))
        });

        let (fixed_mult, adaptive_max) = match method {
            Method::Off => (1usize, 0usize),
            Method::LsfgVk => (lsfg.multiplier.clamp(2, 8) as usize, 0),
            Method::Mako if lsfg.adaptive_mode => {
                (0, lsfg.adaptive_max_multiplier.clamp(2, 5) as usize)
            }
            Method::Mako => (lsfg.multiplier.clamp(2, 5) as usize, 0),
            Method::Afmf | Method::SmoothMotion => (2, 0),
        };
        let show_adaptive = adaptive_max > 0;
        let real_color = fg.opacity(0.88);

        let legend = h_flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .text_xs()
            .text_color(muted_fg)
            .child(Self::legend_item(
                real_color,
                false,
                t("settings.framegen.cadence.real"),
            ))
            .child(Self::legend_item(
                primary.opacity(0.78),
                false,
                t("settings.framegen.cadence.generated"),
            ))
            .when(show_adaptive, |row| {
                row.child(Self::legend_item(
                    primary.opacity(0.85),
                    true,
                    t("settings.framegen.cadence.adaptive"),
                ))
            });

        let wireframe = Self::render_cadence_wireframe(fixed_mult, adaptive_max, cx);

        group_panel(cx)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .py_3p5()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(rems(14.))
                            .items_center()
                            .gap_3()
                            .child(logo)
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_semibold()
                                                    .child(method_display_name(method)),
                                            )
                                            .children(summary_pill),
                                    )
                                    .child(legend),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_3()
                            .child(wireframe)
                            .children(reset_btn),
                    ),
            )
            .into_any_element()
    }

    fn ready_engines_summary(&self) -> Option<SharedString> {
        let g = self.graphics()?;
        let mut ready: Vec<&str> = Vec::new();
        if g.lsfg_blocker().is_none() {
            ready.push("LSFG-VK");
        }
        if g.mako.is_some() {
            ready.push("MAKO");
        }
        if self.has_amd_gpu() && g.afmf {
            ready.push("AFMF");
        }
        if self.has_nvidia_gpu() && g.smooth_motion_blocker().is_none() {
            ready.push("Smooth Motion");
        }
        if ready.is_empty() {
            return None;
        }
        let joined = ready.join(", ");
        Some(t_args(
            "settings.framegen.status.ready_summary",
            &[("engines", joined.as_str())],
        ))
    }

    fn legend_item(color: gpui_kit::Hsla, outlined: bool, label: SharedString) -> AnyElement {
        let swatch = if outlined {
            div()
                .w(rems(0.45))
                .h(rems(0.7))
                .rounded_sm()
                .border_1()
                .border_color(color)
        } else {
            div().w(rems(0.45)).h(rems(0.7)).rounded_sm().bg(color)
        };
        h_flex()
            .items_center()
            .gap_1p5()
            .child(swatch)
            .child(label)
            .into_any_element()
    }

    fn render_cadence_wireframe(fixed_mult: usize, adaptive_max: usize, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let real_bg = theme.foreground.opacity(0.88);
        let gen_bg = theme.primary.opacity(0.75);
        let adapt_border = theme.primary.opacity(0.85);
        let mut row = h_flex().items_end().h(rems(1.75)).gap(rems(0.18));

        for real_idx in 0..4 {
            row = row.child(div().w(rems(0.45)).h(rems(1.75)).rounded_sm().bg(real_bg));
            if real_idx == 3 {
                break;
            }
            if adaptive_max > 0 {
                let gen_slots = adaptive_max.saturating_sub(1);
                for g in 0..gen_slots {
                    if g == 0 {
                        row = row.child(div().w(rems(0.45)).h(rems(1.25)).rounded_sm().bg(gen_bg));
                    } else {
                        row = row.child(
                            div()
                                .w(rems(0.45))
                                .h(rems(1.25))
                                .rounded_sm()
                                .border_1()
                                .border_color(adapt_border),
                        );
                    }
                }
            } else {
                let gen_slots = fixed_mult.saturating_sub(1).min(4);
                for _ in 0..gen_slots {
                    row = row.child(div().w(rems(0.45)).h(rems(1.25)).rounded_sm().bg(gen_bg));
                }
            }
            row = row.child(div().w(rems(0.35)));
        }
        row.into_any_element()
    }
}
