//! 10-foot Mod Detail popup and in-app Nexus Mods companion window bridge
//! (`irori-sign-in --store`) for Big Picture's Mod Store.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::{GameId, Runner};
use irori_services_mods::{
    ModsServiceExt as _,
    mod_store::{ModStoreAction, ModStoreCard, StoreInstallOutcome},
};
use irori_ui::components::art_img;
use irori_ui::hooks::{NexusModJob, NexusWindowEvent};
use irori_ui::i18n::{t, t_args};

use crate::BpStoreView;
use crate::mod_store::{ModCardEntry, format_version, push_stat_counts};
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::gamepad_ext;
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::row_helpers::{
    bp_art_box, bp_centered_overlay, bp_chip, bp_h_box, bp_modal_shell, bp_muted, bp_tint, bp_v_box,
};
use irori_ui_bigpicture::tab_rail::{bp_modal_surface, bp_neutral_pill};

#[derive(Debug, Clone)]
pub struct ModDetailState {
    pub entry: ModCardEntry,
    pub action_ix: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModDetailAction {
    Primary,
    OpenPage,
    Back,
}

pub fn detail_actions(has_page: bool) -> Vec<ModDetailAction> {
    let mut out = vec![ModDetailAction::Primary];
    if has_page {
        out.push(ModDetailAction::OpenPage);
    }
    out.push(ModDetailAction::Back);
    out
}

pub(crate) fn format_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    const UNITS: [(f64, &str, usize); 3] = [
        (1024.0 * 1024.0 * 1024.0, "GB", 1),
        (1024.0 * 1024.0, "MB", 1),
        (1024.0, "KB", 0),
    ];
    let b = bytes as f64;
    for (div, unit, prec) in UNITS {
        if b >= div {
            return format!("{:.*} {unit}", prec, b / div);
        }
    }
    format!("{bytes} B")
}

fn nexus_job_from_card(game_id: &GameId, card: &ModStoreCard) -> Option<NexusModJob> {
    let ModStoreAction::NexusBrowser { domain, mod_id, .. } = &card.action else {
        return None;
    };
    Some(NexusModJob {
        game_id: game_id.clone(),
        domain: domain.clone(),
        mod_id: *mod_id,
        mod_name: card.name.clone(),
        version: card.version.clone(),
        author: Some(card.author.clone()).filter(|s| !s.trim().is_empty()),
        summary: Some(card.summary.clone()).filter(|s| !s.trim().is_empty()),
    })
}

fn primary_action_label(entry: &ModCardEntry) -> (IconName, SharedString, bool) {
    match entry {
        ModCardEntry::Workshop(card) if card.subscribed || card.installed => {
            (IconName::Trash, t("bigpicture.mods.unsubscribe"), true)
        }
        ModCardEntry::Workshop(_) => (IconName::Download, t("bigpicture.action.install"), false),
        ModCardEntry::Store(card) if card.has_update => {
            (IconName::RefreshCw, t("bigpicture.action.update"), false)
        }
        ModCardEntry::Store(card) if matches!(card.action, ModStoreAction::NexusBrowser { .. }) => {
            (
                IconName::Download,
                t("bigpicture.mods.download_nexus"),
                false,
            )
        }
        ModCardEntry::Store(card) if card.installed_mod_id.is_some() => {
            (IconName::Check, t("bigpicture.state.installed"), false)
        }
        ModCardEntry::Store(_) => (IconName::Download, t("bigpicture.action.install"), false),
    }
}

fn detail_metadata(
    entry: &ModCardEntry,
) -> (&'static str, Option<String>, String, String, Vec<String>) {
    let mut parts = Vec::new();
    let (downloads, likes, extra, version, summary, chips) = match entry {
        ModCardEntry::Store(card) => {
            let updated = card
                .updated_at
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|s| s.split('T').next().unwrap_or(s).to_string());
            let version = card.version.as_deref().map(format_version);
            (
                card.downloads,
                card.likes,
                updated,
                version,
                card.summary.clone(),
                card.dependencies.iter().take(6).cloned().collect(),
            )
        }
        ModCardEntry::Workshop(card) => (
            u64::from(card.subscriptions),
            u64::from(card.votes_up),
            (card.file_size > 0).then(|| format_bytes(card.file_size)),
            None,
            card.summary.clone(),
            card.tags.iter().take(6).cloned().collect(),
        ),
    };
    push_stat_counts(&mut parts, downloads, likes);
    if let Some(ex) = extra {
        parts.push(ex);
    }
    (
        entry.provider_label(),
        version,
        parts.join(" · "),
        summary,
        chips,
    )
}

impl BpStoreView {
    pub(super) fn open_mod_detail(&mut self, entry: ModCardEntry, cx: &mut Context<Self>) {
        self.with_mod_store(|ms| {
            ms.detail = Some(ModDetailState {
                entry,
                action_ix: 0,
            })
        });
        cx.notify();
    }

    pub(super) fn mod_detail_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((entry, action_ix)) = self
            .mod_store
            .as_ref()
            .and_then(|ms| ms.detail.as_ref().map(|d| (d.entry.clone(), d.action_ix)))
        else {
            return false;
        };
        let actions = detail_actions(entry.page_url().is_some());
        let last = actions.len().saturating_sub(1);
        let cur = action_ix.min(last);
        match input {
            GamepadInput::Left | GamepadInput::Up | GamepadInput::Right | GamepadInput::Down => {
                if let Some(d) = self.mod_store.as_mut().and_then(|ms| ms.detail.as_mut()) {
                    d.action_ix = if matches!(input, GamepadInput::Left | GamepadInput::Up) {
                        cur.saturating_sub(1)
                    } else {
                        (cur + 1).min(last)
                    };
                }
            }
            GamepadInput::Confirm | GamepadInput::Alt => {
                if let Some(&act) = actions.get(cur) {
                    self.activate_mod_detail_action(act, entry, window, cx);
                }
            }
            GamepadInput::Back | GamepadInput::Menu => self.with_mod_store(|ms| ms.detail = None),
            _ => {}
        }
        cx.notify();
        true
    }

    pub(super) fn activate_mod_detail_action(
        &mut self,
        action: ModDetailAction,
        entry: ModCardEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ModDetailAction::Primary => self.install_mod_store_entry(entry, window, cx),
            ModDetailAction::OpenPage => {
                if let Some(url) = entry.page_url().map(str::to_owned) {
                    let game_id = self.current_mod_game_id();
                    let job = match (&entry, game_id.as_ref()) {
                        (ModCardEntry::Store(card), Some(gid)) => nexus_job_from_card(gid, card),
                        _ => None,
                    };
                    self.open_nexus_in_app(url, job, window, cx);
                }
            }
            ModDetailAction::Back => {
                self.with_mod_store(|ms| ms.detail = None);
                cx.notify();
            }
        }
    }

    pub(super) fn open_nexus_in_app(
        &mut self,
        url: String,
        job: Option<NexusModJob>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.entity().downgrade();
        let on_event = Arc::new(
            move |evt: NexusWindowEvent, _w: &mut Window, cx: &mut gpui_kit::App| {
                let _ = weak.update(cx, |this, cx| {
                    match evt {
                        NexusWindowEvent::Downloading { name, percent } => {
                            this.with_mod_store(|ms| ms.nexus_download = Some((name, percent)));
                        }
                        NexusWindowEvent::Installed { .. } | NexusWindowEvent::Closed => {
                            let installed = matches!(evt, NexusWindowEvent::Installed { .. });
                            gamepad_ext::set_webview_pointer(None);
                            this.with_mod_store(|ms| {
                                ms.nexus_download = None;
                                ms.busy_id = None;
                                if installed {
                                    ms.detail = None;
                                }
                            });
                            if installed {
                                this.refresh_mod_store_counts(cx);
                                this.reload_mod_store(cx);
                            }
                        }
                    }
                    cx.notify();
                });
            },
        );
        if let Some(sink) =
            irori_ui::hooks::open_nexus_window(url.clone(), job, Some(on_event), window, cx)
        {
            gamepad_ext::set_webview_pointer(Some(sink));
        } else {
            cx.open_url(&url);
        }
    }

    pub(super) fn install_mod_store_entry(
        &mut self,
        entry: ModCardEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game_id) = self.current_mod_game_id() else {
            return;
        };
        let entry_id = entry.id();
        let entry_name = entry.title().to_string();
        let nexus_job = match &entry {
            ModCardEntry::Store(card) => nexus_job_from_card(&game_id, card),
            ModCardEntry::Workshop(_) => None,
        };
        self.with_mod_store(|ms| ms.busy_id = Some(entry_id));
        enum InstallResult {
            Done,
            OpenNexus(String),
            NeedsFomod,
        }
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            match entry {
                ModCardEntry::Workshop(card) => {
                    if game_id.runner == Runner::Steam {
                        if card.subscribed || card.installed {
                            b.workshop_unsubscribe(&game_id, card.id).await?;
                        } else {
                            b.workshop_subscribe_and_install(&game_id, card.id).await?;
                        }
                    }
                    Ok(InstallResult::Done)
                }
                ModCardEntry::Store(card) => {
                    let progress = irori_services_mods::mods::ModProgress::default();
                    match b.install_store_mod_card(&game_id, &card, progress).await? {
                        StoreInstallOutcome::WaitingForNxm { url, .. } => {
                            Ok(InstallResult::OpenNexus(url))
                        }
                        StoreInstallOutcome::NeedsFomod(prompt) => {
                            b.cancel_fomod(prompt.token);
                            Ok(InstallResult::NeedsFomod)
                        }
                        StoreInstallOutcome::Installed { .. } => Ok(InstallResult::Done),
                    }
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.with_mod_store(|ms| ms.busy_id = None);
                let notif = match res {
                    Ok(InstallResult::OpenNexus(url)) => {
                        this.open_nexus_in_app(url, nexus_job, window, cx);
                        None
                    }
                    Ok(InstallResult::NeedsFomod) => Some(
                        Notification::warning(t("bigpicture.mods.fomod_desktop_only"))
                            .title(entry_name),
                    ),
                    Ok(InstallResult::Done) => {
                        this.with_mod_store(|ms| ms.detail = None);
                        this.refresh_mod_store_counts(cx);
                        this.reload_mod_store(cx);
                        Some(Notification::success(t_args(
                            "bigpicture.mods.updated",
                            &[("name", entry_name.as_str())],
                        )))
                    }
                    Err(e) => Some(Notification::error(format!("{e:#}")).title(entry_name)),
                };
                if let Some(n) = notif {
                    window.push_notification(n, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_mod_detail(
        &self,
        detail: &ModDetailState,
        busy: bool,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entry = &detail.entry;
        let art = entry
            .thumb_url()
            .and_then(|url| art_img(url, 320, false, cx));
        let (primary_icon, primary_label, primary_danger) = primary_action_label(entry);
        let actions = detail_actions(entry.page_url().is_some());
        let cur = detail.action_ix.min(actions.len().saturating_sub(1));
        let (provider, version, stats, summary, chips) = detail_metadata(entry);
        let summary_text = if summary.trim().is_empty() {
            t("bigpicture.mods.no_summary")
        } else {
            SharedString::from(summary)
        };

        let buttons = actions.into_iter().enumerate().map(|(i, act)| {
            let focused = i == cur;
            let (id, icon, label, danger) = match act {
                ModDetailAction::Primary => (
                    "bp-mod-detail-primary",
                    primary_icon,
                    primary_label.clone(),
                    primary_danger,
                ),
                ModDetailAction::OpenPage => (
                    "bp-mod-detail-page",
                    IconName::ExternalLink,
                    t("bigpicture.mods.open_page"),
                    false,
                ),
                ModDetailAction::Back => (
                    "bp-mod-detail-back",
                    IconName::ArrowLeft,
                    t("bigpicture.hint.back"),
                    false,
                ),
            };
            let accent = if danger { c.danger } else { c.primary };
            let (bg, border, fg) = if focused {
                (
                    bp_tint(accent, c, 0.28, 0.20),
                    accent.opacity(0.85),
                    if danger { c.danger } else { c.foreground },
                )
            } else {
                (
                    c.foreground.opacity(0.06),
                    c.border,
                    c.foreground.opacity(0.82),
                )
            };
            let click_entry = entry.clone();
            bp_h_box(999.0, bg, border)
                .id(id)
                .role(Role::Button)
                .flex_1()
                .h(rems(2.75))
                .px_4()
                .gap_2()
                .justify_center()
                .text_color(fg)
                .when(!focused, |d| d.hover(|s| s.bg(c.foreground.opacity(0.12))))
                .cursor_pointer()
                .text_base()
                .font_semibold()
                .child(if busy && act == ModDetailAction::Primary {
                    Spinner::new().into_any_element()
                } else {
                    Icon::new(icon).small().into_any_element()
                })
                .child(div().min_w_0().truncate().child(label))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.activate_mod_detail_action(act, click_entry.clone(), window, cx);
                    this.refocus(window, cx);
                }))
        });

        let modal = bp_modal_shell(
            "bp-mod-detail",
            Role::Dialog,
            SharedString::from(entry.title().to_string()),
            48.0,
            m,
            bp_modal_surface(c, 0.95, 0.97, cx),
            c,
        )
        .max_h(rems((m.height - 5.0).max(22.0)))
        .child(
            h_flex()
                .w_full()
                .gap_4()
                .items_start()
                .child(
                    bp_art_box(
                        art,
                        IconName::Layers,
                        c.muted_foreground,
                        c.foreground.opacity(0.06),
                        c.radius,
                    )
                    .w(rems(11.5))
                    .h(rems(6.5))
                    .border_1()
                    .border_color(c.border),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1p5()
                        .child(
                            div()
                                .text_2xl()
                                .font_bold()
                                .text_color(c.foreground)
                                .child(entry.title().to_string()),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .flex_wrap()
                                .text_sm()
                                .text_color(c.muted_foreground)
                                .child(entry.author().to_string())
                                .child(bp_chip(
                                    SharedString::new_static(provider),
                                    c.primary.opacity(0.18),
                                    c.foreground,
                                ))
                                .when_some(version, |d, v| {
                                    d.child(bp_neutral_pill(SharedString::from(v), c))
                                }),
                        )
                        .when(!stats.is_empty(), |d| d.child(bp_muted(stats.into(), c))),
                ),
        )
        .child(
            bp_v_box(
                0.0,
                bp_tint(c.foreground, c, 0.04, 0.03),
                c.border.opacity(0.7),
            )
            .id("bp-mod-detail-summary")
            .flex_1()
            .min_h(rems(5.0))
            .max_h(rems(13.0))
            .overflow_y_scroll()
            .p_3p5()
            .gap_2p5()
            .rounded(c.radius)
            .child(
                div()
                    .text_base()
                    .text_color(c.foreground.opacity(0.88))
                    .child(summary_text),
            )
            .when(!chips.is_empty(), |d| {
                d.child(
                    h_flex()
                        .gap_1p5()
                        .flex_wrap()
                        .children(chips.into_iter().map(|tag| bp_neutral_pill(tag.into(), c))),
                )
            }),
        )
        .child(h_flex().w_full().gap_2p5().items_center().children(buttons));

        bp_centered_overlay("bp-mod-detail-in", modal.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_helpers_compress_large_counts_and_sizes() {
        assert_eq!(format_count(420), "420");
        assert_eq!(format_count(12_450), "12.4k");
        assert_eq!(format_count(1_500_000), "1.5M");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(15 * 1024 * 1024), "15.0 MB");
    }

    #[test]
    fn detail_actions_include_open_page_only_when_url_present() {
        assert_eq!(
            detail_actions(true),
            vec![
                ModDetailAction::Primary,
                ModDetailAction::OpenPage,
                ModDetailAction::Back,
            ]
        );
        assert_eq!(
            detail_actions(false),
            vec![ModDetailAction::Primary, ModDetailAction::Back]
        );
    }
}
