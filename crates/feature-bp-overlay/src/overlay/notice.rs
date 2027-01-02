//! Unlock notices over the running game, with `iroriAchievementNotices` and
//! `iroriAchievementToast.overGame` on: a card in the top right corner, one
//! unlock after another, with the lines the user chose. It shares its queue
//! with the overlay's panel ([`super::toasts`]): while the panel is open it
//! shows them in its own corner, and each unlock shows once.
//!
//! The card's surface never takes the keyboard or the focus from the game
//! and exists only while a card shows:
//!
//! - Wayland with wlr layer-shell: a layer surface on the overlay layer,
//!   anchored to the top right, without keyboard interactivity. Without
//!   layer-shell (GNOME) only a window that takes the focus could come above
//!   the game, so nothing opens and the unlock becomes a notice.
//! - X11, macOS and Windows: GPUI's pop-up window (an override-redirect
//!   notification window, a non-activating panel, a topmost tool window),
//!   shown without activating. Windows can't cover a game in exclusive
//!   fullscreen; the unlock becomes a notice then.
//!
//! While Irori's own window is active the unlock is a notice in it instead.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, WindowKind, div, point, px, rems, size,
};
use irori_core::{Achievement, GameId};
use irori_ui::art::LruImageCache;
use irori_ui::components::art_img;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::model::{Toast, ToastLine};
use super::window::passive_window_options;

/// How long one notice shows.
pub(super) const TOAST_TIME: Duration = Duration::from_secs(5);
const WIDTH: f32 = 380.;
const MARGIN: f32 = 24.;
const ICON_REM: f32 = 3.;

/// The card's window while it shows.
pub(super) struct Shown {
    pub window: AnyWindowHandle,
    pub view: Entity<NoticeView>,
}

fn allowed(cx: &App) -> bool {
    let Some(models) = cx.try_global::<irori_ui::Models>() else {
        return false;
    };
    let app = &models.settings.read(cx).app;
    app.achievement_notices
        && app.achievement_toast.over_game
        && super::support::Support::current().available
        && !super::window::covered_by_exclusive_fullscreen()
}

/// Show `unlocks` of the running game `game` over it. Returns false when
/// they can't show there (see the module docs), so they become a notice.
pub fn show_unlocks(game: GameId, unlocks: Vec<Achievement>, cx: &mut App) -> bool {
    #[cfg(any(windows, target_os = "linux"))]
    if cx.has_global::<irori_ui::Models>() {
        let panel = super::drawer::panel::settings(&game, cx);
        if panel.compatibility || !panel.notices {
            return false;
        }
    }
    if !allowed(cx) || cx.active_window().is_some() {
        return false;
    }
    let backend = irori_ui::backend(cx);
    let title = backend
        .game(&game)
        .map(|g| g.title.clone())
        .unwrap_or_default();
    let progress = backend.achievement_progress(&game);
    let prefs = models(cx).settings.read(cx).app.achievement_toast.clone();
    if super::state(cx).notice.is_none() {
        match open(lines_shown(&prefs), cx) {
            Ok(shown) => super::state(cx).notice = Some(shown),
            Err(e) => {
                tracing::info!("unlocks can't show over the game: {e:#}");
                return false;
            }
        }
    }
    super::toasts(cx).offer_unlocks(&game.key(), &unlocks, |a| {
        Toast::new(a, &title, progress, &prefs)
    });
    super::start_toasts(cx);
    true
}

fn lines_shown(prefs: &irori_settings_schema::AchievementToastPrefs) -> usize {
    [
        prefs.show_game,
        prefs.show_description,
        prefs.show_rarity,
        prefs.show_progress,
        prefs.show_points,
    ]
    .into_iter()
    .filter(|on| *on)
    .count()
}

fn height(lines: usize) -> f32 {
    (18. + 22. + 18. * lines as f32).max(48.) + 26.
}

fn open(lines: usize, cx: &mut App) -> anyhow::Result<Shown> {
    let card = size(px(WIDTH), px(height(lines)));
    let build = |_: &mut Window, cx: &mut App| cx.new(NoticeView::new);
    #[cfg(target_os = "linux")]
    if cx.compositor_name() == "Wayland" {
        use gpui_kit::layer_shell::Anchor;
        let kind = super::window::wayland_overlay_layer(
            "irori-notice",
            Anchor::TOP | Anchor::RIGHT,
            (px(MARGIN), px(MARGIN), px(0.), px(0.)),
        );
        let bounds = Bounds::new(point(px(0.), px(0.)), card);
        let (window, view) =
            gpui_kit::open_window(passive_window_options(kind, bounds), cx, build)?;
        return Ok(Shown { window, view });
    }
    let screen = cx
        .primary_display()
        .map(|d| d.visible_bounds())
        .unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(720.))));
    let origin = point(
        screen.origin.x + screen.size.width - card.width - px(MARGIN),
        screen.origin.y + px(MARGIN),
    );
    let (window, view) = gpui_kit::open_window(
        passive_window_options(WindowKind::PopUp, Bounds::new(origin, card)),
        cx,
        build,
    )?;
    Ok(Shown { window, view })
}

pub(super) fn close(shown: Shown, cx: &mut App) {
    let _ = shown
        .window
        .update(cx, |_, window, _| window.remove_window());
}

pub(super) struct NoticeView {
    image_cache: Entity<LruImageCache>,
}

impl NoticeView {
    fn new(cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        Self {
            image_cache: LruImageCache::new(4, cx),
        }
    }
}

impl Render for NoticeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toasts = super::toasts(cx);
        let (toast, waiting) = (toasts.current().cloned(), toasts.waiting());
        div()
            .image_cache(self.image_cache.clone())
            .size_full()
            .children(toast.map(|toast| {
                card("irori-unlock-notice", &toast, waiting, window, cx)
                    .size_full()
                    .cursor_pointer()
                    .on_click(|_, _, cx| super::next_toast(cx))
            }))
    }
}

/// One unlock notice: picture, "Achievement unlocked", name, chosen lines, and queue count.
pub(super) fn card<V: 'static>(
    id: &'static str,
    toast: &Toast,
    waiting: usize,
    window: &mut Window,
    cx: &mut Context<V>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let px_wide = irori_ui::components::physical_width(rems(ICON_REM), window);
    let image = (!toast.image.is_empty())
        .then(|| art_img(&toast.image, px_wide, true, cx))
        .flatten();
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let muted_line = |text: SharedString| div().text_xs().text_color(muted).truncate().child(text);
    let lines: Vec<AnyElement> = toast
        .lines
        .iter()
        .map(|line| muted_line(line_text(line)).into_any_element())
        .collect();
    h_flex()
        .id(id)
        .role(Role::Status)
        .aria_label(SharedString::from(format!(
            "{}: {}",
            t("bigpicture.overlay.unlocked"),
            toast.name
        )))
        .px_4()
        .py_3()
        .gap_3()
        .items_center()
        .rounded(rems(0.95))
        .overflow_hidden()
        .border_1()
        .border_color(irori_ui::surface::hairline_strong(cx))
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .shadow(irori_ui::surface::elevation_shadow(cx))
        .child(
            irori_ui_bigpicture::row_helpers::bp_art_box(
                image,
                IconName::Trophy,
                theme.popover_foreground,
                theme.muted,
                theme.radius,
            )
            .size(rems(ICON_REM)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(muted_line(t("bigpicture.overlay.unlocked")))
                .child(div().font_semibold().truncate().child(toast.name.clone()))
                .children(lines)
                .when(waiting > 0, |d| {
                    d.child(muted_line(if waiting == 1 {
                        t("bigpicture.overlay.more_unlocks_one")
                    } else {
                        t_args(
                            "bigpicture.overlay.more_unlocks_other",
                            &[("count", waiting.to_string().as_str())],
                        )
                    }))
                }),
        )
}

fn line_text(line: &ToastLine) -> SharedString {
    match line {
        ToastLine::Game(title) => title.clone().into(),
        ToastLine::Description(text) => text.clone().into(),
        ToastLine::Rarity { percent, label } => {
            let share = t_args(
                "bigpicture.overlay.notice.rarity",
                &[("percent", &format!("{percent:.1}"))],
            );
            match (label.is_empty(), *percent > 0.) {
                (false, true) => format!("{label} · {share}").into(),
                (false, false) => label.clone().into(),
                _ => share,
            }
        }
        ToastLine::Progress { unlocked, total } => t_args(
            "bigpicture.overlay.achievements_progress",
            &[
                ("unlocked", unlocked.to_string().as_str()),
                ("total", total.to_string().as_str()),
            ],
        ),
        ToastLine::Points(points) => t_args(
            if *points == 1 {
                "bigpicture.overlay.notice.points_one"
            } else {
                "bigpicture.overlay.notice.points_other"
            },
            &[("points", points.to_string().as_str())],
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_grows_with_its_lines() {
        let none = irori_settings_schema::AchievementToastPrefs {
            show_description: false,
            show_rarity: false,
            show_progress: false,
            ..Default::default()
        };
        assert_eq!(lines_shown(&none), 0);
        assert_eq!(lines_shown(&Default::default()), 3);
        assert!(height(0) >= 48. + 24.);
        assert!(height(5) > height(3));
    }
}
