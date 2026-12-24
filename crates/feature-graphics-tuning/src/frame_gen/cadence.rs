//! Active engine summary card and reactive frame cadence wireframe (`Real`,
//! `Generated`, and `Adaptive` bars; 0% idle CPU) for [`FrameGenPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::{Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, div, rems,
};
use irori_core::{AfmfSettings, LsfgSettings};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, HeroStatusCard, Pill, PillTone};
use irori_ui::i18n::{t, t_args};

use irori_ui::settings_widgets::group_panel;

use super::hero::{method_display_name, method_logo};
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
        if method == Method::Off {
            let mut card = HeroStatusCard::new(IconName::Power, t("settings.framegen.method.none"));
            card.tone = PillTone::Neutral;
            card.subtitle = Some(
                self.ready_engines_summary()
                    .unwrap_or_else(|| t("settings.framegen.status.none_ready")),
            );
            return card.into_any_element();
        }

        let c = UiColors::of(cx);
        let logo = method_logo(method, rems(2.5)).unwrap_or_else(|| div().into_any_element());
        let ready = self.method_ready(method).unwrap_or(true);
        let version_pill = self
            .graphics()
            .and_then(|g| match method {
                Method::LsfgVk => g.lsfg.as_ref()?.version.as_deref(),
                Method::Mako => g.mako_version.as_deref(),
                Method::Afmf => g.afmf_version.as_deref(),
                Method::Off | Method::SmoothMotion => None,
            })
            .map(|v| Pill::neutral(format!("v{v}").into()));
        let summary_pill = Self::active_summary(method, lsfg, afmf, smooth_queue).map(|text| {
            if ready {
                Pill::tonal(text, PillTone::Primary)
            } else {
                Pill::neutral(text)
            }
        });
        let modified = Self::method_is_modified(method, lsfg, afmf, smooth_queue);
        let highlight_card = modified
            && irori_ui::models(cx)
                .settings
                .read(cx)
                .app
                .ui
                .highlight_changed_settings;
        let reset_btn = modified.then(|| {
            let mut btn = CapsuleBtn::ghost("fg-reset-method", t("settings.framegen.reset"));
            btn.size = Size::XSmall;
            btn.icon = Some(IconName::RotateCcw);
            btn.on_click = Some(Box::new(cx.listener(move |this, _, _, cx| {
                this.reset_current_method(method, cx);
            })));
            btn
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

        let legend = h_flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .text_xs()
            .text_color(c.muted)
            .child(Self::legend_item(
                c.fg.opacity(0.88),
                false,
                t("settings.framegen.cadence.real"),
            ))
            .child(Self::legend_item(
                c.primary.opacity(0.78),
                false,
                t("settings.framegen.cadence.generated"),
            ))
            .when(adaptive_max > 0, |row| {
                row.child(Self::legend_item(
                    c.primary.opacity(0.85),
                    true,
                    t("settings.framegen.cadence.adaptive"),
                ))
            });

        group_panel(cx)
            .debug_selector(|| "framegen-summary-card".into())
            .when(highlight_card, |d| {
                d.bg(c.warning.opacity(0.08))
                    .border_color(c.warning.opacity(0.55))
            })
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
                                            .children(version_pill)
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
                            .child(Self::render_cadence_wireframe(fixed_mult, adaptive_max, cx))
                            .children(reset_btn),
                    ),
            )
            .into_any_element()
    }

    fn ready_engines_summary(&self) -> Option<SharedString> {
        let g = self.graphics()?;
        let ready: Vec<&str> = [
            (g.lsfg_blocker().is_none(), "LSFG-VK"),
            (g.mako.is_some(), "MAKO"),
            (self.has_amd_gpu() && g.afmf, "AFMF"),
            (
                self.has_nvidia_gpu() && g.smooth_motion_blocker().is_none(),
                "Smooth Motion",
            ),
        ]
        .into_iter()
        .filter_map(|(ok, name)| ok.then_some(name))
        .collect();
        if ready.is_empty() {
            return None;
        }
        let joined = ready.join(", ");
        Some(t_args(
            "settings.framegen.status.ready_summary",
            &[("engines", joined.as_str())],
        ))
    }

    fn cadence_bar(h: gpui_kit::Rems, color: Hsla, outlined: bool) -> gpui_kit::Div {
        let base = div().w(rems(0.45)).h(h).rounded_sm();
        if outlined {
            base.border_1().border_color(color)
        } else {
            base.bg(color)
        }
    }

    fn legend_item(color: Hsla, outlined: bool, label: SharedString) -> AnyElement {
        h_flex()
            .items_center()
            .gap_1p5()
            .child(Self::cadence_bar(rems(0.7), color, outlined))
            .child(label)
            .into_any_element()
    }

    fn render_cadence_wireframe(fixed_mult: usize, adaptive_max: usize, cx: &App) -> AnyElement {
        let c = UiColors::of(cx);
        let (real_bg, gen_bg, adapt_bd) = (
            c.fg.opacity(0.88),
            c.primary.opacity(0.75),
            c.primary.opacity(0.85),
        );
        let mut row = h_flex().items_end().h(rems(1.75)).gap(rems(0.18));
        for real_idx in 0..4 {
            row = row.child(Self::cadence_bar(rems(1.75), real_bg, false));
            if real_idx == 3 {
                break;
            }
            if adaptive_max > 0 {
                for g in 0..adaptive_max.saturating_sub(1) {
                    let (col, outlined) = if g == 0 {
                        (gen_bg, false)
                    } else {
                        (adapt_bd, true)
                    };
                    row = row.child(Self::cadence_bar(rems(1.25), col, outlined));
                }
            } else {
                for _ in 0..fixed_mult.saturating_sub(1).min(4) {
                    row = row.child(Self::cadence_bar(rems(1.25), gen_bg, false));
                }
            }
            row = row.child(div().w(rems(0.35)));
        }
        row.into_any_element()
    }
}
