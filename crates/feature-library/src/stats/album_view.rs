//! Memories -> Captures view and shared Memories top chrome.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Pixels, SharedString, Size, Stateful,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, canvas, div,
    linear_color_stop, linear_gradient, px, rems, size,
};
use irori_core::GameId;
use irori_services::LibrarySnapshot;
use irori_ui::UiColors;
use irori_ui::components::{
    ArtImage, CapsuleBtnVariant, CapsuleTab, EmptyState, art_image, art_img, art_loading,
    art_missing, clip_length, physical_width,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::hover_wash;
use irori_ui::{Route, models, navigate};

use super::album::{Album, Shot};
use super::hero::{
    action_btn, between, capsule_tabs, centered, cover_thumb, game_title, pill_box, row_mid,
    shot_frame, trunc, wrap_row, xs,
};
use super::period::{Period, Span};
use super::{AlbumMediaFilter, MemoriesMode, StatsView, text};

const TILE_MIN_REM: f32 = 14.;
const GAP_REM: f32 = 1.;
pub(super) const PAD_REM: f32 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AlbumItem {
    Row(usize),
    End,
}

impl AlbumItem {
    fn height_rem(&self, layout: &GridLayout) -> f32 {
        match self {
            AlbumItem::Row(_) => layout.row_rem(),
            AlbumItem::End => PAD_REM,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct GridLayout {
    pub columns: usize,
    pub tile_rem: f32,
}

impl GridLayout {
    pub fn for_width(width_rem: f32) -> Self {
        let columns = ((width_rem + GAP_REM) / (TILE_MIN_REM + GAP_REM))
            .floor()
            .max(1.) as usize;
        let tile_rem = ((width_rem - GAP_REM * (columns - 1) as f32) / columns as f32).max(1.);
        Self { columns, tile_rem }
    }

    pub fn row_rem(&self) -> f32 {
        self.tile_rem * 9. / 16. + GAP_REM
    }

    pub fn rows(&self, shots: usize) -> usize {
        shots.div_ceil(self.columns)
    }
}

pub(super) fn memories_shell(chrome: AnyElement, body: AnyElement) -> AnyElement {
    v_flex()
        .size_full()
        .min_h_0()
        .child(
            div()
                .flex_shrink_0()
                .w_full()
                .px(rems(PAD_REM))
                .pt(rems(PAD_REM))
                .pb_4()
                .child(chrome),
        )
        .child(body)
        .into_any_element()
}

pub(super) fn dark_scrim_pill(bg_alpha: f32, border_alpha: f32) -> Div {
    pill_box(
        gpui_kit::black().opacity(bg_alpha),
        gpui_kit::white().opacity(border_alpha),
    )
    .text_color(gpui_kit::white())
}

pub(super) fn shot_picture(
    shot: &Shot,
    library: &LibrarySnapshot,
    physical: u32,
    fit: ObjectFit,
    show_missing_for_video: bool,
    cx: &mut App,
) -> AnyElement {
    let render_img = |img: gpui_kit::Img| img.size_full().object_fit(fit).into_any_element();
    match art_image(&shot.url, physical, false, cx) {
        ArtImage::Ready(img) => render_img(img),
        ArtImage::Loading => art_loading(),
        ArtImage::Missing if shot.video => {
            match game_art(shot, library).and_then(|url| art_img(&url, physical, false, cx)) {
                Some(img) => render_img(img),
                None if show_missing_for_video => art_missing(cx),
                None => div().size_full().into_any_element(),
            }
        }
        ArtImage::Missing => art_missing(cx),
    }
}

pub(super) struct PeriodEmptySpec<'a> {
    pub icon: IconName,
    pub btn_id: &'static str,
    pub title_all: &'a str,
    pub title_period: &'a str,
    pub description: &'a str,
    pub period: Period,
}

impl StatsView {
    pub(super) fn render_period_empty(
        &self,
        spec: PeriodEmptySpec<'_>,
        cx: &mut Context<Self>,
    ) -> EmptyState {
        let title = if spec.period.span == Span::All {
            t(spec.title_all)
        } else {
            t_args(
                spec.title_period,
                &[("period", &text::period(&spec.period))],
            )
        };
        let mut state = EmptyState::new(spec.icon, title).description(t(spec.description));
        if self.span != Span::All {
            state = state.action(action_btn(
                spec.btn_id,
                CapsuleBtnVariant::Outline,
                None,
                t("library.stats.span.all"),
                Box::new(cx.listener(|this, _, _, cx| this.set_span(Span::All, cx))),
            ));
        }
        state
    }

    pub(super) fn render_memories_chrome(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .w_full()
            .gap_3()
            .children(self.render_year_ago_strip(cx))
            .child(self.render_memories_controls(cx))
            .into_any_element()
    }

    fn render_memories_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let captures_count = self.album.as_ref().map_or(0, |a| a.shots.len());
        let journal_count = self.journal.as_ref().map_or(0, |j| j.notes.len());
        let mode_tabs = capsule_tabs(
            "memories-mode",
            vec![
                (
                    CapsuleTab::new(t("library.stats.memories.captures"))
                        .icon(IconName::Camera)
                        .badge(captures_count.to_string()),
                    MemoriesMode::Captures,
                ),
                (
                    CapsuleTab::new(t("library.stats.tab.journal"))
                        .icon(IconName::NotebookPen)
                        .badge(journal_count.to_string()),
                    MemoriesMode::Journal,
                ),
            ],
            self.memories_mode,
            false,
            cx,
            Self::set_memories_mode,
        );
        let right = match self.memories_mode {
            MemoriesMode::Captures => self.render_captures_filters(cx),
            MemoriesMode::Journal => self.render_journal_search_capsule(cx),
        };
        between(mode_tabs, right)
            .flex_wrap()
            .gap_3()
            .into_any_element()
    }

    fn render_captures_filters(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(album) = self.album.as_ref() else {
            return div().into_any_element();
        };
        let media_tabs = (album.clips() > 0).then(|| {
            capsule_tabs(
                "memories-media",
                vec![
                    (
                        CapsuleTab::new(t("library.stats.memories.media.all")),
                        AlbumMediaFilter::All,
                    ),
                    (
                        CapsuleTab::new(t("library.stats.memories.media.photos"))
                            .icon(IconName::Image),
                        AlbumMediaFilter::Photos,
                    ),
                    (
                        CapsuleTab::new(t("library.stats.memories.media.clips"))
                            .icon(IconName::Video),
                        AlbumMediaFilter::Clips,
                    ),
                ],
                self.album_media,
                false,
                cx,
                Self::set_album_media,
            )
        });
        let game_pills = (album.games.len() > 1).then(|| {
            let library = models(cx).library.read(cx).snapshot.clone();
            self.render_game_filter_pills(album, &library, cx)
        });
        wrap_row(0.5)
            .children(media_tabs)
            .children(game_pills)
            .into_any_element()
    }

    fn render_game_filter_pills(
        &self,
        album: &Album,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let hover = hover_wash(cx);
        let pill = |id: ElementId,
                    selected: bool,
                    cover: Option<AnyElement>,
                    label: SharedString,
                    count: usize,
                    pick: Option<GameId>,
                    cx: &mut Context<Self>| {
            row_mid(0.375)
                .id(id)
                .keyboard_focusable(cx)
                .flex_shrink_0()
                .rounded_full()
                .text_xs()
                .cursor_pointer()
                .when(selected, |d| d.bg(c.fg).text_color(c.bg))
                .when(!selected, |d| {
                    d.bg(c.secondary)
                        .border_1()
                        .border_color(c.hairline)
                        .hover(move |s| s.bg(hover))
                })
                .max_w(rems(13.5))
                .pl(if cover.is_some() {
                    rems(0.25)
                } else {
                    rems(0.65)
                })
                .pr_3()
                .py_1()
                .children(cover)
                .child(trunc(label).font_medium())
                .child(
                    div()
                        .flex_shrink_0()
                        .when(!selected, |d| d.text_color(c.muted))
                        .child(count.to_string()),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.set_album_game(pick.clone(), cx)))
                .into_any_element()
        };

        let mut chips = vec![pill(
            "stats-album-all".into(),
            self.album_game.is_none(),
            None,
            t("library.stats.album.all_games"),
            album.shots.len(),
            None,
            cx,
        )];
        for (id, count) in &album.games {
            let Some(game) = library.get(id) else {
                continue;
            };
            chips.push(pill(
                ElementId::Name(format!("stats-album-game:{}", id.key()).into()),
                self.album_game.as_ref() == Some(id),
                Some(cover_thumb(game, 1.1, 3.).into_any_element()),
                game.title.clone().into(),
                *count,
                Some(id.clone()),
                cx,
            ));
        }
        wrap_row(0.375).children(chips).into_any_element()
    }

    pub(super) fn render_memories_captures(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chrome = self.render_memories_chrome(window, cx);
        let body = match self.album.clone() {
            None => centered(Spinner::new()),
            Some(album) if self.album_shown.is_empty() => self.render_album_empty(&album, cx),
            Some(_) => self.render_album_grid(window, cx),
        };
        memories_shell(chrome, body)
    }

    fn render_album_empty(&self, album: &Album, cx: &mut Context<Self>) -> AnyElement {
        if !album.shots.is_empty() {
            let empty =
                EmptyState::new(IconName::Camera, t("library.stats.memories.empty_filtered"))
                    .action(action_btn(
                        "memories-captures-reset-filter",
                        CapsuleBtnVariant::Outline,
                        None,
                        t("library.stats.memories.media.all"),
                        Box::new(cx.listener(|this, _, _, cx| {
                            this.album_media = AlbumMediaFilter::All;
                            this.album_game = None;
                            this.refresh_album_shown();
                            cx.notify();
                        })),
                    ));
            return div().flex_1().min_h_0().child(empty).into_any_element();
        }

        let c = UiColors::of(cx);
        let hover = hover_wash(cx);
        let state = self.render_period_empty(
            PeriodEmptySpec {
                icon: IconName::Camera,
                btn_id: "memories-captures-all-time",
                title_all: "library.stats.album.empty.title_all",
                title_period: "library.stats.album.empty.title",
                description: "library.stats.album.empty.description",
                period: album.period,
            },
            cx,
        );
        let folder_pills: Vec<AnyElement> = self
            .screenshots
            .as_ref()
            .map(|index| {
                index
                    .folders
                    .iter()
                    .enumerate()
                    .map(|(ix, folder)| {
                        let path = folder.clone();
                        capsule_pill(
                            ("memories-folder-pill", ix).into(),
                            c.secondary,
                            hover,
                            c.hairline,
                            cx,
                        )
                        .max_w(rems(32.))
                        .px_3()
                        .py_1()
                        .text_color(c.muted)
                        .on_click(move |_, _, cx| cx.reveal_path(&path))
                        .child(Icon::new(IconName::FolderOpen).xsmall().flex_shrink_0())
                        .child(trunc(folder.display().to_string()))
                        .into_any_element()
                    })
                    .collect()
            })
            .unwrap_or_default();

        div()
            .id("memories-captures-empty")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px(rems(PAD_REM))
                    .pb_6()
                    .child(state)
                    .when(!folder_pills.is_empty(), |d| {
                        d.child(
                            h_flex()
                                .max_w(rems(48.))
                                .flex_wrap()
                                .justify_center()
                                .gap_2()
                                .children(folder_pills),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_album_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let rem = window.rem_size();
        let width = if self.album_width > px(0.) {
            self.album_width
        } else {
            irori_ui::style::visible_size(window).width
        };
        let layout = GridLayout::for_width(f32::from(width) / f32::from(rem) - 2. * PAD_REM);
        let mut items: Vec<AlbumItem> = (0..layout.rows(self.album_shown.len()))
            .map(AlbumItem::Row)
            .collect();
        items.push(AlbumItem::End);
        let sizes: Vec<Size<Pixels>> = items
            .iter()
            .map(|i| size(px(0.), rem * i.height_rem(&layout)))
            .collect();
        if *self.album_sizes != sizes {
            self.album_sizes = Rc::new(sizes);
        }
        self.album_items = Rc::new(items);
        self.album_layout = layout;

        let view = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, _, cx| {
                let width = bounds.size.width;
                view.update(cx, |this, cx| {
                    if (this.album_width - width).abs() > px(0.5) {
                        this.album_width = width;
                        cx.notify();
                    }
                })
                .ok();
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full();

        let list = v_virtual_list(
            cx.entity(),
            "stats-album",
            self.album_sizes.clone(),
            |this, range, window, cx| this.render_album_items(range, window, cx),
        )
        .track_scroll(&self.album_scroll)
        .size_full();

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(measure)
            .child(list)
            .into_any_element()
    }

    fn render_album_items(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (items, layout) = (self.album_items.clone(), self.album_layout);
        let library = models(cx).library.read(cx).snapshot.clone();
        range
            .filter_map(|ix| {
                let item = items.get(ix)?;
                let content = match item {
                    AlbumItem::Row(row) => self.render_album_row(*row, &library, window, cx),
                    AlbumItem::End => div().into_any_element(),
                };
                Some(
                    div()
                        .w_full()
                        .h(rems(item.height_rem(&layout)))
                        .px(rems(PAD_REM))
                        .child(content)
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn render_album_row(
        &self,
        row: usize,
        library: &LibrarySnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (layout, shots) = (self.album_layout, self.album_shown.clone());
        let physical = physical_width(rems(layout.tile_rem), window);
        let start = row * layout.columns;
        let end = (start + layout.columns).min(shots.len());
        h_flex()
            .w_full()
            .items_start()
            .gap(rems(GAP_REM))
            .children(
                (start..end)
                    .map(|ix| self.render_shot(ix, &shots[ix], library, layout, physical, cx)),
            )
            .into_any_element()
    }

    fn render_shot(
        &self,
        ix: usize,
        shot: &Shot,
        library: &LibrarySnapshot,
        layout: GridLayout,
        physical: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (radius, mono) = (cx.theme().radius_lg, cx.theme().mono_font_family.clone());
        let title = game_title(&shot.id, library);
        let picture = shot_picture(shot, library, physical, ObjectFit::Cover, false, cx);
        let clip_pill = shot.video.then(|| {
            dark_scrim_pill(0.68, 0.18)
                .absolute()
                .top_2()
                .right_2()
                .gap_1()
                .px_2()
                .py_0p5()
                .text_xs()
                .font_semibold()
                .font_family(mono)
                .child(Icon::new(IconName::Play).xsmall())
                .children(clip_length(&shot.path))
        });
        let scrim = linear_gradient(
            180.,
            linear_color_stop(gpui_kit::black().opacity(0.), 0.),
            linear_color_stop(gpui_kit::black().opacity(0.82), 1.),
        );
        let (reveal, id) = (shot.path.clone(), shot.id.clone());
        shot_frame(
            ElementId::Name(format!("stats-shot-{ix}").into()),
            layout.tile_rem,
            radius,
            cx,
        )
        .on_click(cx.listener(move |this, _, window, cx| this.open_lightbox(ix, window, cx)))
        .context_menu(move |menu, _, _| {
            let (open, reveal, id) = (reveal.clone(), reveal.clone(), id.clone());
            menu.item(
                PopupMenuItem::new(t("library.stats.album.open"))
                    .icon(Icon::new(IconName::ExternalLink))
                    .on_click(move |_, _, cx| cx.open_with_system(&open)),
            )
            .item(
                PopupMenuItem::new(t("library.stats.album.show_in_folder"))
                    .icon(Icon::new(IconName::FolderOpen))
                    .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
            )
            .item(
                PopupMenuItem::new(t("library.stats.album.go_to_game"))
                    .icon(Icon::new(IconName::Gamepad2))
                    .on_click(move |_, _, cx| navigate(Route::Game(id.clone()), cx)),
            )
        })
        .child(picture)
        .children(clip_pill)
        .child(
            between(
                trunc(title)
                    .text_xs()
                    .font_semibold()
                    .text_color(gpui_kit::white()),
                xs(text::short_date(shot.day), gpui_kit::white().opacity(0.78)).flex_shrink_0(),
            )
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .pt_6()
            .pb_2p5()
            .px_3()
            .items_end()
            .bg(scrim),
        )
        .into_any_element()
    }

    fn finish_album_filter(&mut self, cx: &mut Context<Self>) {
        self.refresh_album_shown();
        self.album_scroll
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        cx.notify();
    }

    fn set_album_game(&mut self, game: Option<GameId>, cx: &mut Context<Self>) {
        self.album_game = game;
        self.finish_album_filter(cx);
    }

    fn set_album_media(&mut self, media: AlbumMediaFilter, cx: &mut Context<Self>) {
        self.album_media = media;
        self.finish_album_filter(cx);
    }

    pub(super) fn refresh_album_shown(&mut self) {
        let Some(album) = &self.album else {
            self.album_shown = Arc::default();
            self.lightbox = None;
            return;
        };
        if self
            .album_game
            .as_ref()
            .is_some_and(|g| !album.games.iter().any(|(id, _)| id == g))
        {
            self.album_game = None;
        }
        if album.clips() == 0 && self.album_media != AlbumMediaFilter::All {
            self.album_media = AlbumMediaFilter::All;
        }
        let filtered: Vec<Shot> = album
            .shown(self.album_game.as_ref())
            .into_iter()
            .filter(|s| match self.album_media {
                AlbumMediaFilter::All => true,
                AlbumMediaFilter::Photos => !s.video,
                AlbumMediaFilter::Clips => s.video,
            })
            .collect();
        self.album_shown = Arc::new(filtered);
        if self.lightbox.is_some_and(|ix| ix >= self.album_shown.len()) {
            self.lightbox = None;
        }
    }
}

pub(super) fn capsule_pill(
    id: ElementId,
    bg: Hsla,
    hover: Hsla,
    hairline: Hsla,
    cx: &App,
) -> Stateful<Div> {
    pill_box(bg, hairline)
        .id(id)
        .keyboard_focusable(cx)
        .flex_shrink_0()
        .text_xs()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
}

fn game_art(shot: &Shot, library: &LibrarySnapshot) -> Option<String> {
    let game = library.get(&shot.id)?;
    game.art_background
        .clone()
        .or_else(|| game.art_cover.clone())
}

#[cfg(test)]
mod tests {
    use super::GridLayout;

    #[test]
    fn the_grid_fills_its_width() {
        let narrow = GridLayout::for_width(10.);
        assert_eq!(narrow.columns, 1);
        assert_eq!(narrow.tile_rem, 10.);
        let wide = GridLayout::for_width(60.);
        assert_eq!(wide.columns, 4);
        assert_eq!(wide.tile_rem, (60. - 3.) / 4.);
        assert_eq!(wide.rows(9), 3);
        assert_eq!(wide.rows(0), 0);
    }
}
