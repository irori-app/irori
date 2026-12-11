//! The pinned 1-row Activity hub header, compact atmospheric hero strip
//! (~9.5 rem), and shared tactile primitives (KPI chips, delta pills, capsule
//! segmented controls) used across Overview, Journeys, Backlog and Memories.

use chrono::Datelike as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, IntoElement, ObjectFit, ParentElement as _, SharedString,
    Styled as _, StyledImage as _, Window, div, linear_color_stop, linear_gradient, px, relative,
    rems,
};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, art_tint, legible};

use super::overview::Streak;
use super::period::Span;
use super::text;
use super::{StatsView, Tab};

/// Height of the compact atmospheric hero strip, in rem.
pub(super) const HERO_REM: f32 = 9.5;

impl StatsView {
    /// Pinned 1-row Hub Header matching `Stores | Deals | News | Recomp | Mods`.
    /// Left: 4 capsule tabs. Right: period span pills, `< Period >` stepper,
    /// and the `Year in review` accent capsule.
    pub(super) fn render_hub_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let tabs = pills(
            "stats-tab",
            [
                (
                    Tab::Overview,
                    IconName::ChartColumn,
                    t("library.stats.tab.overview"),
                ),
                (
                    Tab::Journeys,
                    IconName::Route,
                    t("library.stats.tab.journeys"),
                ),
                (Tab::Backlog, IconName::Flag, t("library.stats.tab.backlog")),
                (
                    Tab::Memories,
                    IconName::Images,
                    t("library.stats.tab.memories"),
                ),
            ]
            .into_iter()
            .map(|(tab, icon, label)| (Some(icon), label, tab == self.tab, tab))
            .collect(),
            cx,
            |this, tab, cx| this.set_tab(tab, cx),
        );
        // Backlog is strictly yearly; Journeys always spans at least a month, so
        // omit Week there without mutating `self.span` for Overview/Memories.
        let spans = match self.tab {
            Tab::Backlog => None,
            Tab::Journeys => {
                let active = if self.span == Span::Week {
                    Span::Month
                } else {
                    self.span
                };
                Some(pills(
                    "stats-span",
                    [Span::Month, Span::Year, Span::All]
                        .into_iter()
                        .map(|span| (None, text::span(span), span == active, span))
                        .collect(),
                    cx,
                    |this, span, cx| this.set_span(span, cx),
                ))
            }
            Tab::Overview | Tab::Memories => Some(pills(
                "stats-span",
                Span::ALL
                    .into_iter()
                    .map(|span| (None, text::span(span), span == self.span, span))
                    .collect(),
                cx,
                |this, span, cx| this.set_span(span, cx),
            )),
        };
        let label = match self.tab {
            Tab::Overview | Tab::Memories => text::period(&self.period()),
            Tab::Journeys => text::period(&super::journeys::shown_period(self.period())),
            Tab::Backlog => self.year().to_string().into(),
        };
        let mono = cx.theme().mono_font_family.clone();
        let stepper = (self.tab == Tab::Backlog || self.span != Span::All).then(|| {
            let (back, forward) = self.can_step(cx);
            h_flex()
                .gap_0p5()
                .items_center()
                .rounded_full()
                .px_1()
                .py_0p5()
                .bg(cx.theme().secondary)
                .border_1()
                .border_color(irori_ui::surface::hairline_color(cx))
                .child(
                    Button::new("stats-previous")
                        .ghost()
                        .xsmall()
                        .rounded_full()
                        .icon(Icon::new(IconName::ChevronLeft))
                        .accessibility_label(t("library.stats.previous"))
                        .tooltip(t("library.stats.previous"))
                        .disabled(!back)
                        .on_click(cx.listener(|this, _, _, cx| this.step(-1, cx))),
                )
                .child(
                    div()
                        .min_w(rems(6.2))
                        .text_center()
                        .font_family(mono)
                        .text_xs()
                        .font_semibold()
                        .child(label),
                )
                .child(
                    Button::new("stats-next")
                        .ghost()
                        .xsmall()
                        .rounded_full()
                        .icon(Icon::new(IconName::ChevronRight))
                        .accessibility_label(t("library.stats.next"))
                        .tooltip(t("library.stats.next"))
                        .disabled(!forward)
                        .on_click(cx.listener(|this, _, _, cx| this.step(1, cx))),
                )
        });
        let inspected_year = match self.tab {
            Tab::Backlog => Some(self.year()),
            _ if self.span != Span::All => Some(self.period().start.year()),
            _ => None,
        }
        .filter(|y| self.years.contains(y));
        let review_year = inspected_year
            .or_else(|| super::year::offered_year(chrono::Local::now().date_naive(), &self.years));
        let review = (!self.years.is_empty()).then(|| {
            let primary = cx.theme().primary;
            let bg = cx.theme().background;
            Button::new("stats-year-review")
                .ghost()
                .small()
                .rounded_full()
                .icon(Icon::new(IconName::Sparkles))
                .label(t("library.stats.year_in_review"))
                .tooltip(t("library.stats.year_in_review_tooltip"))
                .bg(primary.opacity(0.14))
                .text_color(legible(primary, &[bg], TEXT_CONTRAST, cx))
                .border_1()
                .border_color(primary.opacity(0.36))
                .on_click(move |_, _, cx| {
                    irori_ui::navigate(irori_ui::Route::YearInReview(review_year), cx)
                })
        });

        let bg = cx.theme().background;
        let hairline = irori_ui::surface::hairline_color(cx);
        h_flex()
            .flex_shrink_0()
            .w_full()
            .flex_wrap()
            .px_6()
            .py_3()
            .gap_3()
            .items_center()
            .justify_between()
            .bg(bg)
            .border_b_1()
            .border_color(hairline)
            .child(tabs)
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .children(spans)
                    .children(stepper)
                    .children(review),
            )
            .into_any_element()
    }

    /// Compact atmospheric hero strip (~9.5 rem) that scrolls off with the
    /// page: blurred ambient backdrop + sharp art wash on the right, hairline
    /// border, top specular sheen, `headline` left and `aside` right.
    pub(super) fn render_hero(
        &self,
        art: Option<String>,
        headline: AnyElement,
        aside: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ambient = art
            .as_deref()
            .and_then(|url| irori_ui::art::ambient(url, cx));
        let sharp = art.as_deref().and_then(|url| {
            let width = physical_width(rems(HERO_REM * 4.5), window);
            art_img(url, width, false, cx)
        });
        let tint = ambient.as_ref().map(|a| art_tint(a.rgb, cx));
        let theme = cx.theme();
        let bg = theme.secondary;
        let layer = || div().absolute().top_0().left_0().size_full();
        let across = linear_gradient(
            90.,
            linear_color_stop(bg.opacity(0.95), 0.),
            linear_color_stop(bg.opacity(0.58), 0.65),
        );
        let right_fade = linear_gradient(
            90.,
            linear_color_stop(bg.opacity(0.), 0.5),
            linear_color_stop(bg.opacity(0.84), 1.),
        );
        let top_sheen = if theme.mode.is_dark() {
            gpui_kit::white().opacity(0.08)
        } else {
            gpui_kit::white().opacity(0.55)
        };

        div()
            .relative()
            .w_full()
            .min_h(rems(HERO_REM))
            .rounded(theme.radius_lg)
            .overflow_hidden()
            .bg(tint.map_or(bg, |t| t.opacity(0.18)))
            .border_1()
            .border_color(irori_ui::surface::hairline_color(cx))
            .when_some(ambient, |d, a| {
                d.child(
                    gpui_kit::img(a.backdrop.clone())
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(0.52),
                )
            })
            .when_some(sharp, |d, img| {
                d.child(
                    img.absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(0.36),
                )
            })
            .child(layer().bg(across))
            .child(layer().bg(right_fade))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(1.))
                    .bg(top_sheen),
            )
            .child(
                h_flex()
                    .relative()
                    .w_full()
                    .min_h(rems(HERO_REM))
                    .flex_wrap()
                    .px_5()
                    .py_4()
                    .items_center()
                    .justify_between()
                    .gap_5()
                    .child(div().flex_1().min_w(rems(16.)).child(headline))
                    .children(aside),
            )
            .into_any_element()
    }

    /// Overview headline inside the compact hero strip: period eyebrow, big
    /// tabular playtime + pace delta pill, and concise sub-facts.
    pub(super) fn render_overview_headline(
        &self,
        leading_title: Option<&str>,
        period_achievements: Option<SharedString>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(o) = &self.overview else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let change = o
            .change_percent()
            .zip(o.period.previous())
            .map(|(pct, before)| {
                let (color, icon, sign) = match pct.signum() {
                    1 => (theme.success, IconName::TrendingUp, "+"),
                    -1 => (theme.danger, IconName::TrendingDown, "−"),
                    _ => (muted, IconName::Minus, ""),
                };
                let value = format!("{sign}{}%", pct.unsigned_abs());
                chip(
                    Some(icon),
                    t_args(
                        if o.previous_so_far {
                            "library.stats.versus_so_far"
                        } else {
                            "library.stats.versus"
                        },
                        &[("change", &value), ("period", &text::period(&before))],
                    ),
                    color,
                    cx,
                )
            });

        let mut eyebrow_text = text::period(&o.period).to_string();
        if let Some(lead) = leading_title {
            eyebrow_text.push_str(" · ");
            eyebrow_text.push_str(lead);
        }

        let new_count = o.new_games().count();
        let mut sub_facts = vec![text::count(
            "library.stats.album.games_one",
            "library.stats.album.games_other",
            o.games.len() as u64,
        )];
        if new_count > 0 {
            sub_facts.push(text::count(
                "library.year.word.new_games_one",
                "library.year.word.new_games_other",
                new_count as u64,
            ));
        }
        if let Some(ach) = period_achievements {
            sub_facts.push(ach);
        }

        v_flex()
            .gap_1p5()
            .min_w_0()
            .child(eyebrow(eyebrow_text.into(), cx))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .items_center()
                    .child(big_number(text::duration(o.seconds)))
                    .children(change),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_x_2()
                    .gap_y_1()
                    .items_center()
                    .text_xs()
                    .text_color(muted)
                    .children(dotted(sub_facts, muted)),
            )
            .into_any_element()
    }

    /// Right-hand recessed KPI chips for the Overview hero strip: Active days,
    /// Streak, Sessions, plus a compact Copy summary capsule.
    pub(super) fn render_overview_kpis(
        &self,
        copy_button: Option<AnyElement>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(o) = &self.overview else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let days_value: SharedString = format!("{} / {}", o.days_played, o.days).into();
        let streak_val: SharedString = match o.streak {
            Streak::Current(0) | Streak::Longest(0) => "0".into(),
            Streak::Current(n) | Streak::Longest(n) => text::count(
                "library.year.records.streak_days_one",
                "library.year.records.streak_days_other",
                n,
            ),
        };
        h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(kpi_chip(
                Some((IconName::CalendarDays, theme.muted_foreground)),
                t("library.stats.kpi.active_days"),
                days_value,
                cx,
            ))
            .child(kpi_chip(
                Some((IconName::Flame, theme.primary)),
                t("library.stats.kpi.streak"),
                streak_val,
                cx,
            ))
            .child(kpi_chip(
                Some((IconName::Timer, theme.muted_foreground)),
                t("library.stats.kpi.sessions"),
                o.sessions.to_string().into(),
                cx,
            ))
            .children(copy_button)
            .into_any_element()
    }
}

/// Recessed KPI chip inside a hero strip (`Active days`, `Streak`, `Sessions`).
pub(super) fn kpi_chip(
    icon: Option<(IconName, Hsla)>,
    label: SharedString,
    value: SharedString,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .min_w(rems(6.2))
        .gap_0p5()
        .px_3()
        .py_2()
        .rounded(theme.radius)
        .bg(theme.background.opacity(0.74))
        .border_1()
        .border_color(irori_ui::surface::hairline_color(cx))
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .children(icon.map(|(i, c)| Icon::new(i).xsmall().text_color(c)))
                .child(div().truncate().child(label)),
        )
        .child(
            div()
                .text_base()
                .font_bold()
                .font_family(theme.mono_font_family.clone())
                .truncate()
                .child(value),
        )
        .into_any_element()
}

/// A row of pill buttons, one selected.
pub(super) fn pills<T: Copy + 'static>(
    id: &'static str,
    items: Vec<(Option<IconName>, SharedString, bool, T)>,
    cx: &mut Context<StatsView>,
    on_pick: fn(&mut StatsView, T, &mut Context<StatsView>),
) -> AnyElement {
    let selected = items
        .iter()
        .position(|(_, _, is_selected, _)| *is_selected)
        .unwrap_or(0);
    let values: Vec<T> = items.iter().map(|(_, _, _, v)| *v).collect();
    irori_ui::components::CapsuleTabs::new(id)
        .translucent()
        .selected_index(selected)
        .children(
            items.into_iter().map(|(icon, label, _, _)| {
                irori_ui::components::CapsuleTab::new(label).opt_icon(icon)
            }),
        )
        .on_click(cx.listener(move |this, ix: &usize, _, cx| {
            if let Some(&value) = values.get(*ix) {
                on_pick(this, value, cx);
            }
        }))
        .into_any_element()
}

/// The small caption above a headline: "— DEC 2026 · HADES II".
pub(super) fn eyebrow(text: SharedString, cx: &Context<StatsView>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .gap_2()
        .items_center()
        .text_xs()
        .font_bold()
        .text_color(muted)
        .child(
            div()
                .w(rems(1.25))
                .h(px(1.5))
                .rounded_full()
                .bg(cx.theme().primary),
        )
        .child(SharedString::from(text.to_uppercase()))
        .into_any_element()
}

/// A headline figure in display type sized for the compact hero strip.
pub(super) fn big_number(text: SharedString) -> AnyElement {
    div()
        .text_size(rems(2.5))
        .line_height(relative(1.05))
        .font_extrabold()
        .child(text)
        .into_any_element()
}

/// Short facts separated by dots.
pub(super) fn dotted(facts: Vec<SharedString>, muted: Hsla) -> Vec<AnyElement> {
    let mut out = Vec::new();
    for (ix, fact) in facts.into_iter().enumerate() {
        if ix > 0 {
            out.push(div().text_color(muted).child("·").into_any_element());
        }
        out.push(div().child(fact).into_any_element());
    }
    out
}

/// A tinted pill around a short text, with an optional icon held to WCAG AA
/// contrast against the active theme's card and page surfaces.
pub(super) fn chip(
    icon: Option<IconName>,
    text: SharedString,
    color: Hsla,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let fg = legible(
        color,
        &[theme.secondary, theme.background],
        TEXT_CONTRAST,
        cx,
    );
    h_flex()
        .gap_1()
        .items_center()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(color.opacity(0.15))
        .border_1()
        .border_color(color.opacity(0.32))
        .text_color(fg)
        .text_xs()
        .font_semibold()
        .children(icon.map(|i| Icon::new(i).xsmall().text_color(fg)))
        .child(text)
        .into_any_element()
}
