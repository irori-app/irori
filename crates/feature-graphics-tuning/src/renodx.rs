//! RenoDX HDR mods for one game: pick from RenoDX's list or choose a file,
//! install, toggle, update, and remove.

use irori_services_media_tuning::MediaTuningServiceExt as _;
mod render;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, SharedString, Subscription, Window,
};
use irori_core::GameId;
use irori_reshade::GraphicsMod;
use irori_services_media_tuning::{RenodxChoice, RenodxStatus};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use irori_ui::settings_widgets::ChoiceItem;

use crate::graphics_mods::{
    self, GraphicsModsChanged, ModBusy, ModLoad, ModState, confirm_panel_action, confirm_spec,
    game_supports_reshade, game_title, notify_install_result, notify_remove_result,
    pick_single_file, spawn_progress_drain, spawn_task,
};

fn error_text(e: &anyhow::Error) -> SharedString {
    graphics_mods::error_text(e, GraphicsMod::Renodx)
}

pub(crate) fn preselect(status: &RenodxStatus, picked: Option<&str>) -> Option<String> {
    let catalog = status.catalog.as_ref()?;
    picked
        .filter(|id| catalog.get(id).is_some())
        .map(String::from)
        .or_else(|| status.suggested.first().cloned())
}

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

pub struct RenodxPanel {
    id: GameId,
    state: ModState<RenodxStatus>,
    select: Entity<SelectState<Vec<ChoiceItem>>>,
    picked: Option<String>,
    overlay_key: SharedString,
    show_picker: bool,
    #[cfg(test)]
    force_applies: bool,
    _subscriptions: Vec<Subscription>,
}

pub(crate) struct EnableReshadeRequested;

impl EventEmitter<GraphicsModsChanged> for RenodxPanel {}
impl EventEmitter<EnableReshadeRequested> for RenodxPanel {}

impl RenodxPanel {
    pub(crate) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let select = cx.new(|cx| {
            SelectState::new(Vec::<ChoiceItem>::new(), None, window, cx).searchable(true)
        });
        let sub = cx.subscribe_in(
            &select,
            window,
            |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, _, cx| {
                let SelectEvent::Confirm(key) = ev;
                this.picked = key.as_ref().map(|k| k.to_string());
                cx.notify();
            },
        );
        Self {
            id,
            state: ModState::default(),
            select,
            picked: None,
            overlay_key: irori_reshade::ReshadeKey::HOME.display_label().into(),
            show_picker: false,
            #[cfg(test)]
            force_applies: false,
            _subscriptions: vec![sub],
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
        self.state.load = ModLoad::Ready(Box::new(status));
        cx.notify();
    }

    fn applies(&self, cx: &Context<Self>) -> bool {
        #[cfg(test)]
        if self.force_applies {
            return true;
        }
        game_supports_reshade(&self.id, cx)
    }

    fn title(&self, cx: &Context<Self>) -> String {
        game_title(&self.id, cx)
    }

    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.state.load, ModLoad::Idle) && self.applies(cx) {
            self.reload(window, cx);
        }
    }

    pub(crate) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.state.load, ModLoad::Idle) && self.state.busy.is_none() {
            self.reload(window, cx);
        }
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.load = ModLoad::Loading;
        let (b, id) = (backend(cx), self.id.clone());
        spawn_task(
            window,
            cx,
            async move {
                let status = b.renodx_status(&id).await?;
                let key: SharedString = status
                    .reshade
                    .as_ref()
                    .or(status.manifest.as_ref())
                    .and_then(|m| irori_reshade::reshade_ini::read_config(&m.dir).ok())
                    .and_then(|cfg| cfg.overlay_key)
                    .unwrap_or(irori_reshade::ReshadeKey::HOME)
                    .display_label()
                    .into();
                Ok((status, key))
            },
            |this, res, w, cx| {
                match res {
                    Ok((status, key)) => {
                        this.overlay_key = key;
                        this.fill_list(&status, w, cx);
                        this.state.load = ModLoad::Ready(Box::new(status));
                    }
                    Err(e) => this.state.load = ModLoad::Failed(error_text(&e)),
                }
                cx.notify();
            },
        );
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

    fn ask_install(&mut self, choice: RenodxChoice, window: &mut Window, cx: &mut Context<Self>) {
        let anticheat = self
            .state
            .status()
            .map(|s| s.anticheat.join(", "))
            .unwrap_or_default();
        if anticheat.is_empty() || self.state.status().is_some_and(|s| s.manifest.is_some()) {
            self.install(choice, window, cx);
            return;
        }
        let title = self.title(cx);
        let spec = confirm_spec(
            "renodx-anticheat",
            IconName::TriangleAlert,
            t_args("settings.renodx.anticheat.title", &[("title", &title)]),
            t_args(
                "settings.renodx.anticheat.description",
                &[("title", &title), ("anticheat", &anticheat)],
            ),
            t("settings.renodx.anticheat.confirm"),
            true,
        );
        confirm_panel_action(spec, window, cx, move |this, w, cx| {
            this.install(choice.clone(), w, cx)
        });
    }

    fn install_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.picked.clone() {
            self.ask_install(RenodxChoice::Mod(id), window, cx);
        }
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        pick_single_file(
            t("settings.renodx.choose_prompt"),
            window,
            cx,
            |this, file, w, cx| {
                this.ask_install(RenodxChoice::File(file), w, cx);
            },
        );
    }

    fn install(&mut self, choice: RenodxChoice, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy.is_some() {
            return;
        }
        let (step, progress, rx, cancel) = self.state.begin_install();
        let (b, id, title) = (backend(cx), self.id.clone(), self.title(cx));
        spawn_progress_drain(rx, window, cx, |this, r| this.state.apply_report(r));
        spawn_task(
            window,
            cx,
            async move { b.install_renodx(&id, choice, step, progress, cancel).await },
            move |this, res, w, cx| {
                this.state.finish();
                notify_install_result(
                    res,
                    t_args("settings.renodx.installed_notice", &[("title", &title)]),
                    t("settings.renodx.cancelled"),
                    t("settings.renodx.install_failed"),
                    GraphicsMod::Renodx,
                    w,
                    cx,
                );
                this.reload(w, cx);
                cx.emit(GraphicsModsChanged);
            },
        );
        cx.notify();
    }

    fn set_enabled(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy.is_some() {
            return;
        }
        self.state.busy = Some(ModBusy::Toggling);
        let (b, id) = (backend(cx), self.id.clone());
        spawn_task(
            window,
            cx,
            async move {
                b.set_graphics_mod_enabled(&id, GraphicsMod::Renodx, enabled)
                    .await
            },
            |this, res, w, cx| {
                this.state.busy = None;
                if let Err(e) = res {
                    w.push_notification(
                        Notification::error(error_text(&e)).title(t("settings.renodx.failed")),
                        cx,
                    );
                }
                this.reload(w, cx);
            },
        );
        cx.notify();
    }

    fn confirm_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        let spec = confirm_spec(
            "renodx-remove",
            IconName::Trash,
            t_args("settings.renodx.remove.title", &[("title", &title)]),
            t("settings.renodx.remove.description"),
            t("settings.renodx.remove.confirm"),
            true,
        );
        confirm_panel_action(spec, window, cx, Self::remove);
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy.is_some() {
            return;
        }
        self.state.busy = Some(ModBusy::Removing);
        let (b, id, title) = (backend(cx), self.id.clone(), self.title(cx));
        spawn_task(
            window,
            cx,
            async move { b.remove_graphics_mod(&id, GraphicsMod::Renodx).await },
            move |this, res, w, cx| {
                this.state.busy = None;
                notify_remove_result(
                    res,
                    t_args("settings.renodx.removed_notice", &[("title", &title)]),
                    t("settings.renodx.failed"),
                    GraphicsMod::Renodx,
                    w,
                    cx,
                );
                this.reload(w, cx);
                cx.emit(GraphicsModsChanged);
            },
        );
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
        irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings."));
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
