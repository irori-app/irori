//! Off-thread Year in review aggregation, story backdrop art selection, and
//! shareable PNG card save/copy actions.

use std::path::PathBuf;

use chrono::{Local, NaiveDate, NaiveDateTime};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, ClipboardItem, Context, Hsla, Image, ImageFormat, Window, rems};
use irori_core::GameId;
use irori_services::{AchievementIndex, LibrarySnapshot, ScreenshotIndex, UserData};
use irori_ui::UiColors;
use irori_ui::art::{Art, art_store};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::Story;
use super::analytics::{LibrarySources, compute_library_extras};
use super::card::{self, CardColors, CardGame, CardInput, CardLayout};
use super::compute::{self, Timed, YearReview};
use super::primitives::{percent, year_facts};
use super::stories_analytics::badge_title;
use super::stories_library::profile_title;
use super::view::YearReviewView;
use crate::stats::hero::game_title;
use crate::stats::model::History;
use crate::stats::{album, deduplicated_library_keys, text};

const CARD_GAMES: usize = 5;

pub(super) struct FullInput<'a> {
    pub sessions: &'a [Timed],
    pub history: &'a History,
    pub year: i32,
    pub user: &'a UserData,
    pub snapshot: &'a LibrarySnapshot,
    pub achievements: &'a AchievementIndex,
    pub screenshots: &'a ScreenshotIndex,
    pub today: NaiveDate,
}

pub(super) fn compute_full(input: &FullInput<'_>) -> YearReview {
    let mut review = compute::compute(input.sessions, input.year, input.user, |id| {
        input.snapshot.get(id).and_then(|g| g.system.clone())
    });
    if !review.is_empty() {
        let dedup = deduplicated_library_keys(input.snapshot, input.user, input.history);
        let sources = LibrarySources {
            snapshot: input.snapshot,
            user: input.user,
            history: input.history,
            dedup_keys: &dedup,
            achievements: Some(input.achievements),
            screenshots: Some(input.screenshots),
            today: input.today,
        };
        review.extras = compute_library_extras(&review, &sources, local_time, album::local_day);
    }
    review
}

pub(super) fn local_time(time: &str) -> Option<NaiveDateTime> {
    chrono::DateTime::parse_from_rfc3339(time)
        .ok()
        .map(|t| t.with_timezone(&Local).naive_local())
}

pub(super) fn story_art(story: Story, review: &YearReview, sessions: &[Timed]) -> Option<GameId> {
    let top = review.games.first().map(|g| g.id.clone());
    match story {
        Story::Months => review
            .busiest_month()
            .and_then(|m| review.top_of_month(sessions, m).cloned())
            .or(top),
        Story::Records | Story::LongestSessions => review
            .longest_session
            .as_ref()
            .map(|s| s.game.clone())
            .or(top),
        Story::LongestBreak => review
            .longest_break
            .as_ref()
            .map(|b| b.returned_with.clone())
            .or(top),
        Story::Comebacks => review.comebacks.first().map(|c| c.id.clone()).or(top),
        Story::NewAndBeaten | Story::Goal => review
            .beaten
            .last()
            .map(|(id, _)| id.clone())
            .or_else(|| review.new_games.first().cloned())
            .or(top),
        Story::Achievements => review
            .extras
            .achievements
            .as_ref()
            .and_then(|a| a.rarest.as_ref())
            .map(|u| u.game.clone())
            .or(top),
        Story::Captures => review
            .extras
            .captures
            .as_ref()
            .and_then(|c| c.top_game.as_ref())
            .map(|(id, _)| id.clone())
            .or(top),
        Story::Numbers
        | Story::Comparisons
        | Story::Rhythm
        | Story::Heatmap
        | Story::Genres
        | Story::Stores
        | Story::Badges => review.games.get(1).map(|g| g.id.clone()).or(top),
        Story::GuessTop3 => review.games.get(3).map(|g| g.id.clone()).or(top),
        Story::Intro | Story::TopGame | Story::TopGames | Story::Summary => top,
    }
}

fn rgb(color: Hsla) -> [u8; 3] {
    let c = color.to_rgb();
    [c.r, c.g, c.b].map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
}

pub(super) fn card_input(
    review: &YearReview,
    layout: CardLayout,
    window: &mut Window,
    cx: &mut App,
) -> CardInput {
    let snapshot = models(cx).library.read(cx).snapshot.clone();
    let c = UiColors::of(cx);
    let colors = CardColors {
        background: rgb(c.bg),
        foreground: rgb(c.fg),
        muted: rgb(c.muted),
        accent: rgb(irori_ui::style::legible(
            c.primary,
            &[c.bg],
            irori_ui::style::TEXT_CONTRAST,
            cx,
        )),
        surface: rgb(c.secondary),
    };
    let cover_width = irori_ui::components::physical_width(rems(3.5), window);
    let store = art_store(cx);
    let games = review
        .games
        .iter()
        .take(CARD_GAMES)
        .map(|g| {
            let cover = snapshot
                .get(&g.id)
                .and_then(|info| info.cover_art())
                .and_then(|url| {
                    match store.update(cx, |s, cx| s.get(url, cover_width, false, cx)) {
                        Art::Ready(path) => Some(path.to_path_buf()),
                        _ => None,
                    }
                });
            CardGame {
                title: game_title(&g.id, &snapshot).to_string(),
                detail: format!(
                    "{} · {}",
                    text::hours(g.seconds / 60),
                    percent(review.share(g))
                ),
                share: review.share(g),
                cover,
            }
        })
        .collect();
    let backdrop = review
        .games
        .first()
        .and_then(|g| snapshot.get(&g.id))
        .and_then(|g| g.hero_art())
        .and_then(|url| irori_ui::art::ambient(url, cx))
        .map(|a| a.backdrop.to_path_buf());
    let mut facts: Vec<(String, String)> = year_facts(review)
        .into_iter()
        .map(|(v, c)| (v, c.to_string()))
        .collect();
    if let Some(run) = review.longest_streak.filter(|r| r.days > 1) {
        facts.push((
            run.days.to_string(),
            t("library.year.word.day_streak").to_string(),
        ));
    }
    let profile = review.extras.profile.map(|p| profile_title(p).to_string());
    let badges = review
        .extras
        .badges
        .iter()
        .take(3)
        .map(|b| badge_title(b.kind).to_string())
        .collect();
    CardInput {
        layout,
        colors,
        eyebrow: t("library.year.eyebrow").to_string(),
        year: review.year.to_string(),
        headline: t_args(
            "library.year.card.headline",
            &[("hours", &text::hours(review.seconds / 60))],
        )
        .to_string(),
        profile,
        badges,
        facts,
        games_title: t("library.year.top_games.eyebrow").to_string(),
        games,
        backdrop,
        brand: "Irori".into(),
    }
}

impl YearReviewView {
    pub(super) fn save_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.review_clone() else {
            return;
        };
        self.pause_auto_by_interaction(cx);
        let input = card_input(&review, self.card_layout, window, cx);
        let name = t_args(
            "library.year.card.file_name",
            &[("year", &review.year.to_string())],
        );
        let dir = dirs::picture_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(&format!("{name}.png")));
        self.saving = true;
        cx.notify();
        let b = backend(cx);
        cx.spawn_in(window, async move |this, cx| {
            let path: Option<PathBuf> = rx.await.ok().and_then(Result::ok).flatten();
            let result = match path {
                Some(path) => match cx.update(|_, cx| {
                    let b = b.clone();
                    irori_ui::run(cx, async move {
                        let (backdrop, covers) = card::load_images(&input).await;
                        b.spawn_blocking(move || {
                            let fonts = irori_ui::theme::bundled_fonts();
                            let refs: Vec<&[u8]> = fonts.iter().map(Vec::as_slice).collect();
                            let png =
                                card::render_png(&input, backdrop.as_deref(), &covers, &refs)?;
                            irori_core_io::json_store::write_bytes(&path, &png)?;
                            anyhow::Ok(path)
                        })
                        .await?
                    })
                }) {
                    Ok(task) => Some(task.await),
                    Err(e) => Some(Err(e)),
                },
                None => None,
            };
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Some(Ok(path)) => {
                        let file = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        window.push_notification(
                            Notification::success(t_args(
                                "library.year.card.saved",
                                &[("file", &file)],
                            )),
                            cx,
                        );
                        cx.reveal_path(&path);
                    }
                    Some(Err(e)) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("library.year.card.save_failed")),
                        cx,
                    ),
                    None => {}
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn copy_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.review_clone() else {
            return;
        };
        self.pause_auto_by_interaction(cx);
        let input = card_input(&review, self.card_layout, window, cx);
        self.copying = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let (backdrop, covers) = card::load_images(&input).await;
            b.spawn_blocking(move || {
                let fonts = irori_ui::theme::bundled_fonts();
                let refs: Vec<&[u8]> = fonts.iter().map(Vec::as_slice).collect();
                card::render_png(&input, backdrop.as_deref(), &covers, &refs)
            })
            .await?
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.copying = false;
                match result {
                    Ok(png) => {
                        let image = Image::from_bytes(ImageFormat::Png, png);
                        cx.write_to_clipboard(ClipboardItem::new_image(&image));
                        window.push_notification(
                            Notification::success(t("library.year.card.copied")),
                            cx,
                        );
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("library.year.card.copy_failed")),
                        cx,
                    ),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
