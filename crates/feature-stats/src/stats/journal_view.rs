//! Memories -> Journal sub-view.

use std::path::Path;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window,
    div, list, px, rems,
};
use irori_services::LibrarySnapshot;
use irori_ui::UiColors;
use irori_ui::components::{EmptyState, GameCover, art_img, clip_mark, is_clip, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, panel};
use irori_ui::surface::hover_wash;
use irori_ui::{Route, models, navigate};
use irori_ui_dialogs::journal::shot_url;

use super::album_view::{PAD_REM, PeriodEmptySpec, capsule_pill, memories_shell};
use super::hero::{
    col_grow, cover_thumb, dotted_row, game_title, hairline_btn, label_stack, mono_xs, muted_xs,
    row_mid, shot_frame, stop_left, trunc, wrap_row,
};
use super::journal::Note;
use super::{StatsView, text};

const CARD_SHOTS: usize = 5;
const SHOT_REM: f32 = 6.5;
const COVER_REM: f32 = 3.5;

impl StatsView {
    pub(super) fn render_year_ago_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self
            .discoveries
            .as_ref()
            .and_then(|d| d.memories.as_ref())
            .filter(|m| !m.games.is_empty() || !m.notes.is_empty())?;
        let library = models(cx).library.read(cx).snapshot.clone();
        let c = UiColors::of(cx);
        let accent_fg = legible(c.primary, &[c.bg], TEXT_CONTRAST, cx);
        let pill_hover = hover_wash(cx);
        let label = t_args(
            "library.stats.memories.year_ago",
            &[
                ("from", &text::short_date(m.from)),
                ("to", &text::short_date(m.to)),
            ],
        );
        let game_chips = m.games.iter().take(3).filter_map(|(id, secs)| {
            let game = library.get(id)?;
            let sheet_id = id.clone();
            Some(
                capsule_pill(
                    ElementId::Name(format!("memories-year-ago:{}", id.key()).into()),
                    c.bg.opacity(0.6),
                    pill_hover,
                    c.hairline,
                    cx,
                )
                .max_w(rems(15.))
                .pl_1()
                .pr_3()
                .py_0p5()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_game_sheet(sheet_id.clone(), window, cx)
                }))
                .child(cover_thumb(game, 1.1, 3.))
                .child(trunc(game.title.clone()).font_medium())
                .child(mono_xs(text::duration(*secs), c.muted, cx).flex_shrink_0()),
            )
        });
        let quote = m
            .notes
            .first()
            .map(|(_, _, words)| muted_xs(format!("“{words}”"), cx).flex_1().min_w(rems(10.)));
        Some(
            wrap_row(0.625)
                .w_full()
                .px_3()
                .py_2()
                .rounded(cx.theme().radius_lg)
                .bg(c.primary.opacity(0.08))
                .border_1()
                .border_color(c.primary.opacity(0.28))
                .child(
                    row_mid(0.375)
                        .flex_shrink_0()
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

    fn recent_note_games(&self, cx: &Context<Self>) -> Vec<(irori_core::GameId, String)> {
        let library = models(cx).library.read(cx).snapshot.clone();
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        if let Some(history) = &self.history {
            let mut recent: Vec<_> = history
                .last_session
                .iter()
                .filter_map(|(id, day)| Some((*day, id.clone(), library.get(id)?.title.clone())))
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
                if seen.insert(game.id()) {
                    out.push((game.id(), game.title.clone()));
                }
            }
        }
        out
    }

    fn render_new_note_button(&self, id: &'static str, cx: &Context<Self>) -> Option<AnyElement> {
        let games = self.recent_note_games(cx);
        if games.is_empty() {
            return None;
        }
        let today = Self::today();
        let date = text::long_date(today);
        let base = hairline_btn(
            id,
            IconName::Plus,
            t("library.stats.journal.new_note"),
            Some(UiColors::of(cx).secondary),
            cx,
        );
        if games.len() == 1 {
            let (gid, title) = games.into_iter().next()?;
            return Some(
                base.on_click(move |_, w, cx| {
                    irori_ui_dialogs::journal::open_editor(
                        gid.clone(),
                        today,
                        None,
                        &title,
                        &date,
                        w,
                        cx,
                    );
                })
                .into_any_element(),
            );
        }
        Some(
            base.dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    games.iter().fold(menu, |m, (gid, title)| {
                        let (gid, gt, gd) = (gid.clone(), title.clone(), date.clone());
                        m.item(
                            PopupMenuItem::new(title.clone())
                                .icon(Icon::new(IconName::Gamepad2))
                                .on_click(move |_, w, cx| {
                                    irori_ui_dialogs::journal::open_editor(
                                        gid.clone(),
                                        today,
                                        None,
                                        &gt,
                                        &gd,
                                        w,
                                        cx,
                                    );
                                }),
                        )
                    })
                })
                .into_any_element(),
        )
    }

    pub(super) fn render_journal_search_capsule(&self, cx: &Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        wrap_row(0.5)
            .children(self.render_new_note_button("memories-journal-new-note", cx))
            .child(
                div()
                    .w(rems(18.))
                    .max_w_full()
                    .px_2p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(c.secondary)
                    .border_1()
                    .border_color(c.hairline)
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

    pub(super) fn sync_journal_list_state(&mut self) {
        self.journal_list_state
            .reset(self.journal.as_ref().map_or(0, |p| p.notes.len()));
    }

    pub(super) fn render_memories_journal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chrome = self.render_memories_chrome(window, cx);
        let body = match self.journal.clone() {
            None => div().flex_1().min_h_0().into_any_element(),
            Some(page) if page.notes.is_empty() => {
                let state = if !page.query.trim().is_empty() {
                    EmptyState::new(
                        IconName::NotebookPen,
                        t_args(
                            "library.stats.journal.no_match",
                            &[("query", page.query.trim())],
                        ),
                    )
                } else {
                    self.render_period_empty(
                        PeriodEmptySpec {
                            icon: IconName::NotebookPen,
                            btn_id: "memories-journal-all-time",
                            title_all: "library.stats.journal.empty.title_all",
                            title_period: "library.stats.journal.empty.title",
                            description: "library.stats.journal.empty.description",
                            period: page.period,
                        },
                        cx,
                    )
                };
                div().flex_1().min_h_0().child(state).into_any_element()
            }
            Some(_) => {
                let weak = cx.entity().downgrade();
                let list_el = list(self.journal_list_state.clone(), move |ix, window, cx| {
                    weak.upgrade().map_or_else(
                        || div().into_any_element(),
                        |entity| {
                            entity.update(cx, |this, cx| this.render_journal_row_at(ix, window, cx))
                        },
                    )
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
        memories_shell(chrome, body)
    }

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
        let library = models(cx).library.read(cx).snapshot.clone();
        div()
            .w_full()
            .px(rems(PAD_REM))
            .pb(if ix + 1 == page.notes.len() {
                rems(PAD_REM)
            } else {
                rems(0.75)
            })
            .child(self.render_note_card(ix, note, &library, window, cx))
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
        let c = UiColors::of(cx);
        let (radius, hover) = (cx.theme().radius, cx.theme().list_hover);
        let title = game_title(&note.id, library);
        let mut facts = vec![text::long_date(note.day)];
        facts.extend(irori_ui_dialogs::journal::time_label(note.entry.time));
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
                let mark = is_clip(clip_path).then(|| clip_mark(clip_path, cx));
                let target_path = path.clone();
                stop_left(shot_frame(
                    ElementId::Name(format!("journal-note-{ix}-shot-{shot_ix}").into()),
                    SHOT_REM,
                    radius,
                    cx,
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_lightbox_path(Path::new(&target_path), window, cx);
                }))
                .children(image)
                .children(mark)
                .into_any_element()
            })
            .collect();

        let cover = library.get(&note.id).cloned().map(|g| {
            let sheet_id = note.id.clone();
            stop_left(
                div()
                    .id(("journal-note-cover", ix))
                    .keyboard_focusable(cx)
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .cursor_pointer(),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_game_sheet(sheet_id.clone(), window, cx);
            }))
            .child(GameCover::new(g).width(rems(COVER_REM)))
        });

        let heading = (!note.entry.title.is_empty()).then(|| note.entry.title.clone());
        let body_text = (!note.entry.text.trim().is_empty()).then(|| note.entry.text.clone());
        let (edit_id, note_id, day, game_id) = (
            note.id.clone(),
            note.entry.id.clone(),
            note.day,
            note.id.clone(),
        );
        let (date, open_title) = (text::long_date(day), title.clone());

        panel(cx)
            .id(("journal-note", ix))
            .keyboard_focusable(cx)
            .w_full()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(cx.listener(move |_, _, window, cx| {
                irori_ui_dialogs::journal::open_editor(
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
                        col_grow(0.5)
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_start()
                                    .justify_between()
                                    .gap_3()
                                    .child(label_stack(
                                        trunc(title).text_sm().font_semibold(),
                                        Some(dotted_row(facts, c.muted)),
                                    ))
                                    .child(
                                        stop_left(div().flex_shrink_0()).child(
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
                            .when_some(heading, |col, h| {
                                col.child(div().w_full().text_sm().font_semibold().child(h))
                            })
                            .when(note.entry.is_waiting(), |col| {
                                col.child(
                                    row_mid(0.25)
                                        .text_xs()
                                        .text_color(c.warn_fg)
                                        .child(Icon::new(IconName::Bookmark).xsmall())
                                        .child(t("library.stats.journal.marked")),
                                )
                            })
                            .when_some(body_text, |col, text| {
                                col.child(div().w_full().text_sm().child(text))
                            })
                            .when(!shots.is_empty(), |col| {
                                col.child(wrap_row(0.5).pt_1().children(shots))
                            }),
                    ),
            )
            .into_any_element()
    }
}
