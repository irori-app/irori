//! Shared discreet progress banner, completion toast with 1-click Undo, and
//! command entrypoints for manual bulk, global library, and automatic new-game
//! missing-artwork lookups.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Size, WindowExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::GameId;
use irori_services::{ArtworkFillKind, ArtworkFillState, ArtworkFillSummary};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::gliding_progress;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::{backend, models};

use super::LibraryView;
use super::remove::active_library;

/// Viewport width floor (rem) above which the floating bulk dock shows the
/// compact `Find art` button inline without risking clipping `Done`.
pub(super) const DOCK_FIND_ART_MIN_REM: f32 = 68.0;

/// Format the completion/cancellation summary message for an artwork fill run.
pub(crate) fn artwork_summary_message(summary: &ArtworkFillSummary) -> SharedString {
    let filled = summary.filled_games;
    let missed = summary.no_match;
    let filled_s = filled.to_string();
    let missed_s = missed.to_string();
    let total_s = summary.attempted.to_string();

    if summary.offline {
        return t("library.bulk.art.offline");
    }
    if summary.cancelled {
        return match filled {
            0 => t("library.bulk.art.stopped_none"),
            1 => t_args("library.bulk.art.stopped_one", &[("total", &total_s)]),
            _ => t_args(
                "library.bulk.art.stopped_other",
                &[("filled", &filled_s), ("total", &total_s)],
            ),
        };
    }
    match (filled, missed) {
        (0, 0) => t("library.bulk.art.already_complete"),
        (0, 1) => t("library.bulk.art.none_one"),
        (0, _) => t_args("library.bulk.art.none_other", &[("missed", &missed_s)]),
        (1, 0) => t("library.bulk.art.added_one"),
        (_, 0) => t_args("library.bulk.art.added_other", &[("filled", &filled_s)]),
        (1, 1) => t("library.bulk.art.added_one_missed_one"),
        (1, _) => t_args(
            "library.bulk.art.added_one_missed_other",
            &[("missed", &missed_s)],
        ),
        (_, 1) => t_args(
            "library.bulk.art.added_other_missed_one",
            &[("filled", &filled_s)],
        ),
        (_, _) => t_args(
            "library.bulk.art.added_other_missed_other",
            &[("filled", &filled_s), ("missed", &missed_s)],
        ),
    }
}

/// Find missing artwork for the games currently picked in the library
/// (Command Palette command).
pub fn find_picked_artwork(window: &mut Window, cx: &mut App) {
    if let Some(view) = active_library(cx) {
        view.update(cx, |this, cx| {
            let ids: Vec<GameId> = this
                .selection
                .games(&this.frame.games)
                .iter()
                .map(|g| g.id())
                .collect();
            this.start_artwork_fill_for(ids, ArtworkFillKind::ManualSelection, true, window, cx);
        });
    }
}

/// Find missing artwork across the entire library backlog (Command Palette and
/// Settings 1-click action).
pub fn find_library_artwork(window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    if b.working_offline() || !models(cx).accounts.read(cx).online {
        window.push_notification(Notification::info(t("library.bulk.art.offline")), cx);
        return;
    }
    let ids = b.metadata.games_missing_artwork();
    if ids.is_empty() {
        window.push_notification(
            Notification::info(t("library.bulk.art.already_complete")),
            cx,
        );
        return;
    }
    b.metadata
        .start_artwork_fill(ids, ArtworkFillKind::LibraryBacklog, false);
}

impl LibraryView {
    pub(super) fn start_artwork_fill_for(
        &mut self,
        ids: Vec<GameId>,
        kind: ArtworkFillKind,
        force_retry: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ids.is_empty() {
            return;
        }
        let b = backend(cx);
        if b.working_offline() || !models(cx).accounts.read(cx).online {
            window.push_notification(Notification::info(t("library.bulk.art.offline")), cx);
            return;
        }
        let user = b.userdata.snapshot();
        let lib = b.library();
        let any_missing = ids.iter().any(|id| {
            lib.get(id).is_some_and(|g| {
                irori_services::has_missing_artwork(g, user.overrides.get(&id.key()))
            })
        });
        if !any_missing {
            window.push_notification(
                Notification::info(t("library.bulk.art.already_complete")),
                cx,
            );
            return;
        }
        b.metadata.start_artwork_fill(ids, kind, force_retry);
        cx.notify();
    }

    /// Push the single summary notification (with 1-click `Undo` when artwork
    /// was added) once per completed backend revision.
    pub(super) fn maybe_push_artwork_fill_toast(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = models(cx).artwork_fill.read(cx).state.clone();
        let ArtworkFillState::Finished(summary) = state else {
            return;
        };
        if summary.revision == 0 || summary.revision <= self.last_artwork_fill_toast_rev {
            return;
        }
        self.last_artwork_fill_toast_rev = summary.revision;
        if summary.kind == Some(ArtworkFillKind::Metadata) || summary.undone {
            return;
        }
        // Automatic single-game fills stay quiet unless artwork was actually added
        // for a multi-game import (e.g. Scan folder).
        if summary.kind == Some(ArtworkFillKind::AutoNewGames)
            && summary.filled_games == 0
            && !summary.cancelled
        {
            return;
        }
        let msg = artwork_summary_message(&summary);
        let note = if summary.filled_games > 0 {
            Notification::success(msg)
        } else {
            Notification::info(msg)
        };
        if summary.can_undo {
            window.push_notification(
                note.action(|_, _, cx| {
                    let note = cx.entity().downgrade();
                    Button::new("bulk-art-undo")
                        .label(t("library.bulk.undo"))
                        .small()
                        .on_click(move |_, window, cx| {
                            let b = backend(cx);
                            irori_ui::state::run_infallible(cx, async move {
                                b.metadata.undo_last_artwork_fill();
                            })
                            .detach();
                            if let Err(e) = note.update(cx, |n, cx| n.dismiss(window, cx)) {
                                tracing::debug!("dismiss artwork undo toast: {e:#}");
                            }
                        })
                }),
                cx,
            );
        } else {
            window.push_notification(note, cx);
        }
    }

    /// Discreet slim progress banner rendered above the library grid while any
    /// manual bulk, global backlog, or automatic new-game artwork fill runs.
    pub(super) fn render_art_fetch_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ArtworkFillState::Running {
            kind,
            completed,
            total,
            ..
        } = models(cx).artwork_fill.read(cx).state
        else {
            return None;
        };
        if total == 0 {
            return None;
        }
        let c = UiColors::of(cx);
        let bg = c.secondary.opacity(if cx.theme().mode.is_dark() {
            0.34
        } else {
            0.55
        });
        let pct = Some((completed as f32 / total as f32) * 100.0);
        let label = match kind {
            ArtworkFillKind::Metadata => return None,
            ArtworkFillKind::AutoNewGames => t_args(
                "library.bulk.art.auto_progress",
                &[
                    ("done", &completed.to_string()),
                    ("total", &total.to_string()),
                ],
            ),
            ArtworkFillKind::ManualSelection | ArtworkFillKind::LibraryBacklog => t_args(
                "library.bulk.art.progress",
                &[
                    ("done", &completed.to_string()),
                    ("total", &total.to_string()),
                ],
            ),
        };
        let left = h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(Spinner::new().xsmall())
            .child(div().text_xs().text_color(c.muted).truncate().child(label))
            .child(div().w(rems(7.5)).flex_shrink_0().child(gliding_progress(
                ElementId::Name("library-art-progress".into()),
                pct,
            )));
        let mut cancel = CapsuleBtn::new("library-art-cancel".into(), CapsuleBtnVariant::Ghost);
        cancel.debug_id = Some("library-art-cancel".into());
        cancel.size = Size::XSmall;
        cancel.icon = Some(IconName::X);
        cancel.label = Some(t("library.common.cancel"));
        cancel.on_click = Some(Box::new(cx.listener(|_, _, _, cx| {
            backend(cx).metadata.cancel_artwork_fill();
        })));
        Some(
            h_flex()
                .id("library-art-fetch-banner")
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3()
                .py_1p5()
                .rounded(rems(0.65))
                .bg(bg)
                .border_1()
                .border_color(c.hairline)
                .child(left)
                .child(
                    div()
                        .id("library-art-cancel-focus")
                        .keyboard_focusable(cx)
                        .child(cancel),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_messages_cover_all_outcomes() {
        crate::i18n::register();
        let added = ArtworkFillSummary {
            filled_games: 12,
            no_match: 3,
            attempted: 15,
            ..Default::default()
        };
        let msg = artwork_summary_message(&added);
        assert!(msg.contains("12") && msg.contains('3'), "got: {msg}");

        let stopped = ArtworkFillSummary {
            filled_games: 4,
            attempted: 12,
            cancelled: true,
            ..Default::default()
        };
        let msg = artwork_summary_message(&stopped);
        assert!(msg.contains('4') && msg.contains("12"), "got: {msg}");

        let complete = ArtworkFillSummary::default();
        assert!(!artwork_summary_message(&complete).is_empty());
    }
}
