//! "Link RetroAchievements": set or clear a per-game manual RetroAchievements
//! game ID (`iroriRaGameId`) on emulated games so ROM hacks, translations, or
//! non-standard dumps resolve achievements without relying on ROM hashing.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::GameId;
use irori_ui::i18n::{t, t_args};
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
    let dialog = cx.new(|cx| RaLinkDialog::new(id, window, cx));
    let width = window.rem_size() * 30.;
    let heading = t_args("game.ra_link.title", &[("title", &title)]);
    window.open_dialog(cx, move |d, _, _| {
        d.title(heading.clone()).width(width).child(dialog.clone())
    });
}

struct RaLinkDialog {
    id: GameId,
    current: Option<u64>,
    input: Entity<InputState>,
    error: Option<SharedString>,
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl RaLinkDialog {
    fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("game.ra_link.placeholder")));
        let subscriptions = vec![cx.subscribe_in(
            &input,
            window,
            |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change if this.error.take().is_some() => cx.notify(),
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
        Self {
            id,
            current: None,
            input,
            error: None,
            saving: false,
            _subscriptions: subscriptions,
        }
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
        let muted = theme.muted_foreground;
        let danger = theme.danger;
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
            .child(Input::new(&self.input).small().cleanable(true))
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
