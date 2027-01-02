//! V2 unlock notices over the running game, with `iroriAchievementNotices` and
//! `iroriAchievementToast.overGame` on: a frameless, transparent, click-through
//! V2 HUD card anchored in any of 6 screen positions, queued in FIFO order,
//! with non-blocking asynchronous art loading (discarding late results if the
//! card changed), rare glint + 19 embers, V2 harmonic audio, and 0% idle CPU
//! during the resting phase.
//!
//! Surface strategy:
//! - Wayland with `wlr-layer-shell`: overlay-layer surface with
//!   `KeyboardInteractivity::None` and empty input region (`set_input_region(Some(&[]))`).
//! - X11 / `gamescope -e`: frameless transparent `WindowKind::PopUp` with X11
//!   SHAPE empty input region and `STEAM_OVERLAY`/`GAMESCOPE_EXTERNAL_OVERLAY`
//!   tagging when under `gamescope -e`.
//! - Windows & macOS: non-activating topmost `WindowKind::PopUp` with
//!   click-through input region; falls back cleanly to desktop notifications
//!   under exclusive D3D fullscreen.

use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, DisplayId, Entity, IntoElement,
    ParentElement as _, Pixels, Render, Size, Styled as _, Task, Window, WindowKind, WindowOptions,
    div, point, px, size, transparent_black,
};
use irori_core::{Achievement, GameId};
use irori_settings_schema::AchievementToastPlace;
use irori_ui::art::LruImageCache;
use irori_ui::models;
use irori_ui_dialogs::achievement_toast::{
    Toast, ToastRenderOpts, WINDOW_PAD_X_PX, WINDOW_PAD_Y_PX, is_preview_game,
    render_achievement_toast_card, window_size_px,
};
use irori_ui_dialogs::achievement_toast_pose::{Pose, moving, pose_at, sleep_until_exit_ms};

use super::window::{open_passive_overlay_window, passive_window_options};

/// Maximum network wait for asynchronous art warming (never blocks the queue).
const ART_PREFETCH_TIMEOUT: Duration = Duration::from_secs(4);
/// Visual inset from the screen edge to the visible card's outer border (logical px).
const CARD_EDGE_PX: f32 = 24.0;

/// Live overlay window hosting the currently displayed achievement toast.
pub(super) struct Shown {
    pub window: AnyWindowHandle,
    pub view: Entity<NoticeView>,
    pub size_px: (f32, f32),
    pub place: AchievementToastPlace,
    pub display_id: Option<DisplayId>,
    #[cfg(target_os = "linux")]
    pub x11_window: Option<u32>,
    #[cfg(target_os = "linux")]
    pub game_id: GameId,
}

fn allowed(preview: bool, cx: &App) -> bool {
    let Some(models) = cx.try_global::<irori_ui::Models>() else {
        return false;
    };
    let app = &models.settings.read(cx).app;
    if !(preview || (app.achievement_notices && app.achievement_toast.over_game)) {
        return false;
    }
    if !super::support::Support::current().available {
        return false;
    }
    if !preview && super::window::covered_by_exclusive_fullscreen() {
        return false;
    }
    #[cfg(target_os = "linux")]
    if !super::drawer::surface::can_open_drawer_in_compositor(
        cx.compositor_name(),
        irori_core::platform::in_gamescope_session(),
        super::drawer::surface::current_session_has_gamescope_integration(),
    ) {
        return false;
    }
    true
}

fn active_non_drawer_window(cx: &App) -> bool {
    let Some(active) = cx.active_window() else {
        return false;
    };
    Some(active) != super::drawer::window_handle(cx)
}

/// Show `unlocks` of the running game `game` over it (or over Settings when
/// `game` is the reserved preview id). Enqueues immediately without blocking
/// on network art fetches. Returns `false` when the overlay cannot show so the
/// caller falls back to a desktop/in-app notification.
pub fn show_unlocks(game: GameId, unlocks: Vec<Achievement>, cx: &mut App) -> bool {
    if unlocks.is_empty() {
        return false;
    }
    let preview = is_preview_game(&game);
    if !allowed(preview, cx) {
        return false;
    }
    if !preview && active_non_drawer_window(cx) {
        return false;
    }

    let backend = irori_ui::backend(cx);
    let title = if preview {
        "Irori".to_string()
    } else {
        backend
            .game(&game)
            .map(|g| g.title.clone())
            .unwrap_or_default()
    };
    let progress = if preview {
        Some((12, 40))
    } else {
        backend.achievement_progress(&game)
    };
    let prefs = models(cx).settings.read(cx).app.achievement_toast.clone();
    let display_id = target_display_id(preview, cx);

    let added =
        super::toasts(cx).offer_unlocks(&game.key(), &unlocks, preview, &prefs, progress, |a| {
            Toast::new(a, &title, progress, &prefs)
        });
    if added == 0 {
        return true;
    }

    super::state(cx).toast_game = Some(game.clone());
    super::state(cx).toast_display_id = display_id;

    if !ensure_window_for_current(&game, prefs.place, display_id, cx) {
        let drained = super::toasts(cx).drain_all();
        fallback_to_desktop_notice(&game, &title, &drained, cx);
        return false;
    }
    super::start_toasts(cx);
    true
}

/// Warm artwork for the active toast at `expected_turn` in the background.
/// Never blocks the queue; discards late completions if the active toast has
/// already moved on to a different turn.
pub(super) fn prefetch_active_art(url: String, expected_turn: u64, cx: &mut App) {
    if url.is_empty() {
        return;
    }
    irori_ui::art::prefetch_thumb(&url, 148, true, cx);
    if !cx.has_global::<irori_ui::Models>() {
        return;
    }
    let b = irori_ui::backend(cx);
    cx.spawn(async move |cx| {
        if let Err(err) = b
            .spawn(async move {
                if tokio::time::timeout(
                    ART_PREFETCH_TIMEOUT,
                    irori_services::art_cache::notify::resolve_notification_thumb(
                        &url,
                        148,
                        None,
                        || async { Ok::<_, anyhow::Error>(()) },
                    ),
                )
                .await
                .is_err()
                {
                    tracing::debug!("achievement art background prefetch timed out");
                }
            })
            .await
        {
            tracing::debug!("achievement art prefetch task exited: {err}");
            return;
        }
        cx.update(|cx| {
            // Discard late results if the card has already changed.
            if super::state(cx).toast_turn == expected_turn {
                super::refresh_toasts(cx);
            }
        });
    })
    .detach();
}

/// Ensure a live overlay window exists matching the current toast's logical
/// pixel dimensions, corner anchor, and target display. When the overlay
/// drawer is open, the drawer itself renders the toast so no separate popup is
/// created.
pub(super) fn ensure_window_for_current(
    game: &GameId,
    place: AchievementToastPlace,
    display_id: Option<DisplayId>,
    cx: &mut App,
) -> bool {
    if super::drawer::is_open(cx) {
        if let Some(shown) = super::state(cx).notice.take() {
            close(shown, cx);
        }
        return true;
    }
    let Some(toast) = super::toasts(cx).current().cloned() else {
        return true;
    };
    let viewport_w = display_id
        .and_then(|id| cx.find_display(id))
        .or_else(|| cx.primary_display())
        .map(|d| f32::from(d.visible_bounds().size.width));
    let wanted_size = window_size_px(&toast, viewport_w);
    let reuse = super::state(cx).notice.as_ref().is_some_and(|s| {
        s.place == place
            && s.display_id == display_id
            && (s.size_px.0 - wanted_size.0).abs() < 1.0
            && (s.size_px.1 - wanted_size.1).abs() < 1.0
    });
    if reuse {
        return true;
    }
    if let Some(old) = super::state(cx).notice.take() {
        close(old, cx);
    }
    match open(game, wanted_size, place, display_id, cx) {
        Ok(shown) => {
            super::state(cx).notice = Some(shown);
            true
        }
        Err(e) => {
            tracing::info!("unlocks can't show over the game: {e:#}");
            false
        }
    }
}

fn fallback_to_desktop_notice(game: &GameId, title: &str, toasts: &[Toast], cx: &mut App) {
    if toasts.is_empty() || is_preview_game(game) {
        return;
    }
    let achievements: Vec<Achievement> = toasts
        .iter()
        .map(|t| Achievement {
            name: t.name.clone(),
            description: t.description.clone(),
            image_unlocked: t.image.clone(),
            ..Default::default()
        })
        .collect();
    let refs: Vec<&Achievement> = achievements.iter().collect();
    if let Some(notice) = irori_services::unlock_notice(game, title, &refs) {
        let notices = models(cx).notices.clone();
        notices.update(cx, |model, cx| model.push(notice, cx));
    }
}

fn target_display_id(preview: bool, cx: &mut App) -> Option<DisplayId> {
    if preview
        && let Some(active) = cx.active_window()
        && let Ok(Some(display)) = active.update(cx, |_, window, cx| window.display(cx))
    {
        return Some(display.id());
    }
    cx.primary_display().map(|d| d.id())
}

/// Compute screen placement bounds for an overlay window of `win_size` on
/// `screen` at `place`, inset by `edge` pixels from the outer edges.
pub(crate) fn placement_bounds(
    screen: Bounds<Pixels>,
    win_size: Size<Pixels>,
    place: AchievementToastPlace,
    edge: Pixels,
) -> Bounds<Pixels> {
    let width = win_size.width.min(screen.size.width);
    let height = win_size.height.min(screen.size.height);
    let x = if place.is_centered() {
        screen.origin.x + (screen.size.width - width) * 0.5
    } else if place.is_left() {
        screen.origin.x + edge
    } else {
        screen.origin.x + screen.size.width - width - edge
    };
    let y = if place.is_top() {
        screen.origin.y + edge
    } else {
        screen.origin.y + screen.size.height - height - edge
    };
    Bounds::new(point(x, y), size(width, height))
}

#[cfg(target_os = "linux")]
fn wayland_anchor_and_margin(
    place: AchievementToastPlace,
    edge: Pixels,
) -> (
    gpui_kit::layer_shell::Anchor,
    (Pixels, Pixels, Pixels, Pixels),
) {
    use gpui_kit::layer_shell::Anchor;
    let zero = px(0.0);
    match place {
        AchievementToastPlace::TopLeft => (Anchor::TOP | Anchor::LEFT, (edge, zero, zero, edge)),
        AchievementToastPlace::TopCenter => (Anchor::TOP, (edge, zero, zero, zero)),
        AchievementToastPlace::TopRight => (Anchor::TOP | Anchor::RIGHT, (edge, edge, zero, zero)),
        AchievementToastPlace::BottomLeft => {
            (Anchor::BOTTOM | Anchor::LEFT, (zero, zero, edge, edge))
        }
        AchievementToastPlace::BottomCenter => (Anchor::BOTTOM, (zero, zero, edge, zero)),
        AchievementToastPlace::BottomRight => {
            (Anchor::BOTTOM | Anchor::RIGHT, (zero, edge, edge, zero))
        }
    }
}

fn open(
    game: &GameId,
    size_px: (f32, f32),
    place: AchievementToastPlace,
    display_id: Option<DisplayId>,
    cx: &mut App,
) -> anyhow::Result<Shown> {
    let win_size = size(px(size_px.0), px(size_px.1));
    let edge = px((CARD_EDGE_PX - WINDOW_PAD_X_PX).max(0.0));

    #[cfg(target_os = "linux")]
    if cx.compositor_name() == "Wayland" {
        let (anchor, margin) = wayland_anchor_and_margin(place, edge);
        let kind = super::window::wayland_overlay_layer("irori-notice", anchor, margin);
        let bounds = Bounds::new(point(px(0.0), px(0.0)), win_size);
        let options = WindowOptions {
            display_id,
            ..passive_window_options(kind, bounds)
        };
        let (window, view) =
            open_passive_overlay_window(options, cx, |_, cx| cx.new(NoticeView::new))?;
        return Ok(Shown {
            window,
            view,
            size_px,
            place,
            display_id,
            x11_window: None,
            game_id: game.clone(),
        });
    }

    let screen = display_id
        .and_then(|id| cx.find_display(id))
        .or_else(|| cx.primary_display())
        .map(|d| d.visible_bounds())
        .unwrap_or_else(|| Bounds::new(point(px(0.0), px(0.0)), size(px(1280.0), px(720.0))));
    let bounds = placement_bounds(screen, win_size, place, edge);
    #[cfg(not(target_os = "linux"))]
    let options = WindowOptions {
        display_id,
        ..passive_window_options(WindowKind::PopUp, bounds)
    };
    #[cfg(target_os = "linux")]
    let options = passive_window_options(WindowKind::PopUp, bounds);

    #[cfg(target_os = "linux")]
    let mut x11_window = None;
    let (window, view) = open_passive_overlay_window(options, cx, |window, cx| {
        #[cfg(target_os = "linux")]
        {
            x11_window = super::drawer::surface::x11_window_id(window);
        }
        #[cfg(not(target_os = "linux"))]
        drop(window);
        cx.new(NoticeView::new)
    })?;
    #[cfg(target_os = "linux")]
    if !is_preview_game(game) {
        super::drawer::notify_gamescope_overlay(game, x11_window, true, cx);
    }

    Ok(Shown {
        window,
        view,
        size_px,
        place,
        display_id,
        #[cfg(target_os = "linux")]
        x11_window,
        #[cfg(target_os = "linux")]
        game_id: game.clone(),
    })
}

pub(super) fn close(shown: Shown, cx: &mut App) {
    #[cfg(target_os = "linux")]
    if !is_preview_game(&shown.game_id) {
        super::drawer::notify_gamescope_overlay(&shown.game_id, shown.x11_window, false, cx);
    }
    let _ = shown
        .window
        .update(cx, |_, window, _| window.remove_window());
}

pub(super) struct NoticeView {
    image_cache: Entity<LruImageCache>,
    wake_turn: u64,
    _wake_task: Option<Task<()>>,
}

impl NoticeView {
    fn new(cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        Self {
            image_cache: LruImageCache::new(4, cx),
            wake_turn: 0,
            _wake_task: None,
        }
    }
}

impl Render for NoticeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (font_size, font_family) = {
            let theme = cx.theme();
            (theme.font_size, theme.font_family.clone())
        };
        window.set_rem_size(font_size);

        let snapshot = super::active_toast_snapshot(cx);
        let has_models = cx.has_global::<irori_ui::Models>();
        let reduce_motion = has_models && irori_ui::style::reduce_motion(cx);
        let reduce_transparency = has_models && irori_ui::theme::reduce_transparency(cx);
        let viewport_w = window
            .display(cx)
            .map(|d| f32::from(d.visible_bounds().size.width));

        let content = snapshot.map(|(toast, waiting, started_at, place, turn)| {
            let elapsed_ms = started_at.elapsed().as_millis() as u64;
            let pose = pose_at(elapsed_ms, toast.is_rare, reduce_motion);
            if moving(elapsed_ms, toast.is_rare, reduce_motion) {
                window.request_animation_frame();
            } else if let Some(sleep_ms) =
                sleep_until_exit_ms(elapsed_ms, toast.is_rare, reduce_motion)
                && self.wake_turn != turn
            {
                self.wake_turn = turn;
                let delay = Duration::from_millis(sleep_ms.max(1));
                self._wake_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    if let Err(err) = this.update(cx, |_, cx| cx.notify()) {
                        tracing::debug!("achievement toast exit wake skipped: {err}");
                    }
                }));
            }
            render_achievement_toast_card(
                &toast,
                ToastRenderOpts {
                    id: "irori-unlock-notice",
                    waiting,
                    pose,
                    place,
                    reduce_transparency,
                    preview_frame: false,
                    viewport_width_px: viewport_w,
                },
                window,
                cx,
            )
        });

        div()
            .image_cache(self.image_cache.clone())
            .size_full()
            .bg(transparent_black())
            .font_family(font_family)
            .px(px(WINDOW_PAD_X_PX))
            .py(px(WINDOW_PAD_Y_PX))
            .flex()
            .items_center()
            .justify_center()
            .children(content)
    }
}

/// Snapshot helper used by `OverlayDrawerView` to render any active toast in
/// its corner while the drawer is open.
pub(crate) fn render_in_drawer<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
) -> Option<gpui_kit::AnyElement> {
    let (toast, waiting, started_at, place, _) = super::active_toast_snapshot(cx)?;
    let has_models = cx.has_global::<irori_ui::Models>();
    let reduce_motion = has_models && irori_ui::style::reduce_motion(cx);
    let reduce_transparency = has_models && irori_ui::theme::reduce_transparency(cx);
    let elapsed_ms = started_at.elapsed().as_millis() as u64;
    let pose = pose_at(elapsed_ms, toast.is_rare, reduce_motion);
    if moving(elapsed_ms, toast.is_rare, reduce_motion) {
        window.request_animation_frame();
    }
    Some(
        render_achievement_toast_card(
            &toast,
            ToastRenderOpts {
                id: "irori-drawer-unlock-notice",
                waiting,
                pose: Pose {
                    shift_x_px: 0.0,
                    ..pose
                },
                place,
                reduce_transparency,
                preview_frame: true,
                viewport_width_px: Some(f32::from(irori_ui::style::visible_size(window).width)),
            },
            window,
            cx,
        )
        .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;

    #[test]
    fn placement_bounds_positions_all_six_anchors_on_primary_and_secondary_monitors() {
        let secondary = Bounds::new(point(px(1920.0), px(120.0)), size(px(2560.0), px(1440.0)));
        let win = size(px(512.0), px(220.0));
        let edge = px(0.0);

        let tl = placement_bounds(secondary, win, AchievementToastPlace::TopLeft, edge);
        assert_eq!(tl.origin, point(px(1920.0), px(120.0)));

        let tc = placement_bounds(secondary, win, AchievementToastPlace::TopCenter, edge);
        assert_eq!(
            tc.origin,
            point(px(1920.0 + (2560.0 - 512.0) * 0.5), px(120.0))
        );

        let tr = placement_bounds(secondary, win, AchievementToastPlace::TopRight, edge);
        assert_eq!(tr.origin, point(px(1920.0 + 2560.0 - 512.0), px(120.0)));

        let bl = placement_bounds(secondary, win, AchievementToastPlace::BottomLeft, edge);
        assert_eq!(bl.origin, point(px(1920.0), px(120.0 + 1440.0 - 220.0)));

        let bc = placement_bounds(secondary, win, AchievementToastPlace::BottomCenter, edge);
        assert_eq!(
            bc.origin,
            point(
                px(1920.0 + (2560.0 - 512.0) * 0.5),
                px(120.0 + 1440.0 - 220.0)
            )
        );

        let br = placement_bounds(secondary, win, AchievementToastPlace::BottomRight, edge);
        assert_eq!(
            br.origin,
            point(px(1920.0 + 2560.0 - 512.0), px(120.0 + 1440.0 - 220.0))
        );
    }

    #[gpui_kit::test]
    fn open_passive_overlay_mounts_notice_view_directly_with_zero_client_inset(
        cx: &mut TestAppContext,
    ) {
        let shown = cx
            .update(|cx| {
                gpui_kit::init(cx);
                let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(512.0), px(220.0)));
                let options = passive_window_options(WindowKind::PopUp, bounds);
                open_passive_overlay_window(options, cx, |_, cx| cx.new(NoticeView::new))
            })
            .expect("passive overlay opens");
        let (handle, view) = shown;
        let inset = cx.update(|cx| {
            assert!(
                handle.downcast::<NoticeView>().is_some(),
                "NoticeView must mount directly without gpui_kit::base::Root"
            );
            let _ = view;
            handle
                .update(cx, |_, window, _| window.client_inset())
                .expect("read client inset")
        });
        assert_eq!(inset, Some(px(0.0)));
    }
}
