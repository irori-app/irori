//! Glanceable 4-cell personal KPI strip under the Hero action bar, including
//! the consolidated HowLongToBeat segmented bar.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, relative, rems,
};
use irori_core::GameInfo;
use irori_services::userdata::MAX_RATING;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;

use super::{GamePage, InfoTab};
use crate::detail_rows::DetailRow;
use crate::hooks::HowLongToBeat;
use crate::i18n::playtime_label;
use crate::state::completion_percent;

/// Compact segmented HowLongToBeat bar and inline legend for the KPI cell.
fn hltb_kpi_body(
    h: &HowLongToBeat,
    played_hours: f32,
    wide: bool,
    muted: Hsla,
    text: Hsla,
    cx: &App,
) -> Option<AnyElement> {
    let values = [h.main, h.main_extra, h.completionist].map(|v| v.unwrap_or(0.).max(0.));
    let total = values.iter().copied().fold(0., f32::max);
    if total <= 0. {
        return None;
    }
    let theme = cx.theme();
    let colors = [theme.chart_1, theme.chart_2, theme.chart_3];
    let mut start = 0.;
    let mut bar = div()
        .relative()
        .w_full()
        .h(px(5.))
        .rounded_full()
        .overflow_hidden()
        .bg(theme.muted);
    for (value, color) in values.iter().zip(colors) {
        if *value > start {
            bar = bar.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(start / total))
                    .w(relative((value - start) / total))
                    .bg(color),
            );
            start = *value;
        }
    }
    let marker = (played_hours > 0.).then(|| {
        div()
            .absolute()
            .top(px(-2.))
            .h(px(9.))
            .w(px(2.))
            .left(relative((played_hours / total).min(1.)))
            .bg(theme.foreground)
    });
    let labels = [
        "game.details.hltb_main",
        "game.details.hltb_extra",
        "game.details.hltb_complete",
    ];
    let legend = labels
        .iter()
        .zip(values)
        .zip(colors)
        .filter(|((_, v), _)| *v > 0.)
        .map(|((key, value), color)| {
            let mut item = h_flex()
                .items_center()
                .gap_1()
                .min_w_0()
                .child(div().size(px(6.)).flex_shrink_0().rounded_full().bg(color))
                .child(
                    div()
                        .text_xs()
                        .font_bold()
                        .text_color(text)
                        .child(super::compat::hours(Some(value))),
                );
            if wide {
                item = item.child(div().truncate().text_xs().text_color(muted).child(t(key)));
            }
            item
        });
    Some(
        v_flex()
            .w_full()
            .min_w_0()
            .gap_1p5()
            .pt_0p5()
            .child(div().relative().w_full().child(bar).children(marker))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_2p5()
                    .flex_wrap()
                    .children(legend),
            )
            .into_any_element(),
    )
}

impl GamePage {
    pub(super) fn render_kpi_strip(
        &self,
        game: &Arc<GameInfo>,
        page_rem: f32,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);
        let mono = cx.theme().mono_font_family.clone();
        let hairline = irori_ui::surface::hairline_color(cx);
        let wide = page_rem >= super::ULTRAWIDE_REM;
        let right = |s: SharedString| {
            let d = div()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_family(mono.clone())
                .text_color(pm);
            d.child(s).into_any_element()
        };
        let val = |s: SharedString, muted: bool| {
            let mut d = div()
                .min_w_0()
                .truncate()
                .text_sm()
                .font_bold()
                .font_family(mono.clone());
            d = d.text_color(if muted { pm } else { tx }).child(s);
            d.into_any_element()
        };
        let cell = |id: &'static str, lbl: SharedString, r, v, divider: bool| {
            let mut l = div().min_w_0().truncate().text_xs().font_semibold();
            l = l.text_color(pm).child(lbl);
            let mut h = h_flex().w_full().min_w_0().items_center().justify_between();
            h = h.gap_2().child(l).child(r);
            let mut c = v_flex()
                .min_w_0()
                .overflow_hidden()
                .px_3p5()
                .py_2p5()
                .gap_1()
                .child(h)
                .child(v);
            if divider {
                c = c.border_l_1().border_color(hairline);
            }
            c.id(id).debug_selector(move || id.into())
        };
        let hbg = irori_ui::surface::hover_wash(cx);
        type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui_kit::App)>;
        let click = |mut c: Stateful<gpui_kit::Div>, aria, f: OnClick, cx: &Context<Self>| {
            c = c.role(Role::Button).aria_label(aria).keyboard_focusable(cx);
            c = c.cursor_pointer().hover(move |s| s.bg(hbg));
            c.on_click(move |e, w, cx| f(e, w, cx)).into_any_element()
        };
        let lib = models(cx).library.read(cx);
        let rec = lib.user.playtime.get(&self.id.key());
        let mins = rec.map_or(0, |r| r.total_minutes);
        let played = rec.is_some_and(|r| r.last_played.is_some());
        let (pt_id, tip) = (self.id.clone(), t("game.menu.edit_playtime"));
        let mut edit = Button::new("kpi-edit-playtime").ghost().xsmall();
        edit = edit.icon(IconName::Pencil).accessibility_label(tip.clone());
        edit = edit.tooltip(tip).on_click(move |_, w, cx| {
            crate::playtime_edit::open_playtime_dialog(pt_id.clone(), w, cx);
        });
        let pt_v = val(playtime_label(mins, played), false);
        let pt_c = cell(
            "kpi-playtime",
            t("game.info.playtime"),
            edit.into_any_element(),
            pt_v,
            false,
        );
        let list = self.achievements.ready().filter(|a| !a.is_empty());
        let (pct_s, ach_v): (SharedString, AnyElement) = match list {
            Some(items) => {
                let done = items.iter().filter(|a| a.is_unlocked()).count();
                let pct = completion_percent(done, items.len());
                let mut cnt = div()
                    .flex_shrink_0()
                    .text_sm()
                    .font_bold()
                    .font_family(mono.clone());
                cnt = cnt
                    .text_color(tx)
                    .child(format!("{done} / {}", items.len()));
                let bar = Progress::new("kpi-ach-bar").value(pct as f32);
                let bar = div().flex_1().min_w(rems(3.)).child(bar);
                let row = h_flex().w_full().min_w_0().items_center().gap_2();
                (
                    format!("{pct}%").into(),
                    row.child(cnt).child(bar).into_any_element(),
                )
            }
            None => ("—".into(), val(t("game.kpi.no_achievements"), true)),
        };
        let ach_lbl = t("game.header.achievements");
        let ach_c = cell(
            "kpi-achievements",
            ach_lbl.clone(),
            right(pct_s),
            ach_v,
            !compact,
        );
        let ach_el = if list.is_some() {
            let f = cx.listener(|this, _, w, cx| this.select_tab(InfoTab::Achievements, w, cx));
            click(ach_c, ach_lbl, Box::new(f), cx)
        } else {
            ach_c.into_any_element()
        };
        let show_hltb = DetailRow::HowLongToBeat.shown_in(&crate::detail_rows::hidden(cx));
        let h_el = show_hltb.then(|| {
            let compat_ready = self.compat.ready().is_some();
            let h_ref = self
                .compat
                .ready()
                .and_then(|c| c.how_long_to_beat.as_ref());
            let body = h_ref.and_then(|h| hltb_kpi_body(h, mins as f32 / 60., wide, pm, tx, cx));
            let (h_r_lbl, h_v) = match body {
                Some(el) => (
                    if wide {
                        t("game.hltb.change_match")
                    } else {
                        t("game.kpi.hltb_legend")
                    },
                    el,
                ),
                None if compat_ready => (t("game.hltb.find"), val(t("game.hltb.none_found"), true)),
                None => (t("game.kpi.hltb_legend"), val("—".into(), true)),
            };
            let h_c = cell(
                "kpi-hltb",
                "HowLongToBeat".into(),
                right(h_r_lbl),
                h_v,
                !compact,
            );
            if compat_ready {
                let (page, id, title) =
                    (cx.entity().downgrade(), self.id.clone(), game.title.clone());
                let f = move |_: &ClickEvent, w: &mut Window, cx: &mut gpui_kit::App| {
                    let p = page.clone();
                    let cb: crate::hltb_match::OnChosen = std::rc::Rc::new(move |w, cx| {
                        p.update(cx, |this, cx| this.reload_compat(w, cx)).ok();
                    });
                    crate::hltb_match::open_hltb_match_dialog(id.clone(), title.clone(), cb, w, cx);
                };
                click(h_c, t("game.hltb.change_match"), Box::new(f), cx)
            } else {
                h_c.into_any_element()
            }
        });
        let (cur, stars) = self.rating_stars("kpi-rating-star", &[self.ink.panel], cx);
        let badge = if cur > 0 {
            let (r, m) = (cur.to_string(), MAX_RATING.to_string());
            t_args("game.kpi.rating_value", &[("rating", &r), ("max", &m)])
        } else {
            t("game.kpi.unrated")
        };
        let (rl, rr) = (t("game.rating.label"), right(badge));
        let rt_c = cell("kpi-rating", rl, rr, stars, !compact);
        let cols = if compact {
            2
        } else if show_hltb {
            4
        } else {
            3
        };
        let mut g = div().id("game-kpi-strip");
        g = g.debug_selector(|| "game-kpi-strip".into());
        g = g
            .w_full()
            .min_w_0()
            .grid()
            .grid_cols(cols)
            .rounded(rems(0.75))
            .overflow_hidden()
            .bg(self.ink.panel)
            .border_1()
            .border_color(hairline);
        g = g.child(pt_c).child(ach_el).children(h_el);
        g.child(rt_c).into_any_element()
    }
}
