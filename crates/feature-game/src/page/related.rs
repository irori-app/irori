//! "More like this": ranked list of genuinely related library games
//! (same series, same studio, or high-specificity shared store tags).
//! Worked out once per library revision and per genre list, not per frame.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_core::GameInfo;
use irori_services::related::{Related, RelatedReason, related_games};
use irori_ui::components::GameCover;
use irori_ui::hooks::GamePanel;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;
use irori_ui::{Route, models, navigate};

use super::ui::{between_row, trunc_xs};
use super::{GamePage, GamePageEvent};
use crate::i18n::playtime_label;
use crate::load::Load;

const SHOWN_MAX: usize = 12;
const COVER_REM: f32 = 5.5;
const COVER_GAP_REM: f32 = 0.75;
const DRAWER_FIT: usize = 3;

#[derive(Default)]
pub(super) struct RelatedCache {
    key: Option<(u64, usize, Vec<String>)>,
    list: Arc<Vec<Related>>,
    offset: usize,
}

impl GamePage {
    fn related(&mut self, game: &GameInfo, cx: &mut Context<Self>) -> Arc<Vec<Related>> {
        let genres = match &self.extra {
            Load::Ready(extra) => extra.genres.clone(),
            _ => Vec::new(),
        };
        let (snapshot, user) = {
            let library = models(cx).library.read(cx);
            (library.snapshot.clone(), library.user.clone())
        };
        let key = (
            snapshot.revision,
            Arc::as_ptr(&user) as usize,
            genres.clone(),
        );
        if self.related.key.as_ref() != Some(&key) {
            self.related.list = Arc::new(related_games(game, &genres, &snapshot, &user, SHOWN_MAX));
            self.related.key = Some(key);
            self.related.offset = 0;
        }
        self.related.list.clone()
    }

    fn related_tiles_and_arrows(
        &mut self,
        game: &GameInfo,
        fit: usize,
        drawer: bool,
        cx: &mut Context<Self>,
    ) -> Option<(Vec<AnyElement>, Option<AnyElement>)> {
        let list = self.related(game, cx);
        if list.is_empty() {
            return None;
        }
        let max_offset = list.len().saturating_sub(fit);
        if self.related.offset > max_offset {
            self.related.offset = max_offset;
        }
        let offset = self.related.offset;
        let ink = self.ink;
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let dot_idle = c.muted.opacity(0.4);
        let in_focus = !drawer && self.panel == Some(GamePanel::Focus);
        let lib = models(cx).library.read(cx);
        let prefix = if drawer { "drawer-related" } else { "related" };

        let tiles = list
            .iter()
            .skip(offset)
            .take(fit)
            .map(|r| {
                let id = r.game.id();
                let key = id.key();
                let mins = lib.playtime_minutes(&id);
                let played = lib.last_played(&id).is_some() || mins > 0;
                let dot_color = if r.game.is_installed {
                    c.success
                } else {
                    dot_idle
                };
                let reason = (!drawer).then(|| match &r.reason {
                    RelatedReason::Series => t("game.related.series"),
                    RelatedReason::Developer(n) | RelatedReason::Publisher(n) => {
                        SharedString::from(n.clone())
                    }
                    RelatedReason::Tags(tags) => SharedString::from(
                        tags.iter().take(2).cloned().collect::<Vec<_>>().join(" · "),
                    ),
                    RelatedReason::Genres(genres) => t_args(
                        "game.related.genres",
                        &[("genres", &genres.join(&t("game.related.separator")))],
                    ),
                });
                let el_id: SharedString = format!("{prefix}:{key}").into();
                let sel = el_id.clone();
                let click_id = id.clone();
                let mut tile = v_flex()
                    .id(ElementId::Name(el_id))
                    .when(!drawer, |d| d.debug_selector(move || sel.to_string()))
                    .keyboard_focusable(cx)
                    .when_else(
                        drawer,
                        |d| d.min_w_0(),
                        |d| d.w(rems(COVER_REM)).flex_shrink_0(),
                    )
                    .gap_1()
                    .cursor_pointer()
                    .rounded_lg()
                    .child(
                        GameCover::new(r.game.clone())
                            .width(rems(COVER_REM))
                            .captioned(true),
                    )
                    .child(
                        trunc_xs(r.game.title.clone(), ink.text)
                            .w_full()
                            .font_semibold(),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_1()
                            .child(div().flex_none().size(px(5.)).rounded_full().bg(dot_color))
                            .child(
                                trunc_xs(playtime_label(mins, played), ink.panel_muted)
                                    .text_size(rems(0.65))
                                    .font_family(mono.clone()),
                            ),
                    )
                    .when_some(reason, |col, text| {
                        col.child(
                            trunc_xs(text, ink.panel_muted)
                                .w_full()
                                .text_size(rems(0.62)),
                        )
                    });
                tile = if in_focus {
                    tile.on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(GamePageEvent::SelectInFocus(click_id.clone()));
                    }))
                } else {
                    tile.on_click(move |_, _, cx| navigate(Route::Game(click_id.clone()), cx))
                };
                tile.into_any_element()
            })
            .collect();

        let (prev_id, next_id) = if drawer {
            ("drawer-related-prev", "drawer-related-next")
        } else {
            ("related-prev", "related-next")
        };
        let nav = |id: &'static str, icon: IconName, disabled: bool, delta: isize| {
            Button::new(id)
                .xsmall()
                .outline()
                .rounded_full()
                .icon(icon)
                .disabled(disabled)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.related.offset = this
                        .related
                        .offset
                        .saturating_add_signed(delta)
                        .min(max_offset);
                    cx.notify();
                }))
        };
        let arrows = (max_offset > 0).then(|| {
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .child(nav(prev_id, IconName::ChevronLeft, offset == 0, -1))
                .child(nav(
                    next_id,
                    IconName::ChevronRight,
                    offset >= max_offset,
                    1,
                ))
                .into_any_element()
        });
        Some((tiles, arrows))
    }

    fn related_header(&self, arrows: Option<AnyElement>) -> impl IntoElement {
        between_row()
            .child(super::section_title(t("game.related.title"), self.ink.text))
            .children(arrows)
    }

    /// Single-row related games card, or `None` when no library game crosses
    /// the similarity bar.
    pub(super) fn render_related(
        &mut self,
        game: &GameInfo,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let page = self
            .page_rem(window)
            .unwrap_or(super::PAGE_DEFAULT_WIDTH_REM);
        let usable = (super::main_column_rem(page) - 2.0).max(COVER_REM);
        let fit = (((usable + COVER_GAP_REM) / (COVER_REM + COVER_GAP_REM)).floor() as usize)
            .clamp(3, SHOWN_MAX);
        let (tiles, arrows) = self.related_tiles_and_arrows(game, fit, false, cx)?;
        Some(
            super::panel(self.ink.panel, cx)
                .id("game-related-card")
                .debug_selector(|| "game-related-card".into())
                .p_4()
                .gap_3()
                .child(self.related_header(arrows))
                .child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap(rems(COVER_GAP_REM))
                        .children(tiles),
                )
                .into_any_element(),
        )
    }

    /// Compact 3-cover related games strip tailored for the narrow Grid Drawer.
    pub(super) fn render_drawer_related(
        &mut self,
        game: &GameInfo,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (tiles, arrows) = self.related_tiles_and_arrows(game, DRAWER_FIT, true, cx)?;
        Some(
            v_flex()
                .id("drawer-related-section")
                .w_full()
                .gap_2()
                .child(self.related_header(arrows))
                .child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(DRAWER_FIT as u16)
                        .gap_2()
                        .children(tiles),
                )
                .into_any_element(),
        )
    }
}
