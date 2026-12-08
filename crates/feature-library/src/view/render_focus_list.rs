//! Focus view's left sidebar header (search, filters, game count/sort, and
//! collapse toggle) and compact single-column list rows (`FocusSidebarMode::List`,
//! supporting 2-line and 3-line styles).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, px, rems,
};
use irori_core::StatusKind;
use irori_core::settings::{CoverShape, FocusListLines, FocusSidebarMode, LibraryLayout};
use irori_ui::components::{ArtImage, GameCover, art_image};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::gliding_progress;
use irori_ui::{models, play_status};

use super::menus::game_menu;
use super::render_list::pick_mark;
use super::{LibraryView, persist_ui, status_text};
use crate::filter::ViewFilter;

impl LibraryView {
    /// Switch Focus left sidebar style (`Covers` vs `List`) for the active tab
    /// (or globally when no tab is active).
    pub(crate) fn set_focus_sidebar_mode(
        &mut self,
        mode: FocusSidebarMode,
        cx: &mut Context<Self>,
    ) {
        if self.focus_sidebar_mode == mode {
            return;
        }
        self.focus_sidebar_mode = mode;
        if !self.compat_active() {
            self.cancel_compat();
        }
        if !self.save_active_tab_prefs(|p| p.focus_sidebar_mode = Some(mode), cx) {
            persist_ui(cx, move |ui| ui.library_focus_sidebar_mode = mode);
        }
        self.scroll_to_focused();
        cx.notify();
    }

    /// Switch Focus `List` row lines (`Two` vs `Three`) for the active tab
    /// (or globally when no tab is active).
    pub(crate) fn set_focus_list_lines(&mut self, lines: FocusListLines, cx: &mut Context<Self>) {
        if self.focus_list_lines == lines {
            return;
        }
        self.focus_list_lines = lines;
        if !self.compat_active() {
            self.cancel_compat();
        }
        if !self.save_active_tab_prefs(|p| p.focus_list_lines = Some(lines), cx) {
            persist_ui(cx, move |ui| ui.library_focus_list_lines = lines);
        }
        self.scroll_to_focused();
        cx.notify();
    }

    /// Restore the active tab's Focus cover size, sidebar mode, and list density.
    pub(super) fn apply_focus_tab_prefs(&mut self, prefs: &crate::views::TabViewPrefs) {
        self.focus_cover_size = prefs
            .focus_cover_size
            .unwrap_or(self.ui_prefs.library_focus_cover_size);
        self.focus_sidebar_mode = prefs
            .focus_sidebar_mode
            .unwrap_or(self.ui_prefs.library_focus_sidebar_mode);
        self.focus_list_lines = prefs
            .focus_list_lines
            .unwrap_or(self.ui_prefs.library_focus_list_lines);
    }

    /// Select `id` in place inside Focus mode (used when clicking a Related game).
    /// Falls back to navigating to `Route::Game` if `id` is filtered out of the
    /// current Focus list or the library is not in Focus layout.
    pub(crate) fn select_game_in_focus(
        &mut self,
        id: irori_core::GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.layout != LibraryLayout::Focus {
            irori_ui::navigate(irori_ui::Route::Game(id), cx);
            return;
        }
        let Some(ix) = self.games.position(&id) else {
            irori_ui::navigate(irori_ui::Route::Game(id), cx);
            return;
        };
        self.focused = Some(id);
        self.focused_ix = Some(ix);
        self.scroll_to_focused();
        self.show_focused(false, window, cx);
        cx.notify();
    }

    /// Discovery and display controls ("Surprise me" + Display studio popover).
    pub(super) fn render_display_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .child(
                Button::new("library-random")
                    .debug_selector(|| "library-random-trigger".into())
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(IconName::Dices)
                    .label(t("library.random.button"))
                    .tooltip(t("library.random.tooltip"))
                    .on_click(|_, window, cx| {
                        crate::dialogs::shuffle::open_shuffle_dialog(window, cx)
                    }),
            )
            .child(self.render_look_popover(cx))
            .into_any_element()
    }

    /// Sidebar header shown above the Focus game list/covers: search input,
    /// Filters popover trigger, removable filter chips, and item count + sort
    /// readout. `Covers | List` lives inside the Display studio popover (`Focus v`).
    pub(super) fn render_focus_sidebar_header(
        &mut self,
        filter: &ViewFilter,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = self.frame.games.len();
        let count_str = count.to_string();
        let count_label = if count == 1 {
            t_args("library.focus.count_one", &[("count", &count_str)])
        } else {
            t_args("library.focus.count_other", &[("count", &count_str)])
        };
        let sort_label = crate::i18n::sort_label(filter.sort);
        let summary: SharedString = format!("{count_label} · {sort_label}").into();
        let theme = cx.theme();
        let border = irori_ui::surface::hairline_color(cx);
        let muted = theme.muted_foreground;

        v_flex()
            .debug_selector(|| "library-focus-sidebar-header".into())
            .w_full()
            .flex_shrink_0()
            .px_2p5()
            .pt_2()
            .pb_2()
            .gap_1p5()
            .border_b_1()
            .border_color(border)
            .child(self.render_focus_narrowing(filter, cx))
            .child(
                h_flex().w_full().items_center().gap_2().px_1().child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(muted)
                        .child(summary),
                ),
            )
            .into_any_element()
    }

    /// One compact single-column row inside Focus `List` mode.
    pub(super) fn render_focus_list_row(
        &mut self,
        ix: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(game) = self.frame.games.get(ix).cloned() else {
            return div().into_any_element();
        };
        let id = game.id();
        let key = id.key();
        let state = self.state_for(&game, false, cx);
        let status = models(cx).statuses.read(cx).get(&id).cloned();
        let (minutes, last, play_status_val) = {
            let lib = models(cx).library.read(cx);
            (
                lib.playtime_minutes(&id),
                lib.last_played(&id).map(str::to_string),
                lib.user.play_status(&key),
            )
        };
        let selecting = self.selection.is_active();
        let picked = self.selection.contains(&id);
        let selected = self.focused.as_ref() == Some(&id);
        let three_lines = self.focus_list_lines == FocusListLines::Three;
        if three_lines && self.ui_prefs.cover_compat_badges {
            self.request_compat(&game, true, cx);
        }
        let compat_badge = (three_lines && self.ui_prefs.cover_compat_badges)
            .then(|| self.compat.get(&id))
            .flatten();

        let (
            mono,
            muted,
            muted_bg,
            active_bg,
            ring,
            dot_ok,
            dot_warn,
            dot_idle,
            pill_bg,
            icon_radius,
        ) = {
            let theme = cx.theme();
            (
                theme.mono_font_family.clone(),
                theme.muted_foreground,
                theme.muted,
                theme.list_active,
                theme.ring,
                theme.success,
                theme.warning,
                theme.muted_foreground.opacity(0.4),
                theme.secondary.opacity(0.75),
                theme.radius * 0.6,
            )
        };
        let hover_bg = irori_ui::surface::hover_wash(cx);
        let pill_border = irori_ui::surface::hairline_color(cx);

        let scale = self.density.row_scale().min(1.0);
        let icon_rem = if three_lines {
            2.65 * scale
        } else {
            2.05 * scale
        };
        let icon_img = game
            .art_icon
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(|url| match art_image(url, 96, true, cx) {
                ArtImage::Ready(img) => Some(img),
                _ => None,
            });
        let thumb: AnyElement = match icon_img {
            Some(img) => div()
                .size(rems(icon_rem))
                .flex_shrink_0()
                .rounded(icon_radius)
                .overflow_hidden()
                .bg(muted_bg)
                .child(img.size_full().object_fit(ObjectFit::Cover))
                .into_any_element(),
            None => GameCover::new(game.clone())
                .shape(CoverShape::Square)
                .width(rems(icon_rem))
                .radius(icon_radius)
                .into_any_element(),
        };

        let now = crate::format::now();
        let secondary_line: AnyElement = match status.as_ref() {
            Some(s)
                if s.kind.is_busy()
                    && !matches!(s.kind, StatusKind::Playing | StatusKind::Queued) =>
            {
                let pct = s.progress.and_then(|p| p.percent);
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(status_text(s)),
                    )
                    .child(div().w(rems(4.5)).flex_shrink_0().child(gliding_progress(
                        ElementId::Name(format!("focus-row-progress:{key}").into()),
                        pct,
                    )))
                    .into_any_element()
            }
            Some(s) if s.kind == StatusKind::Playing => h_flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .child(div().flex_none().size(px(6.)).rounded_full().bg(dot_ok))
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(dot_ok)
                        .truncate()
                        .child(t("library.status.playing")),
                )
                .into_any_element(),
            _ => {
                let dot_color = if state.unavailable || (state.has_update && !state.sideload) {
                    dot_warn
                } else if state.installed {
                    dot_ok
                } else {
                    dot_idle
                };
                let mut parts: Vec<String> = Vec::new();
                if state.hidden {
                    parts.push(t("library.caption.hidden").to_string());
                } else {
                    if let Some(lp) = crate::format::last_played(last.as_deref(), now) {
                        parts.push(lp);
                    }
                    if let Some(pt) = crate::format::playtime(minutes) {
                        parts.push(pt);
                    }
                    if parts.is_empty() {
                        let key = if state.unavailable {
                            "library.caption.files_missing"
                        } else if state.installed {
                            "library.caption.installed"
                        } else {
                            "library.caption.not_installed"
                        };
                        parts.push(t(key).to_string());
                    }
                }
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(div().flex_none().size(px(6.)).rounded_full().bg(dot_color))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_family(mono)
                            .text_color(muted)
                            .child(parts.join(" · ")),
                    )
                    .into_any_element()
            }
        };

        let capsule_row = three_lines.then(|| {
            let store_text = game
                .system
                .as_deref()
                .and_then(irori_engines::systems::get)
                .map_or_else(
                    || game.runner().short_name().to_string(),
                    |s| s.name.clone(),
                );
            let pill = |label: SharedString, fg| {
                div()
                    .flex_shrink_0()
                    .px_1p5()
                    .py(px(1.))
                    .rounded_full()
                    .bg(pill_bg)
                    .border_1()
                    .border_color(pill_border)
                    .text_size(rems(0.66))
                    .font_semibold()
                    .text_color(fg)
                    .child(label)
            };
            let status_pill = play_status_val.map(|st| {
                let col = play_status::color(st, cx);
                pill(play_status::label(st), col)
            });
            let compat_pill = compat_badge.and_then(|b| {
                b.tier.map(|tier| {
                    let col = crate::compat_badges::tier_color(tier, cx);
                    pill(tier.label().into(), col)
                })
            });
            h_flex()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .items_center()
                .gap_1()
                .child(pill(store_text.into(), muted))
                .children(status_pill)
                .children(compat_pill)
        });

        let view = cx.entity().downgrade();
        let menu_game = game.clone();
        let hover_id = id.clone();
        let click_id = id.clone();
        let row_h = self.frame.metrics.focus_list_row_rem;

        div()
            .w_full()
            .h(rems(row_h))
            .px_2()
            .py(px(1.))
            .child(
                h_flex()
                    .id(ElementId::Name(format!("focus-row:{key}").into()))
                    .debug_selector(move || format!("focus-row:{key}"))
                    .size_full()
                    .px_2()
                    .gap_2p5()
                    .items_center()
                    .rounded(rems(0.65))
                    .relative()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .when(selected || picked, |el| el.bg(active_bg))
                    .when(selected, |el| {
                        el.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_1p5()
                                .bottom_1p5()
                                .w(px(3.))
                                .rounded_full()
                                .bg(ring),
                        )
                    })
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.set_hovered(&hover_id, *hovered, cx)
                    }))
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        this.click_game(&click_id, e.modifiers(), e.click_count(), window, cx)
                    }))
                    .when(selecting, |el| {
                        el.child(div().flex_shrink_0().child(pick_mark(picked, cx)))
                    })
                    .child(thumb)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_sm()
                                            .font_semibold()
                                            .truncate()
                                            .child(game.title.clone()),
                                    )
                                    .when(state.favourite, |el| {
                                        el.child(
                                            Icon::new(IconName::Star)
                                                .xsmall()
                                                .flex_shrink_0()
                                                .text_color(muted),
                                        )
                                    }),
                            )
                            .children(capsule_row)
                            .child(secondary_line),
                    )
                    .context_menu(move |menu, window, cx| {
                        game_menu(menu, &view, &menu_game, false, window, cx)
                    }),
            )
            .into_any_element()
    }
}
