//! Active `Links & torrents` section for [`DownloadsView`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, rems,
};
use irori_core::util::format_bytes;
use irori_services::{WebDownload, WebDownloadKind, WebDownloadState};
use irori_ui::components::SectionTitle;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};

use super::{DownloadsView, list_card};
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

fn active_phase_pill(item: &WebDownload, paused: bool, cx: &App) -> Option<AnyElement> {
    let theme = cx.theme();
    let surface = theme.secondary;
    let bg = theme.background;
    if let Some(provider) = item.transport.debrid_provider() {
        let (label, tone) = match item.state {
            WebDownloadState::CloudResolving if !paused => {
                (t("manage.downloads.web.pill.resolving"), theme.info)
            }
            WebDownloadState::CloudCaching if !paused => {
                (t("manage.downloads.web.pill.caching"), theme.warning)
            }
            _ => (
                SharedString::new_static(provider.display_name()),
                theme.success,
            ),
        };
        let fg = legible(tone, &[bg, surface], TEXT_CONTRAST, cx);
        return Some(
            Tag::custom(tone.opacity(0.14), fg, tone.opacity(0.32))
                .xsmall()
                .rounded_full()
                .flex_shrink_0()
                .whitespace_nowrap()
                .child(label)
                .into_any_element(),
        );
    }
    if item.kind.is_bittorrent() {
        return Some(
            Tag::custom(
                bg,
                theme.muted_foreground,
                irori_ui::surface::hairline_color(cx),
            )
            .xsmall()
            .rounded_full()
            .flex_shrink_0()
            .whitespace_nowrap()
            .child(t("manage.downloads.web.pill.p2p"))
            .into_any_element(),
        );
    }
    None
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
            if let Some(eta) = item.eta_secs.filter(|&s| s > 0) {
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

impl DownloadsView {
    /// Active `Links & torrents` section: only active/queued/fetching/paused/extracting/installing items.
    pub(super) fn render_web_active(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let web = models(cx).downloads.read(cx).web.clone();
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
            .enumerate()
            .map(|(ix, item)| self.render_active_web_row(item, ix, globally_paused, cx))
            .collect();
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

    fn render_active_web_row(
        &self,
        item: &WebDownload,
        ix: usize,
        globally_paused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let border = irori_ui::surface::hairline_color(cx);
        let muted = theme.muted_foreground;
        let hover_bg = theme.muted.opacity(0.35);
        let badge_bg = theme.muted;
        let radius_lg = theme.radius_lg;
        let fg = theme.foreground;
        let id = item.id.clone();
        let key = id.as_str().to_string();
        let paused = is_row_paused(item, globally_paused);
        let pausable = matches!(
            item.state,
            WebDownloadState::Queued
                | WebDownloadState::FetchingMetadata
                | WebDownloadState::CloudResolving
                | WebDownloadState::CloudCaching
                | WebDownloadState::Running
                | WebDownloadState::Paused
        );
        let installing = item.state == WebDownloadState::Installing;
        let show_bar = !matches!(item.state, WebDownloadState::Queued) || item.bytes_done > 0;
        let progress_pct = match item.state {
            WebDownloadState::FetchingMetadata
            | WebDownloadState::CloudResolving
            | WebDownloadState::Extracting
            | WebDownloadState::Installing => None,
            WebDownloadState::CloudCaching => item.cloud_progress,
            _ => item.progress_percent(),
        };
        let status_right = active_status_right(item, globally_paused);
        let meta = active_meta_line(item, globally_paused);
        let phase_pill = active_phase_pill(item, paused, cx);
        let (icon_bg, icon_fg) = if item.transport.is_debrid() {
            let tone = match item.state {
                WebDownloadState::CloudResolving => theme.info,
                WebDownloadState::CloudCaching => theme.warning,
                _ => theme.success,
            };
            let ink = legible(
                tone,
                &[theme.background, theme.secondary],
                ICON_CONTRAST,
                cx,
            );
            (tone.opacity(0.14), ink)
        } else {
            (badge_bg, muted)
        };
        let toggle_id = id.clone();
        let cancel_install_id = id.clone();
        let cancel_install_key = key.clone();
        let menu_id = id.clone();
        let title = item.title.clone();

        h_flex()
            .id(ElementId::Name(format!("web-active-{key}").into()))
            .debug_selector(move || format!("web-active-{key}"))
            .gap_3()
            .px_4()
            .py_3p5()
            .items_center()
            .when(ix > 0, |d| d.border_t_1().border_color(border))
            .hover(move |s| s.bg(hover_bg))
            .child(
                div()
                    .size(rems(2.25))
                    .flex_shrink_0()
                    .rounded(radius_lg)
                    .bg(icon_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(web_icon(item)).small().text_color(icon_fg)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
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
                                    .child(div().text_sm().font_semibold().truncate().child(title))
                                    .children(phase_pill),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(if paused { muted } else { fg })
                                    .child(status_right),
                            ),
                    )
                    .when(show_bar, |col| {
                        let bar = irori_ui::motion::gliding_progress(
                            ElementId::Name(format!("web-progress-{}", id.as_str()).into()),
                            progress_pct,
                        );
                        col.child(div().w_full().when(paused, |d| d.opacity(0.45)).child(bar))
                    })
                    .child(div().text_xs().text_color(muted).truncate().child(meta)),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_shrink_0()
                    .items_center()
                    .when(installing, |row| {
                        let cancel_id = cancel_install_id.clone();
                        let sel_key = cancel_install_key.clone();
                        row.child(
                            Button::new(ElementId::Name(
                                format!("web-cancel-install-{cancel_install_key}").into(),
                            ))
                            .debug_selector(move || format!("web-cancel-install-{sel_key}"))
                            .outline()
                            .small()
                            .rounded_full()
                            .icon(IconName::X)
                            .label(t("manage.downloads.cancel"))
                            .on_click(move |_, _, cx| {
                                let id = cancel_id.clone();
                                backend_op(cx, move |b| b.cancel_web_download(&id, false));
                            }),
                        )
                    })
                    .when(pausable, |row| {
                        row.child(
                            Button::new(ElementId::Name(
                                format!("web-toggle-{}", id.as_str()).into(),
                            ))
                            .ghost()
                            .small()
                            .rounded_full()
                            .icon(if paused {
                                IconName::Play
                            } else {
                                IconName::Pause
                            })
                            .tooltip(if paused {
                                t("manage.downloads.web.resume_one")
                            } else {
                                t("manage.downloads.web.pause_one")
                            })
                            .on_click(move |_, _, cx| {
                                let id = toggle_id.clone();
                                if paused {
                                    backend_op(cx, move |b| b.resume_web_download(&id));
                                } else {
                                    backend_op(cx, move |b| b.pause_web_download(&id));
                                }
                            }),
                        )
                    })
                    .child(
                        Button::new(ElementId::Name(
                            format!("web-active-menu-{}", id.as_str()).into(),
                        ))
                        .ghost()
                        .small()
                        .rounded_full()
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
                                        .on_click(
                                            move |_, _, cx| {
                                                let id = toggle.clone();
                                                if paused {
                                                    backend_op(cx, move |b| {
                                                        b.resume_web_download(&id)
                                                    });
                                                } else {
                                                    backend_op(cx, move |b| {
                                                        b.pause_web_download(&id)
                                                    });
                                                }
                                            },
                                        ),
                                    )
                                    .separator();
                            }
                            let keep_id = menu_id.clone();
                            let delete_id = menu_id.clone();
                            menu.item(
                                PopupMenuItem::new(t("manage.downloads.web.cancel_keep"))
                                    .icon(IconName::X)
                                    .on_click(move |_, _, cx| {
                                        let id = keep_id.clone();
                                        backend_op(cx, move |b| b.cancel_web_download(&id, false));
                                    }),
                            )
                            .item(
                                PopupMenuItem::new(t("manage.downloads.web.cancel_delete"))
                                    .icon(IconName::Trash)
                                    .on_click(move |_, _, cx| {
                                        let id = delete_id.clone();
                                        backend_op(cx, move |b| b.cancel_web_download(&id, true));
                                    }),
                            )
                        }),
                    ),
            )
            .into_any_element()
    }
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
