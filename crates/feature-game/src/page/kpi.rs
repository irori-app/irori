//! Glanceable 4-cell personal KPI strip under the Hero action bar.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::GameInfo;
use irori_services::userdata::MAX_RATING;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;

use super::{GamePage, InfoTab};
use crate::hooks::HowLongToBeat;
use crate::i18n::playtime_label;
use crate::state::completion_percent;

pub(super) fn hltb_summary(h: &HowLongToBeat) -> Option<String> {
    let hrs = |v| super::compat::hours(Some(v));
    let parts = match (h.main, h.completionist, h.main_extra) {
        (Some(m), Some(c), _) if m > 0. && c > 0. => vec![hrs(m), hrs(c)],
        (Some(m), _, _) if m > 0. => vec![hrs(m)],
        (_, _, Some(e)) if e > 0. => vec![hrs(e)],
        (_, Some(c), _) if c > 0. => vec![hrs(c)],
        _ => Vec::new(),
    };
    (!parts.is_empty()).then(|| parts.join(" · "))
}

impl GamePage {
    pub(super) fn render_kpi_strip(
        &self,
        game: &Arc<GameInfo>,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);
        let right = |s: SharedString| {
            let d = div().flex_shrink_0().text_xs().text_color(pm);
            d.child(s).into_any_element()
        };
        let val = |s: SharedString, muted: bool| {
            let mut d = div().min_w_0().truncate().text_sm().font_bold();
            d = d.text_color(if muted { pm } else { tx }).child(s);
            d.into_any_element()
        };
        let cell = |id: &'static str, lbl: SharedString, r, v, cx: &Context<Self>| {
            let mut l = div().min_w_0().truncate().text_xs().font_semibold();
            l = l.text_color(pm).child(lbl);
            let mut h = h_flex().w_full().items_center().justify_between();
            h = h.gap_2().child(l).child(r);
            let mut c = super::panel(self.ink.panel, cx);
            c = c.min_w_0().px_3p5().py_2p5().gap_1().child(h).child(v);
            c.id(id).debug_selector(move || id.into())
        };
        let (hbg, hb) = (cx.theme().secondary_hover, cx.theme().muted_foreground);
        type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui_kit::App)>;
        let click = |mut c: Stateful<gpui_kit::Div>, aria, f: OnClick, cx: &Context<Self>| {
            c = c.role(Role::Button).aria_label(aria).keyboard_focusable(cx);
            c = c
                .cursor_pointer()
                .hover(move |s| s.bg(hbg).border_color(hb));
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
            cx,
        );
        let list = self.achievements.ready().filter(|a| !a.is_empty());
        let (pct_s, ach_v): (SharedString, AnyElement) = match list {
            Some(items) => {
                let done = items.iter().filter(|a| a.is_unlocked()).count();
                let pct = completion_percent(done, items.len());
                let mut cnt = div().flex_shrink_0().text_sm().font_bold();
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
        let ach_c = cell("kpi-achievements", ach_lbl.clone(), right(pct_s), ach_v, cx);
        let ach_el = if list.is_some() {
            let f = cx.listener(|this, _, w, cx| this.select_tab(InfoTab::Achievements, w, cx));
            click(ach_c, ach_lbl, Box::new(f), cx)
        } else {
            ach_c.into_any_element()
        };
        let h_ref = self
            .compat
            .ready()
            .and_then(|c| c.how_long_to_beat.as_ref());
        let h_v = h_ref
            .and_then(hltb_summary)
            .map_or_else(|| val("—".into(), true), |s| val(s.into(), false));
        let h_r = right(t("game.kpi.hltb_legend"));
        let h_c = cell("kpi-hltb", "HowLongToBeat".into(), h_r, h_v, cx);
        let h_el = if self.compat.ready().is_some() {
            let (page, id, title) = (cx.entity().downgrade(), self.id.clone(), game.title.clone());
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
        };
        let (cur, stars) = self.rating_stars("kpi-rating-star", &[self.ink.panel], cx);
        let badge = if cur > 0 {
            let (r, m) = (cur.to_string(), MAX_RATING.to_string());
            t_args("game.kpi.rating_value", &[("rating", &r), ("max", &m)])
        } else {
            t("game.kpi.unrated")
        };
        let (rl, rr) = (t("game.rating.label"), right(badge));
        let rt_c = cell("kpi-rating", rl, rr, stars, cx);
        let cols = if compact { 2 } else { 4 };
        let mut g = div().id("game-kpi-strip");
        g = g.debug_selector(|| "game-kpi-strip".into());
        g = g.w_full().grid().grid_cols(cols).gap_2p5();
        g = g.child(pt_c).child(ach_el);
        g.child(h_el).child(rt_c).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::hltb_summary;
    use crate::hooks::HowLongToBeat;

    #[test]
    fn hltb_summary_formats_available_times() {
        crate::i18n::register();
        let h = |m, e, c| HowLongToBeat {
            main: m,
            main_extra: e,
            completionist: c,
            url: None,
        };
        let full = h(Some(11.0), Some(14.0), Some(19.0));
        assert_eq!(hltb_summary(&full).as_deref(), Some("11 h · 19 h"));
        let main = h(Some(8.2), None, None);
        assert_eq!(hltb_summary(&main).as_deref(), Some("8 h"));
        assert_eq!(hltb_summary(&h(None, None, None)), None);
    }
}
