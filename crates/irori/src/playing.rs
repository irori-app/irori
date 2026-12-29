//! What is playing: the title bar pill naming the running game and how long it
//! has run, and the note after a session saying how long it lasted.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_core::GameId;
use irori_core::activity_metrics::Surface;
use irori_ui::components::GameCover;
use irori_ui::i18n::{t, t_args};
use irori_ui::nav::{self, Route};
use irori_ui::style::{KeyboardFocusable as _, art_tint};
use irori_ui::toast::Toast;

/// How often the pill's elapsed time is refreshed while a game runs. It shows
/// whole minutes, so this only bounds how late a minute ticks over.
pub(crate) const TICK: Duration = Duration::from_secs(20);
/// Sessions shorter than this end without a note: a launcher that closed at
/// once, a quick look at a menu.
const MIN_NOTED_SECONDS: u64 = 60;

/// Minutes as "45 min", "2 h", "2 h 5 min", or "< 1 min".
pub(crate) fn duration_text(minutes: u64) -> SharedString {
    let (h, m) = ((minutes / 60).to_string(), (minutes % 60).to_string());
    match (minutes / 60, minutes % 60) {
        (0, 0) => t("shell.duration.under_minute"),
        (0, _) => t_args("shell.duration.minutes", &[("minutes", &m)]),
        (_, 0) => t_args("shell.duration.hours", &[("hours", &h)]),
        _ => t_args(
            "shell.duration.hours_minutes",
            &[("hours", &h), ("minutes", &m)],
        ),
    }
}

/// Whether a finished session gets a note: it ran long enough to matter.
/// Failed starts get the launch-problem sheet instead.
fn noted(seconds: u64) -> bool {
    seconds >= MIN_NOTED_SECONDS
}

/// The note after a session of `id` ("You played Hades for 47 min · 12 h in
/// total"), opening the game's page when clicked.
pub(crate) fn session_note(id: &GameId, seconds: u64, cx: &App) -> Option<Notification> {
    if !noted(seconds) {
        return None;
    }
    let b = irori_ui::backend(cx);
    let game = b.game(id)?;
    let total = b
        .userdata
        .snapshot()
        .playtime
        .get(&id.key())
        .map(|r| r.total_minutes)
        .unwrap_or(0);
    let played = duration_text(seconds / 60);
    let total = duration_text(total);
    let id = id.clone();
    Some(
        Toast::info(t_args("shell.session.total", &[("total", &total)]))
            .title(t_args(
                "shell.session.played",
                &[("title", &game.title), ("duration", &played)],
            ))
            .on_click(move |_, _, cx| nav::navigate(Route::Game(id.clone()), cx))
            .build(cx),
    )
}

/// The title bar pill for the running game, or `None` when nothing runs.
/// Clicking it opens the game's page; its button stops the game.
pub(crate) fn pill(cx: &mut App) -> Option<AnyElement> {
    let playing = irori_ui::activity::visible_on(Surface::Desktop, cx);
    let entry = playing.first()?;
    let id = entry.game.clone();
    let generation = entry.generation;
    let b = irori_ui::backend(cx);
    let game = b.game(&id)?;
    let minutes = b.playing_for(&id).map_or(0, |d| d.as_secs() / 60);
    // The pill takes the colour of the game's art, like its page does.
    let tint = game
        .hero_art()
        .map(str::to_owned)
        .and_then(|url| irori_ui::art::ambient(&url, cx))
        .map(|a| art_tint(a.rgb, cx));
    let theme = cx.theme();
    let accent = tint.unwrap_or(theme.success);
    let (muted, live) = (theme.muted_foreground, theme.success);
    let label = if entry.controls() {
        duration_text(minutes)
    } else {
        irori_ui::activity::title(entry, &game.title)
    };
    let title = if entry.controls() {
        &game.title
    } else {
        label.as_ref()
    };
    let open = t_args("shell.playing.open", &[("title", title)]);
    let stop_failed = t_args("shell.playing.stop_failed", &[("title", &game.title)]);
    let others = playing.len() - 1;
    let (open_id, stop_id) = (id.clone(), id);
    Some(
        h_flex()
            .id("playing-now")
            .keyboard_focusable(cx)
            // A narrow title bar gives the pill less room than its contents
            // want; the title truncates instead of hiding the stop button.
            .min_w_0()
            .h(rems(1.95))
            .pl_1()
            .pr_1()
            .gap_1p5()
            .rounded_full()
            .bg(accent.opacity(0.16))
            .border_1()
            .border_color(accent.opacity(0.45))
            .text_xs()
            .cursor_pointer()
            .debug_selector(|| "playing-pill".into())
            .child(
                GameCover::new(game.clone())
                    .width(rems(1.15))
                    .radius(px(3.)),
            )
            .child(div().size(px(7.)).flex_shrink_0().rounded_full().bg(live))
            .when(entry.controls(), |d| {
                d.child(
                    div()
                        .max_w(rems(12.))
                        .min_w_0()
                        .truncate()
                        .font_semibold()
                        .child(game.title.clone()),
                )
            })
            // Keep the elapsed time visible. Other phases and the title
            // share one line, with the complete label in the tooltip.
            .child(
                div()
                    .debug_selector(|| "playing-phase".into())
                    .min_w_0()
                    .max_w(rems(20.))
                    .truncate()
                    .text_color(muted)
                    .when(entry.controls(), |d| d.flex_shrink_0())
                    .child(label),
            )
            .when(others > 0, |d| {
                d.child(div().text_color(muted).child(format!("+{others}")))
            })
            .when(entry.controls(), |d| {
                d.child(
                    Button::new("playing-stop")
                        .ghost()
                        .small()
                        .rounded_full()
                        .icon(IconName::CircleStop)
                        .tooltip(t("shell.playing.stop"))
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            stop(stop_id.clone(), generation, stop_failed.clone(), window, cx);
                        }),
                )
            })
            .tooltip(move |window, cx| Tooltip::new(open.clone()).build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                nav::navigate(Route::Game(open_id.clone()), cx);
            })
            .into_any_element(),
    )
}

/// Stop a running game, reporting failure as a notification.
fn stop(id: GameId, generation: u64, failed: SharedString, window: &mut Window, cx: &mut App) {
    let b = irori_ui::backend(cx);
    let task = irori_ui::run(cx, async move { b.stop_session(&id, generation).await });
    window
        .spawn(cx, async move |cx| {
            if let Err(e) = task.await {
                let _ = cx.update(|window, cx| {
                    Toast::error(format!("{e:#}"))
                        .title(failed)
                        .push(window, cx);
                });
            }
        })
        .detach();
}

/// The game whose log to open now: one that just started, when the setting
/// asks for it. `shown` is the game seen playing the last time.
pub fn log_to_open(
    enabled: bool,
    playing: Option<&GameId>,
    shown: Option<&GameId>,
) -> Option<GameId> {
    playing.filter(|id| enabled && Some(*id) != shown).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_the_log_once_per_start() {
        let game = GameId::new(irori_core::Runner::Gog, "a");
        assert_eq!(log_to_open(true, Some(&game), None), Some(game.clone()));
        assert_eq!(log_to_open(true, Some(&game), Some(&game)), None);
        assert_eq!(log_to_open(false, Some(&game), None), None);
        assert_eq!(log_to_open(true, None, Some(&game)), None);
    }

    #[test]
    fn only_real_sessions_are_noted() {
        assert!(noted(60));
        assert!(noted(3 * 3600));
        assert!(!noted(59));
    }
}
