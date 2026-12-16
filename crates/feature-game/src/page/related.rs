//! "More like this": single ranked list of up to 4 genuinely related library
//! games (same series, same studio, or high-specificity shared store tags).
//! Worked out once per library revision and per genre list, not per frame.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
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
use irori_ui::{Route, models, navigate};

use super::{GamePage, GamePageEvent};
use crate::i18n::playtime_label;
use crate::load::Load;

/// Maximum related games computed; paginated via `< >` carousel arrows when
/// more games match than fit in one clean row.
const SHOWN_MAX: usize = 12;
/// Compact proportional cover width (smaller than screenshots, like Heronite).
const COVER_REM: f32 = 5.5;
/// Horizontal gap between related covers, in rem.
const COVER_GAP_REM: f32 = 0.75;

/// The last list worked out, with what it was worked out from.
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

    /// Single-row related games card, or `None` when no library game crosses
    /// the similarity bar.
    pub(super) fn render_related(
        &mut self,
        game: &GameInfo,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let list = self.related(game, cx);
        if list.is_empty() {
            return None;
        }
        let page = self
            .page_rem(window)
            .unwrap_or(super::PAGE_DEFAULT_WIDTH_REM);
        let main_rem = super::main_column_rem(page);
        let usable = (main_rem - 2.0).max(COVER_REM);
        let fit = (((usable + COVER_GAP_REM) / (COVER_REM + COVER_GAP_REM)).floor() as usize)
            .clamp(3, SHOWN_MAX);
        let max_offset = list.len().saturating_sub(fit);
        if self.related.offset > max_offset {
            self.related.offset = max_offset;
        }
        let offset = self.related.offset;
        let ink = self.ink;
        let theme = cx.theme();
        let mono = theme.mono_font_family.clone();
        let (dot_ok, dot_idle) = (theme.success, theme.muted_foreground.opacity(0.4));
        let in_focus = self.panel == Some(GamePanel::Focus);
        let lib = models(cx).library.read(cx);

        let tiles: Vec<AnyElement> = list
            .iter()
            .skip(offset)
            .take(fit)
            .map(|r| {
                let id = r.game.id();
                let mins = lib.playtime_minutes(&id);
                let played = lib.last_played(&id).is_some() || mins > 0;
                let pt_text = playtime_label(mins, played);
                let dot_color = if r.game.is_installed {
                    dot_ok
                } else {
                    dot_idle
                };
                let reason: SharedString = match &r.reason {
                    RelatedReason::Series => t("game.related.series"),
                    RelatedReason::Developer(name) => SharedString::from(name.clone()),
                    RelatedReason::Publisher(name) => SharedString::from(name.clone()),
                    RelatedReason::Tags(tags) => SharedString::from(
                        tags.iter().take(2).cloned().collect::<Vec<_>>().join(" · "),
                    ),
                    RelatedReason::Genres(genres) => t_args(
                        "game.related.genres",
                        &[("genres", &genres.join(&t("game.related.separator")))],
                    ),
                };
                let click_id = id.clone();
                let mut tile = v_flex()
                    .id(ElementId::Name(format!("related:{}", id.key()).into()))
                    .debug_selector(move || format!("related:{}", id.key()))
                    .keyboard_focusable(cx)
                    .w(rems(COVER_REM))
                    .flex_shrink_0()
                    .gap_1()
                    .cursor_pointer()
                    .rounded_lg()
                    .child(GameCover::new(r.game.clone()).width(rems(COVER_REM)))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_xs()
                            .font_semibold()
                            .text_color(ink.text)
                            .truncate()
                            .child(r.game.title.clone()),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_1()
                            .child(div().flex_none().size(px(5.)).rounded_full().bg(dot_color))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(rems(0.65))
                                    .font_family(mono.clone())
                                    .text_color(ink.panel_muted)
                                    .child(pt_text),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(0.62))
                            .text_color(ink.panel_muted)
                            .child(reason),
                    );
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

        let arrows = (max_offset > 0).then(|| {
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .child(
                    Button::new("related-prev")
                        .xsmall()
                        .outline()
                        .rounded_full()
                        .icon(IconName::ChevronLeft)
                        .disabled(offset == 0)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.related.offset = this.related.offset.saturating_sub(1);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("related-next")
                        .xsmall()
                        .outline()
                        .rounded_full()
                        .icon(IconName::ChevronRight)
                        .disabled(offset >= max_offset)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.related.offset < max_offset {
                                this.related.offset += 1;
                                cx.notify();
                            }
                        })),
                )
        });

        Some(
            super::panel(ink.panel, cx)
                .id("game-related-card")
                .debug_selector(|| "game-related-card".into())
                .p_4()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(super::section_title(t("game.related.title"), ink.text))
                        .children(arrows),
                )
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
        let list = self.related(game, cx);
        if list.is_empty() {
            return None;
        }
        const DRAWER_FIT: usize = 3;
        let max_offset = list.len().saturating_sub(DRAWER_FIT);
        if self.related.offset > max_offset {
            self.related.offset = max_offset;
        }
        let offset = self.related.offset;
        let ink = self.ink;
        let theme = cx.theme();
        let mono = theme.mono_font_family.clone();
        let (dot_ok, dot_idle) = (theme.success, theme.muted_foreground.opacity(0.4));
        let lib = models(cx).library.read(cx);

        let tiles: Vec<AnyElement> = list
            .iter()
            .skip(offset)
            .take(DRAWER_FIT)
            .map(|r| {
                let id = r.game.id();
                let mins = lib.playtime_minutes(&id);
                let played = lib.last_played(&id).is_some() || mins > 0;
                let pt_text = playtime_label(mins, played);
                let dot_color = if r.game.is_installed {
                    dot_ok
                } else {
                    dot_idle
                };
                let click_id = id.clone();
                v_flex()
                    .id(ElementId::Name(
                        format!("drawer-related:{}", id.key()).into(),
                    ))
                    .keyboard_focusable(cx)
                    .min_w_0()
                    .gap_1()
                    .cursor_pointer()
                    .rounded_lg()
                    .child(GameCover::new(r.game.clone()).width(rems(COVER_REM)))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_xs()
                            .font_semibold()
                            .text_color(ink.text)
                            .truncate()
                            .child(r.game.title.clone()),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_1()
                            .child(div().flex_none().size(px(5.)).rounded_full().bg(dot_color))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(rems(0.65))
                                    .font_family(mono.clone())
                                    .text_color(ink.panel_muted)
                                    .child(pt_text),
                            ),
                    )
                    .on_click(move |_, _, cx| navigate(Route::Game(click_id.clone()), cx))
                    .into_any_element()
            })
            .collect();

        let arrows = (max_offset > 0).then(|| {
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .child(
                    Button::new("drawer-related-prev")
                        .xsmall()
                        .outline()
                        .rounded_full()
                        .icon(IconName::ChevronLeft)
                        .disabled(offset == 0)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.related.offset = this.related.offset.saturating_sub(1);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("drawer-related-next")
                        .xsmall()
                        .outline()
                        .rounded_full()
                        .icon(IconName::ChevronRight)
                        .disabled(offset >= max_offset)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.related.offset < max_offset {
                                this.related.offset += 1;
                                cx.notify();
                            }
                        })),
                )
        });

        Some(
            v_flex()
                .id("drawer-related-section")
                .w_full()
                .gap_2()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(super::section_title(t("game.related.title"), ink.text))
                        .children(arrows),
                )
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
