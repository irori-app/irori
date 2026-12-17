//! Shared badges, pills, price groups, status banners, and region selector
//! choices for the Stores -> Deals view.

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::ButtonCustomVariant;
use gpui_kit::component::select::SelectItem;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Hsla, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    black, div, rems,
};
use irori_extras::discounts::{self, CatalogProduct, DEALS_REGIONS};
use irori_extras::wiki::ProtonDbTier;
use irori_ui::components::StoreLogo;
use irori_ui::i18n::t_args;
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;

use super::{PROTONDB_SVG, display_money};
use crate::common::status_banner_card;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct SelectChoice {
    pub(super) value: SharedString,
    pub(super) title: SharedString,
}

impl SelectItem for SelectChoice {
    type Value = SharedString;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &SharedString {
        &self.value
    }
}

pub(super) fn tonal_button_variant(tone: Hsla, cx: &App) -> ButtonCustomVariant {
    let theme = cx.theme();
    let fg = legible(
        tone,
        &[theme.background, theme.secondary, theme.popover],
        TEXT_CONTRAST,
        cx,
    );
    ButtonCustomVariant::new(cx)
        .color(tone.opacity(0.16))
        .foreground(fg)
        .hover(tone.opacity(0.24))
        .active(tone.opacity(0.30))
        .shadow(false)
}

pub(super) fn tonal_badge(tone: Hsla, cx: &App) -> Div {
    let theme = cx.theme();
    let fg = legible(
        tone,
        &[theme.background, theme.secondary, theme.popover],
        TEXT_CONTRAST,
        cx,
    );
    h_flex()
        .gap_1()
        .items_center()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(tone.opacity(0.15))
        .border_1()
        .border_color(tone.opacity(0.45))
        .text_xs()
        .font_semibold()
        .text_color(fg)
}

pub(super) fn neutral_badge(cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .gap_1()
        .items_center()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(theme.muted.opacity(0.55))
        .border_1()
        .border_color(hairline_color(cx))
        .text_xs()
        .font_medium()
        .text_color(theme.muted_foreground)
}

pub(super) fn render_steam_review_badge(pct: u8, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let color = if pct >= 70 {
        theme.success
    } else if pct >= 40 {
        theme.warning
    } else {
        theme.danger
    };
    h_flex()
        .gap_1()
        .items_center()
        .flex_shrink_0()
        .text_xs()
        .font_semibold()
        .text_color(color)
        .child(StoreLogo::Steam.icon().size(rems(0.75)))
        .child(format!("{pct}%"))
        .into_any_element()
}

pub(super) fn render_proton_badge(tier: ProtonDbTier, cx: &App) -> Option<AnyElement> {
    if matches!(tier, ProtonDbTier::Unknown | ProtonDbTier::Pending) {
        return None;
    }
    let theme = cx.theme();
    let color = match tier {
        ProtonDbTier::Native => theme.info,
        ProtonDbTier::Platinum => theme.success,
        ProtonDbTier::Gold => theme.warning,
        ProtonDbTier::Silver | ProtonDbTier::Bronze => theme.muted_foreground,
        ProtonDbTier::Borked => theme.danger,
        ProtonDbTier::Pending | ProtonDbTier::Unknown => return None,
    };
    Some(
        h_flex()
            .gap_1()
            .items_center()
            .flex_shrink_0()
            .text_xs()
            .font_semibold()
            .text_color(color)
            .child(Icon::empty().data(PROTONDB_SVG).size(rems(0.75)))
            .child(tier.label())
            .into_any_element(),
    )
}

pub(super) fn discount_pill(percent: u32, at_low: bool, over_art: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let tone = if at_low { theme.warning } else { theme.success };
    let label = format!("-{percent}%");
    if over_art {
        h_flex()
            .gap_1()
            .items_center()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(black().opacity(if at_low { 0.86 } else { 0.84 }))
            .border_1()
            .border_color(tone.opacity(if at_low { 0.78 } else { 0.52 }))
            .font_family(theme.mono_font_family.clone())
            .text_xs()
            .font_bold()
            .text_color(tone)
            .when(at_low, |r| {
                r.child(Icon::new(IconName::TrendingDown).xsmall())
            })
            .child(label)
    } else {
        tonal_badge(tone, cx)
            .font_family(theme.mono_font_family.clone())
            .font_bold()
            .when(at_low, |r| {
                r.child(Icon::new(IconName::TrendingDown).xsmall())
            })
            .child(label)
    }
}

pub(super) fn region_items(system_locale: Option<&str>) -> Vec<SelectChoice> {
    let auto_region = discounts::resolve_region("", system_locale);
    let mut items = vec![SelectChoice {
        value: "".into(),
        title: t_args("manage.deals.region.auto", &[("code", auto_region.code)]),
    }];
    items.extend(DEALS_REGIONS.iter().map(|r| SelectChoice {
        value: r.code.into(),
        title: r.label.into(),
    }));
    items
}

pub(super) fn region_selected_index(setting: &str) -> IndexPath {
    let norm = setting.trim();
    let row = if norm.is_empty() || norm.eq_ignore_ascii_case("auto") {
        0
    } else {
        discounts::find_region(norm)
            .and_then(|target| DEALS_REGIONS.iter().position(|r| r.code == target.code))
            .map(|i| i + 1)
            .unwrap_or(0)
    };
    IndexPath::default().row(row)
}

pub(super) fn status_banner(
    id: &'static str,
    icon: IconName,
    tone: Hsla,
    title: Option<SharedString>,
    message: SharedString,
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    status_banner_card(id, icon, tone, title, message, trailing, cx)
}

pub(super) fn render_price_group(
    p: &CatalogProduct,
    divergent_cur: Option<String>,
    strike_sm: bool,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let mono = theme.mono_font_family.clone();
    let final_text = display_money(p.price.final_money.as_ref(), &p.price.r#final);
    let base_text = if p.price.base.is_empty() && p.price.base_money.is_none() {
        String::new()
    } else {
        display_money(p.price.base_money.as_ref(), &p.price.base)
    };
    h_flex()
        .gap_1p5()
        .items_baseline()
        .flex_shrink_0()
        .when(!base_text.is_empty(), |row| {
            let strike = div()
                .font_family(mono.clone())
                .line_through()
                .text_color(muted)
                .child(base_text);
            row.child(if strike_sm {
                strike.text_sm()
            } else {
                strike.text_xs()
            })
        })
        .child(
            div()
                .font_family(mono)
                .text_sm()
                .font_bold()
                .child(final_text),
        )
        .when_some(divergent_cur, |row, cur| {
            row.child(neutral_badge(cx).child(cur))
        })
}
