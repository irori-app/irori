//! Unified Cinema Media card: 16:9 stage beside an adaptive side rail
//! (stacking below on narrow/compact columns, expanding to multi-column
//! trailers and 3x2 screenshots on ultrawide monitors).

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

/// Default maximum width of the video stage on standard 16:9 screens.
const MAX_VIDEO_STAGE_REM: f32 = 52.;
/// Minimum main-column width (in rem) for a side-by-side media rail.
const SIDE_RAIL_MIN_MAIN_REM: f32 = 50.;
/// Main-column width (in rem) where ultrawide 2-col trailers + 3x2 shots start.
pub(super) const ULTRAWIDE_MAIN_REM: f32 = 84.;
/// Main-column width (in rem) where superwide 3-col trailers start (3440x1440).
pub(super) const SUPERWIDE_MAIN_REM: f32 = 120.;

/// Responsive sizing of the Cinema Media stage and rail for a given main-column width.
#[derive(Debug, Clone, Copy, PartialEq)]
struct MediaLayout {
    /// `None` stacks the rail below the stage; `Some(Some(w))` fixes the side
    /// rail width in rem; `Some(None)` lets the side rail fill remaining width.
    rail: Option<Option<f32>>,
    /// Fixed stage width in rem when the rail grows with `flex_1()`, keeping
    /// the 16:9 player height balanced above the fold.
    stage_w: Option<f32>,
    trailer_cols: u16,
    default_trailers: usize,
    shot_cols: u16,
    shot_count: usize,
}

impl MediaLayout {
    fn for_main(main_rem: f32, has_rail: bool) -> Self {
        if !has_rail {
            return Self {
                rail: None,
                stage_w: None,
                trailer_cols: 1,
                default_trailers: 2,
                shot_cols: 4,
                shot_count: 4,
            };
        }
        if main_rem >= SUPERWIDE_MAIN_REM {
            Self {
                rail: Some(None),
                stage_w: Some((main_rem * 0.52).min(66.)),
                trailer_cols: 3,
                default_trailers: 6,
                shot_cols: 3,
                shot_count: 6,
            }
        } else if main_rem >= ULTRAWIDE_MAIN_REM {
            Self {
                rail: Some(None),
                stage_w: Some((main_rem * 0.56).min(54.)),
                trailer_cols: 2,
                default_trailers: 4,
                shot_cols: 3,
                shot_count: 6,
            }
        } else if main_rem >= SIDE_RAIL_MIN_MAIN_REM {
            let rail_w = if main_rem >= 62. { 18.0 } else { 14.5 };
            Self {
                rail: Some(Some(rail_w)),
                stage_w: None,
                trailer_cols: 1,
                default_trailers: 2,
                shot_cols: 2,
                shot_count: 4,
            }
        } else {
            Self {
                rail: None,
                stage_w: None,
                trailer_cols: if main_rem >= 34. { 2 } else { 1 },
                default_trailers: 2,
                shot_cols: 4,
                shot_count: 4,
            }
        }
    }
}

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

    pub(super) fn select_media(
        &mut self,
        sel: MediaSelection,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        match sel {
            MediaSelection::Trailer(ix) => self.select_trailer(ix, window, cx),
            MediaSelection::Screenshot(ix) => {
                self.pause_trailer(cx);
                self.media_selection = MediaSelection::Screenshot(ix);
                cx.notify();
            }
        }
    }

    fn step_media(
        &mut self,
        d: isize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        let tr = self.extra.ready().map_or(0, |e| e.videos.len());
        let sh = self.screenshots().len();
        let cur = self.media_selection.resolve(tr, sh);
        let Some(sel) = cur.and_then(|c| c.step(d, tr, sh)) else {
            return false;
        };
        self.select_media(sel, window, cx);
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
        let page = self
            .page_rem(window)
            .unwrap_or(super::PAGE_DEFAULT_WIDTH_REM);
        let main_rem = super::main_column_rem(page);
        let layout = MediaLayout::for_main(main_rem, has_rail);
        let stage =
            self.render_media_stage(active, &shots, videos.len(), total, layout.stage_w, cx);
        let rail = has_rail.then(|| self.render_media_rail(active, &videos, &shots, layout, cx));
        let inner = if layout.rail.is_some() {
            h_flex().items_start().gap_4()
        } else {
            v_flex().gap_3()
        };
        let inner = inner.w_full().child(stage).children(rail);
        let card = super::panel(self.ink.panel, cx).p_3().id("game-media-card");
        let card = card.debug_selector(|| "game-media-card".into());
        let on_key = cx.listener(|this, ev: &KeyDownEvent, window, cx| {
            let d = match ev.keystroke.key.as_str() {
                "left" => -1,
                "right" => 1,
                _ => return,
            };
            if this.step_media(d, Some(window), cx) {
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
        stage_w: Option<f32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let MediaSelection::Trailer(_) = active
            && let Some(player) = self.trailer.clone()
        {
            return match stage_w {
                Some(w) => v_flex()
                    .w(rems(w))
                    .flex_shrink_0()
                    .min_w_0()
                    .child(player)
                    .into_any_element(),
                None => {
                    let wrap = div().w_full().max_w(rems(MAX_VIDEO_STAGE_REM));
                    let col = v_flex().flex_1().min_w_0().w_full().items_center();
                    col.child(wrap.child(player)).into_any_element()
                }
            };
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
            b.on_click(cx.listener(move |this, _, window, cx| {
                this.step_media(d, Some(window), cx);
            }))
        };
        let (p_k, n_k) = ("game.screenshots.previous", "game.screenshots.next");
        bar = bar.child(nav("media-prev", IconName::ChevronLeft, p_k, -1));
        bar = bar.child(nav("media-next", IconName::ChevronRight, n_k, 1));
        let col = match stage_w {
            Some(w) => v_flex().w(rems(w)).flex_shrink_0().min_w_0().gap_1p5(),
            None => v_flex().flex_1().min_w_0().w_full().gap_1p5(),
        };
        col.child(s).child(bar).into_any_element()
    }

    fn render_media_rail(
        &self,
        active: MediaSelection,
        videos: &[Video],
        shots: &[String],
        layout: MediaLayout,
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
        let default_tr = if shots.is_empty() {
            layout.default_trailers.max(4)
        } else {
            layout.default_trailers
        };
        let max_tr = if self.trailers_expanded {
            videos.len()
        } else {
            default_tr
        };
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
            let mut name = div()
                .min_w_0()
                .text_xs()
                .font_semibold()
                .text_color(self.ink.text);
            name = if layout.trailer_cols >= 2 {
                name.line_clamp(2)
            } else {
                name.truncate()
            };
            let ic = Icon::new(IconName::Play).xsmall().text_color(muted);
            let info = v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(name.child(title.clone()))
                .child(ic);
            let (bc, bg) = (if sel { pri } else { bdr }, if sel { act } else { mbg });
            let mut row = h_flex().id(("media-trailer", ix)).role(Role::Button);
            row = row.aria_label(title).keyboard_focusable(cx);
            row = row.w_full().min_w_0().items_center().gap_2().p_1p5();
            row = row.rounded(rad).border_1().border_color(bc).bg(bg);
            row = row.cursor_pointer().hover(move |s| s.bg(hov));
            row = row.child(mini.bg(mbg).child(thumb)).child(info);
            let sel_t = MediaSelection::Trailer(ix);
            let f = cx.listener(move |t, _, window, cx| t.select_media(sel_t, Some(window), cx));
            tr.push(row.on_click(f).into_any_element());
        }
        let shown = shots.len().min(layout.shot_count);
        let more = (shots.len() > layout.shot_count).then(|| shots.len() - layout.shot_count + 1);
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
                    t.select_media(sel_s, Some(w), cx);
                }
            });
            st.push(tile.on_click(click).into_any_element());
        }
        let mut col = v_flex().min_w_0().gap_2p5();
        col = match layout.rail {
            Some(Some(w)) => col.w(rems(w)).flex_shrink_0(),
            Some(None) => col.flex_1().min_w(rems(20.)),
            None => col.w_full(),
        };
        let head = |lbl, r: AnyElement| {
            let h = h_flex().w_full().items_center().justify_between();
            h.child(super::caption(lbl, muted)).child(r)
        };
        if !tr.is_empty() {
            let (a, b) = ("game.trailer.title_one", "game.trailer.title_other");
            let k = if videos.len() == 1 { a } else { b };
            let right: AnyElement = if videos.len() > default_tr {
                let cnt_s = videos.len().to_string();
                let lbl = if self.trailers_expanded {
                    t("game.media.fewer_trailers")
                } else {
                    t_args("game.media.all_trailers", &[("count", &cnt_s)])
                };
                Button::new("media-all-trailers")
                    .ghost()
                    .xsmall()
                    .label(lbl)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.trailers_expanded = !this.trailers_expanded;
                        cx.notify();
                    }))
                    .into_any_element()
            } else {
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(videos.len().to_string())
                    .into_any_element()
            };
            let list = if layout.trailer_cols > 1 {
                div()
                    .w_full()
                    .grid()
                    .grid_cols(layout.trailer_cols)
                    .gap_2()
                    .children(tr)
            } else {
                v_flex().w_full().gap_1p5().children(tr)
            };
            col = col.child(head(t(k), right)).child(list);
        }
        if !st.is_empty() {
            let cnt_s = shots.len().to_string();
            let mut all = Button::new("media-all-shots").ghost().xsmall();
            all = all.label(t_args("game.media.all_shots", &[("count", &cnt_s)]));
            all = all.on_click(cx.listener(|t, _, w, cx| t.open_screenshot(0, w, cx)));
            let h = head(t("game.info.tab_screenshots"), all.into_any_element());
            let grid = div().w_full().grid().grid_cols(layout.shot_cols).gap_1p5();
            col = col.child(h).child(grid.children(st));
        }
        col.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::MediaLayout;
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

    #[test]
    fn media_layout_adapts_from_compact_to_superwide() {
        // 1366x768 two-column main (~36 rem): stacks rail below stage so video stays wide.
        let compact = MediaLayout::for_main(36., true);
        assert_eq!(compact.rail, None);
        assert_eq!(compact.shot_cols, 4);

        // 1920x1080 main (~65 rem): side rail at 18 rem, 2x2 shots.
        let hd = MediaLayout::for_main(65., true);
        assert_eq!(hd.rail, Some(Some(18.0)));
        assert_eq!(hd.trailer_cols, 1);
        assert_eq!(hd.shot_count, 4);

        // 2560x1080 main (~100 rem): flexible rail, 2-col trailers, 3x2 shots, capped stage.
        let uw = MediaLayout::for_main(100., true);
        assert_eq!(uw.rail, Some(None));
        assert_eq!(uw.stage_w, Some(54.));
        assert_eq!(uw.trailer_cols, 2);
        assert_eq!(uw.shot_cols, 3);
        assert_eq!(uw.shot_count, 6);

        // 3440x1440 main (~141 rem): 3-col trailers (up to 6 visible), stage capped at 66 rem.
        let sw = MediaLayout::for_main(141., true);
        assert_eq!(sw.rail, Some(None));
        assert_eq!(sw.stage_w, Some(66.));
        assert_eq!(sw.trailer_cols, 3);
        assert_eq!(sw.default_trailers, 6);
    }
}
