//! Zero-click debounced auto-match and automatic `.exe` icon extraction for
//! `Add game` (`SideloadDialog`).
//!
//! When an exact title match arrives and the user has not manually entered
//! artwork or details yet, fields populate live with a reversible 2-line status
//! strip (`[Change] [Clear]`). Partial or ambiguous matches never guess and
//! offer an explicit `[Fill] [Change]` prompt instead.

use std::path::Path;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div,
    rems,
};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::emulation::LaunchBoxStatus;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::dialogs::metadata_fetch::FetchedMetadata;
use crate::dialogs::metadata_fetch::search::{QuickMatchParams, quick_auto_match};
use crate::dialogs::{optional_text, text};

use super::SideloadDialog;
use super::helpers::{PendingLinks, set_input};

const AUTO_MATCH_DEBOUNCE: Duration = Duration::from_millis(350);

/// Tracks which inputs and pending slots were populated by live auto-fill so
/// `Clear` reverts only auto-filled values and never clobbers manual user edits.
#[derive(Debug, Clone, Default)]
pub(super) struct AutoFilledFields {
    pub title_before: Option<String>,
    pub cover: Option<String>,
    pub square: Option<String>,
    pub wide: Option<String>,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub icon: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub release_date: Option<String>,
    pub genres: Option<String>,
    pub series: Option<String>,
    pub themes: Option<String>,
    pub description: Option<String>,
    pub pending_screenshots_filled: bool,
    pub pending_links_filled: bool,
}

/// Format localized `"{source} · {images}, {details}"` summary for the 2-line strip.
pub(crate) fn format_match_meta(
    source: &str,
    images: usize,
    details: usize,
    applied: bool,
) -> SharedString {
    let counts = format_counts(images, details);
    if applied {
        if counts.is_empty() {
            t_args(
                "library.sideload.match_filled_source",
                &[("source", source)],
            )
        } else {
            t_args(
                "library.sideload.match_filled_meta",
                &[("source", source), ("counts", &counts)],
            )
        }
    } else if counts.is_empty() {
        source.to_owned().into()
    } else {
        t_args(
            "library.sideload.match_suggest_meta",
            &[("source", source), ("counts", &counts)],
        )
    }
}

/// Format localized image + detail counts using complete singular/plural templates.
pub(crate) fn format_counts(images: usize, details: usize) -> String {
    let img_s = images.to_string();
    let det_s = details.to_string();
    match (images, details) {
        (0, 0) => String::new(),
        (1, 0) => t("library.meta_fetch.count_img_one").to_string(),
        (_, 0) => t_args("library.meta_fetch.count_img_other", &[("images", &img_s)]).to_string(),
        (0, 1) => t("library.meta_fetch.count_det_one").to_string(),
        (0, _) => t_args("library.meta_fetch.count_det_other", &[("details", &det_s)]).to_string(),
        (1, 1) => t("library.meta_fetch.count_one_one").to_string(),
        (1, _) => t_args("library.meta_fetch.count_one_other", &[("details", &det_s)]).to_string(),
        (_, 1) => t_args("library.meta_fetch.count_other_one", &[("images", &img_s)]).to_string(),
        (_, _) => t_args(
            "library.meta_fetch.count_other_other",
            &[("images", &img_s), ("details", &det_s)],
        )
        .to_string(),
    }
}

impl SideloadDialog {
    pub(super) fn schedule_auto_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(test) || self.editing.is_some() {
            return;
        }
        let query = text(&self.title, cx);
        if query.trim().len() < 2 {
            self.s.auto_match_searching = false;
            self.s._auto_match_task = None;
            return;
        }
        if query == self.s.auto_match_query {
            return;
        }
        self.s.auto_match_query = query.clone();
        self.s.auto_match_searching = true;
        if !self.s.auto_match_applied {
            self.s.auto_match = None;
        }

        let b = backend(cx);
        let app = models(cx).settings.read(cx).app.clone();
        if app.gamedb {
            let b_pre = b.clone();
            let q_pre = query.clone();
            irori_ui::state::run_infallible(cx, async move {
                b_pre.metadata.prefetch_gamedb_bucket(&q_pre).await;
            })
            .detach();
        }
        let emulated = self.s.emulated;
        let rom_system = emulated.then(|| self.selected_rom_system(cx)).flatten();
        let exe_path = optional_text(&self.executable, cx).map(std::path::PathBuf::from);
        let has_launchbox = if emulated {
            crate::emulation_store(cx)
                .is_some_and(|s| s.launchbox_status() == LaunchBoxStatus::Ready)
        } else {
            b.metadata.launchbox_pc_ready()
        };
        let params = QuickMatchParams {
            sgdb_key: b.metadata.cached_steamgrid_api_key(),
            backend: b,
            emulation_store: crate::emulation_store(cx),
            query: query.clone(),
            language: irori_ui::i18n::language(),
            exe_path,
            igdb_on: app.igdb,
            gamedb_on: app.gamedb,
            lutris_on: app.lutris,
            emulated,
            rom_system,
            has_launchbox,
            gamedb_limit: 3,
        };
        self.s._auto_match_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(AUTO_MATCH_DEBOUNCE).await;
            let Ok(task) = cx.update(|_, cx| {
                irori_ui::state::run_infallible(cx, async move {
                    Box::pin(quick_auto_match(params)).await
                })
            }) else {
                return;
            };
            let found = task.await.flatten();
            this.update_in(cx, |this, window, cx| {
                if text(&this.title, cx) != query {
                    return;
                }
                this.s.auto_match_searching = false;
                match found {
                    Some((m, candidates))
                        if m.exact_match
                            && query != this.s.auto_match_dismissed_query
                            && this.can_auto_apply_live(cx) =>
                    {
                        this.s.auto_match_candidates = candidates;
                        this.s.auto_match_candidates_query = query.clone();
                        this.apply_auto_match_live(m, window, cx);
                    }
                    Some((m, candidates)) => {
                        this.s.auto_match_candidates = candidates;
                        this.s.auto_match_candidates_query = query.clone();
                        this.s.auto_match_applied = false;
                        this.s.auto_match_expanded = false;
                        this.s.auto_match = Some(m);
                    }
                    None => {
                        this.s.auto_match_candidates.clear();
                        this.s.auto_match_candidates_query.clear();
                        if !this.s.auto_match_applied {
                            this.s.auto_match_expanded = false;
                            this.s.auto_match = None;
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// True when the user has not manually populated artwork or details beyond
    /// what a previous live auto-fill set.
    fn can_auto_apply_live(&self, cx: &App) -> bool {
        let same_or_empty = |input: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
                             prev: &Option<String>| {
            let cur = text(input, cx);
            cur.is_empty() || prev.as_deref() == Some(cur.as_str())
        };
        let f = &self.s.auto_filled;
        same_or_empty(&self.cover, &f.cover)
            && same_or_empty(&self.background, &f.background)
            && (same_or_empty(&self.icon, &f.icon) || self.s.icon_from_exe)
            && same_or_empty(&self.developer, &f.developer)
            && same_or_empty(&self.publisher, &f.publisher)
            && same_or_empty(&self.release_date, &f.release_date)
            && same_or_empty(&self.genres, &f.genres)
            && same_or_empty(&self.series, &f.series)
            && same_or_empty(&self.themes, &f.themes)
    }

    /// Apply an exact title match silently in place without popping a toast,
    /// recording every populated field so `Clear` can revert cleanly.
    pub(crate) fn apply_auto_match_live(
        &mut self,
        data: FetchedMetadata,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_auto_filled_inputs(window, cx);
        let typed_title = text(&self.title, cx);
        let mut rec = AutoFilledFields::default();
        let [cover, square, wide, bg, logo, icon] = data.art.clone();

        if let Some(ref title) = data.title
            && !title.is_empty()
            && *title != typed_title
        {
            rec.title_before = Some(typed_title);
            set_input(&self.title, title.clone(), window, cx);
        }
        if text(&self.cover, cx).is_empty()
            && let Some(v) = cover
        {
            set_input(&self.cover, v.clone(), window, cx);
            rec.cover = Some(v);
        }
        if text(&self.background, cx).is_empty()
            && let Some(v) = bg
        {
            set_input(&self.background, v.clone(), window, cx);
            rec.background = Some(v);
        }
        if text(&self.icon, cx).is_empty()
            && let Some(v) = icon
        {
            let from_exe = !v.starts_with("http://") && !v.starts_with("https://");
            set_input(&self.icon, v.clone(), window, cx);
            self.s.icon_from_exe = from_exe;
            rec.icon = Some(v);
        }
        if self.s.pending_square.is_none()
            && let Some(v) = square
        {
            self.s.pending_square = Some(v.clone());
            rec.square = Some(v);
        }
        if self.s.pending_wide.is_none()
            && let Some(v) = wide
        {
            self.s.pending_wide = Some(v.clone());
            rec.wide = Some(v);
        }
        if self.s.pending_logo.is_none()
            && let Some(v) = logo
        {
            self.s.pending_logo = Some(v.clone());
            rec.logo = Some(v);
        }
        if text(&self.developer, cx).is_empty()
            && let Some(v) = data.developer.clone()
        {
            set_input(&self.developer, v.clone(), window, cx);
            rec.developer = Some(v);
        }
        if text(&self.publisher, cx).is_empty()
            && let Some(v) = data.publisher.clone()
        {
            set_input(&self.publisher, v.clone(), window, cx);
            rec.publisher = Some(v);
        }
        if text(&self.release_date, cx).is_empty()
            && let Some(v) = data.release_date.clone()
        {
            set_input(&self.release_date, v.clone(), window, cx);
            rec.release_date = Some(v);
        }
        if text(&self.genres, cx).is_empty()
            && let Some(g) = data.genres.as_ref().filter(|g| !g.is_empty())
        {
            let joined = g.join(", ");
            set_input(&self.genres, joined.clone(), window, cx);
            rec.genres = Some(joined);
        }
        if text(&self.series, cx).is_empty()
            && let Some(v) = data.series.clone()
        {
            set_input(&self.series, v.clone(), window, cx);
            rec.series = Some(v);
        }
        if text(&self.themes, cx).is_empty()
            && let Some(t_list) = data.themes.as_ref().filter(|t| !t.is_empty())
        {
            let joined = t_list.join(", ");
            set_input(&self.themes, joined.clone(), window, cx);
            rec.themes = Some(joined);
        }
        if self.description.read(cx).value().trim().is_empty()
            && let Some(desc) = data.description.clone()
        {
            self.description
                .update(cx, |s, cx| s.set_value(desc.clone(), window, cx));
            self.s.pending_extra.wiki_url = data.wiki_url.clone();
            rec.description = Some(desc);
        }
        if self.s.pending_extra.screenshots.is_none() && data.screenshots.is_some() {
            self.s.pending_extra.screenshots = data.screenshots.clone();
            rec.pending_screenshots_filled = true;
        }
        let has_structured_pin = data.steam_app_id.is_some()
            || data.igdb_id.is_some()
            || data.gamedb_id.is_some()
            || data.launchbox_id.is_some()
            || data.lutris_slug.is_some()
            || data.vndb_id.is_some();
        if has_structured_pin {
            self.s.pending_links = PendingLinks {
                steam_link: data.steam_app_id,
                igdb_id: data.igdb_id,
                gamedb_id: data.gamedb_id,
                launchbox_id: data.launchbox_id,
                lutris_slug: data.lutris_slug.clone(),
                vndb_id: data.vndb_id.clone(),
            };
            rec.pending_links_filled = true;
        }
        self.s.auto_filled = rec;
        self.s.auto_match_query = text(&self.title, cx);
        self.s.auto_match_applied = true;
        self.s.auto_match_expanded = false;
        self.s.auto_match = Some(data);
        self.find_online_flash = None;
    }

    fn clear_auto_filled_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rec = std::mem::take(&mut self.s.auto_filled);
        if let Some(prev) = rec.title_before {
            set_input(&self.title, prev, window, cx);
        }
        let revert = |input: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
                      expected: Option<String>,
                      window: &mut Window,
                      cx: &mut Context<Self>| {
            if let Some(val) = expected
                && text(input, cx) == val
            {
                set_input(input, String::new(), window, cx);
            }
        };
        revert(&self.cover, rec.cover, window, cx);
        revert(&self.background, rec.background, window, cx);
        if let Some(val) = rec.icon
            && text(&self.icon, cx) == val
        {
            set_input(&self.icon, String::new(), window, cx);
            self.s.icon_from_exe = false;
        }
        if rec.square.is_some() && self.s.pending_square == rec.square {
            self.s.pending_square = None;
        }
        if rec.wide.is_some() && self.s.pending_wide == rec.wide {
            self.s.pending_wide = None;
        }
        if rec.logo.is_some() && self.s.pending_logo == rec.logo {
            self.s.pending_logo = None;
        }
        revert(&self.developer, rec.developer, window, cx);
        revert(&self.publisher, rec.publisher, window, cx);
        revert(&self.release_date, rec.release_date, window, cx);
        revert(&self.genres, rec.genres, window, cx);
        revert(&self.series, rec.series, window, cx);
        revert(&self.themes, rec.themes, window, cx);
        if let Some(desc) = rec.description
            && self.description.read(cx).value().trim() == desc.trim()
        {
            self.description
                .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        }
        if rec.pending_screenshots_filled {
            self.s.pending_extra.screenshots = None;
        }
        if rec.pending_links_filled {
            self.s.pending_links = PendingLinks::default();
        }
    }

    /// Revert live auto-filled fields on explicit `Clear` click and remember
    /// the query so it is not re-applied automatically.
    pub(crate) fn dismiss_auto_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_auto_filled_inputs(window, cx);
        let q = text(&self.title, cx);
        self.s.auto_match_query = q.clone();
        self.s.auto_match_dismissed_query = q;
        self.s.auto_match_applied = false;
        self.s.auto_match_expanded = false;
        self.s.auto_match_searching = false;
        self.s.auto_match = None;
        cx.notify();
    }

    /// Extract the embedded icon of a picked Windows `.exe` off the UI thread
    /// when `self.icon` is empty (or was previously auto-extracted from another `.exe`).
    pub(super) fn maybe_extract_exe_icon(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cfg!(test)
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            return;
        }
        let icon_empty = text(&self.icon, cx).is_empty();
        if !icon_empty && !self.s.icon_from_exe {
            return;
        }
        let exe = path.to_path_buf();
        let expected_exe = super::helpers::path_str(path);
        let task = irori_ui::run(cx, async move {
            irori_extras::shortcuts::icon::extract_custom_exe_icon(&exe).await
        });
        self.s._exe_icon_task = Some(cx.spawn_in(window, async move |this, cx| {
            if let Ok(png) = task.await {
                let png_str = super::helpers::path_str(&png);
                this.update_in(cx, |this, window, cx| {
                    if text(&this.executable, cx) == expected_exe
                        && (text(&this.icon, cx).is_empty() || this.s.icon_from_exe)
                    {
                        set_input(&this.icon, png_str, window, cx);
                        this.s.icon_from_exe = true;
                        cx.notify();
                    }
                })
                .ok();
            }
        }));
    }

    fn render_auto_match_actions(
        &self,
        applied: bool,
        can_expand: bool,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if applied {
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .when(can_expand, |row| {
                    row.child(
                        Button::new("sideload-auto-match-details-btn")
                            .ghost()
                            .xsmall()
                            .rounded_full()
                            .icon(if expanded {
                                IconName::ChevronUp
                            } else {
                                IconName::ChevronDown
                            })
                            .label(if expanded {
                                t("library.sideload.hide")
                            } else {
                                t("library.edit.tab.details")
                            })
                            .tooltip(t("library.sideload.match_toggle_tip"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.s.auto_match_expanded = !this.s.auto_match_expanded;
                                cx.notify();
                            })),
                    )
                })
                .child(
                    Button::new("sideload-auto-match-change")
                        .ghost()
                        .xsmall()
                        .rounded_full()
                        .label(t("library.sideload.match_change"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.open_metadata_fetcher(w, cx);
                        })),
                )
                .child(
                    Button::new("sideload-auto-match-clear")
                        .ghost()
                        .xsmall()
                        .rounded_full()
                        .label(t("library.sideload.match_clear"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.dismiss_auto_match(w, cx);
                        })),
                )
                .into_any_element()
        } else {
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .child(
                    Button::new("sideload-auto-match-fill")
                        .primary()
                        .xsmall()
                        .rounded_full()
                        .label(t("library.sideload.match_fill"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            if let Some(m) = this.s.auto_match.take() {
                                this.apply_fetched_metadata(m, w, cx);
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Button::new("sideload-auto-match-other")
                        .ghost()
                        .xsmall()
                        .rounded_full()
                        .label(t("library.sideload.match_change"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.open_metadata_fetcher(w, cx);
                        })),
                )
                .into_any_element()
        }
    }

    pub(crate) fn current_detail_count(&self, cx: &App) -> usize {
        usize::from(!text(&self.developer, cx).is_empty())
            + usize::from(!text(&self.publisher, cx).is_empty())
            + usize::from(!text(&self.release_date, cx).is_empty())
            + usize::from(!text(&self.genres, cx).is_empty())
            + usize::from(!text(&self.series, cx).is_empty())
            + usize::from(!text(&self.themes, cx).is_empty())
            + usize::from(!self.description.read(cx).value().trim().is_empty())
    }

    pub(crate) fn current_art_count(&self, cx: &App) -> usize {
        usize::from(!text(&self.cover, cx).is_empty())
            + usize::from(self.s.pending_square.is_some())
            + usize::from(self.s.pending_wide.is_some())
            + usize::from(!text(&self.background, cx).is_empty())
            + usize::from(self.s.pending_logo.is_some())
            + usize::from(!text(&self.icon, cx).is_empty())
    }

    pub(super) fn render_auto_match_strip(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let c = UiColors::of(cx);
        let Some(matched) = self.s.auto_match.as_ref() else {
            if !self.s.auto_match_searching {
                return None;
            }
            return Some(
                h_flex()
                    .id("sideload-auto-match-searching")
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1p5()
                    .rounded(rems(0.65))
                    .bg(c.secondary.opacity(0.45))
                    .border_1()
                    .border_color(c.hairline)
                    .child(Spinner::new().xsmall())
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("library.meta_fetch.searching")),
                    )
                    .into_any_element(),
            );
        };
        let applied = self.s.auto_match_applied;
        let (strip_bg, strip_border) = if applied {
            (c.success.opacity(0.09), c.success.opacity(0.34))
        } else {
            (c.primary.opacity(0.08), c.primary.opacity(0.32))
        };

        let thumb_el: AnyElement = match matched
            .thumb_url
            .as_deref()
            .and_then(|u| art_img(u, physical_width(rems(2.0), window), false, cx))
        {
            Some(img) => div()
                .w(rems(1.75))
                .h(rems(2.35))
                .flex_shrink_0()
                .rounded(rems(0.35))
                .overflow_hidden()
                .border_1()
                .border_color(c.hairline)
                .child(img.size_full().object_fit(ObjectFit::Cover))
                .into_any_element(),
            None => div()
                .w(rems(1.75))
                .h(rems(2.35))
                .flex_shrink_0()
                .rounded(rems(0.35))
                .bg(c.muted_bg)
                .border_1()
                .border_color(c.hairline)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Sparkles)
                        .xsmall()
                        .text_color(if applied { c.success } else { c.primary }),
                )
                .into_any_element(),
        };

        let source = if matched.source_label.is_empty() {
            "Steam"
        } else {
            matched.source_label.as_str()
        };
        let (art_count, detail_count) = if applied {
            (self.current_art_count(cx), self.current_detail_count(cx))
        } else {
            (matched.art_count(), matched.detail_count())
        };
        let meta_line = format_match_meta(source, art_count, detail_count, applied);

        let title_row = h_flex()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_semibold()
                    .text_color(c.fg)
                    .child(matched.matched_name.clone()),
            )
            .when_some(matched.year, |row, yr| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(c.muted)
                        .child(yr.to_string()),
                )
            });

        let can_expand = applied || detail_count > 0 || art_count > 0;
        let expanded = can_expand && self.s.auto_match_expanded;
        let actions = self.render_auto_match_actions(applied, can_expand, expanded, cx);
        let details_el = expanded.then(|| self.render_auto_match_details(matched, applied, cx));
        let hover_bg = if applied {
            c.success.opacity(0.08)
        } else {
            c.primary.opacity(0.08)
        };
        let tip = t("library.sideload.match_toggle_tip");

        Some(
            v_flex()
                .id("sideload-auto-match-strip")
                .w_full()
                .px_2p5()
                .py_1p5()
                .rounded(rems(0.65))
                .bg(strip_bg)
                .border_1()
                .border_color(strip_border)
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2p5()
                        .child(
                            h_flex()
                                .id("sideload-auto-match-toggle")
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .px_1()
                                .py_0p5()
                                .rounded(rems(0.45))
                                .when(can_expand, |row| {
                                    row.cursor_pointer()
                                        .hover(move |s| s.bg(hover_bg))
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(tip.clone()).build(window, cx)
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.s.auto_match_expanded =
                                                !this.s.auto_match_expanded;
                                            cx.notify();
                                        }))
                                })
                                .child(thumb_el)
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_0p5()
                                        .child(title_row)
                                        .child(
                                            h_flex()
                                                .min_w_0()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_xs()
                                                        .text_color(c.muted)
                                                        .child(meta_line),
                                                )
                                                .when(can_expand && !applied, |row| {
                                                    row.child(
                                                        Icon::new(if expanded {
                                                            IconName::ChevronUp
                                                        } else {
                                                            IconName::ChevronDown
                                                        })
                                                        .xsmall()
                                                        .text_color(c.muted),
                                                    )
                                                }),
                                        ),
                                ),
                        )
                        .child(actions),
                )
                .children(details_el)
                .into_any_element(),
        )
    }
}
