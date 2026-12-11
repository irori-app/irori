//! Memories -> Journal sub-view.
//!
//! Shares the pinned Memories top chrome (optional "A year ago" strip +
//! Captures/Journal switcher + capsule search), then renders each day note
//! inside a measured-height `gpui_kit::list` so long notes never clip or
//! overlap. Clicking a note opens the note editor; clicking a cover opens the
//! game breakdown sheet; clicking a linked screenshot opens the native
//! Lightbox.

use std::path::Path;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, MouseButton, ObjectFit,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window,
    div, list, px, rems,
};
use irori_services::LibrarySnapshot;
use irori_ui::components::{EmptyState, GameCover, art_img, clip_mark, is_clip, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::journal::shot_url;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, panel};
use irori_ui::surface::{hairline_color, hover_wash};
use irori_ui::{Route, models, navigate};

use super::album_view::{PAD_REM, capsule_pill};
use super::hero::dotted;
use super::journal::Note;
use super::period::Span;
use super::{StatsView, text};

/// Most linked screenshots shown on a note card.
const CARD_SHOTS: usize = 5;
/// Width of a linked screenshot thumbnail, in rem.
const SHOT_REM: f32 = 6.5;
/// Width of the mini game cover on a note card, in rem.
const COVER_REM: f32 = 3.5;

impl StatsView {
    /// Sleek 1-row warm-tinted "A year ago" strip shown at the top of Memories
    /// when history or journal notes exist from a year ago.
    pub(super) fn render_year_ago_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self
            .discoveries
            .as_ref()
            .and_then(|d| d.memories.as_ref())
            .filter(|m| !m.games.is_empty() || !m.notes.is_empty())?;
        let library = models(cx).library.read(cx).snapshot.clone();
        let theme = cx.theme();
        let primary = theme.primary;
        let accent_fg = legible(primary, &[theme.background], TEXT_CONTRAST, cx);
        let (pill_bg, pill_hover, hairline, muted, mono) = (
            theme.background.opacity(0.6),
            hover_wash(cx),
            hairline_color(cx),
            theme.muted_foreground,
            theme.mono_font_family.clone(),
        );
        let label = t_args(
            "library.stats.memories.year_ago",
            &[
                ("from", &text::short_date(m.from)),
                ("to", &text::short_date(m.to)),
            ],
        );

        let game_chips: Vec<AnyElement> = m
            .games
            .iter()
            .take(3)
            .filter_map(|(id, secs)| {
                let game = library.get(id)?;
                let sheet_id = id.clone();
                let cover = GameCover::new(game.clone()).width(rems(1.1)).radius(px(3.));
                Some(
                    capsule_pill(
                        ElementId::Name(format!("memories-year-ago:{}", id.key()).into()),
                        pill_bg,
                        pill_hover,
                        hairline,
                        cx,
                    )
                    .max_w(rems(15.))
                    .pl_1()
                    .pr_3()
                    .py_0p5()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_game_sheet(sheet_id.clone(), window, cx);
                    }))
                    .child(cover)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_medium()
                            .child(game.title.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(mono.clone())
                            .text_color(muted)
                            .child(text::duration(*secs)),
                    )
                    .into_any_element(),
                )
            })
            .collect();

        let quote = m.notes.first().map(|(_, _, words)| {
            div()
                .flex_1()
                .min_w(rems(10.))
                .truncate()
                .text_xs()
                .text_color(muted)
                .child(format!("“{words}”"))
        });

        Some(
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap_2p5()
                .px_3()
                .py_2()
                .rounded(theme.radius_lg)
                .bg(primary.opacity(0.08))
                .border_1()
                .border_color(primary.opacity(0.28))
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_semibold()
                        .text_color(accent_fg)
                        .child(Icon::new(IconName::Sparkles).xsmall().text_color(accent_fg))
                        .child(label),
                )
                .children(game_chips)
                .children(quote)
                .into_any_element(),
        )
    }

    /// Recently played games offered in the quick `New note` picker (newest first).
    fn recent_note_games(&self, cx: &Context<Self>) -> Vec<(irori_core::GameId, String)> {
        let library = models(cx).library.read(cx).snapshot.clone();
        let mut out: Vec<(irori_core::GameId, String)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        if let Some(history) = &self.history {
            let mut recent: Vec<_> = history
                .last_session
                .iter()
                .filter_map(|(id, day)| {
                    let game = library.get(id)?;
                    Some((*day, id.clone(), game.title.clone()))
                })
                .collect();
            irori_core::util::sort_by(&mut recent, |a, b| {
                b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2))
            });
            for (_, id, title) in recent.into_iter().take(8) {
                if seen.insert(id.clone()) {
                    out.push((id, title));
                }
            }
        }
        if out.is_empty() {
            for game in library.games.iter().take(8) {
                let id = game.id();
                if seen.insert(id.clone()) {
                    out.push((id, game.title.clone()));
                }
            }
        }
        out
    }

    /// Compact `New note` button opening the journal editor for a recently played game.
    fn render_new_note_button(&self, id: &'static str, cx: &Context<Self>) -> Option<AnyElement> {
        let games = self.recent_note_games(cx);
        if games.is_empty() {
            return None;
        }
        let today = Self::today();
        let date = text::long_date(today);
        let base = Button::new(id)
            .ghost()
            .small()
            .rounded_full()
            .bg(cx.theme().secondary)
            .border_1()
            .border_color(hairline_color(cx))
            .icon(Icon::new(IconName::Plus))
            .label(t("library.stats.journal.new_note"));
        if games.len() == 1 {
            let (game_id, title) = games.into_iter().next()?;
            return Some(
                base.on_click(move |_, window, cx| {
                    irori_ui::journal::open_editor(
                        game_id.clone(),
                        today,
                        None,
                        &title,
                        &date,
                        window,
                        cx,
                    );
                })
                .into_any_element(),
            );
        }
        Some(
            base.dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for (game_id, title) in &games {
                        let (gid, gtitle, gdate) = (game_id.clone(), title.clone(), date.clone());
                        menu = menu.item(
                            PopupMenuItem::new(title.clone())
                                .icon(Icon::new(IconName::Gamepad2))
                                .on_click(move |_, window, cx| {
                                    irori_ui::journal::open_editor(
                                        gid.clone(),
                                        today,
                                        None,
                                        &gtitle,
                                        &gdate,
                                        window,
                                        cx,
                                    );
                                }),
                        );
                    }
                    menu
                })
                .into_any_element(),
        )
    }

    /// Tonal capsule search field + quick `New note` trigger for Memories -> Journal.
    pub(super) fn render_journal_search_capsule(&self, cx: &Context<Self>) -> AnyElement {
        h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(self.render_new_note_button("memories-journal-new-note", cx))
            .child(
                div()
                    .w(rems(18.))
                    .max_w_full()
                    .px_2p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(cx.theme().secondary)
                    .border_1()
                    .border_color(hairline_color(cx))
                    .child(
                        Input::new(&self.journal_query)
                            .small()
                            .appearance(false)
                            .prefix(Icon::new(IconName::Search).small())
                            .cleanable(true),
                    ),
            )
            .into_any_element()
    }

    /// Keep `journal_list_state` synchronized with the current note count so
    /// GPUI measures every note card at its true height.
    pub(super) fn sync_journal_list_state(&mut self) {
        let count = self.journal.as_ref().map_or(0, |page| page.notes.len());
        self.journal_list_state.reset(count);
    }

    /// Memories -> Journal sub-view: shared top chrome pinned above either a
    /// minimal empty state or a measured-height `gpui_kit::list` of note cards.
    pub(super) fn render_memories_journal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chrome = self.render_memories_chrome(window, cx);
        let body: AnyElement = match self.journal.clone() {
            None => div().flex_1().min_h_0().into_any_element(),
            Some(page) if page.notes.is_empty() => {
                let searched = !page.query.trim().is_empty();
                let title = if searched {
                    t_args(
                        "library.stats.journal.no_match",
                        &[("query", page.query.trim())],
                    )
                } else if page.period.span == Span::All {
                    t("library.stats.journal.empty.title_all")
                } else {
                    t_args(
                        "library.stats.journal.empty.title",
                        &[("period", &text::period(&page.period))],
                    )
                };
                let mut state = EmptyState::new(IconName::NotebookPen, title);
                if !searched {
                    state = state.description(t("library.stats.journal.empty.description"));
                    if self.span != Span::All {
                        state = state.action(
                            Button::new("memories-journal-all-time")
                                .small()
                                .outline()
                                .rounded_full()
                                .label(t("library.stats.span.all"))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.set_span(Span::All, cx)),
                                ),
                        );
                    }
                }
                div().flex_1().min_h_0().child(state).into_any_element()
            }
            Some(_) => {
                let weak = cx.entity().downgrade();
                let list_el = list(self.journal_list_state.clone(), move |ix, window, cx| {
                    let Some(entity) = weak.upgrade() else {
                        return div().into_any_element();
                    };
                    entity.update(cx, |this, cx| this.render_journal_row_at(ix, window, cx))
                })
                .size_full();
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(list_el)
                    .into_any_element()
            }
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

    /// Render a single measured-height note row for `gpui_kit::list`.
    fn render_journal_row_at(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(page) = self.journal.clone() else {
            return div().into_any_element();
        };
        let Some(note) = page.notes.get(ix) else {
            return div().into_any_element();
        };
        let is_last = ix + 1 == page.notes.len();
        let library = models(cx).library.read(cx).snapshot.clone();
        let card = self.render_note_card(ix, note, &library, window, cx);

        div()
            .w_full()
            .px(rems(PAD_REM))
            .pb(if is_last { rems(PAD_REM) } else { rems(0.75) })
            .child(card)
            .into_any_element()
    }

    fn render_note_card(
        &self,
        ix: usize,
        note: &Note,
        library: &LibrarySnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (radius, fill, hairline, muted, hover) = (
            theme.radius,
            theme.muted,
            hairline_color(cx),
            theme.muted_foreground,
            theme.list_hover,
        );
        let warning = legible(theme.warning, &[theme.secondary], TEXT_CONTRAST, cx);
        let game = library.get(&note.id).cloned();
        let title = game
            .as_ref()
            .map_or_else(|| note.id.app_name.to_string(), |g| g.title.clone());

        let mut facts = vec![text::long_date(note.day)];
        if let Some(time) = irori_ui::journal::time_label(note.entry.time) {
            facts.push(time);
        }
        if note.seconds > 0 {
            facts.push(t_args(
                "library.stats.journal.played",
                &[("duration", &text::duration(note.seconds))],
            ));
        }

        let shot_width = physical_width(rems(SHOT_REM), window);
        let shots: Vec<AnyElement> = note
            .entry
            .pictures()
            .take(CARD_SHOTS)
            .enumerate()
            .map(|(shot_ix, path)| {
                let image = art_img(&shot_url(path), shot_width, false, cx)
                    .map(|img| img.size_full().object_fit(ObjectFit::Cover));
                let clip_path = Path::new(path.as_str());
                let is_video = is_clip(clip_path);
                let mark = is_video.then(|| clip_mark(clip_path, cx));
                let target_path = path.clone();

                div()
                    .id(ElementId::Name(
                        format!("journal-note-{ix}-shot-{shot_ix}").into(),
                    ))
                    .keyboard_focusable(cx)
                    .relative()
                    .w(rems(SHOT_REM))
                    .h(rems(SHOT_REM * 9. / 16.))
                    .flex_shrink_0()
                    .rounded(radius)
                    .overflow_hidden()
                    .bg(fill)
                    .border_1()
                    .border_color(hairline)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_lightbox_path(Path::new(&target_path), window, cx);
                    }))
                    .children(image)
                    .children(mark)
                    .into_any_element()
            })
            .collect();

        let cover = game.map(|g| {
            let sheet_id = note.id.clone();
            div()
                .id(("journal-note-cover", ix))
                .keyboard_focusable(cx)
                .flex_shrink_0()
                .rounded(px(6.))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_game_sheet(sheet_id.clone(), window, cx);
                }))
                .child(GameCover::new(g).width(rems(COVER_REM)))
                .into_any_element()
        });

        let heading = (!note.entry.title.is_empty()).then(|| note.entry.title.clone());
        let body_text = (!note.entry.text.trim().is_empty()).then(|| note.entry.text.clone());
        let waiting = note.entry.is_waiting();
        let edit_id = note.id.clone();
        let note_id = note.entry.id.clone();
        let day = note.day;
        let date = text::long_date(day);
        let open_title = title.clone();
        let game_id = note.id.clone();

        panel(cx)
            .id(("journal-note", ix))
            .keyboard_focusable(cx)
            .w_full()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(cx.listener(move |_, _, window, cx| {
                irori_ui::journal::open_editor(
                    edit_id.clone(),
                    day,
                    Some(note_id.clone()),
                    &open_title,
                    &date,
                    window,
                    cx,
                )
            }))
            .child(
                h_flex()
                    .w_full()
                    .items_start()
                    .gap_4()
                    .children(cover)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_start()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .child(title),
                                            )
                                            .child(
                                                h_flex()
                                                    .flex_wrap()
                                                    .gap_x_2()
                                                    .gap_y_0p5()
                                                    .items_center()
                                                    .text_xs()
                                                    .text_color(muted)
                                                    .children(dotted(facts, muted)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .child(
                                                Button::new(("journal-open-game", ix))
                                                    .ghost()
                                                    .xsmall()
                                                    .rounded_full()
                                                    .icon(Icon::new(IconName::Gamepad2))
                                                    .label(t("library.stats.journal.open_game"))
                                                    .on_click(move |_, _, cx| {
                                                        cx.stop_propagation();
                                                        navigate(Route::Game(game_id.clone()), cx);
                                                    }),
                                            ),
                                    ),
                            )
                            .when_some(heading, |c, h| {
                                c.child(div().w_full().text_sm().font_semibold().child(h))
                            })
                            .when(waiting, |c| {
                                c.child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .text_xs()
                                        .text_color(warning)
                                        .child(Icon::new(IconName::Bookmark).xsmall())
                                        .child(t("library.stats.journal.marked")),
                                )
                            })
                            .when_some(body_text, |c, text| {
                                c.child(div().w_full().text_sm().child(text))
                            })
                            .when(!shots.is_empty(), |c| {
                                c.child(h_flex().flex_wrap().pt_1().gap_2().children(shots))
                            }),
                    ),
            )
            .into_any_element()
    }
}
