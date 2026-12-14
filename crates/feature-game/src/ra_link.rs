//! "Link RetroAchievements": set or clear a per-game manual RetroAchievements
//! game ID (`iroriRaGameId`) on emulated games so ROM hacks, translations, or
//! non-standard dumps resolve achievements without relying on ROM hashing.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, rems,
};
use irori_core::{AchievementGameCandidate, GameId};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models, run};

/// Parse a positive RetroAchievements game ID from either a bare integer
/// (`"14402"`) or a RetroAchievements game URL
/// (`"https://retroachievements.org/game/14402"`).
pub fn parse_ra_game_id(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(id) = trimmed.parse::<u64>() {
        return (id > 0).then_some(id);
    }
    let lower = trimmed.to_ascii_lowercase();
    let idx = lower.find("retroachievements.org/game/")?;
    let after = trimmed.get(idx + "retroachievements.org/game/".len()..)?;
    let digits = after
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap_or_default();
    let id = digits.parse::<u64>().ok()?;
    (id > 0).then_some(id)
}

/// Human-readable status sentence for the current manual RA link.
pub(crate) fn describe(ra_game_id: Option<u64>) -> SharedString {
    match ra_game_id.filter(|id| *id > 0) {
        Some(id) => t_args("game.ra_link.chosen", &[("id", &id.to_string())]),
        None => t("game.ra_link.unlinked"),
    }
}

/// Full Details card row for an emulated game's manual RetroAchievements link,
/// keeping the `"RetroAchievements"` brand label on a single line.
pub(crate) fn render_detail_row(id: &GameId, ra_game_id: Option<u64>, muted: Hsla) -> AnyElement {
    h_flex()
        .w_full()
        .items_center()
        .gap_3()
        .py_1p5()
        .text_sm()
        .child(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_color(muted)
                .child("RetroAchievements"),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(render_detail_value(id, ra_game_id)),
        )
        .into_any_element()
}

/// Inline Details card value + Link/Change button for an emulated game's
/// manual RetroAchievements game ID override.
pub(crate) fn render_detail_value(id: &GameId, ra_game_id: Option<u64>) -> AnyElement {
    let current = ra_game_id.filter(|v| *v > 0);
    let value: AnyElement = match current {
        Some(ra_id) => {
            let label = t_args("game.ra_link.game_id", &[("id", &ra_id.to_string())]);
            match irori_ui::web_url(&format!("https://retroachievements.org/game/{ra_id}")) {
                Some(url) => gpui_kit::component::link::Link::new("details-ra-game")
                    .href(url)
                    .child(label)
                    .into_any_element(),
                None => div().text_sm().child(label).into_any_element(),
            }
        }
        None => div()
            .text_sm()
            .child(t("game.ra_link.automatic_short"))
            .into_any_element(),
    };
    let click_id = id.clone();
    let change = Button::new("details-ra-link")
        .ghost()
        .xsmall()
        .label(if current.is_some() {
            t("game.ra_link.change")
        } else {
            t("game.ra_link.link")
        })
        .tooltip(describe(current))
        .on_click(move |_, window, cx| open_ra_link_dialog(click_id.clone(), window, cx));
    h_flex()
        .w_full()
        .gap_2()
        .justify_between()
        .child(div().min_w_0().truncate().child(value))
        .child(change)
        .into_any_element()
}

/// Open the manual RetroAchievements link dialog for an emulated game.
pub fn open_ra_link_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let Some(game) = models(cx).library.read(cx).snapshot.get(&id).cloned() else {
        return;
    };
    let title = game.title.clone();
    let system = game.system.clone();
    let dialog = cx.new(|cx| RaLinkDialog::new(id, system, title.clone(), window, cx));
    let width = window.rem_size() * 34.;
    let heading = t_args("game.ra_link.title", &[("title", &title)]);
    window.open_dialog(cx, move |d, _, _| {
        d.title(heading.clone()).width(width).child(dialog.clone())
    });
}

struct RaLinkDialog {
    id: GameId,
    system: Option<String>,
    game_title: String,
    current: Option<u64>,
    candidates: Vec<AchievementGameCandidate>,
    search_seq: u64,
    input: Entity<InputState>,
    error: Option<SharedString>,
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl RaLinkDialog {
    fn new(
        id: GameId,
        system: Option<String>,
        game_title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("game.ra_link.placeholder")));
        let subscriptions = vec![cx.subscribe_in(
            &input,
            window,
            |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change => {
                    this.error = None;
                    let q = this.input.read(cx).value().to_string();
                    this.refresh_candidates(q, window, cx);
                    cx.notify();
                }
                _ => {}
            },
        )];
        let (b, load_id) = (backend(cx), id.clone());
        let load_task = irori_ui::state::run_infallible(cx, async move {
            let settings = b.settings.clone();
            b.spawn_blocking(move || settings.game(&load_id).ra_game_id.filter(|v| *v > 0))
                .await
                .ok()
                .flatten()
        });
        cx.spawn_in(window, async move |this, cx| {
            let loaded = load_task.await.flatten();
            let _ = this.update_in(cx, |this, window, cx| {
                this.current = loaded;
                if let Some(ra_id) = loaded
                    && this.input.read(cx).value().trim().is_empty()
                {
                    this.input
                        .update(cx, |s, cx| s.set_value(ra_id.to_string(), window, cx));
                }
                cx.notify();
            });
        })
        .detach();
        let mut this = Self {
            id,
            system,
            game_title: game_title.clone(),
            current: None,
            candidates: Vec::new(),
            search_seq: 0,
            input,
            error: None,
            saving: false,
            _subscriptions: subscriptions,
        };
        this.refresh_candidates(game_title, window, cx);
        this
    }

    fn refresh_candidates(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(system) = self.system.clone() else {
            return;
        };
        // If the user typed a raw numeric ID or RA URL, search using the game title instead.
        let effective = if query.trim().is_empty() || parse_ra_game_id(&query).is_some() {
            self.game_title.clone()
        } else {
            query
        };
        self.search_seq = self.search_seq.wrapping_add(1);
        let seq = self.search_seq;
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            b.search_ra_games(&system, &effective).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(found) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.search_seq == seq {
                    this.candidates = found;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let raw = self.input.read(cx).value().to_string();
        if raw.trim().is_empty() {
            self.save(None, window, cx);
            return;
        }
        match parse_ra_game_id(&raw) {
            Some(id) => self.save(Some(id), window, cx),
            None => {
                self.error = Some(t("game.ra_link.invalid"));
                cx.notify();
            }
        }
    }

    fn save(&mut self, ra_game_id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        self.saving = true;
        self.error = None;
        cx.notify();
        let (b, id) = (backend(cx), self.id.clone());
        let task = run(cx, async move { b.set_ra_game_id(&id, ra_game_id).await });
        cx.spawn_in(window, async move |_, cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| {
                window.close_dialog(cx);
                if let Err(e) = result {
                    window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("game.ra_link.failed")),
                        cx,
                    );
                }
            });
        })
        .detach();
    }
}

impl Render for RaLinkDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, danger, primary, fg, bg) = (
            theme.muted_foreground,
            theme.danger,
            theme.primary,
            theme.foreground,
            theme.background,
        );
        let hairline = hairline_color(cx);
        let capsule_input = h_flex()
            .w_full()
            .h(rems(2.1))
            .px_3()
            .gap_2()
            .items_center()
            .rounded_full()
            .bg(bg)
            .border_1()
            .border_color(hairline)
            .child(Icon::new(IconName::Search).xsmall().text_color(muted))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.input)
                        .appearance(false)
                        .small()
                        .cleanable(true),
                ),
            );

        let candidates = self.candidates.clone();
        let current = self.current;
        let list_el = (!candidates.is_empty()).then(|| {
            let shown = candidates.len().min(6);
            let list_h = (shown as f32 * 3.35).min(11.5);
            div().w_full().h(rems(list_h)).overflow_hidden().child(
                v_flex()
                    .id("ra-candidate-list")
                    .size_full()
                    .pr_1p5()
                    .gap_1()
                    .overflow_y_scrollbar()
                    .children(candidates.into_iter().take(6).enumerate().map(|(ix, c)| {
                        let active = current == Some(c.id);
                        let ra_id = c.id;
                        let sub = if c.achievements > 0 {
                            t_args(
                                "game.ra_link.candidate_meta",
                                &[
                                    ("id", &c.id.to_string()),
                                    ("count", &c.achievements.to_string()),
                                ],
                            )
                        } else {
                            t_args("game.ra_link.game_id", &[("id", &c.id.to_string())])
                        };
                        h_flex()
                            .id(("ra-candidate", ix))
                            .w_full()
                            .px_3()
                            .py_1p5()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .rounded(theme.radius)
                            .border_1()
                            .cursor_pointer()
                            .border_color(if active { primary } else { hairline })
                            .bg(if active {
                                primary.opacity(0.14)
                            } else {
                                bg.opacity(0.6)
                            })
                            .hover(|s| s.bg(fg.opacity(0.08)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.save(Some(ra_id), window, cx);
                            }))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div().text_xs().font_semibold().truncate().child(c.title),
                                    )
                                    .child(div().text_xs().text_color(muted).truncate().child(sub)),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(if active { primary } else { muted })
                                    .child(t("game.ra_link.link")),
                            )
                    })),
            )
        });

        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .text_sm()
                    .child(div().child(describe(self.current)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("game.ra_link.explain")),
                    ),
            )
            .child(capsule_input)
            .children(list_el)
            .when_some(self.error.clone(), |el, msg| {
                el.child(div().text_xs().text_color(danger).child(msg))
            })
            .child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .items_center()
                    .child(div().when(self.current.is_some(), |slot| {
                        slot.child(
                            Button::new("ra-link-automatic")
                                .ghost()
                                .small()
                                .icon(IconName::Undo2)
                                .label(t("game.ra_link.automatic"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save(None, window, cx);
                                })),
                        )
                    }))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("ra-link-cancel")
                                    .ghost()
                                    .small()
                                    .label(t("game.common.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("ra-link-save")
                                    .primary()
                                    .small()
                                    .icon(IconName::Check)
                                    .label(t("game.ra_link.save"))
                                    .loading(self.saving)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit(window, cx);
                                    })),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bare_ids_and_retroachievements_urls() {
        assert_eq!(parse_ra_game_id("14402"), Some(14402));
        assert_eq!(parse_ra_game_id("  123  "), Some(123));
        assert_eq!(
            parse_ra_game_id("https://retroachievements.org/game/14402"),
            Some(14402)
        );
        assert_eq!(
            parse_ra_game_id("https://RetroAchievements.org/game/999/foo?bar=1"),
            Some(999)
        );
        assert_eq!(parse_ra_game_id(""), None);
        assert_eq!(parse_ra_game_id("0"), None);
        assert_eq!(
            parse_ra_game_id("https://retroachievements.org/game/0"),
            None
        );
        assert_eq!(parse_ra_game_id("not-an-id"), None);
        assert_eq!(parse_ra_game_id("https://example.com/game/14402"), None);
    }
}
