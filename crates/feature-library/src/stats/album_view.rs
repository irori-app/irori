//! Memories -> Captures view and shared Memories top chrome.
//!
//! Renders the optional "A year ago" warm strip, the 1-row Captures / Journal
//! control bar with media & game filters (or journal search), and a virtualized
//! 16:9 screenshot & clip gallery that opens the native Lightbox on click.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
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
use irori_ui::components::{
    ArtImage, CapsuleTab, CapsuleTabs, EmptyState, GameCover, art_image, art_img, art_loading,
    clip_length, physical_width,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::{hairline_color, hover_wash};
use irori_ui::{Route, models, navigate};

use super::album::{Album, Shot};
use super::period::Span;
use super::{AlbumMediaFilter, MemoriesMode, StatsView, text};

/// Narrowest a screenshot tile is drawn, in rem.
const TILE_MIN_REM: f32 = 14.;
/// Space between screenshot tiles, in rem.
const GAP_REM: f32 = 1.;
/// Horizontal page padding, in rem.
pub(super) const PAD_REM: f32 = 1.5;

/// One entry of the captures virtualized list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AlbumItem {
    /// A row of 16:9 screenshots/clips.
    Row(usize),
    /// Breathing room below the last row.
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

/// The grid's columns and tile width derived from the available width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct GridLayout {
    pub columns: usize,
    /// Width of one 16:9 tile, in rem.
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

    /// Height of one 16:9 row plus the vertical gap below it, in rem.
    pub fn row_rem(&self) -> f32 {
        self.tile_rem * 9. / 16. + GAP_REM
    }

    pub fn rows(&self, shots: usize) -> usize {
        shots.div_ceil(self.columns)
    }
}

impl StatsView {
    /// Shared Memories top chrome rendered above both Captures and Journal:
    /// optional "A year ago" strip + 1-row mode switcher and view controls.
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

    /// 1-row sub-view control bar: Captures/Journal switcher on left,
    /// context-aware media/game filters or journal search on right.
    fn render_memories_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let captures_count = self.album.as_ref().map_or(0, |a| a.shots.len());
        let journal_count = self.journal.as_ref().map_or(0, |j| j.notes.len());
        let selected_mode = usize::from(self.memories_mode == MemoriesMode::Journal);

        let mode_tabs = CapsuleTabs::new("memories-mode")
            .selected_index(selected_mode)
            .child(
                CapsuleTab::new(t("library.stats.memories.captures"))
                    .icon(IconName::Camera)
                    .badge(captures_count.to_string()),
            )
            .child(
                CapsuleTab::new(t("library.stats.tab.journal"))
                    .icon(IconName::NotebookPen)
                    .badge(journal_count.to_string()),
            )
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                let mode = if *ix == 0 {
                    MemoriesMode::Captures
                } else {
                    MemoriesMode::Journal
                };
                this.set_memories_mode(mode, cx);
            }));

        let right: AnyElement = match self.memories_mode {
            MemoriesMode::Captures => self.render_captures_filters(cx),
            MemoriesMode::Journal => self.render_journal_search_capsule(cx),
        };

        h_flex()
            .w_full()
            .flex_wrap()
            .justify_between()
            .items_center()
            .gap_3()
            .child(mode_tabs)
            .child(right)
            .into_any_element()
    }

    /// Right-hand controls for Captures: media filter tabs (only when clips
    /// exist) and game filter pills (when > 1 game).
    fn render_captures_filters(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(album) = self.album.as_ref() else {
            return div().into_any_element();
        };
        let media_tabs = (album.clips() > 0).then(|| {
            let selected = match self.album_media {
                AlbumMediaFilter::All => 0,
                AlbumMediaFilter::Photos => 1,
                AlbumMediaFilter::Clips => 2,
            };
            CapsuleTabs::new("memories-media")
                .selected_index(selected)
                .child(CapsuleTab::new(t("library.stats.memories.media.all")))
                .child(
                    CapsuleTab::new(t("library.stats.memories.media.photos")).icon(IconName::Image),
                )
                .child(
                    CapsuleTab::new(t("library.stats.memories.media.clips")).icon(IconName::Video),
                )
                .on_click(cx.listener(|this, ix: &usize, _, cx| {
                    let filter = match *ix {
                        1 => AlbumMediaFilter::Photos,
                        2 => AlbumMediaFilter::Clips,
                        _ => AlbumMediaFilter::All,
                    };
                    this.set_album_media(filter, cx);
                }))
        });

        let game_pills = (album.games.len() > 1).then(|| {
            let library = models(cx).library.read(cx).snapshot.clone();
            self.render_game_filter_pills(album, &library, cx)
        });

        h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(media_tabs)
            .children(game_pills)
            .into_any_element()
    }

    /// Compact game filter pills narrowing Captures to a single game.
    fn render_game_filter_pills(
        &self,
        album: &Album,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (track, active, active_fg, hover, muted, hairline) = (
            theme.secondary,
            theme.foreground,
            theme.background,
            hover_wash(cx),
            theme.muted_foreground,
            hairline_color(cx),
        );

        let pill = |id: ElementId,
                    selected: bool,
                    cover: Option<AnyElement>,
                    label: SharedString,
                    count: usize,
                    pick: Option<GameId>,
                    cx: &mut Context<Self>| {
            let base = if selected {
                h_flex()
                    .id(id)
                    .keyboard_focusable(cx)
                    .flex_shrink_0()
                    .items_center()
                    .gap_1p5()
                    .rounded_full()
                    .text_xs()
                    .cursor_pointer()
                    .bg(active)
                    .text_color(active_fg)
            } else {
                capsule_pill(id, track, hover, hairline, cx)
            };
            base.max_w(rems(13.5))
                .pl(if cover.is_some() {
                    rems(0.25)
                } else {
                    rems(0.65)
                })
                .pr_3()
                .py_1()
                .children(cover)
                .child(div().min_w_0().truncate().font_medium().child(label))
                .child(
                    div()
                        .flex_shrink_0()
                        .when(!selected, |d| d.text_color(muted))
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
            let cover = GameCover::new(game.clone())
                .width(rems(1.1))
                .radius(px(3.))
                .into_any_element();
            chips.push(pill(
                ElementId::Name(format!("stats-album-game:{}", id.key()).into()),
                self.album_game.as_ref() == Some(id),
                Some(cover),
                game.title.clone().into(),
                *count,
                Some(id.clone()),
                cx,
            ));
        }

        h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .children(chips)
            .into_any_element()
    }

    /// Memories -> Captures sub-view: shared chrome pinned above the
    /// virtualized 16:9 gallery (or empty state with monitored folder pills).
    pub(super) fn render_memories_captures(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chrome = self.render_memories_chrome(window, cx);
        let body: AnyElement = match self.album.clone() {
            None => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(Spinner::new())
                .into_any_element(),
            Some(album) if self.album_shown.is_empty() => self.render_album_empty(&album, cx),
            Some(_) => self.render_album_grid(window, cx),
        };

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

    /// Centered empty state for Captures: clickable monitored folder pills and
    /// a quick "All time" button (or filter reset when shots exist in period).
    fn render_album_empty(&self, album: &Album, cx: &mut Context<Self>) -> AnyElement {
        if !album.shots.is_empty() {
            let empty =
                EmptyState::new(IconName::Camera, t("library.stats.memories.empty_filtered"))
                    .action(
                        Button::new("memories-captures-reset-filter")
                            .small()
                            .outline()
                            .rounded_full()
                            .label(t("library.stats.memories.media.all"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.album_media = AlbumMediaFilter::All;
                                this.album_game = None;
                                this.refresh_album_shown();
                                cx.notify();
                            })),
                    );
            return div().flex_1().min_h_0().child(empty).into_any_element();
        }

        let theme = cx.theme();
        let (pill_bg, hover, hairline, muted) = (
            theme.secondary,
            hover_wash(cx),
            hairline_color(cx),
            theme.muted_foreground,
        );
        let title = if album.period.span == Span::All {
            t("library.stats.album.empty.title_all")
        } else {
            t_args(
                "library.stats.album.empty.title",
                &[("period", &text::period(&album.period))],
            )
        };
        let mut state = EmptyState::new(IconName::Camera, title)
            .description(t("library.stats.album.empty.description"));
        if self.span != Span::All {
            state = state.action(
                Button::new("memories-captures-all-time")
                    .small()
                    .outline()
                    .rounded_full()
                    .label(t("library.stats.span.all"))
                    .on_click(cx.listener(|this, _, _, cx| this.set_span(Span::All, cx))),
            );
        }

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
                        let label: SharedString = folder.display().to_string().into();
                        capsule_pill(
                            ("memories-folder-pill", ix).into(),
                            pill_bg,
                            hover,
                            hairline,
                            cx,
                        )
                        .max_w(rems(32.))
                        .px_3()
                        .py_1()
                        .text_color(muted)
                        .on_click(move |_, _, cx| cx.reveal_path(&path))
                        .child(Icon::new(IconName::FolderOpen).xsmall().flex_shrink_0())
                        .child(div().min_w_0().truncate().child(label))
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

    /// Virtualized 16:9 gallery grid beneath the pinned Memories chrome.
    fn render_album_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let rem = window.rem_size();
        let width = if self.album_width > px(0.) {
            self.album_width
        } else {
            irori_ui::style::visible_size(window).width
        };
        let layout = GridLayout::for_width(f32::from(width) / f32::from(rem) - 2. * PAD_REM);
        let rows = layout.rows(self.album_shown.len());
        let mut items: Vec<AlbumItem> = (0..rows).map(AlbumItem::Row).collect();
        items.push(AlbumItem::End);
        let sizes: Vec<Size<Pixels>> = items
            .iter()
            .map(|item| size(px(0.), rem * item.height_rem(&layout)))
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
        .top_0()
        .left_0()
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
        let items = self.album_items.clone();
        let layout = self.album_layout;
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
        let layout = self.album_layout;
        let shots = self.album_shown.clone();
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
        let theme = cx.theme();
        let (radius, bg, hairline, mono) = (
            theme.radius_lg,
            theme.muted,
            hairline_color(cx),
            theme.mono_font_family.clone(),
        );
        let title: SharedString = library
            .get(&shot.id)
            .map(|g| g.title.clone().into())
            .unwrap_or_else(|| shot.id.app_name.to_string().into());
        let cover = |img: gpui_kit::Img| {
            img.size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        };
        let picture = match art_image(&shot.url, physical, false, cx) {
            ArtImage::Ready(img) => cover(img),
            ArtImage::Loading => art_loading(),
            ArtImage::Missing if shot.video => {
                match game_art(shot, library).and_then(|url| art_img(&url, physical, false, cx)) {
                    Some(img) => cover(img),
                    None => div().size_full().into_any_element(),
                }
            }
            ArtImage::Missing => irori_ui::components::art_missing(cx),
        };

        let clip_pill = shot.video.then(|| {
            h_flex()
                .absolute()
                .top_2()
                .right_2()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(gpui_kit::black().opacity(0.68))
                .border_1()
                .border_color(gpui_kit::white().opacity(0.18))
                .text_color(gpui_kit::white())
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
        let date = text::short_date(shot.day);
        let (reveal, id) = (shot.path.clone(), shot.id.clone());

        div()
            .id(ElementId::Name(format!("stats-shot-{ix}").into()))
            .keyboard_focusable(cx)
            .relative()
            .w(rems(layout.tile_rem))
            .h(rems(layout.tile_rem * 9. / 16.))
            .flex_shrink_0()
            .rounded(radius)
            .overflow_hidden()
            .bg(bg)
            .border_1()
            .border_color(hairline)
            .cursor_pointer()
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
                h_flex()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .pt_6()
                    .pb_2p5()
                    .px_3()
                    .items_end()
                    .justify_between()
                    .gap_2()
                    .bg(scrim)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_semibold()
                            .text_color(gpui_kit::white())
                            .child(title),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(gpui_kit::white().opacity(0.78))
                            .child(date),
                    ),
            )
            .into_any_element()
    }

    /// Show only `game`'s captures, or all games in the period.
    pub(super) fn set_album_game(&mut self, game: Option<GameId>, cx: &mut Context<Self>) {
        self.album_game = game;
        self.refresh_album_shown();
        self.album_scroll
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        cx.notify();
    }

    /// Filter Captures by media kind (All / Photos / Clips).
    pub(super) fn set_album_media(&mut self, media: AlbumMediaFilter, cx: &mut Context<Self>) {
        self.album_media = media;
        self.refresh_album_shown();
        self.album_scroll
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        cx.notify();
    }

    /// Recompute `album_shown` from the active game and media filters, clearing
    /// any out-of-bounds Lightbox index.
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

/// Interactive hairline capsule pill shared by the year-ago strip, game
/// filters, and empty-state folder shortcuts.
pub(super) fn capsule_pill(
    id: ElementId,
    bg: Hsla,
    hover: Hsla,
    hairline: Hsla,
    cx: &App,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .keyboard_focusable(cx)
        .flex_shrink_0()
        .items_center()
        .gap_1p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(hairline)
        .text_xs()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
}

/// Fallback artwork for a clip without an extracted poster frame.
pub(super) fn game_art(shot: &Shot, library: &LibrarySnapshot) -> Option<String> {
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
