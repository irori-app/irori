//! Unified Steam Launch Options sync state and top-header controls for Steam
//! games in [`GameSettingsView`].

use std::sync::Arc;

use gpui_kit::{AnyElement, Context, Window};
use irori_core::Runner;
use irori_ui::{backend, models};
pub(super) use irori_ui_dialogs::perf::steam_header::SteamSyncState;
use irori_ui_dialogs::perf::steam_header::{SteamControlData, SteamLoadState};

use super::{GameSection, GameSettingsView};
use crate::steam_launch::SteamLaunchSaved;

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
            self._subscriptions
                .push(cx.observe(&panel, |_, _, cx| cx.notify()));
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

impl GameSettingsView {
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
        if self.id.runner != Runner::Steam || crate::stores::steam(cx).is_none() {
            return None;
        }
        let panel = self.form.read(cx).steam_launch_panel();
        let (draft, managed) = panel
            .map(|p| p.read(cx).command_draft())
            .unwrap_or_default();

        let proton = self.proton.pending_choice();
        let had_proton = proton.is_some();
        let data = SteamControlData::new(&self.id, &self.steam_sync, draft, managed, proton, cx)?;
        let save_launch = data.save_launch();
        let weak_cb = cx.entity().downgrade();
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

        Some(data.render(
            &self.id,
            cx.listener(|this, _, window, cx| this.open_steam_launch_options(window, cx)),
            on_saved,
            cx,
        ))
    }
}
