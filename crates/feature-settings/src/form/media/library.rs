//! Library artwork coverage, with the real backlog job and score progress.
use super::*;
use gpui_kit::component::progress::Progress;
use irori_services::{ArtworkFillState, ArtworkReviewAction};
use irori_ui::components::GameCover;

fn meter(id: &'static str, label: SharedString, count: usize, total: usize, color: Hsla) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(
            h_flex()
                .w_full()
                .gap_1()
                .flex_wrap()
                .justify_between()
                .text_xs()
                .child(div().font_semibold().child(label.clone()))
                .child(
                    div()
                        .font_family(irori_ui::theme::MONO_FONT_FAMILY)
                        .child(format!("{count} / {total}")),
                ),
        )
        .child(
            Progress::new(id)
                .small()
                .color(color)
                .value(100. * count as f32 / total.max(1) as f32)
                .accessibility_label(label),
        )
}

impl SettingsForm {
    pub(super) fn library_art(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = UiColors::of(cx);
        let b = backend(cx);
        let lib = models(cx).library.read(cx);
        let mut total = 0;
        let mut covers = 0;
        let mut backgrounds = 0;
        let mut stack = h_flex().items_center();
        for game in &lib.snapshot.games {
            if game.is_dlc || lib.user.hidden.contains(&game.id().key()) {
                continue;
            }
            total += 1;
            if game.cover_art().is_some() {
                if covers < 3 {
                    stack = stack.child(
                        div()
                            .when(covers > 0, |d| d.ml(rems(-0.38)))
                            .when(covers != 1, |d| d.pt_1())
                            .child(
                                GameCover::new(game.clone())
                                    .width(rems(1.8))
                                    .height(rems(2.65))
                                    .radius(window.rem_size() * 0.25),
                            ),
                    );
                }
                covers += 1;
            }
            backgrounds += usize::from(
                game.art_background
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty()),
            );
        }
        let busy = matches!(
            b.metadata.artwork_fill_state(),
            ArtworkFillState::Running { .. }
        );
        let retry = !self.artwork_backlog_visible
            && !busy
            && b.is_online()
            && (covers < total || backgrounds < total);
        let mut art = group_panel(cx)
            .rounded(rems(0.9))
            .bg(gpui_kit::linear_gradient(
                110.,
                gpui_kit::linear_color_stop(cx.theme().blue.opacity(0.16), 0.),
                gpui_kit::linear_color_stop(cx.theme().magenta.opacity(0.10), 1.),
            ))
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .pt_3()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(Icon::new(IconName::Image).text_color(c.primary))
                    .child(
                        div()
                            .flex_1()
                            .min_w(rems(10.))
                            .text_lg()
                            .font_semibold()
                            .child(t("settings.media.library_art")),
                    )
                    .when(viewport_rem(window) >= 48., |row| row.child(stack))
                    .when(retry, |row| {
                        row.child(
                            CapsuleBtn::outline(
                                "media-check-again",
                                t("settings.saves.ludusavi_check_again"),
                            )
                            .on_press(|_, _, cx| {
                                let lib = models(cx).library.read(cx);
                                let ids = lib
                                    .snapshot
                                    .games
                                    .iter()
                                    .filter(|g| {
                                        !g.is_dlc
                                            && !lib.user.hidden.contains(&g.id().key())
                                            && (g.cover_art().is_none()
                                                || g.art_background
                                                    .as_deref()
                                                    .is_none_or(|s| s.trim().is_empty()))
                                    })
                                    .map(|g| g.id())
                                    .collect::<Vec<_>>();
                                if !ids.is_empty() {
                                    backend(cx).metadata.artwork_review(
                                        ArtworkReviewAction::Search {
                                            ids,
                                            force_retry: true,
                                        },
                                    );
                                }
                            }),
                        )
                    }),
            );
        if self.artwork_backlog_visible {
            art = art.child(
                self.media.position.target(
                    "panel.artwork-backlog",
                    div()
                        .debug_selector(|| "row-panel.artwork-backlog".into())
                        .w_full()
                        .px_4()
                        .pt_2()
                        .children(self.panels.get("panel.artwork-backlog").cloned()),
                ),
            );
        } else if !b.is_online() && total > 0 {
            art = art.child(
                div()
                    .px_4()
                    .pt_1()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("settings.media.wait_online")),
            );
        }
        let meters = if viewport_rem(window) >= 47. {
            h_flex().gap_5()
        } else {
            v_flex().gap_2()
        };
        art = art.child(
            meters
                .w_full()
                .px_4()
                .py_3()
                .child(meter(
                    "media-covers",
                    t("settings.media.covers"),
                    covers,
                    total,
                    c.primary,
                ))
                .child(meter(
                    "media-backgrounds",
                    t("settings.media.backgrounds"),
                    backgrounds,
                    total,
                    cx.theme().blue,
                )),
        );
        if let Some(field) = fields.iter().find(|f| f.path == "iroriAutoFillArtwork") {
            let row = self.render_field(field, false, window, cx);
            art = art
                .child(hairline(cx))
                .child(self.media.position.target(field.path, row));
        }
        let reviews = b.metadata.media_review().0;
        if reviews > 0 {
            art = art.child(hairline(cx)).child(
                h_flex().px_4().py_2().child(
                    CapsuleBtn::outline(
                        "media-review",
                        format!(
                            "ScreenScraper · {} ({reviews})",
                            t("manage.rom_sources.review")
                        )
                        .into(),
                    )
                    .on_press(|_, window, cx| {
                        irori_ui::hooks::open_scrape_dialog(vec![], window, cx)
                    }),
                ),
            );
        }
        art
    }

    pub(super) fn provider_heading(&self) -> Div {
        self.media.position.target(
            "panel.score-refresh",
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .pt_1()
                .items_center()
                .flex_wrap()
                .child(
                    div()
                        .flex_1()
                        .min_w(rems(12.))
                        .font_semibold()
                        .child(t("settings.group.artwork_sources")),
                )
                .child(
                    div()
                        .debug_selector(|| "row-panel.score-refresh".into())
                        .children(self.panels.get("panel.score-refresh").cloned()),
                ),
        )
    }
}
