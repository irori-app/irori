//! Shared ROM media progress and review actions.
use crate::{
    backend,
    i18n::{t, t_args},
};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div};
use irori_services::screenscraper::RomMedia as _;

/// Render the current ROM media task, including outstanding reviews.
pub fn media_task(cx: &App) -> Option<AnyElement> {
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    let b = backend(cx);
    let p = b.metadata.screenscraper_progress();
    let (count, _) = b.metadata.media_review();
    let failed = b.metadata.failed_media();
    if !p.active && count == 0 && failed == 0 {
        return None;
    }
    let paused = b.metadata.media_paused();
    let label = if p.quota_reached {
        t_args("library.scrape.quota", &[("remaining", "0"), ("max", "–")])
    } else if !b.is_online() {
        t("manage.friends.offline")
    } else if p.needs_login {
        t("manage.accounts.login")
    } else if paused {
        t("manage.downloads.web.pause_one")
    } else if p.paused && !b.running_games().is_empty() {
        t("manage.setup.media.paused")
    } else if p.paused {
        t("manage.downloads.history.retry")
    } else {
        t("manage.setup.media.heading")
    };
    let mut row = h_flex()
        .gap_2()
        .flex_wrap()
        .items_center()
        .px_3()
        .py_2()
        .rounded_xl()
        .bg(cx.theme().secondary)
        .child(div().text_sm().child(format!("ScreenScraper · {label}")))
        .when(p.active, |r| {
            r.child(t_args(
                "manage.setup.media.progress",
                &[
                    ("done", &p.done.to_string()),
                    ("total", &p.total.to_string()),
                ],
            ))
        })
        .child(div().flex_1());
    if count > 0 {
        row = row.child(
            Button::new("ss-review")
                .small()
                .label(format!("{} ({count})", t("manage.rom_sources.review")))
                .on_click(|_, w, cx| crate::hooks::open_scrape_dialog(vec![], w, cx)),
        );
    }
    if failed > 0 {
        row = row.child(
            Button::new("ss-retry")
                .small()
                .label(format!(
                    "{} ({failed})",
                    t("manage.downloads.history.retry")
                ))
                .on_click(|_, _, cx| backend(cx).metadata.retry_media()),
        );
    }
    if p.needs_login {
        row = row.child(
            Button::new("ss-login")
                .small()
                .label(t("manage.accounts.login"))
                .on_click(|_, w, cx| {
                    let ids = backend(cx).metadata.pending_media_ids();
                    crate::hooks::open_scrape_dialog(ids, w, cx)
                }),
        );
    } else if p.active {
        row = row.child(
            Button::new("ss-pause")
                .small()
                .ghost()
                .label(if paused {
                    t("manage.downloads.web.resume_one")
                } else {
                    t("manage.downloads.web.pause_one")
                })
                .on_click(move |_, _, cx| backend(cx).metadata.pause_media(!paused)),
        );
    }
    Some(
        row.when(p.active, |r| {
            r.child(
                Button::new("ss-stop")
                    .small()
                    .ghost()
                    .label(t("manage.setup.media.stop"))
                    .on_click(|_, _, cx| backend(cx).metadata.screenscraper_cancel()),
            )
        })
        .into_any_element(),
    )
}
