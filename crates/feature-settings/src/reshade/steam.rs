//! Steam launch option synchronization for [`ReshadePanel`].

use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, Window};
use irori_reshade::Manifest;
use irori_steam::{LaunchOptionsState, SteamRunning, SteamStore};
use irori_ui::i18n::{t, t_args};

use super::ReshadePanel;

pub(super) struct SteamLine {
    pub(super) store: Arc<SteamStore>,
    pub(super) state: Option<LaunchOptionsState>,
    /// The DLLs a ReShade that was removed had Steam load, to take out.
    pub(super) removed: Vec<String>,
    /// Bring the line in step on the next read when Steam is closed.
    pub(super) follow: bool,
    pub(super) saving: bool,
}

/// The launch line ReShade's install wants: its DLLs loaded from the game
/// folder while it is on and complete, nothing about them otherwise (or
/// about those of a ReShade just removed). `None` when the line is right.
pub(super) fn wanted_line(
    current: Option<&str>,
    manifest: Option<&Manifest>,
    removed: &[String],
) -> Option<Option<String>> {
    let line = current.unwrap_or_default();
    let on = manifest.is_some_and(|m| m.enabled && m.complete);
    let ours: Vec<&str> = manifest
        .map(|m| m.overrides.iter().map(String::as_str).collect())
        .unwrap_or_default();
    let unset: Vec<&str> = ours
        .iter()
        .copied()
        .chain(removed.iter().map(String::as_str))
        .collect();
    let set: &[&str] = if on { &ours } else { &[] };
    let next = irori_steam::with_dll_overrides(line, set, &unset);
    (next != line.trim()).then(|| (!next.is_empty()).then_some(next))
}

impl ReshadePanel {
    pub(super) fn read_steam_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(steam) = &self.steam else { return };
        let store = steam.store.clone();
        let app = self.id.app_name.to_string();
        let task = irori_ui::run(cx, async move { store.launch_options(&app).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                let Some(steam) = &mut this.steam else { return };
                match result {
                    Ok(state) => steam.state = Some(state),
                    Err(e) => tracing::info!("Steam's launch options: {e:#}"),
                }
                let follow = std::mem::take(&mut steam.follow);
                let closed = steam.state.as_ref().is_some_and(|s| !s.steam_running);
                if follow && closed && this.steam_change().is_some() {
                    this.write_steam_line(false, window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The line to write into Steam, when it differs from Steam's.
    pub(super) fn steam_change(&self) -> Option<Option<String>> {
        let steam = self.steam.as_ref()?;
        let state = steam.state.as_ref()?;
        let manifest = self.status().and_then(|s| s.manifest.as_ref());
        wanted_line(state.line.as_deref(), manifest, &steam.removed)
    }

    pub(super) fn write_steam_line(
        &mut self,
        close_steam: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(line) = self.steam_change() else {
            return;
        };
        let Some(steam) = &mut self.steam else { return };
        if steam.saving {
            return;
        }
        steam.saving = true;
        let store = steam.store.clone();
        let app = self.id.app_name.to_string();
        let task = irori_ui::run(cx, async move {
            if close_steam {
                store.close_steam().await?;
            }
            store.set_launch_options(&app, line).await
        });
        let title = self.title(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                if let Some(steam) = &mut this.steam {
                    steam.saving = false;
                    if result.is_ok() {
                        steam.removed.clear();
                    }
                }
                match result {
                    Ok(()) => window.push_notification(
                        Notification::success(t_args(
                            "settings.reshade.steam.updated",
                            &[("title", &title)],
                        )),
                        cx,
                    ),
                    Err(e) if e.downcast_ref::<SteamRunning>().is_some() => {}
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.steam_launch.save_failed")),
                        cx,
                    ),
                }
                this.read_steam_line(window, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn follow_in_steam(&mut self) {
        if let Some(steam) = &mut self.steam {
            steam.follow = true;
        }
    }
}
