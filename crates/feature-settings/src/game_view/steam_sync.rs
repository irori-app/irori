//! Unified Steam Launch Options sync state and top-header controls for Steam
//! games in [`GameSettingsView`].

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::steam_launch::SteamLaunchSaved;
use crate::steam_launch_bar::{compose_for_ui_with_extras, save_to_steam_with_compat};
use crate::widgets::CAPSULE_RADIUS;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{AnyElement, Context, IntoElement, Window};
use irori_core::Runner;
use irori_services::steam_launch_compose::{
    SteamGameLaunchExtras, SteamLaunchScope, SteamProposal, propose_steam_line,
};
use irori_settings_schema::steam_sync::{LaunchOptionsState, SteamEdit};
use irori_ui::i18n::t;
use irori_ui::{backend, models};
use irori_ui_dialogs::perf::steam_launch_bar::{OnSteamSave, SaveStatus};

use super::{GameSection, GameSettingsView};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum SteamLoadState {
    #[default]
    Loading,
    Ready(LaunchOptionsState),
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
        if self.official_proton(cx) {
            self.refresh_proton(window, cx);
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
                Some(store) => store.launch_options(&app_id).await.ok(),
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

impl GameSettingsView {
    fn open_steam_launch_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open(GameSection::Launch, window, cx);
        if let Some(spec) = crate::registry::find("panel.steamLaunchOptions") {
            self.form
                .update(cx, |f, cx| f.reveal_field(spec, window, cx));
        }
    }

    pub(super) fn render_header_steam_controls(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if self.id.runner != Runner::Steam || crate::stores::steam(cx).is_none() {
            return None;
        }
        let direct = self.steam_aurelia_launch(cx);
        let compat = (!direct).then(|| self.proton.pending_choice()).flatten();
        let SteamLoadState::Ready(state) = &self.steam_sync.load else {
            return (matches!(self.steam_sync.load, SteamLoadState::Unavailable)
                && compat.is_some())
            .then(|| {
                Button::new("header-steam-retry")
                    .small()
                    .label(t("settings.common.retry"))
                    .on_click(cx.listener(|this, _, w, cx| this.refresh_steam_sync(w, cx)))
                    .into_any_element()
            });
        };
        let comp = compose_for_ui_with_extras(
            &SteamLaunchScope::PerGame(self.id.clone()),
            &self.steam_sync.extras,
            cx,
        );
        let proposal = if direct {
            SteamProposal::Current
        } else {
            propose_steam_line(state, &comp, &self.steam_sync.extras)
        };
        let launch = match proposal {
            SteamProposal::Current if compat.is_none() => return None,
            SteamProposal::Current => None,
            SteamProposal::Review(_) => {
                return Some(
                    Button::new("header-steam-open")
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.setup.review"))
                        .tooltip(t("settings.steam_bar.open_launch_tip"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_steam_launch_options(window, cx)
                        }))
                        .into_any_element(),
                );
            }
            SteamProposal::Apply(line) => Some(line),
        };
        let tip = irori_ui_dialogs::perf::steam_launch_bar::steam_sync_status_label(
            launch.is_some(),
            comp.features.len(),
            launch.as_ref().is_some_and(Option::is_some),
            compat.is_some(),
            false,
        );
        let comp = launch.is_some().then_some(comp);
        let edit = SteamEdit {
            expected: state.clone(),
            launch,
            managed: true,
            compat,
        };
        let weak = cx.entity().downgrade();
        let id = self.id.clone();
        Some(
            Button::new("header-steam-save")
                .primary()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Check)
                .tooltip(tip)
                .label(t("settings.steam_bar.save_to_steam"))
                .on_click(move |_, w, cx| {
                    let weak = weak.clone();
                    let had_proton = edit.compat.is_some();
                    let on_saved: OnSteamSave = Arc::new(move |status, saved, w, cx| {
                        drop(weak.update(cx, |this, cx| {
                            this.steam_sync.load = SteamLoadState::Ready(saved.clone());
                            if let Some(panel) = this.form.read(cx).steam_launch_panel() {
                                panel.update(cx, |p, cx| p.sync_saved_line(status, saved, w, cx));
                            }
                            if status == SaveStatus::SourceChanged {
                                this.open_steam_launch_options(w, cx);
                            } else if had_proton {
                                this.clear_proton_pending(cx);
                                this.refresh_proton(w, cx);
                            }
                            cx.notify();
                        }));
                    });
                    save_to_steam_with_compat(
                        id.clone(),
                        edit.clone(),
                        comp.clone(),
                        Some(on_saved),
                        w,
                        cx,
                    );
                })
                .into_any_element(),
        )
    }
}
