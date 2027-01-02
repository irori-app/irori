//! Active `Links & torrents` section for [`DownloadsView`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, rems,
};
use irori_core::util::format_bytes;
use irori_services::{WebDownload, WebDownloadKind, WebDownloadState};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, Pill, PillTone, SectionTitle};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::{DownloadsView, list_card, list_row};
use crate::common::backend_op;
use crate::format;

pub(super) fn web_icon(item: &WebDownload) -> IconName {
    if item.transport.is_debrid() {
        return IconName::CloudDownload;
    }
    match item.kind {
        WebDownloadKind::DirectUrl => IconName::Link,
        WebDownloadKind::TorrentFile | WebDownloadKind::Magnet => IconName::Globe,
    }
}

fn is_row_paused(item: &WebDownload, globally_paused: bool) -> bool {
    item.state == WebDownloadState::Paused
        || (globally_paused
            && matches!(
                item.state,
                WebDownloadState::Queued
                    | WebDownloadState::FetchingMetadata
                    | WebDownloadState::CloudResolving
                    | WebDownloadState::CloudCaching
                    | WebDownloadState::Running
            ))
}

fn active_status_right(item: &WebDownload, globally_paused: bool) -> SharedString {
    if is_row_paused(item, globally_paused) {
        return t("manage.downloads.summary.paused");
    }
    match item.state {
        WebDownloadState::Queued => t("manage.downloads.web.state.queued"),
        WebDownloadState::FetchingMetadata => t("manage.downloads.web.state.fetching"),
        WebDownloadState::CloudResolving => t("manage.downloads.web.state.cloud_resolving"),
        WebDownloadState::CloudCaching => match item.cloud_progress {
            Some(pct) => format!("{pct:.0}%").into(),
            None => t("manage.downloads.web.state.cloud_caching"),
        },
        WebDownloadState::Extracting => t("manage.downloads.web.state.extracting"),
        WebDownloadState::Installing => t("manage.downloads.web.state.installing"),
        WebDownloadState::Running => match item.progress_percent() {
            Some(pct) => format!("{pct:.0}%").into(),
            None => t("manage.downloads.summary.downloading"),
        },
        _ => "".into(),
    }
}

fn active_phase_pill(item: &WebDownload, paused: bool) -> Option<AnyElement> {
    if let Some(provider) = item.transport.debrid_provider() {
        let (label, tone) = match item.state {
            WebDownloadState::CloudResolving if !paused => {
                (t("manage.downloads.web.pill.resolving"), PillTone::Info)
            }
            WebDownloadState::CloudCaching if !paused => {
                (t("manage.downloads.web.pill.caching"), PillTone::Warning)
            }
            _ => (
                SharedString::new_static(provider.display_name()),
                PillTone::Success,
            ),
        };
        return Some(Pill::tonal(label, tone).into_any_element());
    }
    item.kind
        .is_bittorrent()
        .then(|| Pill::neutral(t("manage.downloads.web.pill.p2p")).into_any_element())
}

fn active_meta_line(item: &WebDownload, globally_paused: bool) -> String {
    if is_row_paused(item, globally_paused) {
        let mut parts = vec![t("manage.downloads.web.meta.paused_saved").to_string()];
        if let Some(bytes) = progress_bytes(item) {
            parts.push(bytes);
        }
        return parts.join(" · ");
    }
    match item.state {
        WebDownloadState::Queued => {
            let mut parts = vec![t("manage.downloads.web.meta.waiting").to_string()];
            if let Some(size) = format::size(item.bytes_total) {
                parts.push(size);
            }
            parts.join(" · ")
        }
        WebDownloadState::FetchingMetadata => t("manage.downloads.add.magnet.reading").to_string(),
        WebDownloadState::CloudResolving => {
            let provider = item
                .transport
                .debrid_provider()
                .map_or("Cloud", |p| p.display_name());
            t_args(
                "manage.downloads.web.meta.cloud_resolving",
                &[("provider", provider)],
            )
            .to_string()
        }
        WebDownloadState::CloudCaching => {
            let provider = item
                .transport
                .debrid_provider()
                .map_or("Cloud", |p| p.display_name());
            let mut parts = vec![
                t_args(
                    "manage.downloads.web.meta.cloud_caching",
                    &[("provider", provider)],
                )
                .to_string(),
            ];
            if item.download_speed > 0 {
                parts.push(format::rate(Some(item.download_speed)));
            }
            parts.join(" · ")
        }
        WebDownloadState::Extracting => t("manage.downloads.web.meta.extracting").to_string(),
        WebDownloadState::Installing => t("manage.downloads.web.meta.installing").to_string(),
        WebDownloadState::Running => {
            let mut parts: Vec<String> = Vec::new();
            if let Some(bytes) = progress_bytes(item) {
                parts.push(bytes);
            }
            if item.download_speed > 0 {
                parts.push(format::rate(Some(item.download_speed)));
            }
            if let Some(eta) = display_eta(item).filter(|&s| s > 0) {
                parts.push(
                    t_args(
                        "manage.downloads.pill.left",
                        &[("time", &format::eta(Some(eta)))],
                    )
                    .to_string(),
                );
            }
            if parts.is_empty() {
                t("manage.downloads.summary.downloading").to_string()
            } else {
                parts.join(" · ")
            }
        }
        _ => String::new(),
    }
}

// Recovered chunks advance disk progress immediately after a resume. Only
// use network throughput for the remaining bytes of direct HTTP transfers.
fn display_eta(item: &WebDownload) -> Option<u64> {
    if item.kind == WebDownloadKind::DirectUrl
        && !item.transport.is_debrid()
        && item.bytes_total > 0
    {
        return (item.download_speed > 0)
            .then(|| item.remaining_bytes().div_ceil(item.download_speed));
    }
    item.eta_secs
}

fn progress_bytes(item: &WebDownload) -> Option<String> {
    if item.bytes_total > 0 {
        Some(format!(
            "{} / {}",
            format_bytes(item.bytes_done),
            format_bytes(item.bytes_total)
        ))
    } else if item.bytes_done > 0 {
        Some(format_bytes(item.bytes_done))
    } else {
        None
    }
}

fn can_pause_transfer(item: &WebDownload) -> bool {
    matches!(
        item.state,
        WebDownloadState::Queued
            | WebDownloadState::FetchingMetadata
            | WebDownloadState::CloudResolving
            | WebDownloadState::CloudCaching
            | WebDownloadState::Running
            | WebDownloadState::Paused
    )
}

impl DownloadsView {
    /// Active `Links & torrents` section: only active/queued/fetching/paused/extracting/installing items.
    pub(super) fn render_web_active(
        &self,
        web: &irori_services::WebDownloadSnapshot,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if web.active.is_empty() {
            return None;
        }
        let max_slots = models(cx)
            .settings
            .read(cx)
            .app
            .web_downloads
            .clamped_max_concurrent();
        let globally_paused = web.paused;
        let rows: Vec<AnyElement> = web
            .active
            .iter()
            .filter(|w| Some(&w.id) != self.featured_link.as_ref())
            .enumerate()
            .map(|(ix, item)| self.render_active_web_row(item, ix, globally_paused, cx))
            .collect();
        if rows.is_empty() {
            return None;
        }
        let active_slots = web
            .active
            .iter()
            .filter(|w| w.state.is_network_active())
            .count();
        let count_text = t_args(
            "manage.downloads.web.slots_count",
            &[
                ("active", &active_slots.to_string()),
                ("max", &max_slots.to_string()),
            ],
        );
        let has_http = web
            .active
            .iter()
            .any(|w| matches!(w.kind, WebDownloadKind::DirectUrl));
        let has_torrent = web.active.iter().any(|w| w.kind.is_bittorrent());
        let section_title = match (has_http, has_torrent) {
            (true, false) => t("manage.downloads.web.section_title_http"),
            (false, true) => t("manage.downloads.web.section_title_torrents"),
            _ => t("manage.downloads.web.section_title"),
        };
        let muted = cx.theme().muted_foreground;
        Some(
            v_flex()
                .gap_2()
                .child(super::section_header(
                    SectionTitle::new(section_title)
                        .trailing(div().text_xs().text_color(muted).child(count_text)),
                ))
                .child(list_card(cx).children(rows))
                .into_any_element(),
        )
    }

    fn web_controls(
        &self,
        item: &WebDownload,
        featured: bool,
        paused: bool,
        no_details: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = item.id.clone();
        let pick_id = id.clone();
        let toggle_id = id.clone();
        let pausable = can_pause_transfer(item);
        let extracting = item.state == WebDownloadState::Extracting;
        let show_details = featured && self.detail_open && !no_details;

        h_flex()
            .gap_1()
            .flex_shrink_0()
            .items_center()
            .when(featured && no_details, |r| {
                r.child(super::store_menus::folder_controls(
                    item.destination.clone(),
                    false,
                ))
            })
            .when(!featured || !no_details, |r| {
                r.child(
                    Button::new(ElementId::Name(format!("focus-web-{}", id.as_str()).into()))
                        .ghost()
                        .small()
                        .icon(if !featured {
                            IconName::ArrowUp
                        } else if show_details {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .when(
                            featured && self.viewport_width.get() > self.disc_rem * 40.,
                            |b| b.label(t("manage.downloads.details")),
                        )
                        .tooltip(if featured {
                            t("manage.downloads.details")
                        } else {
                            t("manage.downloads.feature")
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if featured {
                                this.detail_open = !this.detail_open;
                            } else {
                                this.featured_link = Some(pick_id.clone());
                                this.detail_open = false;
                            }
                            cx.notify();
                        })),
                )
            })
            .when(pausable, |row| {
                row.child(CapsuleBtn {
                    label: featured.then(|| {
                        if paused {
                            t("manage.downloads.web.resume_one")
                        } else {
                            t("manage.downloads.web.pause_one")
                        }
                    }),
                    icon: Some(if paused {
                        IconName::Play
                    } else {
                        IconName::Pause
                    }),
                    tooltip: Some(if paused {
                        t("manage.downloads.web.resume_one")
                    } else {
                        t("manage.downloads.web.pause_one")
                    }),
                    on_click: Some(Box::new(move |_, _, cx| {
                        let id = toggle_id.clone();
                        if paused {
                            backend_op(cx, move |b| b.web.resume_web_download(&id));
                        } else {
                            backend_op(cx, move |b| b.web.pause_web_download(&id));
                        }
                    })),
                    ..CapsuleBtn::new(
                        ElementId::Name(format!("web-toggle-{}", id.as_str()).into()),
                        if featured {
                            CapsuleBtnVariant::Primary
                        } else {
                            CapsuleBtnVariant::Ghost
                        },
                    )
                })
            })
            .when(!extracting, |row| {
                row.child(active_menu(item, pausable, paused))
            })
            .into_any_element()
    }

    pub(super) fn render_active_web_row(
        &self,
        item: &WebDownload,
        ix: usize,
        globally_paused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let radius_lg = cx.theme().radius_lg;
        let id = item.id.clone();
        let key = id.as_str().to_string();
        let paused = is_row_paused(item, globally_paused);
        let featured = self.featured_link.as_ref() == Some(&id);
        let spinning =
            featured && !paused && item.state.is_network_active() && super::disc::can_spin(cx);
        let extra = if featured {
            transfer_details(item)
        } else {
            String::new()
        };
        let show_details = featured && self.detail_open && !extra.is_empty();

        let show_bar = !matches!(item.state, WebDownloadState::Queued) || item.bytes_done > 0;
        let progress_pct = transfer_progress(item);
        let status_right = active_status_right(item, globally_paused);
        let meta = row_meta(item, paused, globally_paused);
        let phase_pill = active_phase_pill(item, paused);
        let (icon_bg, icon_fg) = if item.transport.is_debrid() {
            let tone = match item.state {
                WebDownloadState::CloudResolving => c.info,
                WebDownloadState::CloudCaching => c.warning,
                _ => c.success,
            };
            (
                tone.opacity(0.14),
                legible(tone, &[c.bg, c.secondary], ICON_CONTRAST, cx),
            )
        } else {
            (c.muted_bg, c.muted)
        };

        let title = item.title.clone();

        let mut controls = Some(self.web_controls(item, featured, paused, extra.is_empty(), cx));
        let wide = featured && self.viewport_width.get() >= self.disc_rem * 41.;
        let show_bar = show_bar && (!paused || progress_pct.is_some());
        list_row(ElementId::Name(format!("web-active-{key}").into()), ix, &c)
            .debug_selector(move || format!("web-active-{key}"))
            .py_3p5()
            .when(featured, |d| {
                d.py_5()
                    .gap_5()
                    .rounded(radius_lg)
                    .bg(c.primary.opacity(0.045))
            })
            .child(if featured {
                let resolving = matches!(
                    item.state,
                    WebDownloadState::FetchingMetadata | WebDownloadState::CloudResolving
                );
                div().flex_shrink_0().child(super::disc::Disc {
                    key: format!("link-{}", id.as_str()),
                    label: super::disc::Label::Link {
                        title: item.title.clone(),
                        resolving,
                    },
                    percent: progress_pct,
                    spinning,
                    diameter: if wide { 10. } else { 5. },
                })
            } else {
                div()
                    .size(rems(2.25))
                    .flex_shrink_0()
                    .rounded(radius_lg)
                    .bg(icon_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(web_icon(item)).text_color(icon_fg))
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .when(featured, |col| {
                        col.gap_2().child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .text_xs()
                                .text_color(c.muted)
                                .child(Icon::new(web_icon(item)).small())
                                .child(if paused {
                                    t("manage.downloads.summary.paused")
                                } else if item.state == WebDownloadState::Running {
                                    t("manage.downloads.summary.downloading")
                                } else {
                                    active_status_right(item, globally_paused)
                                }),
                        )
                    })
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .when(featured, |d| d.text_2xl())
                                            .font_semibold()
                                            .truncate()
                                            .child(title),
                                    )
                                    .children(phase_pill),
                            )
                            .when(!featured, |row| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(if paused { c.muted } else { c.fg })
                                        .child(status_right),
                                )
                            }),
                    )
                    .when(wide, |col| {
                        col.child(super::stages::Stages::web(
                            item,
                            paused,
                            c.fg,
                            [c.bg, c.secondary],
                        ))
                    })
                    .when(show_bar, |col| {
                        let bar = irori_ui::motion::TransferBar {
                            id: ElementId::Name(format!("web-progress-{}", id.as_str()).into()),
                            percent: progress_pct,
                            moving: spinning,
                        };
                        col.child(div().w_full().when(paused, |d| d.opacity(0.45)).child(bar))
                    })
                    .child(
                        h_flex()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .when_some(progress_pct.filter(|_| featured && show_bar), |row, pct| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(if paused { c.muted } else { c.fg })
                                        .child(format!("{pct:.0}%")),
                                )
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .text_xs()
                                    .when(featured, |d| d.text_sm())
                                    .text_color(c.muted)
                                    .truncate()
                                    .child(meta),
                            ),
                    )
                    .when(featured, |d| d.children(controls.take()))
                    .when(show_details, |d| {
                        d.child(div().text_xs().text_color(c.muted).child(extra.clone()))
                            .child(super::store_menus::folder_controls(
                                item.destination.clone(),
                                true,
                            ))
                    }),
            )
            .children(controls)
            .into_any_element()
    }
}

fn row_meta(item: &WebDownload, paused: bool, globally_paused: bool) -> String {
    if paused {
        progress_bytes(item)
            .unwrap_or_else(|| t("manage.downloads.web.meta.paused_saved").to_string())
    } else {
        active_meta_line(item, globally_paused)
    }
}

fn transfer_progress(item: &WebDownload) -> Option<f32> {
    match item.state {
        WebDownloadState::FetchingMetadata
        | WebDownloadState::CloudResolving
        | WebDownloadState::Extracting
        | WebDownloadState::Installing => None,
        WebDownloadState::CloudCaching => item.cloud_progress,
        _ => item.progress_percent(),
    }
}

fn transfer_details(item: &WebDownload) -> String {
    let mut parts = Vec::new();
    if !item.kind.is_bittorrent()
        && let Ok(url) = url::Url::parse(&item.source)
        && matches!(url.scheme(), "http" | "https")
        && let Some(host) = url.host_str()
    {
        parts.push(host.to_string());
    }
    if item.kind.is_bittorrent()
        && !item.transport.is_debrid()
        && let Some(count) = item.seeders
    {
        parts.push(
            t_args(
                "manage.downloads.web.seeders",
                &[("count", &count.to_string())],
            )
            .to_string(),
        );
    }
    if item.kind.is_bittorrent()
        && !item.transport.is_debrid()
        && let Some(peers) = item.peers
    {
        let count = peers.to_string();
        parts.push(
            if peers == 1 {
                t_args("manage.downloads.web.peers_one", &[("count", &count)])
            } else {
                t_args("manage.downloads.web.peers_other", &[("count", &count)])
            }
            .to_string(),
        );
    }

    parts.join(" · ")
}

fn active_menu(item: &WebDownload, pausable: bool, paused: bool) -> impl IntoElement + use<> {
    let id = item.id.clone();
    let menu_id = id.clone();
    let selector = format!("web-active-menu-{}", id.as_str());
    let folder = super::store_menus::folder_url(&item.destination);
    let mut description = item.title.clone();
    if item.bytes_done > 0 {
        description.push_str(&format!(
            " · {} {}",
            format_bytes(item.bytes_done),
            t("game.extras.done")
        ));
    }
    description.push_str(&format!("\n{}", t("manage.downloads.removal.body")));
    Button::new(ElementId::Name(
        format!("web-active-menu-{}", id.as_str()).into(),
    ))
    .ghost()
    .small()
    .rounded_full()
    .debug_selector(move || selector.clone())
    .icon(IconName::EllipsisVertical)
    .tooltip(t("manage.downloads.web.more"))
    .dropdown_menu(move |mut menu, _, _| {
        if pausable {
            let toggle = menu_id.clone();
            menu = menu
                .item(
                    PopupMenuItem::new(if paused {
                        t("manage.downloads.web.resume_one")
                    } else {
                        t("manage.downloads.web.pause_one")
                    })
                    .icon(if paused {
                        IconName::Play
                    } else {
                        IconName::Pause
                    })
                    .on_click(move |_, _, cx| {
                        let id = toggle.clone();
                        if paused {
                            backend_op(cx, move |b| b.web.resume_web_download(&id));
                        } else {
                            backend_op(cx, move |b| b.web.pause_web_download(&id));
                        }
                    }),
                )
                .separator();
        }
        if let Some(url) = folder.clone() {
            menu = menu
                .item(super::store_menus::folder_action(url))
                .separator();
        }
        let description = description.clone();
        let keep_id = menu_id.clone();
        let delete_id = menu_id.clone();
        menu.item(
            PopupMenuItem::new(t("manage.downloads.web.cancel_keep"))
                .icon(IconName::Ban)
                .on_click(move |_, _, cx| {
                    let id = keep_id.clone();
                    backend_op(cx, move |b| b.web.cancel_web_download(&id, false));
                }),
        )
        .item(
            irori_ui::style::danger_menu_item(
                t("manage.downloads.web.cancel_delete"),
                IconName::Trash,
                false,
            )
            .on_click(move |_, window, cx| {
                let id = delete_id.clone();
                super::confirm_file_removal(
                    "manage.downloads.web.cancel_delete",
                    description.clone(),
                    move |_, cx| {
                        let id = id.clone();
                        backend_op(cx, move |b| b.web.cancel_web_download(&id, true));
                    },
                    window,
                    cx,
                );
            }),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(state: WebDownloadState) -> WebDownload {
        WebDownload {
            state,
            ..Default::default()
        }
    }

    #[test]
    fn restored_bytes_are_not_new_network_throughput() {
        let mut item = sample(WebDownloadState::Running);
        item.bytes_total = 50000;
        item.bytes_done = 10000;
        item.download_speed = 800;
        item.eta_secs = Some(1);
        assert_eq!(display_eta(&item), Some(50));
        item.kind = WebDownloadKind::Magnet;
        assert_eq!(display_eta(&item), Some(1));
    }

    #[test]
    fn details_do_not_expose_signed_urls_or_credentials() {
        let mut item = sample(WebDownloadState::Paused);
        item.source = "https://person:secret@example.org/private?token=secret".into();
        assert_eq!(transfer_details(&item), "example.org");
        item.source = "magnet:?xt=example".into();
        assert!(transfer_details(&item).is_empty());
    }

    #[test]
    fn queued_and_fetching_rows_render_as_paused_when_queue_globally_paused() {
        crate::i18n::register();

        for state in [
            WebDownloadState::Queued,
            WebDownloadState::FetchingMetadata,
            WebDownloadState::CloudResolving,
            WebDownloadState::CloudCaching,
            WebDownloadState::Running,
            WebDownloadState::Paused,
        ] {
            let item = sample(state);
            assert!(
                is_row_paused(&item, true),
                "{state:?} should be treated as paused when globally paused"
            );
            assert_eq!(
                active_status_right(&item, true),
                t("manage.downloads.summary.paused")
            );
            assert!(
                active_meta_line(&item, true)
                    .starts_with(t("manage.downloads.web.meta.paused_saved").as_ref())
            );
        }

        // Local post-processing continues even when the download queue is globally paused.
        for state in [WebDownloadState::Extracting, WebDownloadState::Installing] {
            let item = sample(state);
            assert!(!is_row_paused(&item, true));
        }

        // Normal unpaused queue renders Queued as waiting, not paused.
        let queued = sample(WebDownloadState::Queued);
        assert!(!is_row_paused(&queued, false));
        assert_eq!(
            active_status_right(&queued, false),
            t("manage.downloads.web.state.queued")
        );
        assert_eq!(
            active_meta_line(&queued, false),
            t("manage.downloads.web.meta.waiting").as_ref()
        );
    }
}
