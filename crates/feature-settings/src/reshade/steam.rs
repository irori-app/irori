//! Steam launch option synchronization for [`ReshadePanel`].

use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, Window};
use irori_reshade::Manifest;
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::steam::{LaunchOptionsState, SteamPort, SteamRunning};

use super::ReshadePanel;
use crate::graphics_mods::spawn_task;

pub(super) struct SteamLine {
    pub(super) store: Arc<dyn SteamPort>,
    pub(super) state: Option<LaunchOptionsState>,
    pub(super) removed: Vec<String>,
    pub(super) follow: bool,
    pub(super) saving: bool,
}

impl SteamLine {
    pub(super) fn new(store: Arc<dyn SteamPort>) -> Self {
        Self {
            store,
            state: None,
            removed: Vec::new(),
            follow: false,
            saving: false,
        }
    }
}

/// The launch line ReShade's install wants, or `None` when Steam already matches.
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
    let next = irori_runtime::steam_launch_options::with_dll_overrides(
        line,
        if on { &ours } else { &[] },
        &unset,
    );
    (next != line.trim()).then(|| (!next.is_empty()).then_some(next))
}

impl ReshadePanel {
    pub(super) fn read_steam_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(steam) = &self.steam else { return };
        let (store, app) = (steam.store.clone(), self.id.app_name.to_string());
        spawn_task(
            window,
            cx,
            async move { store.launch_options(&app).await },
            |this, res, window, cx| {
                let Some(steam) = &mut this.steam else { return };
                match res {
                    Ok(state) => steam.state = Some(state),
                    Err(e) => tracing::info!("Steam's launch options: {e:#}"),
                }
                let follow = std::mem::take(&mut steam.follow);
                let closed = steam.state.as_ref().is_some_and(|s| !s.steam_running);
                if follow && closed && this.steam_change().is_some() {
                    this.write_steam_line(false, window, cx);
                }
                cx.notify();
            },
        );
    }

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
        let (store, app, title) = (
            steam.store.clone(),
            self.id.app_name.to_string(),
            self.title(cx),
        );
        spawn_task(
            window,
            cx,
            async move {
                if close_steam {
                    store.close_steam().await?;
                }
                store.set_launch_options(&app, line).await
            },
            move |this, res, window, cx| {
                if let Some(steam) = &mut this.steam {
                    steam.saving = false;
                    if res.is_ok() {
                        steam.removed.clear();
                    }
                }
                match res {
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
            },
        );
        cx.notify();
    }

    pub(super) fn follow_in_steam(&mut self) {
        if let Some(steam) = &mut self.steam {
            steam.follow = true;
        }
    }
}
