//! Artwork helpers.
use super::*;
/// The latest library artwork batch, sharing the same undo record as Settings.
pub(super) fn artwork_result(cx: &App) -> Option<AnyElement> {
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use irori_services::{ArtworkFillKind, ArtworkFillState, ArtworkReviewAction};
    let state = &models(cx).artwork_fill.read(cx).state;
    if let ArtworkFillState::Running {
        kind: ArtworkFillKind::Metadata,
        completed,
        total,
        ..
    } = state
    {
        return Some(
            h_flex()
                .w_full()
                .gap_2()
                .child(Icon::new(IconName::Layers))
                .child(div().flex_1().child(format!(
                    "{} · {completed} / {total}",
                    t("settings.media.sources")
                )))
                .child(
                    Button::new("metadata-cancel")
                        .small()
                        .label(t("manage.downloads.cancel"))
                        .on_click(|_, _, cx| backend(cx).metadata.cancel_artwork_fill()),
                )
                .into_any_element(),
        );
    }
    let ArtworkFillState::Finished(summary) = state else {
        return None;
    };
    if summary.kind == Some(ArtworkFillKind::Metadata) {
        let status = if summary.offline {
            t("manage.friends.offline")
        } else if summary.cancelled {
            t("manage.media.stopped")
        } else {
            t("settings.media.sources")
        };
        let counts = t_args(
            "manage.media.counts",
            &[
                ("updated", &summary.filled_games.to_string()),
                ("same", &summary.skipped_complete.to_string()),
                ("failed", &summary.no_match.to_string()),
            ],
        );
        return Some(
            h_flex()
                .w_full()
                .gap_2()
                .child(div().flex_1().child(format!("{status} · {counts}")))
                .child(
                    Button::new("metadata-dismiss")
                        .ghost()
                        .small()
                        .icon(IconName::X)
                        .on_click(|_, _, cx| {
                            backend(cx)
                                .metadata
                                .artwork_review(ArtworkReviewAction::DismissSummary)
                        }),
                )
                .into_any_element(),
        );
    }
    if summary.undone
        || summary.kind != Some(ArtworkFillKind::LibraryBacklog)
        || summary.filled_games == 0
    {
        return None;
    }
    let text = if summary.filled_games == 1 {
        t("settings.art_backlog.added_one")
    } else {
        t_args(
            "settings.art_backlog.added_other",
            &[("filled", &summary.filled_games.to_string())],
        )
    };
    let mut row = h_flex()
        .w_full()
        .gap_2()
        .items_center()
        .child(Icon::new(IconName::Image))
        .child(div().flex_1().text_sm().child(text));
    if summary.can_undo {
        row = row.child(
            Button::new("downloads-art-undo")
                .outline()
                .small()
                .label(t("settings.art_backlog.undo"))
                .on_click(|_, _, cx| {
                    let b = backend(cx);
                    irori_ui::state::run_infallible(cx, async move {
                        b.metadata.undo_last_artwork_fill();
                    })
                    .detach();
                }),
        );
    }
    Some(
        row.child(
            Button::new("downloads-art-dismiss")
                .ghost()
                .small()
                .icon(IconName::X)
                .on_click(|_, _, cx| {
                    backend(cx)
                        .metadata
                        .artwork_review(ArtworkReviewAction::DismissSummary)
                }),
        )
        .into_any_element(),
    )
}
