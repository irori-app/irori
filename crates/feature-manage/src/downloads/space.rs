//! Free space against what the queue still downloads, per disk, on the
//! downloads page, plus subtle free-space pills for configured install folders
//! and auto-detected main drives when idle. The disks are read off the UI
//! thread, and again only when the queue's items, configured library folders,
//! or route visits change, never on a progress tick.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, relative, rems,
};
use irori_core::GameId;
use irori_core::util::format_bytes;
use irori_services::{
    DownloadQueueSnapshot, DownloadState, QueueDisk, WebDownloadId, WebDownloadSnapshot,
    WebDownloadState,
};
use irori_ui::i18n::{t, t_args};

use crate::common::{card, plain_tooltip};

/// What the queue disk reading depends on: active store and web items and their
/// states/destinations. Progress isn't part of it, so running transfers do not
/// reread disks on every tick.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct SpaceKey {
    store: Vec<(GameId, DownloadState, u64)>,
    web: Vec<(WebDownloadId, WebDownloadState, PathBuf, u64)>,
}

impl SpaceKey {
    pub(crate) fn new() -> Self {
        Self::default()
    }
}

pub(crate) fn key_of(queue: &DownloadQueueSnapshot, web: &WebDownloadSnapshot) -> SpaceKey {
    SpaceKey {
        store: queue
            .active
            .iter()
            .map(|i| (i.id.clone(), i.state, i.download_size))
            .collect(),
        web: web
            .active
            .iter()
            .map(|w| (w.id.clone(), w.state, w.destination.clone(), w.bytes_total))
            .collect(),
    }
}

/// Proportional segments of a disk bar: `(already_used, queued_downloads)` in
/// `0.0..=1.0`, or `None` when total or free capacity is unknown.
pub(crate) fn bar_fractions(disk: &QueueDisk) -> Option<(f32, f32)> {
    let total = disk.total.filter(|&t| t > 0)?;
    let free = disk.free?;
    let total_f = total as f64;
    let used = total.saturating_sub(free) as f64 / total_f;
    let queued = disk.needed.min(free) as f64 / total_f;
    Some((used.clamp(0.0, 1.0) as f32, queued.clamp(0.0, 1.0) as f32))
}

/// Concise status text for one queued disk (its folder is displayed beside it).
pub(crate) fn line(disk: &QueueDisk) -> SharedString {
    let needed = format_bytes(disk.needed);
    match disk.free {
        Some(free) if disk.is_short() => t_args(
            "manage.downloads.space.short",
            &[("needed", &needed), ("free", &format_bytes(free))],
        ),
        Some(free) => t_args(
            "manage.downloads.space.fits",
            &[("needed", &needed), ("free", &format_bytes(free))],
        ),
        None => t_args("manage.downloads.space.unknown", &[("needed", &needed)]),
    }
}

/// Split a disk's resolved label into a concise drive name and optional mount
/// path for the Bento Storage card.
pub(crate) fn drive_name_and_mount(disk: &QueueDisk) -> (String, Option<String>) {
    if let Some(label) = disk
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some((mount, name)) = label.split_once(" · ") {
            return (name.trim().to_string(), Some(mount.trim().to_string()));
        }
        let folder = disk.folder.display().to_string();
        if label != folder {
            return (label.to_string(), Some(folder));
        }
        return (label.to_string(), None);
    }
    (disk.display_label(), None)
}

/// Percentage of total capacity left free after the queued bytes are written,
/// or `None` when disk totals are unknown.
pub(crate) fn free_after_percent(disk: &QueueDisk) -> Option<u64> {
    let total = disk.total.filter(|&t| t > 0)?;
    let free = disk.free?;
    let after = free.saturating_sub(disk.needed);
    Some(((after as f64 / total as f64) * 100.0).round() as u64)
}

/// Whether `disk` is short on space or drops to <= 10% free after queued downloads.
pub(crate) fn is_low_after_queue(disk: &QueueDisk) -> bool {
    disk.is_short() || free_after_percent(disk).is_some_and(|pct| pct <= 10)
}

/// Bento Storage card showing per-drive segmented `Used + Queued` bars,
/// legend dots, and queued/remaining summary footer.
pub(crate) fn render_storage_card(disks: &[QueueDisk], cx: &App) -> Option<AnyElement> {
    if disks.is_empty() {
        return None;
    }
    let theme = cx.theme();
    let any_low = disks.iter().any(is_low_after_queue);
    let any_short = disks.iter().any(QueueDisk::is_short);
    let total_queued: u64 = disks
        .iter()
        .fold(0u64, |acc, d| acc.saturating_add(d.needed));
    let min_after_pct = disks
        .iter()
        .filter(|d| d.needed > 0)
        .filter_map(free_after_percent)
        .min()
        .or_else(|| disks.iter().filter_map(free_after_percent).min());

    let mono = theme.mono_font_family.clone();
    let queued_legend_color = if any_low { theme.danger } else { theme.primary };

    let footer_right = if any_short {
        Some((t("manage.downloads.storage.not_enough_space"), theme.danger))
    } else {
        min_after_pct.map(|pct| {
            let color = if pct <= 10 {
                theme.danger
            } else {
                theme.foreground
            };
            (
                t_args(
                    "manage.downloads.storage.free_after",
                    &[("percent", &pct.to_string())],
                ),
                color,
            )
        })
    };

    Some(
        card(cx)
            .id("downloads-telemetry-storage")
            .debug_selector(|| "downloads-telemetry-storage".into())
            .h_full()
            .p_4()
            .justify_between()
            .gap_3p5()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .child(t("manage.downloads.storage.title")),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_3()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .size(rems(0.5))
                                            .rounded_full()
                                            .bg(theme.muted_foreground.opacity(0.55)),
                                    )
                                    .child(t("manage.downloads.storage.used")),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .size(rems(0.5))
                                            .rounded_full()
                                            .bg(queued_legend_color),
                                    )
                                    .child(t("manage.downloads.storage.queued")),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_3p5()
                    .children(disks.iter().enumerate().map(|(ix, disk)| {
                        let low = is_low_after_queue(disk);
                        let queued_color = if low { theme.danger } else { theme.primary };
                        let (name, mount) = drive_name_and_mount(disk);
                        let free_label: SharedString = match disk.free {
                            Some(free) => t_args(
                                "manage.downloads.space.idle_free",
                                &[("free", &format_bytes(free))],
                            ),
                            None => line(disk),
                        };
                        let tip: SharedString =
                            format!("{} · {}", disk.folder.display(), line(disk)).into();
                        let bar = bar_fractions(disk).map(|(used, queued)| {
                            let visible_queued = if queued > 0.0 {
                                queued.max(0.015).min((1.0 - used).max(0.0))
                            } else {
                                0.0
                            };
                            h_flex()
                                .h_2()
                                .w_full()
                                .rounded_full()
                                .bg(theme.background)
                                .overflow_hidden()
                                .gap_0p5()
                                .when(used > 0.0, |b| {
                                    b.child(
                                        div()
                                            .h_full()
                                            .w(relative(used))
                                            .bg(theme.muted_foreground.opacity(0.45)),
                                    )
                                })
                                .when(visible_queued > 0.0, |b| {
                                    b.child(
                                        div().h_full().w(relative(visible_queued)).bg(queued_color),
                                    )
                                })
                        });
                        v_flex()
                            .id(("downloads-storage-disk", ix))
                            .debug_selector(move || format!("downloads-storage-disk-{ix}"))
                            .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .items_baseline()
                                    .justify_between()
                                    .gap_2()
                                    .text_xs()
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .items_baseline()
                                            .gap_1p5()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .font_medium()
                                                    .truncate()
                                                    .child(name),
                                            )
                                            .when_some(mount, |row, m| {
                                                row.child(
                                                    div()
                                                        .min_w_0()
                                                        .font_family(mono.clone())
                                                        .text_color(theme.muted_foreground)
                                                        .truncate()
                                                        .child(m),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_color(if low {
                                                theme.danger
                                            } else {
                                                theme.muted_foreground
                                            })
                                            .when(low, |d| d.font_medium())
                                            .child(free_label),
                                    ),
                            )
                            .children(bar)
                    })),
            )
            .child(
                h_flex()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_xs()
                    .child(div().text_color(theme.muted_foreground).child(t_args(
                        "manage.downloads.storage.queued_total",
                        &[("size", &format_bytes(total_queued))],
                    )))
                    .when_some(footer_right, |row, (text, color)| {
                        row.child(div().font_medium().text_color(color).child(text))
                    }),
            )
            .into_any_element(),
    )
}

/// Subtle free-space pills for configured install drives, shown beneath the
/// idle empty state.
pub(crate) fn render_idle_pills(disks: &[QueueDisk], cx: &App) -> Option<AnyElement> {
    idle_pills(disks, false, cx)
}

/// Compact right-aligned drive pills for the post-download idle header card.
pub(crate) fn render_compact_idle_pills(disks: &[QueueDisk], cx: &App) -> Option<AnyElement> {
    idle_pills(disks, true, cx)
}

fn idle_pills(disks: &[QueueDisk], compact: bool, cx: &App) -> Option<AnyElement> {
    let readable: Vec<&QueueDisk> = disks.iter().filter(|d| d.free.is_some()).collect();
    if readable.is_empty() {
        return None;
    }
    let theme = cx.theme();
    let row = if compact {
        h_flex().flex_wrap().justify_end().gap_2()
    } else {
        h_flex().flex_wrap().justify_center().gap_2().pt_2()
    };
    Some(
        row.children(readable.into_iter().enumerate().map(|(ix, disk)| {
            let free = disk.free.unwrap_or(0);
            let label = disk.display_label();
            let folder_tip: SharedString = disk.folder.display().to_string().into();
            let used_bar = bar_fractions(disk).map(|(used, _)| {
                div()
                    .w_12()
                    .h_1p5()
                    .rounded_full()
                    .overflow_hidden()
                    .bg(theme.muted)
                    .when(used > 0.0, |b| {
                        b.child(
                            div()
                                .h_full()
                                .w(relative(used))
                                .bg(theme.muted_foreground.opacity(0.45)),
                        )
                    })
            });
            h_flex()
                .id(("downloads-idle-disk", ix))
                .debug_selector(move || format!("downloads-idle-disk-{ix}"))
                .tooltip(move |window, cx| plain_tooltip(folder_tip.clone(), window, cx))
                .gap_2()
                .items_center()
                .px_3()
                .py_1p5()
                .rounded_full()
                .bg(theme.group_box)
                .border_1()
                .border_color(irori_ui::surface::hairline_color(cx))
                .text_xs()
                .child(
                    Icon::new(IconName::HardDrive)
                        .xsmall()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .max_w(rems(18.))
                        .truncate()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .children(used_bar)
                .child(
                    div()
                        .flex_shrink_0()
                        .font_medium()
                        .text_color(theme.foreground)
                        .child(t_args(
                            "manage.downloads.space.idle_free",
                            &[("free", &format_bytes(free))],
                        )),
                )
        }))
        .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn disk(needed: u64, free: Option<u64>, total: Option<u64>) -> QueueDisk {
        QueueDisk {
            folder: PathBuf::from("/games"),
            label: None,
            needed,
            free,
            total,
        }
    }

    #[test]
    fn lines_say_whether_the_queue_fits() {
        crate::i18n::register();
        assert_eq!(
            line(&disk(2048, Some(1024), Some(8192))),
            "Needs 2.0 KiB · only 1.0 KiB free"
        );
        assert_eq!(
            line(&disk(2048, Some(4096), Some(8192))),
            "2.0 KiB queued · 4.0 KiB free"
        );
        assert_eq!(line(&disk(2048, None, None)), "2.0 KiB queued");
    }

    #[test]
    fn bar_fractions_measure_used_and_queued_shares() {
        assert_eq!(
            bar_fractions(&disk(400, Some(1000), Some(4000))),
            Some((0.75, 0.1))
        );
        // Queued share caps at remaining free space when short.
        assert_eq!(
            bar_fractions(&disk(9000, Some(1000), Some(4000))),
            Some((0.75, 0.25))
        );
        // Zero or unknown total omits the bar.
        assert_eq!(bar_fractions(&disk(400, Some(1000), Some(0))), None);
        assert_eq!(bar_fractions(&disk(400, Some(1000), None)), None);
        assert_eq!(bar_fractions(&disk(400, None, Some(4000))), None);
    }

    #[test]
    fn space_key_tracks_active_web_destinations() {
        let empty = key_of(
            &DownloadQueueSnapshot::default(),
            &WebDownloadSnapshot::default(),
        );
        let with_web = key_of(
            &DownloadQueueSnapshot::default(),
            &WebDownloadSnapshot {
                active: vec![irori_services::WebDownload {
                    id: "w1".into(),
                    destination: PathBuf::from("/downloads"),
                    bytes_total: 2048,
                    state: WebDownloadState::Running,
                    ..Default::default()
                }],
                ..Default::default()
            },
        );
        assert_ne!(empty, with_web);
    }

    #[test]
    fn storage_helpers_split_drive_labels_and_flag_low_space() {
        let labeled = QueueDisk {
            folder: PathBuf::from("/mnt/games/Irori"),
            label: Some("/mnt/games · NVMe Games".into()),
            needed: 150,
            free: Some(500),
            total: Some(1_000),
        };
        assert_eq!(
            drive_name_and_mount(&labeled),
            ("NVMe Games".into(), Some("/mnt/games".into()))
        );
        assert_eq!(free_after_percent(&labeled), Some(35));
        assert!(!is_low_after_queue(&labeled));

        let tight = QueueDisk {
            folder: PathBuf::from("/mnt/games"),
            label: Some("NVMe".into()),
            needed: 180,
            free: Some(210),
            total: Some(1_000),
        };
        assert_eq!(free_after_percent(&tight), Some(3));
        assert!(is_low_after_queue(&tight), "3% free after queue is low");
    }
}
