//! Unified Cinema Media card: 16:9 stage (trailer capped at 48 rem or
//! screenshot with fullscreen lightbox) beside a 14.5 rem side rail.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, KeyDownEvent, ObjectFit,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_core::Video;
use irori_ui::components::{ArtImage, art_image, art_loading, art_missing};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;

use super::GamePage;

const MAX_VIDEO_STAGE_REM: f32 = 48.;
const RAIL_REM: f32 = 14.5;
const RAIL_SHOTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MediaSelection {
    Trailer(usize),
    Screenshot(usize),
}

impl MediaSelection {
    pub(super) fn resolve(self, tr: usize, sh: usize) -> Option<Self> {
        match self {
            Self::Trailer(ix) if ix < tr => Some(Self::Trailer(ix)),
            Self::Screenshot(ix) if ix < sh => Some(Self::Screenshot(ix)),
            _ if tr > 0 => Some(Self::Trailer(0)),
            _ if sh > 0 => Some(Self::Screenshot(0)),
            _ => None,
        }
    }

    pub(super) fn step(self, d: isize, tr: usize, sh: usize) -> Option<Self> {
        let flat = match self {
            Self::Trailer(ix) => ix.min(tr.saturating_sub(1)),
            Self::Screenshot(ix) => tr + ix.min(sh.saturating_sub(1)),
        } as isize;
        let n = usize::try_from(flat + d).ok().filter(|&n| n < tr + sh)?;
        let (a, b) = (Self::Trailer(n), Self::Screenshot(n.saturating_sub(tr)));
        Some(if n < tr { a } else { b })
    }
}

impl GamePage {
    fn media_art(&self, url: &str, w: u32, cx: &mut Context<Self>) -> AnyElement {
        match art_image(url, w, false, cx) {
            ArtImage::Ready(img) => {
                let i = img.image_cache(&self.image_cache).size_full();
                i.object_fit(ObjectFit::Cover).into_any_element()
            }
            ArtImage::Loading => art_loading(),
            ArtImage::Missing => art_missing(cx),
        }
    }

    pub(super) fn select_media(&mut self, sel: MediaSelection, cx: &mut Context<Self>) {
        match sel {
            MediaSelection::Trailer(ix) => self.select_trailer(ix, cx),
            MediaSelection::Screenshot(ix) => {
                self.pause_trailer(cx);
                self.media_selection = MediaSelection::Screenshot(ix);
                cx.notify();
            }
        }
    }

    fn step_media(&mut self, d: isize, cx: &mut Context<Self>) -> bool {
        let tr = self.extra.ready().map_or(0, |e| e.videos.len());
        let sh = self.screenshots().len();
        let cur = self.media_selection.resolve(tr, sh);
        let Some(sel) = cur.and_then(|c| c.step(d, tr, sh)) else {
            return false;
        };
        self.select_media(sel, cx);
        true
    }

    pub(super) fn render_media_card(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let videos = self
            .extra
            .ready()
            .map_or_else(Vec::new, |e| e.videos.clone());
        let shots = self.screenshots();
        let active = self.media_selection.resolve(videos.len(), shots.len())?;
        let total = videos.len() + shots.len();
        let has_rail = total > 1;
        let page = self.page_rem(window).unwrap_or(super::PAGE_MAX_WIDTH_REM);
        let rail_w = (has_rail && page >= 46.).then_some(if page >= 66. { RAIL_REM } else { 13.0 });
        let stage = self.render_media_stage(active, &shots, videos.len(), total, cx);
        let rail = has_rail.then(|| self.render_media_rail(active, &videos, &shots, rail_w, cx));
        let inner = if rail_w.is_some() {
            h_flex().items_start()
        } else {
            v_flex()
        };
        let inner = inner.w_full().gap_3().child(stage).children(rail);
        let card = super::panel(self.ink.panel, cx).p_3().id("game-media-card");
        let card = card.debug_selector(|| "game-media-card".into());
        let on_key = cx.listener(|this, ev: &KeyDownEvent, _, cx| {
            let d = match ev.keystroke.key.as_str() {
                "left" => -1,
                "right" => 1,
                _ => return,
            };
            if this.step_media(d, cx) {
                cx.stop_propagation();
            } else {
                cx.propagate();
            }
        });
        Some(card.on_key_down(on_key).child(inner).into_any_element())
    }

    fn render_media_stage(
        &mut self,
        active: MediaSelection,
        shots: &[String],
        trailers: usize,
        total: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let MediaSelection::Trailer(_) = active
            && let Some(player) = self.trailer.clone()
        {
            let wrap = div().w_full().max_w(rems(MAX_VIDEO_STAGE_REM));
            let col = v_flex().flex_1().min_w_0().w_full().items_center();
            return col.child(wrap.child(player)).into_any_element();
        }
        let ix = match active {
            MediaSelection::Screenshot(i) | MediaSelection::Trailer(i) => i,
        };
        let Some(url) = shots.get(ix) else {
            return div().flex_1().into_any_element();
        };
        let art = self.media_art(url, 1280, cx);
        let (rad, muted, border) = (cx.theme().radius, cx.theme().muted, cx.theme().border);
        let mut full = Button::new("media-stage-fullscreen").small().outline();
        full = full.icon(IconName::Maximize2);
        full = full.label(t("game.media.fullscreen"));
        let on_f = cx.listener(move |this, _, w, cx| this.open_screenshot(ix, w, cx));
        let on_s = cx.listener(move |this, _, w, cx| this.open_screenshot(ix, w, cx));
        let mut s = div().id("media-screenshot-stage");
        s = s.debug_selector(|| "media-screenshot-stage".into());
        s = s.role(Role::Button).aria_label(t("game.media.fullscreen"));
        s = s.keyboard_focusable(cx).relative().w_full();
        s = s.aspect_ratio(16. / 9.).rounded(rad).overflow_hidden();
        s = s.bg(muted).border_1().border_color(border).cursor_pointer();
        let mut corner = div().absolute().top_2p5().right_2p5();
        corner = corner.child(full.on_click(on_f));
        s = s.child(art).child(corner).on_click(on_s);
        let mut bar = h_flex().w_full().items_center().justify_end().gap_1p5();
        let cnt = div().text_xs().text_color(self.ink.panel_muted);
        bar = bar.child(cnt.child(format!("{} / {total}", trailers + ix + 1)));
        let nav = |id, ic, key, d| {
            let mut b = Button::new(id).ghost().xsmall().icon(ic);
            b = b.accessibility_label(t(key));
            b.on_click(cx.listener(move |this, _, _, cx| {
                this.step_media(d, cx);
            }))
        };
        let (p_k, n_k) = ("game.screenshots.previous", "game.screenshots.next");
        bar = bar.child(nav("media-prev", IconName::ChevronLeft, p_k, -1));
        bar = bar.child(nav("media-next", IconName::ChevronRight, n_k, 1));
        let col = v_flex().flex_1().min_w_0().w_full().gap_1p5();
        col.child(s).child(bar).into_any_element()
    }

    fn render_media_rail(
        &self,
        active: MediaSelection,
        videos: &[Video],
        shots: &[String],
        rail_w: Option<f32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = cx.theme();
        let (rad, bdr, pri, mbg) = (th.radius, th.border, th.primary, th.muted);
        let (act, hov, muted) = (th.list_active, th.secondary_hover, self.ink.panel_muted);
        let (dk, lt) = (
            (th.background, th.foreground),
            (th.foreground, th.background),
        );
        let (s_bg, fg) = if th.mode.is_dark() { dk } else { lt };
        let scrim = s_bg.opacity(0.72);
        let max_tr = if shots.is_empty() { 4 } else { 2 };
        let mut tr = Vec::new();
        for (ix, v) in videos.iter().take(max_tr).enumerate() {
            let sel = active == MediaSelection::Trailer(ix);
            let thumb = match v.thumbnail.as_deref() {
                Some(u) => self.media_art(u, 480, cx),
                None => art_missing(cx),
            };
            let title: SharedString = if v.name.trim().is_empty() {
                t("game.trailer.title_one")
            } else {
                v.name.clone().into()
            };
            let mut mini = div().w(rems(4.25)).aspect_ratio(16. / 9.);
            mini = mini.flex_shrink_0().rounded_sm().overflow_hidden();
            let mut name = div().min_w_0().truncate().text_xs().font_semibold();
            name = name.text_color(self.ink.text).child(title.clone());
            let ic = Icon::new(IconName::Play).xsmall().text_color(muted);
            let info = v_flex().flex_1().min_w_0().gap_0p5().child(name).child(ic);
            let (bc, bg) = (if sel { pri } else { bdr }, if sel { act } else { mbg });
            let mut row = h_flex().id(("media-trailer", ix)).role(Role::Button);
            row = row.aria_label(title).keyboard_focusable(cx);
            row = row.w_full().min_w_0().items_center().gap_2().p_1p5();
            row = row.rounded(rad).border_1().border_color(bc).bg(bg);
            row = row.cursor_pointer().hover(move |s| s.bg(hov));
            row = row.child(mini.bg(mbg).child(thumb)).child(info);
            let sel_t = MediaSelection::Trailer(ix);
            let f = cx.listener(move |t, _, _, cx| t.select_media(sel_t, cx));
            tr.push(row.on_click(f).into_any_element());
        }
        let shown = shots.len().min(RAIL_SHOTS);
        let more = (shots.len() > RAIL_SHOTS).then(|| shots.len() - RAIL_SHOTS + 1);
        let mut st = Vec::new();
        for (ix, url) in shots.iter().take(shown).enumerate() {
            let ex = more.filter(|_| ix + 1 == shown);
            let thumb = self.media_art(url, 480, cx);
            let (i_s, c_s) = ((ix + 1).to_string(), shots.len().to_string());
            let args = [("index", i_s.as_str()), ("count", c_s.as_str())];
            let aria = t_args("game.screenshots.counter", &args);
            let bc = if active == MediaSelection::Screenshot(ix) {
                pri
            } else {
                bdr
            };
            let mut tile = div().id(("media-shot", ix));
            tile = tile.debug_selector(move || format!("media-shot-{ix}"));
            tile = tile.role(Role::Button).aria_label(aria);
            tile = tile.keyboard_focusable(cx).relative().w_full().min_w_0();
            tile = tile.aspect_ratio(16. / 9.).rounded_md().overflow_hidden();
            tile = tile.bg(mbg).border_2().border_color(bc);
            tile = tile.cursor_pointer().child(thumb).when_some(ex, |el, n| {
                let mut b = div().absolute().top_0().left_0().size_full();
                b = b.flex().items_center().justify_center().bg(scrim);
                b = b.text_color(fg).text_sm().font_bold();
                let ns = n.to_string();
                el.child(b.child(t_args("game.screenshots.more", &[("count", &ns)])))
            });
            let sel_s = MediaSelection::Screenshot(ix);
            let click = cx.listener(move |t, _, w, cx| {
                if ex.is_some() {
                    t.open_screenshot(ix, w, cx);
                } else {
                    t.select_media(sel_s, cx);
                }
            });
            st.push(tile.on_click(click).into_any_element());
        }
        let mut col = v_flex().flex_shrink_0().min_w_0().gap_2();
        col = match rail_w {
            Some(w) => col.w(rems(w)),
            None => col.w_full(),
        };
        let head = |lbl, r: AnyElement| {
            let h = h_flex().w_full().items_center().justify_between();
            h.child(super::caption(lbl, muted)).child(r)
        };
        if !tr.is_empty() {
            let (a, b) = ("game.trailer.title_one", "game.trailer.title_other");
            let k = if videos.len() == 1 { a } else { b };
            let mut cnt = div().text_xs().text_color(muted);
            cnt = cnt.child(videos.len().to_string());
            let list = v_flex().w_full().gap_1p5().children(tr);
            col = col.child(head(t(k), cnt.into_any_element())).child(list);
        }
        if !st.is_empty() {
            let cnt_s = shots.len().to_string();
            let mut all = Button::new("media-all-shots").ghost().xsmall();
            all = all.label(t_args("game.media.all_shots", &[("count", &cnt_s)]));
            all = all.on_click(cx.listener(|t, _, w, cx| t.open_screenshot(0, w, cx)));
            let h = head(t("game.info.tab_screenshots"), all.into_any_element());
            let cols = if rail_w.is_some() { 2 } else { 4 };
            let grid = div().w_full().grid().grid_cols(cols).gap_1p5();
            col = col.child(h).child(grid.children(st));
        }
        col.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::MediaSelection::{Screenshot as S, Trailer as T};

    #[test]
    fn selection_and_stepping_cover_trailers_and_screenshots() {
        assert_eq!(T(0).resolve(0, 0), None);
        assert_eq!(T(0).resolve(0, 3), Some(S(0)));
        assert_eq!(S(5).resolve(2, 3), Some(T(0)));
        assert_eq!(T(0).step(-1, 2, 3), None);
        assert_eq!(T(1).step(1, 2, 3), Some(S(0)));
        assert_eq!(S(0).step(-1, 2, 3), Some(T(1)));
        assert_eq!(S(2).step(1, 2, 3), None);
    }
}
