//! Persistent segmented stepper and Step 3 ("All Set") summary view for
//! first-run onboarding.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::settings::same_folder;
use irori_core::util::format_bytes;
use irori_ui::i18n::{LANGUAGES, t};
use irori_ui::models;
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::{OnboardingStep, OnboardingView, hub, icon_badge, inset_bg, language_index};

impl OnboardingView {
    pub(super) fn render_stepper(
        &self,
        compact: bool,
        tiny: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let (primary_fg, hover_wash) = (
            cx.theme().primary_foreground,
            irori_ui::surface::hover_wash(cx),
        );
        let success_fg = legible(c.success, &[c.secondary], ICON_CONTRAST, cx);
        let steps = self.steps();
        let max_width = if irori_ui::theme::is_irori_night(cx) {
            rems(steps.len() as f32 * 10.7)
        } else if steps.len() > 3 {
            rems(35.)
        } else {
            rems(27.)
        };

        h_flex()
            .flex_1()
            .min_w_0()
            .max_w(max_width)
            .items_center()
            .p_0p5()
            .gap_0p5()
            .rounded_full()
            .when(irori_ui::theme::is_irori_night(cx), |d| {
                d.rounded(rems(0.75))
            })
            .bg(c.secondary)
            .border_1()
            .border_color(c.hairline)
            .children(steps.iter().enumerate().map(|(i, s)| {
                let (done, active) = (i < self.ix, i == self.ix);
                let label = match s {
                    OnboardingStep::Sources => t("manage.onboarding.steps.sources"),
                    OnboardingStep::InstallFolder => t("manage.onboarding.steps.folder"),
                    OnboardingStep::GoogleDrive => t("manage.onboarding.steps.gdrive"),
                    OnboardingStep::Done => t("manage.onboarding.steps.done"),
                };
                let badge: AnyElement = if done {
                    Icon::new(IconName::Check)
                        .xsmall()
                        .text_color(success_fg)
                        .into_any_element()
                } else {
                    div()
                        .text_xs()
                        .font_bold()
                        .text_color(if active { primary_fg } else { c.muted })
                        .child((i + 1).to_string())
                        .into_any_element()
                };
                h_flex()
                    .id(("onboarding-step", i))
                    .debug_selector(move || format!("onboarding-step-{i}"))
                    .aria_label(label.clone())
                    .when_else(
                        compact && !active,
                        |d| d.flex_shrink_0().w(rems(if tiny { 1.6 } else { 2.3 })),
                        |d| d.flex_1().w_0(),
                    )
                    .min_w_0()
                    .items_center()
                    .justify_center()
                    .gap_1p5()
                    .when_else(compact, |d| d.px_0(), |d| d.px_2p5())
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .border_color(if active {
                        c.primary.opacity(0.50)
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .when(active, |d| d.bg(c.primary.opacity(0.16)))
                    .when(active && irori_ui::theme::is_irori_night(cx), |d| {
                        d.rounded(rems(0.52)).border_b_2().border_color(c.primary)
                    })
                    .when(!active, |d| d.hover(move |s| s.bg(hover_wash)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to_step(i, cx)))
                    .child(
                        h_flex()
                            .size(rems(1.15))
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .flex_shrink_0()
                            .when(active, |d| d.bg(c.primary))
                            .when(done, |d| {
                                d.bg(c.success.opacity(0.16))
                                    .border_1()
                                    .border_color(c.success.opacity(0.40))
                            })
                            .when(!done && !active, |d| {
                                d.bg(c.muted_bg).border_1().border_color(c.hairline)
                            })
                            .child(badge),
                    )
                    .when(!compact || (active && !tiny), |d| {
                        d.child(
                            div()
                                .min_w_0()
                                .text_xs()
                                .truncate()
                                .text_color(if active || done { c.fg } else { c.muted })
                                .when(active, |d| d.font_semibold())
                                .child(label),
                        )
                    })
            }))
            .into_any_element()
    }

    fn render_summary_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let (radius, bg, hover_wash) = (
            cx.theme().radius,
            inset_bg(cx),
            irori_ui::surface::hover_wash(cx),
        );
        let edit_color = legible(c.muted, &[c.secondary], TEXT_CONTRAST, cx);

        let connected = self.connected_source_labels();
        let has_sources = !connected.is_empty();
        let sources_value: SharedString = if has_sources {
            connected.join(", ").into()
        } else {
            t("manage.onboarding.done.summary_none")
        };
        let folder_value = self
            .drives
            .iter()
            .find(|d| same_folder(&self.install_path, &d.path))
            .and_then(|d| d.free.map(|f| format!("{} ({})", d.path, format_bytes(f))))
            .unwrap_or_else(|| self.install_path.clone());
        let lang_code = models(cx).settings.read(cx).app.ui_language.clone();
        let lang_name = LANGUAGES[language_index(&lang_code)].native_name;

        let summary_cell = |id: &'static str,
                            label: SharedString,
                            value: SharedString,
                            dim_value: bool,
                            step_ix: Option<usize>,
                            cx: &mut Context<Self>| {
            v_flex()
                .id(id)
                .debug_selector(move || id.into())
                .flex_1()
                .min_w(rems(10.))
                .gap_1()
                .px_3p5()
                .py_3()
                .when_some(step_ix, |col, ix| {
                    col.cursor_pointer()
                        .hover(move |s| s.bg(hover_wash))
                        .on_click(cx.listener(move |this, _, _, cx| this.go_to_step(ix, cx)))
                })
                .child(div().text_xs().text_color(edit_color).child(label))
                .child(
                    div()
                        .text_xs()
                        .when(!dim_value, |d| d.font_semibold())
                        .text_color(if dim_value { c.muted } else { c.fg })
                        .truncate()
                        .child(value),
                )
        };

        h_flex()
            .w_full()
            .overflow_hidden()
            .rounded(radius)
            .border_1()
            .border_color(c.hairline)
            .bg(bg)
            .child(summary_cell(
                "onboarding-summary-sources",
                t("manage.onboarding.done.summary_sources"),
                sources_value,
                !has_sources,
                Some(0),
                cx,
            ))
            .child(irori_ui::surface::hairline_vertical(cx))
            .child(summary_cell(
                "onboarding-summary-folder",
                t("manage.onboarding.done.summary_folder"),
                folder_value.into(),
                false,
                Some(1),
                cx,
            ))
            .when(self.gdrive_oauth_configured, |row| {
                let (gdrive_val, gdrive_dim) = self.gdrive_summary_value();
                row.child(irori_ui::surface::hairline_vertical(cx))
                    .child(summary_cell(
                        "onboarding-summary-gdrive",
                        t("manage.onboarding.done.summary_gdrive"),
                        gdrive_val,
                        gdrive_dim,
                        Some(2),
                        cx,
                    ))
            })
            .child(irori_ui::surface::hairline_vertical(cx))
            .child(summary_cell(
                "onboarding-summary-language",
                t("manage.onboarding.done.summary_language"),
                lang_name.into(),
                false,
                None,
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn render_done(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let (secondary_hover, radius, bg) =
            (cx.theme().secondary_hover, cx.theme().radius, inset_bg(cx));

        let action_card = |id: &'static str,
                           icon: IconName,
                           tone: gpui_kit::Hsla,
                           title: SharedString,
                           desc: SharedString,
                           cx: &App| {
            h_flex()
                .id(id)
                .debug_selector(move || id.into())
                .flex_1()
                .min_w(rems(14.))
                .items_center()
                .gap_3()
                .p_3p5()
                .rounded(radius)
                .border_1()
                .border_color(c.hairline)
                .bg(bg)
                .cursor_pointer()
                .hover(move |s| s.bg(secondary_hover).border_color(c.primary.opacity(0.45)))
                .child(icon_badge(
                    Icon::new(icon).small(),
                    rems(2.1),
                    Some(tone),
                    c.secondary,
                    cx,
                ))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(div().text_sm().font_semibold().truncate().child(title))
                        .child(div().text_xs().text_color(c.muted).truncate().child(desc)),
                )
                .child(
                    Icon::new(IconName::ChevronRight)
                        .small()
                        .flex_shrink_0()
                        .text_color(c.muted),
                )
        };

        v_flex()
            .gap_4()
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(icon_badge(
                        Icon::new(IconName::Check).small(),
                        rems(2.25),
                        Some(c.success),
                        c.secondary,
                        cx,
                    ))
                    .child(
                        div()
                            .text_xl()
                            .font_bold()
                            .child(t("manage.onboarding.done.title")),
                    ),
            )
            .child(self.render_summary_bar(cx))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        action_card(
                            "onboarding-take-tour",
                            IconName::Compass,
                            c.primary,
                            t("manage.onboarding.done.take_tour"),
                            t("manage.onboarding.done.take_tour_desc"),
                            cx,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.finish(cx);
                            irori_ui::tour::start(window, cx);
                        })),
                    )
                    .child(
                        action_card(
                            "onboarding-getting-started",
                            IconName::Sparkles,
                            c.info,
                            t("manage.onboarding.done.getting_started"),
                            t("manage.onboarding.done.getting_started_desc"),
                            cx,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.finish(cx);
                            hub::open_getting_started(window, cx);
                        })),
                    ),
            )
            .into_any_element()
    }
}
