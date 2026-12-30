//! Media & artwork section for the emulation setup dialog: 1-click LaunchBox
//! box art & metadata download (keyless, no account) plus ScreenScraper media.

use gpui_kit::component::notification::Notification;
use irori_ui::store_ports::emulation::LaunchBoxStatus;

use super::*;

impl SetupGuide {
    fn download_launchbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = irori_ui::import_dialogs::turn_on_and_download_launchbox(cx) else {
            return;
        };
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |_, window, cx| {
                let notice = match result {
                    Ok(()) => Notification::success(t("manage.setup.media.launchbox_done")),
                    Err(e) => Notification::error(format!("{e:#}"))
                        .title(t("manage.setup.media.launchbox_failed")),
                };
                window.push_notification(notice, cx);
                cx.notify();
            }) {
                tracing::debug!("setup dialog closed before LaunchBox download finished: {err:#}");
            }
        })
        .detach();
    }

    pub(super) fn render_media_section(
        &self,
        games: usize,
        c: &UiColors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if games == 0 {
            return None;
        }
        let mut rows: Vec<AnyElement> = Vec::with_capacity(2);

        if let Some(port) = irori_ui::store_ports::emulation_port(cx) {
            let (lb_left, lb_right): (AnyElement, AnyElement) = match port.launchbox_status() {
                LaunchBoxStatus::Ready => (
                    muted_xs(t("manage.setup.media.launchbox_desc"), cx).into_any_element(),
                    semantic_pill(t("manage.setup.media.launchbox_ready"), c.success, cx)
                        .into_any_element(),
                ),
                LaunchBoxStatus::Downloading => (
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(Spinner::new().xsmall())
                        .child(
                            div()
                                .text_sm()
                                .child(t("manage.setup.media.launchbox_downloading")),
                        )
                        .into_any_element(),
                    div().into_any_element(),
                ),
                LaunchBoxStatus::Missing => (
                    muted_xs(t("manage.setup.media.launchbox_desc"), cx).into_any_element(),
                    btn(
                        "setup-launchbox-download",
                        t("manage.setup.media.launchbox_download"),
                    )
                    .debug_selector(|| "setup-launchbox-download".into())
                    .outline()
                    .icon(IconName::Image)
                    .disabled(self.scanning)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.download_launchbox(window, cx)),
                    )
                    .into_any_element(),
                ),
            };
            rows.push(
                h_flex()
                    .id("setup-launchbox-row")
                    .debug_selector(|| "setup-launchbox-row".into())
                    .gap_3()
                    .py_2()
                    .px_3()
                    .items_center()
                    .justify_between()
                    .child(div().flex_1().min_w_0().child(lb_left))
                    .child(lb_right)
                    .into_any_element(),
            );
        }

        let progress = backend(cx).metadata.screenscraper_progress();
        let auto_on = models(cx)
            .settings
            .read(cx)
            .app
            .screenscraper
            .auto_scrape_new_roms;
        let connected = self
            .ss_status
            .as_ref()
            .is_some_and(|s| s.configured && s.username.is_some());

        let (left, right): (AnyElement, AnyElement) = if progress.active {
            let label = if progress.paused {
                t("manage.setup.media.paused")
            } else {
                let done = progress.done.to_string();
                let total = progress.total.to_string();
                t_args(
                    "manage.setup.media.progress",
                    &[("done", &done), ("total", &total)],
                )
            };
            (
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(if progress.paused {
                        Icon::new(IconName::Pause)
                            .xsmall()
                            .text_color(c.muted)
                            .into_any_element()
                    } else {
                        Spinner::new().xsmall().into_any_element()
                    })
                    .child(div().text_sm().child(label))
                    .into_any_element(),
                btn("setup-media-stop", t("manage.setup.media.stop"))
                    .ghost()
                    .on_click(|_, _, cx| backend(cx).metadata.screenscraper_cancel())
                    .into_any_element(),
            )
        } else {
            let desc = if connected && auto_on {
                t("manage.setup.media.auto_on")
            } else {
                t("manage.setup.media.desc")
            };
            let action = btn("setup-media-download", t("manage.setup.media.download"))
                .icon(IconName::Download)
                .disabled(self.scanning)
                .on_click(cx.listener(|this, _, window, cx| this.download_media(window, cx)));
            let action = if connected && auto_on {
                action.ghost()
            } else {
                action.outline()
            };
            (
                muted_xs(desc, cx).into_any_element(),
                action.into_any_element(),
            )
        };

        rows.push(
            h_flex()
                .id("setup-media-row")
                .gap_3()
                .py_2()
                .px_3()
                .items_center()
                .justify_between()
                .child(div().flex_1().min_w_0().child(left))
                .child(right)
                .into_any_element(),
        );

        Some(
            v_flex()
                .pt_2p5()
                .border_t_1()
                .border_color(c.hairline)
                .child(
                    SectionCard::new()
                        .first(true)
                        .title(t("manage.setup.media.heading"))
                        .rows(rows),
                )
                .into_any_element(),
        )
    }
}
