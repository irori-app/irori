//! Unified Steam Launch Options sync state and top-header controls for Steam
//! games in [`GameSettingsView`].

use std::collections::BTreeSet;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use irori_core::Runner;
use irori_services::steam_launch_compose::{
    SteamGameLaunchExtras, SteamLaunchComposition, SteamLaunchScope, merge_into_steam_line,
};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::steam_launch::SteamLaunchSaved;
use crate::steam_launch_bar::{
    compose_for_ui_with_extras, flush_sidecars, save_to_steam_with_compat, steam_copy_button,
    steam_sync_status_label,
};
use crate::widgets::CAPSULE_RADIUS;

use super::{GameSection, GameSettingsView};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum SteamLoadState {
    #[default]
    Loading,
    Ready(Option<String>),
    Unavailable,
}

#[derive(Debug, Clone, Default)]
pub(super) struct SteamSyncState {
    pub(super) extras: SteamGameLaunchExtras,
    pub(super) load: SteamLoadState,
    /// Tracks active DLL overrides seen during this session so uninstalling
    /// ReShade, OptiScaler, or a mod also strips its DLL from `WINEDLLOVERRIDES`.
    pub(super) seen_dll_overrides: BTreeSet<String>,
}

impl SteamSyncState {
    fn saved_line(&self) -> Option<&str> {
        match &self.load {
            SteamLoadState::Ready(line) => line.as_deref(),
            _ => None,
        }
    }

    fn update_extras(&mut self, mut next: SteamGameLaunchExtras) {
        let active: BTreeSet<String> = next
            .active_dll_overrides
            .iter()
            .map(|d| d.to_ascii_lowercase())
            .collect();
        self.seen_dll_overrides.extend(active.iter().cloned());
        for prev in &self.seen_dll_overrides {
            if !active.contains(prev)
                && !next
                    .inactive_dll_overrides
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(prev))
            {
                next.inactive_dll_overrides.push(prev.clone());
            }
        }
        self.extras = next;
    }
}

pub(super) fn show_steam_note(runner: Runner, section: GameSection, hud_supported: bool) -> bool {
    runner == Runner::Steam
        && !cfg!(target_os = "linux")
        && (section == GameSection::Launch
            || (matches!(
                section,
                GameSection::DisplayPerformance | GameSection::PerformanceHud
            ) && !hud_supported))
}

impl GameSettingsView {
    /// Wire Steam sync subscriptions and initial async loads when viewing a
    /// Steam game. No-op for non-Steam games.
    pub(super) fn init_steam_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.id.runner != Runner::Steam {
            return;
        }
        let settings_model = models(cx).settings.clone();
        self._subscriptions
            .push(cx.observe(&settings_model, |_, _, cx| cx.notify()));
        if let Some(mq) = &self.mods_quick {
            let weak = cx.entity().downgrade();
            let sub = (mq.observe_in)(
                std::rc::Rc::new(move |window, cx| {
                    drop(weak.update(cx, |this, cx| this.refresh_steam_extras(window, cx)));
                }),
                window,
                cx,
            );
            self._subscriptions.push(sub);
        }
        if let Some(panel) = self.form.read(cx).steam_launch_panel() {
            self._subscriptions.push(cx.subscribe(
                &panel,
                |this, _, event: &SteamLaunchSaved, cx| {
                    this.steam_sync.load = SteamLoadState::Ready(event.0.clone());
                    cx.notify();
                },
            ));
        }
        self.refresh_steam_sync(window, cx);
    }

    /// Reload both `localconfig.vdf` and Steam launch extras off the UI thread.
    pub(super) fn refresh_steam_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.id.runner != Runner::Steam {
            return;
        }
        let b = backend(cx);
        let id = self.id.clone();
        let steam = crate::stores::steam(cx);
        let app_id = id.app_name.to_string();
        let task = irori_ui::run(cx, async move {
            let extras = b.load_steam_launch_extras(&id).await;
            let saved = match steam {
                Some(store) => store.launch_options(&app_id).await.ok().map(|s| s.line),
                None => None,
            };
            Ok((extras, saved))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((extras, saved)) = task.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.steam_sync.update_extras(extras);
                this.steam_sync.load = match saved {
                    Some(line) => SteamLoadState::Ready(line),
                    None => SteamLoadState::Unavailable,
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reload async Steam extras (ReShade, OptiScaler, Mod proxy DLLs) after
    /// graphics mod or mod list changes, also notifying `SteamLaunchPanel`.
    pub(super) fn refresh_steam_extras(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.id.runner != Runner::Steam {
            return;
        }
        if let Some(panel) = self.form.read(cx).steam_launch_panel() {
            panel.update(cx, |p, cx| p.reload_extras(window, cx));
        }
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { Ok(b.load_steam_launch_extras(&id).await) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(extras) = task.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.steam_sync.update_extras(extras);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

struct SteamControlData {
    comp: SteamLaunchComposition,
    merged: Option<String>,
    is_ready: bool,
    launch_dirty: bool,
    proton_pending: Option<Option<String>>,
    status_label: SharedString,
    copy_cmd: Option<String>,
}

impl GameSettingsView {
    fn steam_control_data(&self, cx: &Context<Self>) -> Option<SteamControlData> {
        if self.id.runner != Runner::Steam || crate::stores::steam(cx).is_none() {
            return None;
        }
        let scope = SteamLaunchScope::PerGame(self.id.clone());
        let comp = compose_for_ui_with_extras(&scope, &self.steam_sync.extras, cx);
        let saved_norm = self
            .steam_sync
            .saved_line()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let merged = merge_into_steam_line(saved_norm.as_deref(), &comp, &self.steam_sync.extras);
        let is_ready = matches!(self.steam_sync.load, SteamLoadState::Ready(_));
        let launch_dirty = is_ready && merged != saved_norm;
        let proton_pending = self.proton.pending_choice();
        let dirty = launch_dirty || proton_pending.is_some();
        if comp.command.is_none() && !dirty {
            return None;
        }
        let status_label = steam_sync_status_label(
            launch_dirty,
            comp.features.len(),
            merged.is_some(),
            proton_pending.is_some(),
            is_ready && !dirty,
        );
        let copy_cmd = if launch_dirty {
            merged.clone()
        } else {
            saved_norm
        };
        Some(SteamControlData {
            comp,
            merged,
            is_ready,
            launch_dirty,
            proton_pending,
            status_label,
            copy_cmd,
        })
    }

    fn steam_save_btn(&self, data: &SteamControlData, cx: &Context<Self>) -> Option<Button> {
        let save_launch = data.launch_dirty || (!data.is_ready && data.merged.is_some());
        let proton_pending = data.proton_pending.clone();
        if !(save_launch || proton_pending.is_some()) {
            return None;
        }
        let (comp, id_save, target_line) =
            (data.comp.clone(), self.id.clone(), data.merged.clone());
        let weak = cx.entity().downgrade();
        let label = t(
            if !save_launch || target_line.is_some() || proton_pending.is_some() {
                "settings.steam_bar.save_to_steam"
            } else {
                "settings.steam_bar.clear_irori"
            },
        );
        let btn = Button::new("header-steam-save")
            .primary()
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Check)
            .label(label)
            .on_click(move |_, window, cx| {
                if save_launch {
                    flush_sidecars(&comp, &SteamLaunchScope::PerGame(id_save.clone()), cx);
                }
                let weak_cb = weak.clone();
                let had_proton = proton_pending.is_some();
                let on_saved = Arc::new(
                    move |saved: Option<String>, window: &mut Window, cx: &mut gpui_kit::App| {
                        let _ = weak_cb.update(cx, |this, cx| {
                            if save_launch {
                                this.steam_sync.load = SteamLoadState::Ready(saved.clone());
                                if let Some(panel) = this.form.read(cx).steam_launch_panel() {
                                    panel.update(cx, |p, cx| p.sync_saved_line(saved, window, cx));
                                }
                            }
                            if had_proton {
                                this.clear_proton_pending(cx);
                                this.refresh_proton(false, false, window, cx);
                            }
                            cx.notify();
                        });
                    },
                );
                save_to_steam_with_compat(
                    id_save.clone(),
                    save_launch,
                    target_line.clone(),
                    proton_pending.clone(),
                    Some(on_saved),
                    window,
                    cx,
                );
            });
        Some(btn)
    }

    fn open_steam_launch_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open(GameSection::Launch, window, cx);
        if let Some(spec) = crate::registry::find("panel.steamLaunchOptions") {
            self.form
                .update(cx, |f, cx| f.reveal_field(spec, window, cx));
        }
    }

    /// Compact Steam Launch Options status capsule and direct `Save to Steam`
    /// CTA rendered in the top-right header bar of [`GameSettingsView`].
    pub(super) fn render_header_steam_controls(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.section == GameSection::Launch
            && self.query.trim().is_empty()
            && self.proton.pending_choice().is_none()
        {
            return None;
        }
        let data = self.steam_control_data(cx)?;
        let dirty = data.launch_dirty || data.proton_pending.is_some();
        let c = UiColors::of(cx);
        let dot_color = dirty
            .then_some(c.warning)
            .or_else(|| (data.is_ready && !dirty).then_some(c.success));
        let open_tip = t("settings.steam_bar.open_launch_tip");
        let status_pill = h_flex()
            .items_center()
            .gap_1()
            .pl_2p5()
            .pr_1()
            .py_0p5()
            .rounded_full()
            .bg(if dirty {
                c.warning.opacity(0.12)
            } else {
                c.bg.opacity(0.55)
            })
            .border_1()
            .border_color(if dirty {
                c.warning.opacity(0.45)
            } else {
                c.hairline
            })
            .child(
                h_flex()
                    .id("header-steam-open")
                    .items_center()
                    .gap_1p5()
                    .py_0p5()
                    .px_1()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(move |s| s.bg(c.secondary.opacity(0.65)))
                    .tooltip(move |window, cx| {
                        irori_ui::tooltip::plain(open_tip.clone(), window, cx)
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_steam_launch_options(window, cx);
                    }))
                    .child(
                        StoreLogo::Steam
                            .icon()
                            .small()
                            .text_color(if dirty { c.warning } else { c.muted })
                            .flex_shrink_0(),
                    )
                    .when_some(dot_color, |row, color| {
                        row.child(div().size(px(7.)).rounded_full().flex_shrink_0().bg(color))
                    })
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .whitespace_nowrap()
                            .text_color(if dirty { c.fg } else { c.muted })
                            .child(data.status_label.clone()),
                    ),
            )
            .children(data.copy_cmd.clone().map(|cmd| {
                steam_copy_button(
                    "header-steam-copy",
                    cmd,
                    data.comp.clone(),
                    SteamLaunchScope::PerGame(self.id.clone()),
                )
            }));

        Some(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .child(status_pill)
                .children(self.steam_save_btn(&data, cx))
                .into_any_element(),
        )
    }
}
