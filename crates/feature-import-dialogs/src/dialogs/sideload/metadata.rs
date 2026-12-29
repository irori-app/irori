//! `Download metadata` modal integration and fetched-field application for `SideloadDialog`.

use gpui_kit::component::input::{Input, InputState, Textarea};
use gpui_kit::component::{Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div, rems,
};
use irori_core::{GameId, Runner};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::dialogs::metadata_fetch::{
    ExistingMetadata, FetchedMetadata, FetcherMode, MetadataFetchEvent, MetadataFetcher,
};
use crate::dialogs::steamgrid::{ArtKind, ArtSource};
use crate::dialogs::{optional_text, text};

use super::SideloadDialog;
use super::helpers::{PendingLinks, set_input};

impl SideloadDialog {
    pub(super) fn open_metadata_fetcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = text(&self.title, cx);
        let linked_steam_app = self.s.pending_links.steam_link.or_else(|| {
            let b = backend(cx);
            let id = GameId::new(Runner::Sideload, self.editing.as_deref()?);
            b.metadata.steam_link(b.library().get(&id)?).app_id()
        });
        let game_id = self
            .editing
            .as_deref()
            .map(|name| GameId::new(Runner::Sideload, name));
        let (has_series, has_themes) = game_id
            .as_ref()
            .map(|id| backend(cx).metadata.learned_series_and_themes(id))
            .unwrap_or((false, false));
        let existing = ExistingMetadata {
            game_id,
            linked_steam_app,
            exe_path: optional_text(&self.executable, cx).map(std::path::PathBuf::from),
            emulated: self.s.emulated,
            rom_system: self
                .s
                .emulated
                .then(|| self.selected_rom_system(cx))
                .flatten(),
            has_title: !text(&self.title, cx).is_empty(),
            has_developer: !text(&self.developer, cx).is_empty(),
            has_publisher: !text(&self.publisher, cx).is_empty()
                || self.s.pending_extra.publisher.is_some(),
            has_genres: !text(&self.genres, cx).is_empty(),
            has_release_date: !text(&self.release_date, cx).is_empty(),
            has_description: !self.description.read(cx).value().trim().is_empty(),
            has_series: !text(&self.series, cx).is_empty()
                || has_series
                || self.s.pending_extra.series.is_some(),
            has_themes: !text(&self.themes, cx).is_empty()
                || has_themes
                || self.s.pending_extra.themes.is_some(),
            has_art: [
                !text(&self.cover, cx).is_empty(),
                self.s.pending_square.is_some(),
                self.s.pending_wide.is_some(),
                !text(&self.background, cx).is_empty(),
                self.s.pending_logo.is_some(),
                !text(&self.icon, cx).is_empty(),
            ],
        };
        let prefetched = if !self.s.auto_match_candidates.is_empty()
            && self
                .s
                .auto_match_candidates_query
                .trim()
                .eq_ignore_ascii_case(query.trim())
        {
            self.s.auto_match_candidates.clone()
        } else {
            Vec::new()
        };
        let fetcher = cx.new(|cx| {
            MetadataFetcher::with_prefetched_candidates(
                FetcherMode::Sideload,
                &query,
                existing,
                prefetched,
                window,
                cx,
            )
        });
        fetcher.update(cx, |f, cx| f.focus(window, cx));
        self.s._fetcher_subscription = Some(cx.subscribe_in(
            &fetcher,
            window,
            |this, _, ev: &MetadataFetchEvent, w, cx| {
                (this.s.fetcher, this.s._fetcher_subscription) = (None, None);
                match ev {
                    MetadataFetchEvent::Applied(data) => {
                        this.apply_fetched_metadata((**data).clone(), w, cx);
                        cx.notify();
                    }
                    MetadataFetchEvent::SearchWeb(q) => {
                        let q = q.clone();
                        this.find_art_with_source(
                            ArtKind::Cover,
                            Some(&q),
                            Some(ArtSource::Web),
                            w,
                            cx,
                        );
                    }
                    MetadataFetchEvent::Cancelled => cx.notify(),
                }
            },
        ));
        self.s.fetcher = Some(fetcher);
        cx.notify();
    }

    pub(super) fn apply_fetched_metadata(
        &mut self,
        data: FetchedMetadata,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let art_count = data.art_count();
        let detail_count = data.detail_count();
        let typed_title = text(&self.title, cx);
        let mut rec = super::auto_match::AutoFilledFields::default();
        let [cover, square, wide, bg, logo, icon] = data.art.clone();
        if let Some(ref title) = data.title
            && !title.is_empty()
            && *title != typed_title
        {
            rec.title_before = Some(typed_title);
            set_input(&self.title, title.clone(), window, cx);
        }
        if let Some(v) = data.developer.clone() {
            set_input(&self.developer, v.clone(), window, cx);
            rec.developer = Some(v);
        }
        if let Some(v) = data.publisher.clone() {
            set_input(&self.publisher, v.clone(), window, cx);
            rec.publisher = Some(v);
        }
        if let Some(v) = data.release_date.clone() {
            set_input(&self.release_date, v.clone(), window, cx);
            rec.release_date = Some(v);
        }
        if let Some(g) = data.genres.as_ref().filter(|g| !g.is_empty()) {
            let joined = g.join(", ");
            set_input(&self.genres, joined.clone(), window, cx);
            rec.genres = Some(joined);
        }
        if let Some(v) = data.series.clone() {
            set_input(&self.series, v.clone(), window, cx);
            rec.series = Some(v);
        }
        if let Some(t_list) = data.themes.as_ref().filter(|t| !t.is_empty()) {
            let joined = t_list.join(", ");
            set_input(&self.themes, joined.clone(), window, cx);
            rec.themes = Some(joined);
        }
        if let Some(v) = cover {
            set_input(&self.cover, v.clone(), window, cx);
            rec.cover = Some(v);
        }
        if let Some(v) = bg {
            set_input(&self.background, v.clone(), window, cx);
            rec.background = Some(v);
        }
        if let Some(icon_val) = icon {
            self.s.icon_from_exe =
                !icon_val.starts_with("http://") && !icon_val.starts_with("https://");
            set_input(&self.icon, icon_val.clone(), window, cx);
            rec.icon = Some(icon_val);
        } else if let Some(exe) = optional_text(&self.executable, cx) {
            self.maybe_extract_exe_icon(std::path::Path::new(&exe), window, cx);
        }
        if let Some(desc) = data.description.clone() {
            self.description
                .update(cx, |s, cx| s.set_value(desc.clone(), window, cx));
            self.s.pending_extra.wiki_url = data.wiki_url.clone();
            rec.description = Some(desc);
        }
        if data.screenshots.is_some() {
            self.s.pending_extra.screenshots = data.screenshots.clone();
            rec.pending_screenshots_filled = true;
        }
        if let Some(v) = square {
            self.s.pending_square = Some(v.clone());
            rec.square = Some(v);
        }
        if let Some(v) = wide {
            self.s.pending_wide = Some(v.clone());
            rec.wide = Some(v);
        }
        if let Some(v) = logo {
            self.s.pending_logo = Some(v.clone());
            rec.logo = Some(v);
        }
        if self.s.emulated
            && let Some(ref sys_id) = data.rom_system
        {
            self.rom_system_select
                .update(cx, |s, cx| s.set_selected_value(sys_id, window, cx));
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
        let matched_name = data.matched_name.clone();
        self.s.auto_filled = rec;
        self.s.auto_match_query = text(&self.title, cx);
        self.s.auto_match_searching = false;
        self.s.auto_match_expanded = false;
        if !matched_name.is_empty() {
            self.s.auto_match_applied = true;
            self.s.auto_match = Some(data);
        } else {
            self.s.auto_match_applied = false;
            self.s.auto_match = None;
        }
        self.find_online_flash = None;
        if !matched_name.is_empty() {
            let counts = super::auto_match::format_counts(art_count, detail_count);
            let msg = if counts.is_empty() {
                t_args(
                    "library.meta_fetch.applied_toast",
                    &[("name", &matched_name)],
                )
            } else {
                t_args(
                    "library.meta_fetch.applied_summary",
                    &[("name", &matched_name), ("counts", &counts)],
                )
            };
            window.push_notification(irori_ui::toast::Toast::success(msg).build(cx), cx);
        }
    }

    fn filled_art_summary(&self, matched: &FetchedMetadata, applied: bool) -> String {
        let slot_keys = [
            "library.sideload.preview.cover",
            "library.sideload.extra_square",
            "library.sideload.extra_wide",
            "library.sideload.preview.banner",
            "library.sideload.extra_logo",
            "library.sideload.preview.icon",
        ];
        let mut art_names: Vec<String> = matched
            .art
            .iter()
            .zip(slot_keys)
            .filter(|(u, _)| u.as_deref().is_some_and(|s| !s.trim().is_empty()))
            .map(|(_, k)| t(k).to_string())
            .collect();
        if applied && self.s.icon_from_exe && matched.art[5].is_none() {
            art_names.push(format!(
                "{} ({})",
                t("library.sideload.preview.icon"),
                t("library.sideload.icon_from_exe")
            ));
        }
        art_names.join(", ")
    }

    fn render_editable_match_details(
        &self,
        matched: &FetchedMetadata,
        cx: &Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let cell = |label: SharedString, input: &Entity<InputState>| {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().text_xs().text_color(c.muted).truncate().child(label))
                .child(Input::new(input).small())
        };
        let show_series_row = optional_text(&self.series, cx).is_some()
            || optional_text(&self.themes, cx).is_some()
            || matched.series.is_some()
            || matched.themes.as_ref().is_some_and(|v| !v.is_empty());
        let art_summary = self.filled_art_summary(matched, true);

        v_flex()
            .id("sideload-auto-match-details")
            .w_full()
            .mt_1p5()
            .pt_2()
            .border_t_1()
            .border_color(c.hairline)
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(cell(t("library.sideload.field.developer"), &self.developer))
                    .child(cell(t("library.metadata.publisher"), &self.publisher)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(cell(
                        t("library.sideload.field.release_date"),
                        &self.release_date,
                    ))
                    .child(cell(t("library.sideload.field.genres"), &self.genres)),
            )
            .when(show_series_row, |col| {
                col.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(cell(t("library.meta_fetch.field_series"), &self.series))
                        .child(cell(t("library.meta_fetch.field_themes"), &self.themes)),
                )
            })
            .child(
                v_flex()
                    .w_full()
                    .gap_0p5()
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("library.sideload.field.description")),
                    )
                    .child(Textarea::new(&self.description)),
            )
            .when(!art_summary.is_empty(), |col| {
                col.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(c.muted)
                                .child(t("library.meta_fetch.section_artwork")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(c.fg)
                                .truncate()
                                .child(art_summary),
                        ),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_auto_match_details(
        &self,
        matched: &FetchedMetadata,
        applied: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        if applied {
            return self.render_editable_match_details(matched, cx);
        }
        let c = UiColors::of(cx);
        let mut rows: Vec<(SharedString, String)> = Vec::new();
        let push_opt = |rows: &mut Vec<(SharedString, String)>, key: &str, v: Option<&str>| {
            if let Some(val) = v.map(str::trim).filter(|s| !s.is_empty()) {
                rows.push((t(key), val.to_string()));
            }
        };
        push_opt(
            &mut rows,
            "library.sideload.field.developer",
            matched.developer.as_deref(),
        );
        push_opt(
            &mut rows,
            "library.metadata.publisher",
            matched.publisher.as_deref(),
        );
        push_opt(
            &mut rows,
            "library.sideload.field.release_date",
            matched.release_date.as_deref(),
        );
        if let Some(genres) = matched.genres.as_ref().filter(|g| !g.is_empty()) {
            rows.push((t("library.sideload.field.genres"), genres.join(", ")));
        }
        push_opt(
            &mut rows,
            "library.meta_fetch.field_series",
            matched.series.as_deref(),
        );
        if let Some(themes) = matched.themes.as_ref().filter(|t| !t.is_empty()) {
            rows.push((t("library.meta_fetch.field_themes"), themes.join(", ")));
        }
        let art_summary = self.filled_art_summary(matched, false);
        if !art_summary.is_empty() {
            rows.push((t("library.meta_fetch.section_artwork"), art_summary));
        }
        let description = matched
            .description
            .as_deref()
            .map(|d| truncate_snippet(d, 220))
            .filter(|s| !s.is_empty());

        v_flex()
            .id("sideload-auto-match-details")
            .w_full()
            .mt_1p5()
            .pt_2()
            .border_t_1()
            .border_color(c.hairline)
            .gap_1()
            .children(rows.into_iter().map(|(label, value)| {
                h_flex()
                    .w_full()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .w(rems(6.25))
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(c.muted)
                            .truncate()
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(c.fg)
                            .child(value),
                    )
            }))
            .when_some(description, |col, snippet| {
                col.child(
                    v_flex()
                        .w_full()
                        .pt_0p5()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .text_color(c.muted)
                                .child(t("library.sideload.field.description")),
                        )
                        .child(div().text_xs().text_color(c.fg).child(snippet)),
                )
            })
            .into_any_element()
    }
}

/// Collapse whitespace and truncate long descriptions cleanly on char boundaries.
pub(crate) fn truncate_snippet(raw: &str, max_chars: usize) -> String {
    let clean = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = clean.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", head.trim_end())
    } else {
        head
    }
}
