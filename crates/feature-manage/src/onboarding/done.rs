//! Persistent segmented stepper and Step 3 ("All Set") summary view for
//! first-run onboarding.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::settings::same_folder;
use irori_core::util::format_bytes;
use irori_ui::i18n::{LANGUAGES, t};
use irori_ui::models;
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};

use super::{OnboardingStep, OnboardingView, STEPS, hub, language_index};

impl OnboardingView {
    pub(super) fn render_stepper(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let hover_wash = irori_ui::surface::hover_wash(cx);
        let (primary, primary_fg, success, secondary, muted_bg, fg, muted) = (
            theme.primary,
            theme.primary_foreground,
            theme.success,
            theme.secondary,
            theme.muted,
            theme.foreground,
            theme.muted_foreground,
        );
        let success_fg = legible(success, &[secondary], ICON_CONTRAST, cx);

        h_flex()
            .flex_1()
            .min_w_0()
            .max_w(rems(27.))
            .items_center()
            .p_0p5()
            .gap_0p5()
            .rounded_full()
            .bg(secondary)
            .border_1()
            .border_color(hairline)
            .children(STEPS.iter().enumerate().map(|(i, s)| {
                let done = i < self.ix;
                let active = i == self.ix;
                let label = match s {
                    OnboardingStep::Sources => t("manage.onboarding.steps.sources"),
                    OnboardingStep::InstallFolder => t("manage.onboarding.steps.folder"),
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
                        .text_color(if active { primary_fg } else { muted })
                        .child((i + 1).to_string())
                        .into_any_element()
                };
                h_flex()
                    .id(("onboarding-step", i))
                    .debug_selector(move || format!("onboarding-step-{i}"))
                    .flex_1()
                    .w_0()
                    .min_w_0()
                    .items_center()
                    .justify_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .border_color(if active {
                        primary.opacity(0.50)
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .when(active, |d| d.bg(primary.opacity(0.16)))
                    .when(!active, |d| d.hover(move |s| s.bg(hover_wash)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to_step(i, cx)))
                    .child(
                        div()
                            .size(rems(1.15))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .flex_shrink_0()
                            .when(active, |d| d.bg(primary))
                            .when(done, |d| {
                                d.bg(success.opacity(0.16))
                                    .border_1()
                                    .border_color(success.opacity(0.40))
                            })
                            .when(!done && !active, |d| {
                                d.bg(muted_bg).border_1().border_color(hairline)
                            })
                            .child(badge),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_xs()
                            .truncate()
                            .text_color(if active || done { fg } else { muted })
                            .when(active, |d| d.font_semibold())
                            .child(label),
                    )
            }))
            .into_any_element()
    }

    pub(super) fn render_done(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let hover_wash = irori_ui::surface::hover_wash(cx);
        let (fg, muted, secondary, secondary_hover, primary, success, info, radius) = (
            theme.foreground,
            theme.muted_foreground,
            theme.secondary,
            theme.secondary_hover,
            theme.primary,
            theme.success,
            theme.info,
            theme.radius,
        );
        let success_fg = legible(success, &[secondary], ICON_CONTRAST, cx);
        let primary_icon_fg = legible(primary, &[secondary], ICON_CONTRAST, cx);
        let info_icon_fg = legible(info, &[secondary], ICON_CONTRAST, cx);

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
            let value_color = if dim_value { muted } else { fg };
            let edit_color = legible(muted, &[secondary], TEXT_CONTRAST, cx);
            v_flex()
                .id(id)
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
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .child(div().text_xs().text_color(edit_color).child(label)),
                )
                .child(
                    div()
                        .text_xs()
                        .when(!dim_value, |d| d.font_semibold())
                        .text_color(value_color)
                        .truncate()
                        .child(value),
                )
        };

        let inset_bg = theme
            .muted
            .opacity(if theme.mode.is_dark() { 0.45 } else { 0.60 });
        let action_card = |id: &'static str,
                           icon: IconName,
                           halo_tone: gpui_kit::Hsla,
                           icon_fg: gpui_kit::Hsla,
                           title: SharedString,
                           desc: SharedString| {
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
                .border_color(hairline)
                .bg(inset_bg)
                .cursor_pointer()
                .hover(move |s| s.bg(secondary_hover).border_color(primary.opacity(0.45)))
                .child(
                    div()
                        .size(rems(2.1))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(halo_tone.opacity(0.14))
                        .border_1()
                        .border_color(halo_tone.opacity(0.32))
                        .child(Icon::new(icon).small().text_color(icon_fg)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(div().text_sm().font_semibold().truncate().child(title))
                        .child(div().text_xs().text_color(muted).truncate().child(desc)),
                )
                .child(
                    Icon::new(IconName::ChevronRight)
                        .small()
                        .flex_shrink_0()
                        .text_color(muted),
                )
        };

        v_flex()
            .gap_4()
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size(rems(2.25))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(success.opacity(0.14))
                            .border_1()
                            .border_color(success.opacity(0.34))
                            .child(Icon::new(IconName::Check).small().text_color(success_fg)),
                    )
                    .child(
                        div()
                            .text_xl()
                            .font_bold()
                            .child(t("manage.onboarding.done.title")),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .overflow_hidden()
                    .rounded(radius)
                    .border_1()
                    .border_color(hairline)
                    .bg(inset_bg)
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
                    .child(irori_ui::surface::hairline_vertical(cx))
                    .child(summary_cell(
                        "onboarding-summary-language",
                        t("manage.onboarding.done.summary_language"),
                        lang_name.into(),
                        false,
                        None,
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        action_card(
                            "onboarding-take-tour",
                            IconName::Compass,
                            primary,
                            primary_icon_fg,
                            t("manage.onboarding.done.take_tour"),
                            t("manage.onboarding.done.take_tour_desc"),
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
                            info,
                            info_icon_fg,
                            t("manage.onboarding.done.getting_started"),
                            t("manage.onboarding.done.getting_started_desc"),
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
