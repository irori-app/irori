//! RenoDX HDR mods for one game: pick from RenoDX's list or choose a file,
//! install, toggle, update, and remove.

use irori_services_media_tuning::MediaTuningServiceExt as _;
mod prompts;
mod render;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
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
    self, GraphicsModsChanged, ModBusy, ModLoad, ModState, game_supports_reshade, game_title,
    notify_install_result, notify_remove_result, spawn_progress_drain, spawn_task,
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
        (None, Some(_)) => lines.push(t("settings.renodx.catalog_failed").to_string()),
        (None, None) => {}
    }
    lines.join("\n")
}

fn addon_active(status: &RenodxStatus) -> bool {
    status
        .manifest
        .as_ref()
        .is_some_and(|m| m.enabled && m.complete)
        && status
            .reshade
            .as_ref()
            .is_some_and(|m| m.enabled && m.complete && m.addon)
}

pub struct RenodxPanel {
    id: GameId,
    state: ModState<RenodxStatus>,
    select: Entity<SelectState<SearchableVec<ChoiceItem>>>,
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
            SelectState::new(SearchableVec::new(Vec::new()), None, window, cx).searchable(true)
        });
        let sub = cx.subscribe_in(
            &select,
            window,
            |this, _, ev: &SelectEvent<SearchableVec<ChoiceItem>>, _, cx| {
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

    pub(crate) fn is_installed(&self) -> bool {
        self.state.status().is_some_and(|s| s.manifest.is_some())
    }

    pub(crate) fn is_active(&self) -> bool {
        self.state.status().is_some_and(addon_active)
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
            s.set_items(SearchableVec::new(items), window, cx);
            if let Some(key) = &picked {
                s.set_selected_value(&SharedString::from(key.clone()), window, cx);
            }
        });
        self.picked = picked;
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
                cx.emit(GraphicsModsChanged);
            },
        );
        cx.notify();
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
            {"id": "unrealengine", "title": "Unreal Engine",
             "artifacts": [{"name": "renodx-unrealengine.addon64", "arch": "x64"}]}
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
            asset("renodx-unrealengine.addon64"),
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
            backups: Vec::new(),
        }
    }

    #[test]
    fn an_enabled_mod_needs_an_active_addon_loader() {
        let mut addon = reshade(false);
        addon.kind = GraphicsMod::Renodx;
        let mut status = RenodxStatus {
            manifest: Some(addon),
            ..Default::default()
        };
        assert!(!addon_active(&status));
        for (enabled, complete, addon, active) in [
            (true, true, true, true),
            (false, true, true, false),
            (true, false, true, false),
            (true, true, false, false),
        ] {
            let mut loader = reshade(addon);
            loader.enabled = enabled;
            loader.complete = complete;
            status.reshade = Some(loader);
            assert_eq!(addon_active(&status), active);
        }
    }

    #[gpui_kit::test]
    fn searching_the_mod_picker_confirms_the_matching_mod(cx: &mut gpui_kit::TestAppContext) {
        check_search(cx, None);
    }

    #[gpui_kit::test]
    fn searching_other_mod_overrides_the_suggestion(cx: &mut gpui_kit::TestAppContext) {
        check_search(cx, Some("hades2"));
    }

    fn check_search(cx: &mut gpui_kit::TestAppContext, suggestion: Option<&'static str>) {
        let _guard = crate::lock_test_settings();
        let (handle, panel, _, _root) = crate::ui_tests::open_at_with_win_game(
            1024.,
            760.,
            "renodx-search",
            cx,
            move |id, window, cx| {
                let mut panel = RenodxPanel::new(id, window, cx);
                panel.set_status_for_test(
                    RenodxStatus {
                        catalog: Some(catalog()),
                        suggested: suggestion.into_iter().map(str::to_owned).collect(),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
                panel
            },
        );
        let mut view = gpui_kit::VisualTestContext::from_window(handle, cx);
        view.run_until_parked();
        view.read(|cx| assert_eq!(panel.read(cx).picked.as_deref(), suggestion));
        if suggestion.is_some() {
            assert!(view.debug_bounds("renodx-select-wrap").is_none());
            let other = view.debug_bounds("renodx-toggle-picker").unwrap();
            view.simulate_click(other.center(), Default::default());
            view.run_until_parked();
        }
        let picker = view.debug_bounds("renodx-select-wrap").unwrap();
        view.simulate_click(picker.center(), Default::default());
        view.simulate_input("Un");
        view.run_until_parked();
        view.simulate_input("real");
        view.run_until_parked();
        view.simulate_keystrokes("enter");
        view.run_until_parked();
        view.read(|cx| assert_eq!(panel.read(cx).picked.as_deref(), Some("unrealengine")));
    }

    #[test]
    fn preselects_the_pick_then_the_games_mod() {
        let mut status = RenodxStatus {
            catalog: Some(catalog()),
            suggested: vec!["hades2".into()],
            ..Default::default()
        };
        assert_eq!(preselect(&status, None).as_deref(), Some("hades2"));
        assert_eq!(
            preselect(&status, Some("unrealengine")).as_deref(),
            Some("unrealengine")
        );
        assert_eq!(preselect(&status, Some("gone")).as_deref(), Some("hades2"));
        status.suggested.clear();
        assert_eq!(preselect(&status, None), None);
        status.catalog = None;
        assert_eq!(preselect(&status, Some("unrealengine")), None);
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
            catalog_error: Some(
                "error sending request for url https://example.invalid/releases".into(),
            ),
            ..Default::default()
        };
        let help = not_installed_help(&status);
        assert!(help.contains(&*t("settings.renodx.catalog_failed")));
        assert!(!help.contains("example.invalid"));

        let reshade_help = t("settings.reshade.help");
        assert!(!reshade_help.contains("reshade.me"), "{reshade_help}");
        assert!(!reshade_help.contains("standard shaders"), "{reshade_help}");
    }
}
