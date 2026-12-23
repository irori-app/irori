//! Full-window Year in review stories, keyboard/click navigation, and PNG card export.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::{Local, NaiveDateTime};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, FocusHandle, Hsla, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px, relative, rems,
};
use irori_core::GameId;
use irori_services::{LibrarySnapshot, UserData};
use irori_ui::UiColors;
use irori_ui::art::{Art, LruImageCache, art_store};
use irori_ui::components::{ArtBackdrop, BackdropInk, CapsuleBtn, EmptyState, RowClickFn};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend, models, nav};

use super::hero::{abs_fill, centered, game_title, glow_shadow, icon_btn, row_mid, trunc};
use super::spawn_blocking_load;
use super::text;
use super::year::{self, Story, Timed, YearReview};
use super::year_card::{self, CardColors, CardGame, CardInput};
use super::year_primitives::{accent, glass_pill, percent, year_facts};

pub const YEAR_REVIEW_CONTEXT: &str = "YearReview";
const CARD_GAMES: usize = 5;
const RISE_PX: f32 = 18.;

struct Loaded {
    sessions: Arc<Vec<Timed>>,
    /// Years with play, newest first.
    years: Vec<i32>,
}

pub struct YearReviewView {
    focus: FocusHandle,
    requested: Option<i32>,
    loaded: Option<Loaded>,
    review: Option<Arc<YearReview>>,
    stories: Vec<Story>,
    index: usize,
    pub(super) saving: bool,
    images: Entity<LruImageCache>,
    _subscriptions: Vec<Subscription>,
}

impl YearReviewView {
    pub fn new(year: Option<i32>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let handle = focus.clone();
        window.defer(cx, move |window, cx| handle.focus(window, cx));
        let store = art_store(cx);
        let mut view = Self {
            focus,
            requested: year,
            loaded: None,
            review: None,
            stories: Vec::new(),
            index: 0,
            saving: false,
            images: LruImageCache::new(32, cx),
            _subscriptions: vec![cx.observe(&store, |_, _, cx| cx.notify())],
        };
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (snapshot, user) = super::StatsView::library_data(cx);
        let (requested, today) = (self.requested, Local::now().date_naive());
        spawn_blocking_load(
            cx,
            move |b| {
                let sessions = Arc::new(year::timed(b.visible_sessions(), local_time));
                let years = year::years(&sessions);
                let year = requested
                    .filter(|y| years.contains(y))
                    .or_else(|| year::default_year(today, &years));
                let review = year.map(|y| Arc::new(compute(&sessions, y, &user, &snapshot)));
                (Loaded { sessions, years }, review)
            },
            |this, (loaded, review), cx| {
                this.loaded = Some(loaded);
                this.show(review, cx);
            },
        );
    }

    fn pick_year(&mut self, year: i32, cx: &mut Context<Self>) {
        let Some(sessions) = self.loaded.as_ref().map(|l| l.sessions.clone()) else {
            return;
        };
        let (snapshot, user) = super::StatsView::library_data(cx);
        spawn_blocking_load(
            cx,
            move |_| Arc::new(compute(&sessions, year, &user, &snapshot)),
            |this, review, cx| this.show(Some(review), cx),
        );
    }

    fn show(&mut self, review: Option<Arc<YearReview>>, cx: &mut Context<Self>) {
        self.stories = review.as_deref().map(year::stories).unwrap_or_default();
        self.review = review;
        self.index = 0;
        cx.notify();
    }

    fn year(&self) -> Option<i32> {
        self.review.as_ref().map(|r| r.year)
    }

    fn neighbour_year(&self, by: i32) -> Option<i32> {
        let (years, year) = (&self.loaded.as_ref()?.years, self.year()?);
        let ix = years.iter().position(|y| *y == year)?;
        if by < 0 {
            years.get(ix + 1).copied()
        } else {
            ix.checked_sub(1).and_then(|i| years.get(i).copied())
        }
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.stories.is_empty() {
            return;
        }
        self.index = self
            .index
            .saturating_add_signed(by)
            .min(self.stories.len() - 1);
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn go_to(&mut self, index: usize, cx: &mut Context<Self>) {
        self.index = index.min(self.stories.len().saturating_sub(1));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if nav::navigator(cx).read(cx).can_go_back() {
            nav::go_back(cx);
        } else {
            nav::navigate(Route::Stats, cx);
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let on_page = self.focus.is_focused(window);
        match event.keystroke.key.as_str() {
            "left" | "pageup" => self.step(-1, window, cx),
            "right" | "pagedown" => self.step(1, window, cx),
            "space" | "enter" if on_page => self.step(1, window, cx),
            "home" => self.go_to(0, cx),
            "end" => self.go_to(usize::MAX, cx),
            "escape" => self.close(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn save_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.review.clone() else {
            return;
        };
        let input = card_input(&review, window, cx);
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
                        let (backdrop, covers) = year_card::load_images(&input).await;
                        b.spawn_blocking(move || {
                            let fonts = irori_ui::theme::bundled_fonts();
                            let refs: Vec<&[u8]> = fonts.iter().map(Vec::as_slice).collect();
                            let png =
                                year_card::render_png(&input, backdrop.as_deref(), &covers, &refs)?;
                            irori_core::json_store::write_bytes(&path, &png)?;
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
            let _ = this.update_in(cx, |this, window, cx| {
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
            });
        })
        .detach();
    }
    #[cfg(test)]
    pub(crate) fn is_loaded(&self) -> bool {
        self.loaded.is_some()
    }

    #[cfg(test)]
    pub(crate) fn story_count(&self) -> usize {
        self.stories.len()
    }

    #[cfg(test)]
    pub(crate) fn current_index(&self) -> usize {
        self.index
    }

    #[cfg(test)]
    pub(crate) fn active_year(&self) -> Option<i32> {
        self.year()
    }
}

fn compute(
    sessions: &[Timed],
    year: i32,
    user: &UserData,
    snapshot: &LibrarySnapshot,
) -> YearReview {
    year::compute(sessions, year, user, |id| {
        snapshot.get(id).and_then(|g| g.system.clone())
    })
}

fn local_time(time: &str) -> Option<NaiveDateTime> {
    chrono::DateTime::parse_from_rfc3339(time)
        .ok()
        .map(|t| t.with_timezone(&Local).naive_local())
}

fn story_art(story: Story, review: &YearReview, sessions: &[Timed]) -> Option<GameId> {
    let top = review.games.first().map(|g| g.id.clone());
    match story {
        Story::Months => review
            .busiest_month()
            .and_then(|m| review.top_of_month(sessions, m).cloned())
            .or(top),
        Story::Records => review
            .longest_session
            .as_ref()
            .map(|s| s.game.clone())
            .or(top),
        Story::Comebacks => review.comebacks.first().map(|c| c.id.clone()).or(top),
        Story::NewAndBeaten => review
            .beaten
            .last()
            .map(|(id, _)| id.clone())
            .or_else(|| review.new_games.first().cloned())
            .or(top),
        Story::Numbers | Story::Rhythm | Story::Stores => {
            review.games.get(1).map(|g| g.id.clone()).or(top)
        }
        _ => top,
    }
}

fn rgb(color: Hsla) -> [u8; 3] {
    let c = color.to_rgb();
    [c.r, c.g, c.b].map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
}

fn card_input(review: &YearReview, window: &mut Window, cx: &mut App) -> CardInput {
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
    CardInput {
        colors,
        eyebrow: t("library.year.eyebrow").to_string(),
        year: review.year.to_string(),
        headline: t_args(
            "library.year.card.headline",
            &[("hours", &text::hours(review.seconds / 60))],
        )
        .to_string(),
        facts,
        games_title: t("library.year.top_games.eyebrow").to_string(),
        games,
        backdrop,
        brand: "Irori".into(),
    }
}

fn glass_nav_btn(
    id: &'static str,
    icon: IconName,
    label: SharedString,
    disabled: bool,
    ink: BackdropInk,
    on_click: RowClickFn,
) -> AnyElement {
    Button::new(id)
        .ghost()
        .small()
        .rounded_full()
        .bg(ink.panel)
        .border_1()
        .border_color(ink.text.opacity(0.14))
        .icon(Icon::new(icon))
        .accessibility_label(label.clone())
        .tooltip(label)
        .disabled(disabled)
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .into_any_element()
}

impl Render for YearReviewView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = models(cx).library.read(cx).snapshot.clone();
        let story = self.stories.get(self.index).copied();
        let art = match (&self.review, &self.loaded, story) {
            (Some(r), Some(l), Some(s)) => story_art(s, r, &l.sessions),
            _ => None,
        }
        .and_then(|id| snapshot.get(&id))
        .and_then(|g| g.hero_art())
        .map(str::to_owned);
        let ink = BackdropInk::of(art.as_deref(), cx);
        let body = match (&self.loaded, self.review.clone(), story) {
            (None, _, _) => centered(Spinner::new().large()),
            (Some(_), Some(review), Some(story)) => {
                let content = self.render_story(story, &review, &snapshot, ink, cx);
                irori_ui::motion::rise_in(
                    SharedString::from(format!("year-story-{}-{}", review.year, self.index)),
                    div().size_full().child(content),
                    RISE_PX,
                )
            }
            _ => {
                let mut close_btn =
                    CapsuleBtn::outline("year-empty-close", t("library.year.close"));
                close_btn.size = gpui_kit::component::Size::Medium;
                close_btn.on_click = Some(Box::new(cx.listener(|this, _, _, cx| this.close(cx))));
                centered(
                    v_flex()
                        .items_center()
                        .gap_4()
                        .child(
                            EmptyState::new(IconName::Sparkles, t("library.year.empty.title"))
                                .description(t("library.year.empty.description")),
                        )
                        .child(close_btn),
                )
            }
        };
        let zone =
            |id: &'static str, left: bool, frac: f32, step: isize, cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .absolute()
                    .top_0()
                    .map(|d| if left { d.left_0() } else { d.right_0() })
                    .h_full()
                    .w(relative(frac))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| this.step(step, window, cx)))
            };
        div()
            .image_cache(self.images.clone())
            .id("year-review")
            .key_context(YEAR_REVIEW_CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(
                cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    this.on_key(event, window, cx)
                }),
            )
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(cx.theme().background)
            .text_color(ink.text)
            .child(ArtBackdrop::new(art).image_cache(&self.images))
            .when(!self.stories.is_empty(), |d| {
                d.child(zone("year-zone-back", true, 0.3, -1, cx))
                    .child(zone("year-zone-next", false, 0.7, 1, cx))
            })
            .child(
                abs_fill()
                    .flex()
                    .flex_col()
                    .child(self.render_top(ink, cx))
                    .child(v_flex().flex_1().min_h_0().px_10().py_4().child(body))
                    .child(self.render_bottom(ink, cx)),
            )
    }
}

impl YearReviewView {
    fn render_top(&self, ink: BackdropInk, cx: &mut Context<Self>) -> AnyElement {
        let glow = accent(ink, cx);
        let segments: Vec<_> = (0..self.stories.len())
            .map(|ix| {
                div()
                    .id(("year-segment", ix))
                    .flex_1()
                    .h(px(4.))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(if ix <= self.index {
                        glow
                    } else {
                        ink.text.opacity(0.22)
                    })
                    .when(ix == self.index, |d| {
                        d.shadow(glow_shadow(glow.opacity(0.55), 8.))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to(ix, cx)))
            })
            .collect();
        let year = self.year().map(|y| y.to_string()).unwrap_or_default();
        let (before, after) = (self.neighbour_year(-1), self.neighbour_year(1));
        let picker = self
            .loaded
            .as_ref()
            .is_some_and(|l| l.years.len() > 1)
            .then(|| {
                let step_year = |id, icon, key, target: Option<i32>, cx: &mut Context<Self>| {
                    icon_btn(
                        id,
                        icon,
                        t(key),
                        true,
                        target.is_none(),
                        Box::new(cx.listener(move |this, _, _, cx| {
                            if let Some(y) = target {
                                this.pick_year(y, cx);
                            }
                        })),
                    )
                };
                glass_pill(ink)
                    .gap_1()
                    .px_1()
                    .py_0()
                    .child(step_year(
                        "year-previous",
                        IconName::ChevronLeft,
                        "library.year.previous_year",
                        before,
                        cx,
                    ))
                    .child(
                        div()
                            .min_w(rems(3.5))
                            .text_center()
                            .text_sm()
                            .font_semibold()
                            .child(year),
                    )
                    .child(step_year(
                        "year-next",
                        IconName::ChevronRight,
                        "library.year.next_year",
                        after,
                        cx,
                    ))
            });
        v_flex()
            .id("year-top")
            .occlude()
            .w_full()
            .px_10()
            .pt_6()
            .gap_4()
            .child(h_flex().w_full().gap_1().children(segments))
            .child(
                row_mid(0.75)
                    .w_full()
                    .child(
                        row_mid(0.5)
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_semibold()
                            .text_color(ink.muted)
                            .child(Icon::new(IconName::Sparkles).small().text_color(glow))
                            .child(trunc(t("library.year.eyebrow"))),
                    )
                    .children(picker)
                    .child(icon_btn(
                        "year-close",
                        IconName::X,
                        t("library.year.close"),
                        false,
                        false,
                        Box::new(cx.listener(|this, _, _, cx| this.close(cx))),
                    )),
            )
            .into_any_element()
    }

    fn render_bottom(&self, ink: BackdropInk, cx: &mut Context<Self>) -> AnyElement {
        if self.stories.is_empty() {
            return div().into_any_element();
        }
        let last = self.index + 1 == self.stories.len();
        let (fwd_icon, fwd_label) = if last {
            (IconName::X, t("library.year.close"))
        } else {
            (IconName::ChevronRight, t("library.year.forward"))
        };
        row_mid(0.75)
            .id("year-bottom")
            .occlude()
            .w_full()
            .px_10()
            .pb_6()
            .child(
                trunc(t("library.year.hint"))
                    .flex_1()
                    .text_xs()
                    .text_color(ink.muted),
            )
            .child(
                glass_pill(ink)
                    .text_xs()
                    .font_semibold()
                    .text_color(ink.text)
                    .child(format!("{} / {}", self.index + 1, self.stories.len())),
            )
            .child(glass_nav_btn(
                "year-back",
                IconName::ChevronLeft,
                t("library.year.back"),
                self.index == 0,
                ink,
                Box::new(cx.listener(|this, _, window, cx| this.step(-1, window, cx))),
            ))
            .child(glass_nav_btn(
                "year-forward",
                fwd_icon,
                fwd_label,
                false,
                ink,
                Box::new(cx.listener(move |this, _, window, cx| {
                    if last {
                        this.close(cx)
                    } else {
                        this.step(1, window, cx)
                    }
                })),
            ))
            .into_any_element()
    }
}
