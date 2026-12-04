//! Detail and version-switcher dialog for a grouped PC recompilation.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Subscription, Window, div, rems,
};
use irori_core::{GameId, Runner};
use irori_recomp_api::CatalogEntry;
use irori_ui::art::art_store;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, navigate, web_url};

use super::query::entry_rating;
use super::{
    CardStatus, DisplayGroup, card_status, compat_tag, format_stars, is_recomp_installed,
    recomp_store, trigger_one_click_install,
};

const MAX_FEATURE_CHIPS: usize = 8;

/// Open the detail and version-picker modal for a grouped title.
pub(crate) fn open_detail_dialog(
    group: DisplayGroup,
    origin_label: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let title: SharedString = group.title.clone().into();
    let initial_ix = std::iter::once(&group.primary)
        .chain(group.alternatives.iter())
        .position(|v| is_recomp_installed(&v.id, cx))
        .unwrap_or(0);
    let view = cx.new(|cx| {
        let art = art_store(cx);
        let settings = irori_ui::models(cx).settings.clone();
        let art_sub = cx.observe(&art, |_, _, cx| cx.notify());
        let settings_sub = cx.observe(&settings, |_, _, cx| cx.notify());
        RecompDetailDialog {
            group,
            origin_label,
            selected_ix: initial_ix,
            expanded_desc: false,
            expanded_features: false,
            _art_sub: art_sub,
            _settings_sub: settings_sub,
        }
    });
    let width = window.rem_size() * 46.;
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title(title.clone()).width(width).child(view.clone())
    });
}

struct RecompDetailDialog {
    group: DisplayGroup,
    origin_label: Option<String>,
    selected_ix: usize,
    expanded_desc: bool,
    expanded_features: bool,
    _art_sub: Subscription,
    _settings_sub: Subscription,
}

impl RecompDetailDialog {
    fn all_variants(&self) -> Vec<&CatalogEntry> {
        let mut out = Vec::with_capacity(1 + self.group.alternatives.len());
        out.push(&self.group.primary);
        out.extend(self.group.alternatives.iter());
        out
    }

    fn current(&self) -> &CatalogEntry {
        let variants = self.all_variants();
        variants
            .get(self.selected_ix)
            .copied()
            .unwrap_or(&self.group.primary)
    }
}

fn format_downloads(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}k", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

/// Truncate `text` cleanly on a word boundary to at most `max_chars` characters,
/// appending `…`. Returns `(display_text, was_truncated)`.
pub(crate) fn truncate_ellipsis(text: &str, max_chars: usize) -> (String, bool) {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return (trimmed.to_owned(), false);
    }
    let byte_limit = trimmed
        .char_indices()
        .nth(max_chars)
        .map(|(i, _)| i)
        .unwrap_or(trimmed.len());
    let slice = &trimmed[..byte_limit];
    let cut = slice
        .rfind(|c: char| c.is_whitespace())
        .filter(|&i| i >= byte_limit / 2)
        .unwrap_or(byte_limit);
    let clean = slice[..cut]
        .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-'));
    (format!("{clean}…"), true)
}

/// Drop upstream-only phrases (like "Settings in the launcher") from `why`.
fn clean_why(raw: &str) -> Option<String> {
    let parts: Vec<&str> = raw
        .split('·')
        .map(str::trim)
        .filter(|p| !p.is_empty() && !p.eq_ignore_ascii_case("settings in the launcher"))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Deduplicated high-signal port features merged from `tags` and `features`.
fn collect_feature_chips(entry: &CatalogEntry) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in entry.tags.iter().chain(entry.features.iter()) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || out.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
            continue;
        }
        out.push(trimmed.to_owned());
    }
    out
}

/// Compact one-line summary of original game metadata and port author.
fn build_facts_line(entry: &CatalogEntry) -> Option<SharedString> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(about) = entry.about.as_ref() {
        if let Some(rel) = about
            .released
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            parts.push(rel.to_owned());
        }
        if let Some(dev) = about
            .developer
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            parts.push(dev.to_owned());
        }
        let genres: Vec<&str> = about
            .genres
            .iter()
            .map(|g| g.trim())
            .filter(|g| !g.is_empty())
            .take(3)
            .collect();
        if !genres.is_empty() {
            parts.push(genres.join(", "));
        }
    }
    if let Some(author) = entry
        .author
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(t_args("manage.recomps.detail.by_author", &[("author", author)]).to_string());
    }
    (!parts.is_empty()).then(|| SharedString::from(parts.join(" · ")))
}

impl Render for RecompDetailDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (fg, muted, muted_bg, border, primary, success, radius) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.muted,
                theme.border,
                theme.primary,
                theme.success,
                theme.radius,
            )
        };
        let entry = self.current().clone();
        let status = card_status(&entry.id, cx);
        let has_alternatives = !self.group.alternatives.is_empty();
        let art_w = rems(8.);
        let art = entry
            .cover
            .as_deref()
            .or(entry.hero.as_deref())
            .or(entry.icon.as_deref())
            .and_then(|url| art_img(url, physical_width(art_w, window), false, cx));
        let raw_desc = entry.best_description();
        let has_long_port_desc = entry
            .description
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let (desc, desc_truncated) = match raw_desc {
            Some(text) if self.expanded_desc => (Some(SharedString::from(text.to_owned())), true),
            Some(text) => {
                let (short, cut) = truncate_ellipsis(text, 240);
                (Some(SharedString::from(short)), cut)
            }
            None => (None, false),
        };
        let game_summary = if has_long_port_desc {
            None
        } else {
            entry
                .about
                .as_ref()
                .and_then(|a| a.summary.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty() && raw_desc != Some(*s))
                .map(|s| {
                    let (short, _) = truncate_ellipsis(s, 210);
                    SharedString::from(short)
                })
        };
        let repo_url = entry.repo_url().and_then(|u| web_url(&u));
        let stars_label = entry.stars.filter(|&s| s > 0).map(format_stars);
        let downloads_label = entry.downloads.filter(|&d| d > 0).map(|d| {
            t_args(
                "manage.recomps.detail.downloads",
                &[("count", &format_downloads(d))],
            )
        });
        let rating_label = entry_rating(&entry).map(|score| {
            t_args(
                "manage.recomps.badge.igdb",
                &[("score", &score.to_string())],
            )
        });
        let steam_deck = entry.supports_steam_deck();
        let version_label = entry
            .version
            .as_deref()
            .or(entry.tag.as_deref())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        let license_label = entry
            .license
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        let facts_line = build_facts_line(&entry);
        let adds_line = entry
            .adds
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && raw_desc != Some(*s))
            .map(|adds| t_args("manage.recomps.detail.highlights", &[("adds", adds)]));
        let all_features = collect_feature_chips(&entry);
        let hidden_features = all_features.len().saturating_sub(MAX_FEATURE_CHIPS);
        let visible_features: Vec<String> = if self.expanded_features {
            all_features
        } else {
            all_features.into_iter().take(MAX_FEATURE_CHIPS).collect()
        };
        let needs_text = entry.requirement_text().map(str::to_owned);
        let note_text = entry
            .boot
            .as_ref()
            .and_then(|b| b.player_note.as_deref())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        let variant_note: Option<SharedString> = if self.selected_ix == 0 {
            self.group.why.as_deref().and_then(clean_why).map(|why| {
                t_args(
                    "manage.recomps.detail.recommended_why",
                    &[("name", &self.group.primary.name), ("why", &why)],
                )
            })
        } else {
            Some(t_args(
                "manage.recomps.detail.alternative_selected",
                &[
                    ("selected", &entry.name),
                    ("recommended", &self.group.primary.name),
                ],
            ))
        };
        let variants: Vec<(usize, String, Option<u64>, bool, bool)> = self
            .all_variants()
            .into_iter()
            .enumerate()
            .map(|(ix, v)| {
                (
                    ix,
                    v.name.clone(),
                    v.stars,
                    ix == 0,
                    is_recomp_installed(&v.id, cx),
                )
            })
            .collect();
        let entry_for_install = entry.clone();
        let id = GameId::new(Runner::Recomp, entry.id.clone());
        let id_opts = id.clone();
        let id_play = id.clone();
        let id_page = id.clone();
        let installed = is_recomp_installed(&entry.id, cx);
        let setup_pending = installed
            && recomp_store(cx)
                .map(|s| s.pending_setup_apps().contains(entry.id.as_str()))
                .unwrap_or(false);

        let rem = window.rem_size();
        let max_body_h = (window.viewport_size().height - rem * 14.).clamp(rem * 20., rem * 42.);

        v_flex()
            .gap_4()
            .child(
                div()
                    .w_full()
                    .max_h(max_body_h)
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .w_full()
                            .gap_4()
                            .pb_1()
                            .pr_2()
                            .child(
                                h_flex()
                                    .gap_4()
                                    .items_start()
                                    .child(
                                        div()
                                            .w(art_w)
                                            .h(rems(10.5))
                                            .flex_shrink_0()
                                            .rounded(radius)
                                            .overflow_hidden()
                                            .bg(muted_bg)
                                            .border_1()
                                            .border_color(border)
                                            .child(match art {
                                                Some(img) => img
                                                    .size_full()
                                                    .object_fit(ObjectFit::Cover)
                                                    .into_any_element(),
                                                None => div()
                                                    .size_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_2xl()
                                                    .font_semibold()
                                                    .text_color(muted)
                                                    .child(
                                                        entry
                                                            .name
                                                            .chars()
                                                            .next()
                                                            .unwrap_or('R')
                                                            .to_uppercase()
                                                            .to_string(),
                                                    )
                                                    .into_any_element(),
                                            }),
                                    )
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_2()
                                            .child(
                                                h_flex()
                                                    .flex_wrap()
                                                    .gap_1p5()
                                                    .when_some(
                                                        self.origin_label.clone(),
                                                        |row, orig| {
                                                            row.child(
                                                                Tag::secondary()
                                                                    .xsmall()
                                                                    .child(orig),
                                                            )
                                                        },
                                                    )
                                                    .when_some(
                                                        compat_tag(&entry, cx),
                                                        |row, tag| row.child(tag),
                                                    )
                                                    .when(steam_deck, |row| {
                                                        row.child(Tag::info().xsmall().child(t(
                                                            "manage.recomps.badge.steam_deck",
                                                        )))
                                                    })
                                                    .when_some(rating_label, |row, rating| {
                                                        row.child(
                                                            Tag::secondary().xsmall().child(rating),
                                                        )
                                                    })
                                                    .when_some(version_label, |row, ver| {
                                                        row.child(
                                                            Tag::secondary().xsmall().child(ver),
                                                        )
                                                    })
                                                    .when_some(stars_label, |row, stars| {
                                                        row.child(
                                                            Tag::secondary().xsmall().child(stars),
                                                        )
                                                    })
                                                    .when_some(downloads_label, |row, dl| {
                                                        row.child(
                                                            Tag::secondary().xsmall().child(dl),
                                                        )
                                                    })
                                                    .when_some(license_label, |row, lic| {
                                                        row.child(
                                                            Tag::secondary().xsmall().child(lic),
                                                        )
                                                    }),
                                            )
                                            .when_some(facts_line, |col, facts| {
                                                col.child(
                                                    div().text_xs().text_color(muted).child(facts),
                                                )
                                            })
                                            .when_some(adds_line, |col, adds| {
                                                col.child(
                                                    div()
                                                        .text_xs()
                                                        .font_medium()
                                                        .text_color(fg)
                                                        .child(adds),
                                                )
                                            })
                                            .when_some(desc, |col, text| {
                                                col.child(
                                                    v_flex()
                                                        .gap_1()
                                                        .child(
                                                            div()
                                                                .text_sm()
                                                                .text_color(muted)
                                                                .child(text),
                                                        )
                                                        .when(desc_truncated, |inner| {
                                                            let label = if self.expanded_desc {
                                                                t("manage.recomps.detail.show_less")
                                                            } else {
                                                                t("manage.recomps.detail.show_more")
                                                            };
                                                            inner.child(
                                                                h_flex().child(
                                                                    Button::new(
                                                                        "recomp-detail-toggle-desc",
                                                                    )
                                                                    .ghost()
                                                                    .xsmall()
                                                                    .label(label)
                                                                    .on_click(cx.listener(
                                                                        |this, _, _, cx| {
                                                                            this.expanded_desc =
                                                                                !this.expanded_desc;
                                                                            cx.notify();
                                                                        },
                                                                    )),
                                                                ),
                                                            )
                                                        }),
                                                )
                                            })
                                            .when_some(game_summary, |col, summary| {
                                                col.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(muted)
                                                        .child(summary),
                                                )
                                            })
                                            .when_some(repo_url, |col, url| {
                                                col.child(
                                                    h_flex().child(
                                                        Button::new("recomp-detail-repo")
                                                            .ghost()
                                                            .xsmall()
                                                            .icon(IconName::ExternalLink)
                                                            .label(t(
                                                                "manage.recomps.detail.source_repo",
                                                            ))
                                                            .on_click(move |_, _, cx| {
                                                                cx.open_url(&url)
                                                            }),
                                                    ),
                                                )
                                            }),
                                    ),
                            )
                            // Port features and high-signal tags from catalog metadata.
                            .when(!visible_features.is_empty(), |col| {
                                col.child(
                                    v_flex()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(muted)
                                                .child(t("manage.recomps.detail.features_heading")),
                                        )
                                        .child(
                                            h_flex()
                                                .flex_wrap()
                                                .items_center()
                                                .gap_1p5()
                                                .children(visible_features.into_iter().map(
                                                    |feat| Tag::secondary().xsmall().child(feat),
                                                ))
                                                .when(hidden_features > 0, |row| {
                                                    let label = if self.expanded_features {
                                                        t("manage.recomps.detail.show_less")
                                                    } else {
                                                        t_args(
                                                            "manage.recomps.detail.features_more",
                                                            &[(
                                                                "count",
                                                                &hidden_features.to_string(),
                                                            )],
                                                        )
                                                    };
                                                    row.child(
                                                        Button::new(
                                                            "recomp-detail-toggle-features",
                                                        )
                                                        .ghost()
                                                        .xsmall()
                                                        .label(label)
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.expanded_features =
                                                                !this.expanded_features;
                                                            cx.notify();
                                                        })),
                                                    )
                                                }),
                                        ),
                                )
                            })
                            // Alternative ports selector when a game has competing recompilations.
                            .when(has_alternatives, |col| {
                                col.child(
                            v_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .child(t("manage.recomps.detail.versions_heading")),
                                )
                                .child(h_flex().flex_wrap().gap_2().children(
                                    variants.into_iter().map(
                                        |(ix, name, stars, recommended, var_installed)| {
                                            let active = ix == self.selected_ix;
                                            let label =
                                                match (recommended, stars.filter(|&s| s > 0)) {
                                                    (true, Some(s)) => t_args(
                                                        "manage.recomps.detail.variant_rec_stars",
                                                        &[
                                                            ("name", &name),
                                                            ("stars", &format_stars(s)),
                                                        ],
                                                    ),
                                                    (true, None) => t_args(
                                                        "manage.recomps.detail.variant_rec",
                                                        &[("name", &name)],
                                                    ),
                                                    (false, Some(s)) => SharedString::from(
                                                        format!("{name} ({})", format_stars(s)),
                                                    ),
                                                    (false, None) => SharedString::from(name),
                                                };
                                            h_flex()
                                                .id(ElementId::Name(
                                                    format!("recomp-var-{ix}").into(),
                                                ))
                                                .items_center()
                                                .gap_1p5()
                                                .cursor_pointer()
                                                .px_3()
                                                .py_1p5()
                                                .rounded(radius)
                                                .border_1()
                                                .border_color(if active { primary } else { border })
                                                .text_xs()
                                                .font_medium()
                                                .when(var_installed, |pill| {
                                                    pill.child(
                                                        Icon::new(IconName::Check)
                                                            .xsmall()
                                                            .text_color(success),
                                                    )
                                                })
                                                .child(label)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.selected_ix = ix;
                                                    this.expanded_desc = false;
                                                    this.expanded_features = false;
                                                    cx.notify();
                                                }))
                                        },
                                    ),
                                ))
                                .when_some(variant_note, |inner, note| {
                                    inner.child(div().text_xs().text_color(muted).child(note))
                                }),
                        )
                            })
                            // Plain-language BYOD requirement box.
                            .child(if setup_pending {
                                Alert::warning(
                                    "recomp-setup-pending-alert",
                                    t("manage.recomps.detail.setup_pending"),
                                )
                                .title(t("manage.recomps.badge.setup_needed"))
                            } else {
                                match needs_text {
                                    Some(req) => Alert::warning(
                                        "recomp-needs-alert",
                                        t_args(
                                            "manage.recomps.detail.needs_body",
                                            &[("needs", &req)],
                                        ),
                                    )
                                    .title(t("manage.recomps.detail.needs_title")),
                                    None => Alert::info(
                                        "recomp-standalone-alert",
                                        t("manage.recomps.detail.standalone_body"),
                                    )
                                    .title(t("manage.recomps.detail.standalone_title")),
                                }
                            })
                            .when_some(note_text, |col, note| {
                                col.child(div().text_xs().text_color(muted).child(note))
                            }),
                    ),
            )
            .child({
                let viewer = irori_ui::models::viewer_mode(cx);
                DialogFooter::new()
                    .when(!viewer && !installed, |f| {
                        f.child(
                            Button::new("recomp-detail-options")
                                .outline()
                                .label(t("manage.recomps.detail.install_options"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    irori_ui::hooks::install_game(id_opts.clone(), window, cx);
                                }),
                        )
                    })
                    .when(installed, |f| {
                        f.child(
                            Button::new("recomp-detail-open-page")
                                .outline()
                                .label(t("manage.recomps.detail.open_page"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    navigate(Route::Game(id_page.clone()), cx);
                                }),
                        )
                    })
                    .when(!viewer, |f| {
                        f.child(match status {
                            CardStatus::Installed => Button::new("recomp-detail-play")
                                .primary()
                                .icon(IconName::Play)
                                .label(t("manage.recomps.action.play"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    irori_ui::hooks::play_game(id_play.clone(), window, cx);
                                }),
                            CardStatus::Busy => Button::new("recomp-detail-busy")
                                .outline()
                                .label(t("manage.recomps.action.installing")),
                            CardStatus::Available => Button::new("recomp-detail-install")
                                .primary()
                                .icon(IconName::Download)
                                .label(t("manage.recomps.action.install"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    trigger_one_click_install(
                                        entry_for_install.clone(),
                                        window,
                                        cx,
                                    );
                                }),
                        })
                    })
            })
    }
}
