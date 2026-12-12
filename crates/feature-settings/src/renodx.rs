//! RenoDX HDR mods for one game, in the game's Tools section below ReShade:
//! pick a mod from RenoDX's official list (the game's own preselected when
//! the list names it) or choose a mod file, install it (asking first when
//! the game has anticheat; ReShade's build with add-on support comes with
//! it), turn it on or off, update it when RenoDX rebuilt it, and remove it.

mod render;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, PathPromptOptions, SharedString, Subscription,
    Window,
};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_reshade::{GraphicsMod, Step};
use irori_services::{RenodxChoice, RenodxStatus, supports_reshade};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use crate::form::ChoiceItem;
use crate::graphics_mods::{
    self, GraphicsModsChanged, Report, progress_channel, removed_notification,
};

enum Load {
    Idle,
    Loading,
    Ready(Box<RenodxStatus>),
    Failed(SharedString),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Installing,
    Toggling,
    Removing,
}

fn error_text(e: &anyhow::Error) -> SharedString {
    graphics_mods::error_text(e, GraphicsMod::Renodx)
}

/// The mod preselected in the list: the one picked before when it is still
/// offered, else the best one the list names for the game.
pub(crate) fn preselect(status: &RenodxStatus, picked: Option<&str>) -> Option<String> {
    let catalog = status.catalog.as_ref()?;
    picked
        .filter(|id| catalog.get(id).is_some())
        .map(String::from)
        .or_else(|| status.suggested.first().cloned())
}

/// The help under the not-installed row: what RenoDX is, what installing
/// changes about ReShade, and how the list matched the game.
#[cfg(test)]
pub(crate) fn not_installed_help(status: &RenodxStatus) -> String {
    let mut lines = vec![t("settings.renodx.help").to_string()];
    if status.reshade.as_ref().is_some_and(|m| !m.addon) {
        lines.push(t("settings.renodx.switch_note").to_string());
    }
    match (&status.catalog, &status.catalog_error) {
        (Some(catalog), _) => match status.suggested.first().and_then(|id| catalog.get(id)) {
            Some(m) => {
                lines.push(t_args("settings.renodx.suggested", &[("mod", &m.label())]).to_string())
            }
            None => lines.push(t("settings.renodx.no_match").to_string()),
        },
        (None, Some(error)) => {
            lines.push(t_args("settings.renodx.catalog_failed", &[("error", error)]).to_string())
        }
        (None, None) => {}
    }
    lines.join("\n")
}

/// The RenoDX rows of one game.
pub(crate) struct RenodxPanel {
    id: GameId,
    load: Load,
    busy: Option<Busy>,
    step: Option<Step>,
    percent: Option<f32>,
    cancel: Option<CancellationToken>,
    select: Entity<SelectState<Vec<ChoiceItem>>>,
    /// The mod picked in the list.
    picked: Option<String>,
    /// Cached ReShade overlay shortcut label (`ReShade.ini` `[INPUT] KeyOverlay`).
    overlay_key: SharedString,
    /// Whether the manual mod picker drawer is expanded under a 1-click hero card.
    show_picker: bool,
    #[cfg(test)]
    force_applies: bool,
    _subscriptions: Vec<Subscription>,
}

/// Emitted when the user clicks `Turn on` inside RenoDX's "ReShade is off" bar.
pub(crate) struct EnableReshadeRequested;

impl EventEmitter<GraphicsModsChanged> for RenodxPanel {}
impl EventEmitter<EnableReshadeRequested> for RenodxPanel {}

impl RenodxPanel {
    pub(crate) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let select = cx.new(|cx| {
            SelectState::new(Vec::<ChoiceItem>::new(), None, window, cx).searchable(true)
        });
        let subscription = cx.subscribe_in(
            &select,
            window,
            |this, _, event: &SelectEvent<Vec<ChoiceItem>>, _, cx| {
                let SelectEvent::Confirm(key) = event;
                this.picked = key.as_ref().map(|k| k.to_string());
                cx.notify();
            },
        );
        Self {
            id,
            load: Load::Idle,
            busy: None,
            step: None,
            percent: None,
            cancel: None,
            select,
            picked: None,
            overlay_key: irori_reshade::ReshadeKey::HOME.display_label().into(),
            show_picker: false,
            #[cfg(test)]
            force_applies: false,
            _subscriptions: vec![subscription],
        }
    }

    #[cfg(test)]
    pub(crate) fn set_status_for_test(
        &mut self,
        status: RenodxStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.force_applies = true;
        self.fill_list(&status, window, cx);
        self.load = Load::Ready(Box::new(status));
        cx.notify();
    }

    fn applies(&self, cx: &Context<Self>) -> bool {
        #[cfg(test)]
        if self.force_applies {
            return true;
        }
        backend(cx)
            .game(&self.id)
            .is_some_and(|g| supports_reshade(&g))
    }

    fn title(&self, cx: &Context<Self>) -> String {
        backend(cx)
            .game(&self.id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| self.id.app_name.to_string())
    }

    /// Read the install state the first time the panel is shown.
    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.load, Load::Idle) && self.applies(cx) {
            self.reload(window, cx);
        }
    }

    /// Read the install state again when it was read before: ReShade
    /// changed.
    pub(crate) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.load, Load::Idle) && self.busy.is_none() {
            self.reload(window, cx);
        }
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load = Load::Loading;
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            let status = b.renodx_status(&id).await?;
            let overlay_key: SharedString = status
                .reshade
                .as_ref()
                .or(status.manifest.as_ref())
                .and_then(|m| irori_reshade::reshade_ini::read_config(&m.dir).ok())
                .and_then(|cfg| cfg.overlay_key)
                .unwrap_or(irori_reshade::ReshadeKey::HOME)
                .display_label()
                .into();
            Ok((status, overlay_key))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((status, overlay_key)) => {
                        this.overlay_key = overlay_key;
                        this.fill_list(&status, window, cx);
                        this.load = Load::Ready(Box::new(status));
                    }
                    Err(e) => this.load = Load::Failed(error_text(&e)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn fill_list(&mut self, status: &RenodxStatus, window: &mut Window, cx: &mut Context<Self>) {
        let items: Vec<ChoiceItem> = status
            .catalog
            .iter()
            .flat_map(|c| c.mods.iter())
            .map(|m| ChoiceItem::new(m.id.clone(), m.label()))
            .collect();
        let picked = preselect(status, self.picked.as_deref());
        self.select.update(cx, |s, cx| {
            s.set_items(items, window, cx);
            if let Some(key) = &picked {
                s.set_selected_value(&SharedString::from(key.clone()), window, cx);
            }
        });
        self.picked = picked;
    }

    fn status(&self) -> Option<&RenodxStatus> {
        match &self.load {
            Load::Ready(s) => Some(s),
            _ => None,
        }
    }

    /// Install, after asking when the game has anticheat.
    fn ask_install(&mut self, choice: RenodxChoice, window: &mut Window, cx: &mut Context<Self>) {
        let anticheat = self
            .status()
            .map(|s| s.anticheat.join(", "))
            .unwrap_or_default();
        let installed = self.status().is_some_and(|s| s.manifest.is_some());
        if anticheat.is_empty() || installed {
            self.install(choice, window, cx);
            return;
        }
        let title = self.title(cx);
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            let choice = choice.clone();
            alert
                .title(t_args(
                    "settings.renodx.anticheat.title",
                    &[("title", &title)],
                ))
                .description(t_args(
                    "settings.renodx.anticheat.description",
                    &[("title", &title), ("anticheat", &anticheat)],
                ))
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.renodx.anticheat.confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| this.install(choice.clone(), window, cx))
                        .ok();
                    true
                })
        });
    }

    fn install_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.picked.clone() {
            self.ask_install(RenodxChoice::Mod(id), window, cx);
        }
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.renodx.choose_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(file) = paths.into_iter().next()
            {
                this.update_in(cx, |this, window, cx| {
                    this.ask_install(RenodxChoice::File(file), window, cx)
                })
                .ok();
            }
        })
        .detach();
    }

    fn install(&mut self, choice: RenodxChoice, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy::Installing);
        self.step = None;
        self.percent = None;
        let cancel = CancellationToken::new();
        self.cancel = Some(cancel.clone());
        let (step, progress, mut rx) = progress_channel();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            b.install_renodx(&id, choice, step, progress, cancel).await
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(report) = rx.recv().await {
                let alive = this.update(cx, |this, cx| {
                    match report {
                        Report::Step(s) => {
                            this.step = Some(s);
                            this.percent = None;
                        }
                        Report::Percent(p) => this.percent = p,
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        let title = self.title(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                this.cancel = None;
                this.step = None;
                match result {
                    Ok(_) => window.push_notification(
                        Notification::success(t_args(
                            "settings.renodx.installed_notice",
                            &[("title", &title)],
                        )),
                        cx,
                    ),
                    Err(e) if irori_runtime::is_cancelled(&e) => window
                        .push_notification(Notification::info(t("settings.renodx.cancelled")), cx),
                    Err(e) => window.push_notification(
                        Notification::error(error_text(&e))
                            .title(t("settings.renodx.install_failed")),
                        cx,
                    ),
                }
                this.reload(window, cx);
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn set_enabled(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy::Toggling);
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            b.set_graphics_mod_enabled(&id, GraphicsMod::Renodx, enabled)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                if let Err(e) = result {
                    window.push_notification(
                        Notification::error(error_text(&e)).title(t("settings.renodx.failed")),
                        cx,
                    );
                }
                this.reload(window, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn confirm_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(t_args("settings.renodx.remove.title", &[("title", &title)]))
                .description(t("settings.renodx.remove.description"))
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.renodx.remove.confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| this.remove(window, cx)).ok();
                    true
                })
        });
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy::Removing);
        let b = backend(cx);
        let id = self.id.clone();
        let title = self.title(cx);
        let task = irori_ui::run(cx, async move {
            b.remove_graphics_mod(&id, GraphicsMod::Renodx).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match result {
                    Ok(report) => {
                        let removed =
                            t_args("settings.renodx.removed_notice", &[("title", &title)]);
                        window.push_notification(removed_notification(removed, &report), cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(error_text(&e)).title(t("settings.renodx.failed")),
                        cx,
                    ),
                }
                this.reload(window, cx);
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use irori_reshade::renodx::{Catalog, DOWNLOADS_URL};
    use irori_reshade::{Api, Machine, Manifest};

    use super::*;

    fn catalog() -> Arc<Catalog> {
        let index = serde_json::json!({"games": [{"title": "Hades II", "mods": [
            {"id": "hades2", "title": "Hades II",
             "artifacts": [{"name": "renodx-hades2.addon64", "arch": "x64"}]},
            {"id": "other", "title": "Other",
             "artifacts": [{"name": "renodx-other.addon64", "arch": "x64"}]}
        ]}]});
        let asset = |name: &str| {
            serde_json::json!({
                "name": name,
                "digest": format!("sha256:{}", "a".repeat(64)),
                "updated_at": "2026-11-10T00:00:00Z",
                "browser_download_url": format!("{DOWNLOADS_URL}{name}"),
            })
        };
        let release = serde_json::json!({"assets": [
            asset("renodx-hades2.addon64"),
            asset("renodx-other.addon64"),
        ]});
        Arc::new(
            Catalog::parse(
                index.to_string().as_bytes(),
                release.to_string().as_bytes(),
                DOWNLOADS_URL,
            )
            .unwrap(),
        )
    }

    fn reshade(addon: bool) -> Manifest {
        Manifest {
            kind: GraphicsMod::Reshade,
            version: "6.8.0".into(),
            exe: PathBuf::from("/g/Game.exe"),
            machine: Machine::X64,
            api: Api::Dxgi,
            dll: "dxgi.dll".into(),
            dir: PathBuf::from("/g"),
            enabled: true,
            complete: true,
            overrides: Vec::new(),
            files: Vec::new(),
            created_dirs: Vec::new(),
            addon,
            source: None,
            optiscaler: None,
        }
    }

    #[test]
    fn preselects_the_pick_then_the_games_mod() {
        let mut status = RenodxStatus {
            catalog: Some(catalog()),
            suggested: vec!["hades2".into()],
            ..Default::default()
        };
        assert_eq!(preselect(&status, None).as_deref(), Some("hades2"));
        assert_eq!(preselect(&status, Some("other")).as_deref(), Some("other"));
        assert_eq!(preselect(&status, Some("gone")).as_deref(), Some("hades2"));
        status.suggested.clear();
        assert_eq!(preselect(&status, None), None);
        status.catalog = None;
        assert_eq!(preselect(&status, Some("other")), None);
    }

    #[test]
    fn the_help_says_what_installing_changes() {
        crate::i18n::register();
        let status = RenodxStatus {
            catalog: Some(catalog()),
            suggested: vec!["hades2".into()],
            reshade: Some(reshade(false)),
            ..Default::default()
        };
        let help = not_installed_help(&status);
        assert!(help.contains(&*t("settings.renodx.switch_note")), "{help}");
        assert!(help.contains("Hades II"), "{help}");

        let status = RenodxStatus {
            catalog: Some(catalog()),
            reshade: Some(reshade(true)),
            ..Default::default()
        };
        let help = not_installed_help(&status);
        assert!(!help.contains(&*t("settings.renodx.switch_note")), "{help}");
        assert!(help.contains(&*t("settings.renodx.no_match")), "{help}");
        assert_eq!(help.lines().count(), 2, "{help}");
        assert!(!help.contains("DXVK_HDR"), "{help}");
        assert!(!help.contains("GitHub"), "{help}");

        let status = RenodxStatus {
            catalog_error: Some("offline".into()),
            ..Default::default()
        };
        assert!(not_installed_help(&status).contains("offline"));

        let reshade_help = t("settings.reshade.help");
        assert!(!reshade_help.contains("reshade.me"), "{reshade_help}");
        assert!(!reshade_help.contains("standard shaders"), "{reshade_help}");
    }
}
