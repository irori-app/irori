//! 10-foot Mod Detail popup and in-app Nexus Mods companion window bridge
//! (`irori-sign-in --store`) for Big Picture's Mod Store.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div,
    rems,
};
use irori_core::{GameId, Runner};
use irori_services::mod_store::{ModStoreAction, ModStoreCard, StoreInstallOutcome};
use irori_services::workshop::WorkshopCard;
use irori_ui::components::art_img;
use irori_ui::hooks::{NexusModJob, NexusWindowEvent};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::fade_in;

use super::mod_store::ModCardEntry;
use super::{BigPictureView, Colors};
use crate::gamepad::{self, GamepadInput};
use crate::layout::Metrics;

#[derive(Debug, Clone)]
pub(crate) struct ModDetailState {
    pub entry: ModCardEntry,
    pub action_ix: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModDetailAction {
    Primary,
    OpenPage,
    Back,
}

pub(crate) fn detail_actions(has_page: bool) -> Vec<ModDetailAction> {
    if has_page {
        vec![
            ModDetailAction::Primary,
            ModDetailAction::OpenPage,
            ModDetailAction::Back,
        ]
    } else {
        vec![ModDetailAction::Primary, ModDetailAction::Back]
    }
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
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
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
        ModCardEntry::Workshop(card) => {
            if card.subscribed || card.installed {
                (IconName::Trash, t("bigpicture.mods.unsubscribe"), true)
            } else {
                (IconName::Download, t("bigpicture.action.install"), false)
            }
        }
        ModCardEntry::Store(card) => {
            if card.has_update {
                (IconName::RefreshCw, t("bigpicture.action.update"), false)
            } else if matches!(card.action, ModStoreAction::NexusBrowser { .. }) {
                (
                    IconName::Download,
                    t("bigpicture.mods.download_nexus"),
                    false,
                )
            } else if card.installed_mod_id.is_some() {
                (IconName::Check, t("bigpicture.state.installed"), false)
            } else {
                (IconName::Download, t("bigpicture.action.install"), false)
            }
        }
    }
}

impl BigPictureView {
    pub(super) fn open_mod_detail(&mut self, entry: ModCardEntry, cx: &mut Context<Self>) {
        if let Some(ms) = &mut self.mod_store {
            ms.detail = Some(ModDetailState {
                entry,
                action_ix: 0,
            });
            cx.notify();
        }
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
        let cur = action_ix.min(actions.len().saturating_sub(1));
        match input {
            GamepadInput::Left | GamepadInput::Up => {
                if let Some(d) = self.mod_store.as_mut().and_then(|ms| ms.detail.as_mut()) {
                    d.action_ix = cur.saturating_sub(1);
                }
            }
            GamepadInput::Right | GamepadInput::Down => {
                if let Some(d) = self.mod_store.as_mut().and_then(|ms| ms.detail.as_mut()) {
                    d.action_ix = (cur + 1).min(actions.len().saturating_sub(1));
                }
            }
            GamepadInput::Confirm | GamepadInput::Alt => {
                if let Some(&act) = actions.get(cur) {
                    self.activate_mod_detail_action(act, entry, window, cx);
                }
            }
            GamepadInput::Back | GamepadInput::Menu => {
                if let Some(ms) = &mut self.mod_store {
                    ms.detail = None;
                }
            }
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
            ModDetailAction::Primary => {
                self.install_mod_store_entry(entry, window, cx);
            }
            ModDetailAction::OpenPage => {
                if let Some(url) = entry.page_url().map(str::to_owned) {
                    let game_id = self
                        .mod_store
                        .as_ref()
                        .and_then(|ms| ms.current_game().map(|g| g.id()));
                    let job = match (&entry, game_id.as_ref()) {
                        (ModCardEntry::Store(card), Some(gid)) => nexus_job_from_card(gid, card),
                        _ => None,
                    };
                    self.open_nexus_in_app(url, job, window, cx);
                }
            }
            ModDetailAction::Back => {
                if let Some(ms) = &mut self.mod_store {
                    ms.detail = None;
                }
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
                let _ = weak.update(cx, |this, cx| match evt {
                    NexusWindowEvent::Downloading { name, percent } => {
                        if let Some(ms) = &mut this.mod_store {
                            ms.nexus_download = Some((name, percent));
                        }
                        cx.notify();
                    }
                    NexusWindowEvent::Installed { .. } => {
                        gamepad::set_webview_pointer(None);
                        if let Some(ms) = &mut this.mod_store {
                            ms.nexus_download = None;
                            ms.busy_id = None;
                            ms.detail = None;
                        }
                        this.refresh_mod_store_counts(cx);
                        this.reload_mod_store(cx);
                        cx.notify();
                    }
                    NexusWindowEvent::Closed => {
                        gamepad::set_webview_pointer(None);
                        if let Some(ms) = &mut this.mod_store {
                            ms.nexus_download = None;
                            ms.busy_id = None;
                        }
                        cx.notify();
                    }
                });
            },
        );

        if let Some(sink) =
            irori_ui::hooks::open_nexus_window(url.clone(), job, Some(on_event), window, cx)
        {
            gamepad::set_webview_pointer(Some(sink));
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
        let Some(game_id) = self
            .mod_store
            .as_ref()
            .and_then(|ms| ms.current_game().map(|g| g.id()))
        else {
            return;
        };
        let entry_id = entry.id();
        let entry_name = entry.title().to_string();
        let nexus_job = match &entry {
            ModCardEntry::Store(card) => nexus_job_from_card(&game_id, card),
            ModCardEntry::Workshop(_) => None,
        };
        if let Some(ms) = &mut self.mod_store {
            ms.busy_id = Some(entry_id);
        }
        enum InstallResult {
            Done,
            OpenNexus(String),
            NeedsFomod,
        }
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            match entry {
                ModCardEntry::Workshop(card) => {
                    if game_id.runner != Runner::Steam {
                        return Ok(InstallResult::Done);
                    }
                    if card.subscribed || card.installed {
                        b.workshop_unsubscribe(&game_id, card.id).await?;
                        Ok(InstallResult::Done)
                    } else {
                        b.workshop_subscribe_and_install(&game_id, card.id).await?;
                        Ok(InstallResult::Done)
                    }
                }
                ModCardEntry::Store(card) => {
                    let progress = irori_services::mods::ModProgress::default();
                    let outcome = b.install_store_mod_card(&game_id, &card, progress).await?;
                    match outcome {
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
                if let Some(ms) = &mut this.mod_store {
                    ms.busy_id = None;
                }
                match res {
                    Ok(InstallResult::OpenNexus(url)) => {
                        this.open_nexus_in_app(url, nexus_job, window, cx);
                    }
                    Ok(InstallResult::NeedsFomod) => {
                        window.push_notification(
                            Notification::warning(t("bigpicture.mods.fomod_desktop_only"))
                                .title(entry_name),
                            cx,
                        );
                    }
                    Ok(InstallResult::Done) => {
                        if let Some(ms) = &mut this.mod_store {
                            ms.detail = None;
                        }
                        this.refresh_mod_store_counts(cx);
                        window.push_notification(
                            Notification::success(t_args(
                                "bigpicture.mods.updated",
                                &[("name", entry_name.as_str())],
                            )),
                            cx,
                        );
                        this.reload_mod_store(cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}")).title(entry_name),
                            cx,
                        );
                    }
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
        let is_dark = c.background.l < 0.5;
        let art = entry
            .thumb_url()
            .and_then(|url| art_img(url, 320, false, cx));
        let has_art = art.is_some();
        let (primary_icon, primary_label, primary_danger) = primary_action_label(entry);
        let actions = detail_actions(entry.page_url().is_some());
        let cur = detail.action_ix.min(actions.len().saturating_sub(1));

        let (provider, version, stats, summary, chips) = detail_metadata(entry);
        let summary_text: SharedString = if summary.trim().is_empty() {
            t("bigpicture.mods.no_summary")
        } else {
            SharedString::from(summary)
        };

        let buttons: Vec<AnyElement> = actions
            .into_iter()
            .enumerate()
            .map(|(i, act)| {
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
                let click_entry = entry.clone();
                h_flex()
                    .id(id)
                    .role(Role::Button)
                    .flex_1()
                    .h(rems(2.75))
                    .px_4()
                    .gap_2()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .cursor_pointer()
                    .text_base()
                    .font_semibold()
                    .map(|d| {
                        let accent = if danger { c.danger } else { c.primary };
                        if focused {
                            d.bg(accent.opacity(if is_dark { 0.28 } else { 0.20 }))
                                .border_color(accent.opacity(0.85))
                                .text_color(if danger { c.danger } else { c.foreground })
                        } else {
                            d.bg(c.foreground.opacity(0.06))
                                .border_color(c.border)
                                .text_color(c.foreground.opacity(0.82))
                                .hover(|s| s.bg(c.foreground.opacity(0.12)))
                        }
                    })
                    .child(if busy && act == ModDetailAction::Primary {
                        Spinner::new().into_any_element()
                    } else {
                        Icon::new(icon).small().into_any_element()
                    })
                    .child(div().min_w_0().truncate().child(label))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.activate_mod_detail_action(act, click_entry.clone(), window, cx);
                        this.focus.focus(window, cx);
                    }))
                    .into_any_element()
            })
            .collect();

        let modal = v_flex()
            .id("bp-mod-detail")
            .role(Role::Dialog)
            .aria_label(SharedString::from(entry.title().to_string()))
            .w(rems(48.0))
            .max_w(rems(m.width - 2.0 * m.gutter))
            .max_h(rems((m.height - 5.0).max(22.0)))
            .p_6()
            .gap_4()
            .rounded(rems(1.15))
            .bg(c.popover.opacity(if is_dark { 0.95 } else { 0.97 }))
            .border_1()
            .border_color(c.foreground.opacity(if is_dark { 0.12 } else { 0.14 }))
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .items_start()
                    .child(
                        div()
                            .w(rems(11.5))
                            .h(rems(6.5))
                            .flex_shrink_0()
                            .rounded(c.radius)
                            .overflow_hidden()
                            .border_1()
                            .border_color(c.border)
                            .bg(c.foreground.opacity(0.06))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(art, |d, img| {
                                d.child(
                                    img.size_full()
                                        .rounded(c.radius)
                                        .object_fit(ObjectFit::Cover),
                                )
                            })
                            .when(!has_art, |d| {
                                d.child(
                                    Icon::new(IconName::Layers)
                                        .large()
                                        .text_color(c.muted_foreground),
                                )
                            }),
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
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(c.primary.opacity(0.18))
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(c.foreground)
                                            .child(provider),
                                    )
                                    .when_some(version, |d, v| {
                                        d.child(
                                            div()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(c.foreground.opacity(0.08))
                                                .text_xs()
                                                .child(v),
                                        )
                                    }),
                            )
                            .when(!stats.is_empty(), |d| {
                                d.child(div().text_sm().text_color(c.muted_foreground).child(stats))
                            }),
                    ),
            )
            .child(
                v_flex()
                    .id("bp-mod-detail-summary")
                    .flex_1()
                    .min_h(rems(5.0))
                    .max_h(rems(13.0))
                    .overflow_y_scroll()
                    .p_3p5()
                    .gap_2p5()
                    .rounded(c.radius)
                    .bg(c.foreground.opacity(if is_dark { 0.04 } else { 0.03 }))
                    .border_1()
                    .border_color(c.border.opacity(0.7))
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
                                .children(chips.into_iter().map(|tag| {
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(c.foreground.opacity(0.08))
                                        .text_xs()
                                        .text_color(c.muted_foreground)
                                        .child(tag)
                                })),
                        )
                    }),
            )
            .child(h_flex().w_full().gap_2p5().items_center().children(buttons));

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-mod-detail-in", modal))
            .into_any_element()
    }
}

fn detail_metadata(
    entry: &ModCardEntry,
) -> (&'static str, Option<String>, String, String, Vec<String>) {
    match entry {
        ModCardEntry::Store(card) => store_card_metadata(card),
        ModCardEntry::Workshop(card) => workshop_card_metadata(card),
    }
}

fn store_card_metadata(
    card: &ModStoreCard,
) -> (&'static str, Option<String>, String, String, Vec<String>) {
    let provider = match card.provider {
        irori_services::mod_store::StoreModProviderKind::Thunderstore => "Thunderstore",
        irori_services::mod_store::StoreModProviderKind::GameBanana => "GameBanana",
        irori_services::mod_store::StoreModProviderKind::Nexus => "Nexus",
        irori_services::mod_store::StoreModProviderKind::SteamWorkshop => "Workshop",
        irori_services::mod_store::StoreModProviderKind::All => "Mods",
    };
    let mut parts = Vec::new();
    if card.downloads > 0 {
        parts.push(format!("↓ {}", format_count(card.downloads)));
    }
    if card.likes > 0 {
        parts.push(format!("★ {}", format_count(card.likes)));
    }
    if let Some(updated) = card.updated_at.as_deref().filter(|s| !s.is_empty()) {
        let short = updated.split('T').next().unwrap_or(updated);
        parts.push(short.to_string());
    }
    let version = card.version.as_ref().map(|v| {
        if v.starts_with('v') || v.starts_with('V') {
            v.clone()
        } else {
            format!("v{v}")
        }
    });
    let chips: Vec<String> = card.dependencies.iter().take(6).cloned().collect();
    (
        provider,
        version,
        parts.join(" · "),
        card.summary.clone(),
        chips,
    )
}

fn workshop_card_metadata(
    card: &WorkshopCard,
) -> (&'static str, Option<String>, String, String, Vec<String>) {
    let mut parts = Vec::new();
    if card.subscriptions > 0 {
        parts.push(format!("↓ {}", format_count(u64::from(card.subscriptions))));
    }
    if card.votes_up > 0 {
        parts.push(format!("★ {}", format_count(u64::from(card.votes_up))));
    }
    if card.file_size > 0 {
        parts.push(format_bytes(card.file_size));
    }
    let chips: Vec<String> = card.tags.iter().take(6).cloned().collect();
    (
        "Workshop",
        None,
        parts.join(" · "),
        card.summary.clone(),
        chips,
    )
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
