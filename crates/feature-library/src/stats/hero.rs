//! Pinned Activity hub header, compact atmospheric hero strip (~9.5 rem), and
//! shared layout/control primitives used across `stats/` views.

use std::sync::Arc;

use chrono::Datelike as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, App, BoxShadow, Context, Div, ElementId, Hsla, Img, InteractiveElement,
    IntoElement, MouseButton, ObjectFit, ParentElement as _, Pixels, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, linear_color_stop,
    linear_gradient, point, px, relative, rems,
};
use irori_core::{GameId, GameInfo};
use irori_services::LibrarySnapshot;
use irori_ui::UiColors;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, CapsuleTab, CapsuleTabs, GameCover, Pill, PillTone, RowClickFn,
    SectionTitle, art_img, physical_width,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, art_tint, legible, panel};
use irori_ui::surface::{hover_wash, surface_inset};

use super::overview::Streak;
use super::period::Span;
use super::text;
use super::{StatsView, Tab};

pub(super) const HERO_REM: f32 = 9.5;

pub(super) struct RingSpec {
    pub id: &'static str,
    pub size_rem: f32,
    pub color: Hsla,
    pub percent: f32,
    pub a11y: SharedString,
    pub top: AnyElement,
    pub bottom: SharedString,
}

impl StatsView {
    pub(super) fn render_hub_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let tabs = capsule_tabs(
            "stats-tab",
            [
                (
                    Tab::Overview,
                    IconName::ChartColumn,
                    "library.stats.tab.overview",
                ),
                (Tab::Journeys, IconName::Route, "library.stats.tab.journeys"),
                (Tab::Backlog, IconName::Flag, "library.stats.tab.backlog"),
                (
                    Tab::Memories,
                    IconName::Images,
                    "library.stats.tab.memories",
                ),
            ]
            .into_iter()
            .map(|(tab, icon, key)| (CapsuleTab::new(t(key)).icon(icon), tab))
            .collect(),
            self.tab,
            true,
            cx,
            Self::set_tab,
        );
        let spans = (self.tab != Tab::Backlog).then(|| {
            let (opts, active): (&[Span], Span) = match (self.tab, self.span) {
                (Tab::Journeys, Span::Week) => (&[Span::Month, Span::Year, Span::All], Span::Month),
                (Tab::Journeys, s) => (&[Span::Month, Span::Year, Span::All], s),
                (_, s) => (&Span::ALL, s),
            };
            let items = opts
                .iter()
                .map(|&s| (CapsuleTab::new(text::span(s)), s))
                .collect();
            capsule_tabs("stats-span", items, active, true, cx, Self::set_span)
        });
        let label = match self.tab {
            Tab::Overview | Tab::Memories => text::period(&self.period()),
            Tab::Journeys => text::period(&super::journeys::shown_period(self.period())),
            Tab::Backlog => self.year().to_string().into(),
        };
        let stepper = (self.tab == Tab::Backlog || self.span != Span::All).then(|| {
            let (back, forward) = self.can_step(cx);
            let [prev, next] = [
                (
                    "stats-previous",
                    IconName::ChevronLeft,
                    "library.stats.previous",
                    !back,
                    -1,
                ),
                (
                    "stats-next",
                    IconName::ChevronRight,
                    "library.stats.next",
                    !forward,
                    1,
                ),
            ]
            .map(|(id, icon, key, off, dir)| {
                icon_btn(
                    id,
                    icon,
                    t(key),
                    true,
                    off,
                    Box::new(cx.listener(move |this, _, _, cx| this.step(dir, cx))),
                )
            });
            let center = mono_xs(label, UiColors::of(cx).fg, cx)
                .min_w(rems(6.2))
                .text_center()
                .font_semibold()
                .into_any_element();
            stepper_pill(prev, center, next, cx)
        });
        let review_year = match self.tab {
            Tab::Backlog => Some(self.year()),
            _ if self.span != Span::All => Some(self.period().start.year()),
            _ => None,
        }
        .filter(|y| self.years.contains(y))
        .or_else(|| super::year::offered_year(chrono::Local::now().date_naive(), &self.years));
        let review = (!self.years.is_empty()).then(|| {
            tinted_action_btn(
                "stats-year-review",
                IconName::Sparkles,
                t("library.stats.year_in_review"),
                Some(t("library.stats.year_in_review_tooltip")),
                false,
                Box::new(move |_, _, cx| {
                    irori_ui::navigate(irori_ui::Route::YearInReview(review_year), cx)
                }),
                cx,
            )
        });
        let c = UiColors::of(cx);
        between(
            tabs,
            wrap_row(0.5)
                .children(spans)
                .children(stepper)
                .children(review),
        )
        .flex_shrink_0()
        .flex_wrap()
        .px_6()
        .py_3()
        .gap_3()
        .bg(c.bg)
        .border_b_1()
        .border_color(c.hairline)
        .into_any_element()
    }

    pub(super) fn render_hero(
        &self,
        art: Option<String>,
        headline: AnyElement,
        aside: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sharp = art
            .as_deref()
            .and_then(|url| art_img(url, physical_width(rems(HERO_REM * 4.5), window), false, cx));
        atmospheric_box(art.as_deref(), sharp, true, cx)
            .min_h(rems(HERO_REM))
            .child(
                between(
                    div().flex_1().min_w(rems(16.)).child(headline),
                    h_flex().children(aside),
                )
                .relative()
                .min_h(rems(HERO_REM))
                .flex_wrap()
                .px_5()
                .py_4()
                .gap_5(),
            )
            .into_any_element()
    }

    pub(super) fn render_overview_headline(
        &self,
        leading_title: Option<&str>,
        period_achievements: Option<SharedString>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(o) = &self.overview else {
            return div().into_any_element();
        };
        let c = UiColors::of(cx);
        let change = o
            .change_percent()
            .zip(o.period.previous())
            .map(|(pct, before)| {
                let (color, icon, value) = pct_delta(pct, c);
                let key = if o.previous_so_far {
                    "library.stats.versus_so_far"
                } else {
                    "library.stats.versus"
                };
                chip(
                    Some(icon),
                    t_args(
                        key,
                        &[("change", &value), ("period", &text::period(&before))],
                    ),
                    color,
                )
            });
        let eyebrow_text: SharedString = match leading_title {
            Some(lead) => format!("{} · {lead}", text::period(&o.period)).into(),
            None => text::period(&o.period),
        };
        let mut sub_facts = vec![text::count(
            "library.stats.album.games_one",
            "library.stats.album.games_other",
            o.games.len() as u64,
        )];
        let new_count = o.new_games().count() as u64;
        if new_count > 0 {
            sub_facts.push(text::count(
                "library.year.word.new_games_one",
                "library.year.word.new_games_other",
                new_count,
            ));
        }
        sub_facts.extend(period_achievements);
        hero_headline(
            eyebrow_text,
            wrap_row(0.75)
                .child(big_number(text::duration(o.seconds)))
                .children(change)
                .into_any_element(),
            Some(dotted_row(sub_facts, c.muted)),
            cx,
        )
    }

    pub(super) fn render_overview_kpis(
        &self,
        copy_button: Option<AnyElement>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(o) = &self.overview else {
            return div().into_any_element();
        };
        let c = UiColors::of(cx);
        let streak_val: SharedString = match o.streak {
            Streak::Current(0) | Streak::Longest(0) => "0".into(),
            Streak::Current(n) | Streak::Longest(n) => text::count(
                "library.year.records.streak_days_one",
                "library.year.records.streak_days_other",
                n,
            ),
        };
        let kpi = |icon, col, key, val: SharedString| (icon, col, t(key), val);
        kpi_strip(
            &[
                kpi(
                    IconName::CalendarDays,
                    c.muted,
                    "library.stats.kpi.active_days",
                    format!("{} / {}", o.days_played, o.days).into(),
                ),
                kpi(
                    IconName::Flame,
                    c.primary,
                    "library.stats.kpi.streak",
                    streak_val,
                ),
                kpi(
                    IconName::Timer,
                    c.muted,
                    "library.stats.kpi.sessions",
                    o.sessions.to_string().into(),
                ),
            ],
            copy_button,
            cx,
        )
    }
}

pub(super) fn atmospheric_box(
    art_url: Option<&str>,
    sharp: Option<Img>,
    right_vignette: bool,
    cx: &mut App,
) -> Div {
    let ambient = art_url.and_then(|url| irori_ui::art::ambient(url, cx));
    let tint = ambient.as_ref().map(|a| art_tint(a.rgb, cx));
    let th = cx.theme();
    let bg = th.secondary;
    let across = linear_gradient(
        90.,
        linear_color_stop(bg.opacity(0.95), 0.),
        linear_color_stop(bg.opacity(0.58), 0.65),
    );
    let sheen = gpui_kit::white().opacity(if th.mode.is_dark() { 0.08 } else { 0.55 });
    div()
        .relative()
        .w_full()
        .rounded(th.radius_lg)
        .overflow_hidden()
        .bg(tint.map_or(bg, |t| t.opacity(0.18)))
        .border_1()
        .border_color(irori_ui::surface::hairline_color(cx))
        .when_some(ambient, |d, a| {
            d.child(cover_backdrop(gpui_kit::img(a.backdrop), 0.52))
        })
        .when_some(sharp, |d, img| d.child(cover_backdrop(img, 0.36)))
        .child(abs_fill().bg(across))
        .when(right_vignette, |d| {
            d.child(abs_fill().bg(linear_gradient(
                90.,
                linear_color_stop(bg.opacity(0.), 0.5),
                linear_color_stop(bg.opacity(0.84), 1.),
            )))
        })
        .child(h_line(sheen).top_0())
}

pub(super) fn abs_fill() -> Div {
    div().absolute().inset_0().size_full()
}

pub(super) fn h_line(color: Hsla) -> Div {
    div().absolute().left_0().right_0().h(px(1.)).bg(color)
}

pub(super) fn glow_shadow(color: Hsla, blur_px: f32) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(blur_px),
        spread_radius: px(0.),
        inset: false,
    }]
}

pub(super) fn pill_box(bg: Hsla, border: Hsla) -> Div {
    row_mid(0.375)
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
}

pub(super) fn shot_frame(id: ElementId, w_rem: f32, radius: Pixels, cx: &App) -> Stateful<Div> {
    let c = UiColors::of(cx);
    div()
        .id(id)
        .keyboard_focusable(cx)
        .relative()
        .w(rems(w_rem))
        .h(rems(w_rem * 9. / 16.))
        .flex_shrink_0()
        .rounded(radius)
        .overflow_hidden()
        .bg(c.muted_bg)
        .border_1()
        .border_color(c.hairline)
        .cursor_pointer()
}

pub(super) fn stop_left<E: InteractiveElement>(el: E) -> E {
    el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

pub(super) fn pair_rows(items: Vec<AnyElement>, gap_rem: f32, stretch: bool) -> Vec<Div> {
    let (mut rows, mut iter) = (Vec::new(), items.into_iter());
    while let Some(a) = iter.next() {
        rows.push(
            h_flex()
                .w_full()
                .gap(rems(gap_rem))
                .when(stretch, |r| r.flex_wrap().items_stretch())
                .child(a)
                .children(iter.next()),
        );
    }
    rows
}

pub(super) fn cover_backdrop(img: Img, opacity: f32) -> Img {
    img.absolute()
        .inset_0()
        .size_full()
        .object_fit(ObjectFit::Cover)
        .opacity(opacity)
}

pub(super) fn kpi_strip(
    items: &[(IconName, Hsla, SharedString, SharedString)],
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let (th, c) = (cx.theme(), UiColors::of(cx));
    let mono = th.mono_font_family.clone();
    wrap_row(0.5)
        .children(items.iter().map(|(icon, col, label, value)| {
            v_flex()
                .min_w(rems(6.2))
                .gap_0p5()
                .px_3()
                .py_2()
                .rounded(th.radius)
                .bg(c.bg.opacity(0.74))
                .border_1()
                .border_color(c.hairline)
                .child(
                    row_mid(0.25)
                        .text_xs()
                        .text_color(c.muted)
                        .child(Icon::new(*icon).xsmall().text_color(*col))
                        .child(trunc(label.clone())),
                )
                .child(
                    trunc(value.clone())
                        .text_base()
                        .font_bold()
                        .font_family(mono.clone()),
                )
        }))
        .children(trailing)
        .into_any_element()
}

pub(super) fn hero_headline(
    eyebrow_text: SharedString,
    primary_row: AnyElement,
    footer: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    v_flex()
        .gap_1p5()
        .min_w_0()
        .child(eyebrow(eyebrow_text, cx))
        .child(primary_row)
        .children(footer)
        .into_any_element()
}

pub(super) fn progress_ring(spec: RingSpec, cx: &App) -> AnyElement {
    ProgressCircle::new(spec.id)
        .size(rems(spec.size_rem))
        .color(spec.color)
        .value(spec.percent)
        .accessibility_label(spec.a11y)
        .child(
            v_flex()
                .items_center()
                .font_family(cx.theme().mono_font_family.clone())
                .child(spec.top)
                .child(xs(spec.bottom, UiColors::of(cx).muted)),
        )
        .into_any_element()
}

pub(super) fn stepper_pill(
    prev: AnyElement,
    center: AnyElement,
    next: AnyElement,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    pill_box(c.secondary, c.hairline)
        .gap_0p5()
        .px_1()
        .py_0p5()
        .child(prev)
        .child(center)
        .child(next)
        .into_any_element()
}

pub(super) fn icon_btn(
    id: &'static str,
    icon: IconName,
    label: SharedString,
    xsmall: bool,
    disabled: bool,
    on_click: RowClickFn,
) -> AnyElement {
    let mut btn = CapsuleBtn::icon_only(id, icon, label);
    btn.size = if xsmall { Size::XSmall } else { Size::Small };
    btn.compact = false;
    btn.disabled = disabled;
    btn.on_click = Some(on_click);
    btn.into_any_element()
}

pub(super) fn action_btn(
    id: &'static str,
    variant: CapsuleBtnVariant,
    icon: Option<IconName>,
    label: SharedString,
    on_click: RowClickFn,
) -> AnyElement {
    let mut btn = CapsuleBtn::new(id.into(), variant);
    btn.icon = icon;
    btn.label = Some(label);
    btn.on_click = Some(on_click);
    btn.into_any_element()
}

pub(super) fn tinted_action_btn(
    id: impl Into<ElementId>,
    icon: IconName,
    label: SharedString,
    tooltip: Option<SharedString>,
    xsmall: bool,
    on_click: RowClickFn,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    Button::new(id)
        .ghost()
        .with_size(if xsmall { Size::XSmall } else { Size::Small })
        .rounded_full()
        .icon(Icon::new(icon))
        .label(label)
        .when_some(tooltip, |b, tip| b.tooltip(tip))
        .bg(c.primary.opacity(0.15))
        .text_color(legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx))
        .border_1()
        .border_color(c.primary.opacity(0.36))
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .into_any_element()
}

pub(super) fn dot(size_rem: f32, color: Hsla) -> Div {
    div()
        .size(rems(size_rem))
        .flex_shrink_0()
        .rounded_full()
        .bg(color)
}

pub(super) fn legend_dot(color: Hsla, label: SharedString) -> Div {
    row_mid(0.375).child(dot(0.5, color)).child(label)
}

pub(super) fn capsule_tabs<T: Copy + PartialEq + 'static>(
    id: &'static str,
    items: Vec<(CapsuleTab, T)>,
    active: T,
    translucent: bool,
    cx: &mut Context<StatsView>,
    on_pick: fn(&mut StatsView, T, &mut Context<StatsView>),
) -> AnyElement {
    let selected = items.iter().position(|(_, v)| *v == active).unwrap_or(0);
    let values: Vec<T> = items.iter().map(|(_, v)| *v).collect();
    let tabs = CapsuleTabs::new(id)
        .selected_index(selected)
        .children(items.into_iter().map(|(tab, _)| tab))
        .on_click(cx.listener(move |this, ix: &usize, _, cx| {
            if let Some(&value) = values.get(*ix) {
                on_pick(this, value, cx);
            }
        }));
    if translucent {
        tabs.translucent().into_any_element()
    } else {
        tabs.into_any_element()
    }
}

pub(super) fn row_mid(gap_rem: f32) -> Div {
    h_flex().items_center().gap(rems(gap_rem))
}

pub(super) fn wrap_row(gap_rem: f32) -> Div {
    h_flex().flex_wrap().items_center().gap(rems(gap_rem))
}

pub(super) fn flex_center() -> Div {
    div().flex().items_center().justify_center()
}

pub(super) fn col_grow(gap_rem: f32) -> Div {
    v_flex().flex_1().min_w_0().gap(rems(gap_rem))
}

pub(super) fn between(left: impl IntoElement, right: impl IntoElement) -> Div {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .child(left)
        .child(right)
}

pub(super) fn trunc(text: impl Into<SharedString>) -> Div {
    div().min_w_0().truncate().child(text.into())
}

pub(super) fn xs(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().text_xs().text_color(color).child(text.into())
}

pub(super) fn sm(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().text_sm().text_color(color).child(text.into())
}

pub(super) fn muted_xs(text: impl Into<SharedString>, cx: &App) -> Div {
    trunc(text).text_xs().text_color(UiColors::of(cx).muted)
}

pub(super) fn label_stack(title: impl IntoElement, subtitle: Option<AnyElement>) -> Div {
    col_grow(0.125).child(title).children(subtitle)
}

pub(super) fn cover_thumb(game: &Arc<GameInfo>, width_rem: f32, radius_px: f32) -> GameCover {
    GameCover::new(game.clone())
        .width(rems(width_rem))
        .radius(px(radius_px))
}

pub(super) fn centered(child: impl IntoElement) -> AnyElement {
    flex_center()
        .flex_1()
        .w_full()
        .child(child)
        .into_any_element()
}

pub(super) fn game_title(id: &GameId, library: &LibrarySnapshot) -> SharedString {
    library
        .get(id)
        .map_or_else(|| id.app_name.to_string(), |g| g.title.clone())
        .into()
}

pub(super) fn mono_xs(text: impl Into<SharedString>, color: Hsla, cx: &App) -> Div {
    xs(text, color).font_family(cx.theme().mono_font_family.clone())
}

pub(super) fn pct_delta(pct: i64, c: UiColors) -> (Hsla, IconName, String) {
    let (color, icon, sign) = match pct.signum() {
        1 => (c.success, IconName::TrendingUp, "+"),
        -1 => (c.danger, IconName::TrendingDown, "−"),
        _ => (c.muted, IconName::Minus, ""),
    };
    (color, icon, format!("{sign}{}%", pct.unsigned_abs()))
}

pub(super) fn progress_bar(
    fraction: f32,
    height_rem: f32,
    min_frac: f32,
    fill: Hsla,
    track: Hsla,
) -> Div {
    div()
        .w_full()
        .h(rems(height_rem))
        .rounded_full()
        .bg(track)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(fraction.clamp(0., 1.).max(min_frac)))
                .rounded_full()
                .bg(fill),
        )
}

pub(super) fn hairline_btn(
    id: impl Into<ElementId>,
    icon: IconName,
    label: SharedString,
    bg: Option<Hsla>,
    cx: &App,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .rounded_full()
        .border_1()
        .border_color(UiColors::of(cx).hairline)
        .when_some(bg, |b, fill| b.bg(fill))
        .icon(Icon::new(icon))
        .label(label)
}

pub(super) fn section_header(title: SharedString, trailing: Option<AnyElement>) -> SectionTitle {
    match trailing {
        Some(el) => SectionTitle::new(title).trailing(el),
        None => SectionTitle::new(title),
    }
}

pub(super) fn bento_card(
    title: SharedString,
    trailing: Option<AnyElement>,
    body: AnyElement,
    cx: &App,
) -> AnyElement {
    panel(cx)
        .flex_1()
        .min_w(rems(22.))
        .h_full()
        .gap_3()
        .child(section_header(title, trailing))
        .child(body)
        .into_any_element()
}

pub(super) fn sheet_inset(
    id: ElementId,
    game_id: GameId,
    hover: Option<Hsla>,
    cx: &mut Context<StatsView>,
) -> Stateful<Div> {
    let hover = hover.unwrap_or_else(|| hover_wash(cx));
    surface_inset(cx)
        .id(id)
        .keyboard_focusable(cx)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(
            cx.listener(move |this, _, window, cx| {
                this.open_game_sheet(game_id.clone(), window, cx)
            }),
        )
}

pub(super) fn inset_row(
    id: ElementId,
    game_id: GameId,
    hover: Option<Hsla>,
    cx: &mut Context<StatsView>,
) -> Stateful<Div> {
    sheet_inset(id, game_id, hover, cx)
        .flex()
        .flex_row()
        .items_center()
}

pub(super) fn text_tip(text: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

pub(super) fn eyebrow(text: SharedString, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    row_mid(0.5)
        .text_xs()
        .font_bold()
        .text_color(c.muted)
        .child(div().w(rems(1.25)).h(px(1.5)).rounded_full().bg(c.primary))
        .child(SharedString::from(text.to_uppercase()))
        .into_any_element()
}

pub(super) fn big_number(text: SharedString) -> AnyElement {
    div()
        .text_size(rems(2.5))
        .line_height(relative(1.05))
        .font_extrabold()
        .child(text)
        .into_any_element()
}

pub(super) fn dotted_row(facts: Vec<SharedString>, muted: Hsla) -> AnyElement {
    wrap_row(0.5)
        .gap_y_1()
        .text_xs()
        .text_color(muted)
        .children(facts.into_iter().enumerate().flat_map(|(i, f)| {
            (i > 0)
                .then(|| div().child("·"))
                .into_iter()
                .chain(std::iter::once(div().child(f)))
        }))
        .into_any_element()
}

pub(super) fn chip(icon: Option<IconName>, text: SharedString, color: Hsla) -> AnyElement {
    Pill::tonal(text, PillTone::Custom(color))
        .opt_icon(icon)
        .into_any_element()
}
