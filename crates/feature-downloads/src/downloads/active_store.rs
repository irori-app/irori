//! Multi-slot active store downloads section and aggregate store speed helper
//! for [`DownloadsView`].

use gpui_kit::assets::IconName;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Window, div,
};
use irori_core::util::format_bytes;
use irori_core::{GameId, InstallProgress};
use irori_ui::components::SectionTitle;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::theme::UiColors;

use super::queue::CurrentRow;
use super::{DownloadsView, game_row_body, list_card, list_row, queue};
use crate::common::cap_icon_btn;
use crate::format;

/// Aggregate live `(any_active, download_speed, disk_speed, bytes_done)` across
/// all concurrently running store downloads.
pub(super) fn aggregate_store_rates(running: &[CurrentRow], cx: &App) -> (bool, u64, u64, u64) {
    if running.is_empty() {
        return (false, 0, 0, 0);
    }
    let statuses = models(cx).statuses.read(cx);
    let mut down = 0u64;
    let mut disk = 0u64;
    let mut bytes_done = 0u64;
    for row in running {
        if row.paused {
            continue;
        }
        if let Some(p) = statuses
            .get(&row.item.id)
            .and_then(|s| s.progress)
            .or(row.item.progress)
        {
            down = down.saturating_add(p.download_speed.unwrap_or(0));
            disk = disk.saturating_add(p.disk_speed.unwrap_or(0));
            bytes_done = bytes_done.saturating_add(p.bytes_done.unwrap_or(0));
        }
    }
    (true, down, disk, bytes_done)
}

fn compact_active_meta(row: &CurrentRow, progress: Option<InstallProgress>) -> String {
    let mut parts: Vec<String> = vec![queue::kind_label(&row.item.kind).to_string()];
    if let Some(p) = progress {
        if let Some(pct) = p.percent {
            parts.push(format!("{pct:.0}%"));
        }
        match (p.bytes_done, p.bytes_total) {
            (Some(d), Some(total)) if total > 0 => {
                parts.push(format!("{} / {}", format_bytes(d), format_bytes(total)));
            }
            (Some(d), _) if d > 0 => parts.push(format_bytes(d)),
            _ => {}
        }
        if let Some(speed) = p.download_speed.filter(|&v| v > 0) {
            parts.push(format::rate(Some(speed)));
        }
        if let Some(eta) = p.eta_secs.filter(|&v| v > 0) {
            parts.push(
                t_args(
                    "manage.downloads.pill.left",
                    &[("time", &format::eta(Some(eta)))],
                )
                .to_string(),
            );
        }
    } else if let Some(size) = format::size(row.item.download_size) {
        parts.push(size);
    }
    parts.join(" · ")
}

impl DownloadsView {
    /// Render active store downloads: single prominent hero card for 1 item
    /// (or paused head), or a unified `Downloading` section with the spotlighted
    /// hero plus compact active rows for 2-3 concurrent downloads.
    pub(super) fn render_active_store(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.queue.running.len() <= 1 || self.featured_link.is_some() {
            return self.render_current(window, cx);
        }
        let max_slots = models(cx)
            .settings
            .read(cx)
            .app
            .clamped_max_concurrent_downloads();
        let active_slots = self.queue.running.len();
        let featured_id = self.queue.current.as_ref().map(|c| c.item.id.clone());
        let hero = self.render_current(window, cx);
        let c = UiColors::of(cx);
        let muted = cx.theme().muted_foreground;
        let count_text = t_args(
            "manage.downloads.web.slots_count",
            &[
                ("active", &active_slots.to_string()),
                ("max", &max_slots.to_string()),
            ],
        );
        let rows: Vec<AnyElement> = self
            .queue
            .running
            .iter()
            .filter(|r| Some(&r.item.id) != featured_id.as_ref())
            .enumerate()
            .map(|(ix, row)| self.render_active_store_row(row, ix, &c, cx))
            .collect();
        Some(
            v_flex()
                .gap_2()
                .child(super::section_header(
                    SectionTitle::new(t("manage.downloads.summary.downloading"))
                        .trailing(div().text_xs().text_color(muted).child(count_text)),
                ))
                .children(hero)
                .when(!rows.is_empty(), |col| {
                    col.child(list_card(cx).children(rows))
                })
                .into_any_element(),
        )
    }

    fn render_active_store_row(
        &self,
        row: &CurrentRow,
        ix: usize,
        c: &UiColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = row.item.id.clone();
        let key = id.key();
        let progress = models(cx)
            .statuses
            .read(cx)
            .get(&id)
            .and_then(|s| s.progress)
            .or(row.item.progress);
        let meta = compact_active_meta(row, progress);
        let bar = progress.and_then(|p| p.percent).map(|pct| {
            div()
                .w_full()
                .pt_0p5()
                .child(Progress::new(format!("active-progress-{key}")).value(pct))
                .into_any_element()
        });
        let (focus_id, pause_id, menu_id, page_id) =
            (id.clone(), id.clone(), id.clone(), id.clone());
        list_row(ElementId::Name(format!("active-store-{key}").into()), ix, c)
            .debug_selector(|| format!("active-store-{key}"))
            .child(game_row_body(
                ElementId::Name(format!("active-open-{key}").into()),
                None,
                page_id,
                row.game.clone(),
                row.item.title.clone(),
                (
                    div()
                        .text_sm()
                        .text_color(c.muted)
                        .truncate()
                        .child(meta)
                        .into_any_element(),
                    bar,
                ),
                cx,
            ))
            .child(
                h_flex()
                    .gap_1()
                    .flex_shrink_0()
                    .child(cap_icon_btn(
                        format!("active-focus-{key}"),
                        Size::Small,
                        IconName::ArrowUp,
                        t("manage.downloads.feature"),
                        cx.listener(move |this, _, _, cx| {
                            this.featured_link = None;
                            this.featured_store = Some(focus_id.clone());
                            this.detail_open = false;
                            this.rebuild(cx);
                            cx.notify();
                        }),
                    ))
                    .child(cap_icon_btn(
                        format!("active-pause-{key}"),
                        Size::Small,
                        IconName::Pause,
                        t("manage.downloads.web.pause_one"),
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_pause_item(&pause_id, false, cx);
                        }),
                    ))
                    .child(self.store_menu(menu_id, cx)),
            )
            .into_any_element()
    }

    pub(super) fn find_active_store_row(&self, id: &GameId) -> Option<&CurrentRow> {
        self.queue
            .running
            .iter()
            .find(|r| &r.item.id == id)
            .or_else(|| self.queue.current.as_ref().filter(|c| &c.item.id == id))
    }

    pub(super) fn sample_multi_speed(&mut self, cx: &mut Context<Self>) -> bool {
        let store_rates = aggregate_store_rates(&self.queue.running, cx);
        let store_active = store_rates.0;
        let web_rates = {
            let web = &models(cx).downloads.read(cx).web;
            let transferring =
                !web.paused && web.active.iter().any(|w| w.state.is_network_active());
            let bytes = web
                .active
                .iter()
                .fold(0u64, |acc, w| acc.saturating_add(w.bytes_done));
            (transferring, web.total_speed, bytes)
        };
        let changed = self.speeds.record_multi(store_rates, web_rates);
        self.estimates = if store_active && !self.queue.paused {
            let rate = self.speeds.average_download();
            let slots = models(cx)
                .settings
                .read(cx)
                .app
                .clamped_max_concurrent_downloads();
            let statuses = models(cx).statuses.read(cx);
            let featured_progress = self
                .queue
                .current
                .as_ref()
                .and_then(|c| statuses.get(&c.item.id))
                .and_then(|s| s.progress);
            let running_left: Vec<Option<u64>> = self
                .queue
                .running
                .iter()
                .map(|r| {
                    let p = statuses.get(&r.item.id).and_then(|s| s.progress);
                    let per_rate =
                        rate.map(|total| (total / self.queue.running.len().max(1) as u64).max(1));
                    queue::current_left(p, per_rate)
                })
                .collect();
            let sizes: Vec<u64> = self
                .queue
                .waiting
                .iter()
                .map(|r| r.item.download_size)
                .collect();
            queue::estimate_multi(
                queue::current_left(featured_progress, rate),
                &running_left,
                &sizes,
                rate,
                slots,
            )
        } else {
            super::Estimates::default()
        };
        changed
    }
}
