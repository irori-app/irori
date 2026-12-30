//! Embedded panel construction and lazy Controller/Overlay panel hydration
//! for [`SettingsForm`].

use std::rc::Rc;

use gpui_kit::{AnyView, AppContext as _, Context, Window};
use irori_core::Runner;
use irori_ui::hooks::{
    ButtonMapMode, HudPanelScope, button_map_panel, controller_test_panel, controllers_panel,
    hud_panel, optiscaler_panel, replay_panel,
};

use crate::appearance::LibraryLookShortcut;
use crate::artwork::ArtworkPanel;
use crate::igdb::IgdbPanel;
use crate::launch_presets::LaunchPresetsPanel;
use crate::launch_programs::LaunchProgramsPanel;
use crate::overlay::OverlayPanel;
use crate::registry::{FieldKind, FieldSpec, PanelKind};
use crate::saves::SaveSyncPanel;
use crate::sunshine::SunshinePanel;
use crate::umu::UmuPanel;
use crate::user_actions::UserActionsPanel;

use super::{FormTarget, SettingsForm};

impl SettingsForm {
    // Reuse the same dependency and hardware checks as the full settings rows.
    pub(crate) fn steam_toggle_state(
        &self,
        spec: &FieldSpec,
    ) -> (bool, Option<gpui_kit::SharedString>) {
        (self.bool_value(spec.path), self.disabled_reason(spec))
    }

    pub(crate) fn set_steam_toggle(
        &mut self,
        spec: &'static FieldSpec,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled_reason(spec).is_none() {
            self.toggle_preference(spec.path, on, window, cx);
        }
    }

    /// Lazily construct any deferred Controller/Overlay panel for the currently
    /// visible fields, avoiding 3x `ButtonMapPanel` allocation on every open.
    pub(super) fn ensure_visible_panels(
        &mut self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut built_test = false;
        for &spec in fields {
            if let FieldKind::Panel(kind) = spec.kind
                && !self.panels.contains_key(spec.path)
                && matches!(
                    kind,
                    PanelKind::Controllers
                        | PanelKind::ButtonMap
                        | PanelKind::GameRemaps
                        | PanelKind::ControllerTest
                        | PanelKind::Overlay
                        | PanelKind::SteamGuideOverlay
                )
            {
                self.build_panel(spec, kind, window, cx);
                if kind == PanelKind::ControllerTest {
                    built_test = true;
                }
            }
        }
        if built_test {
            self.sync_controller_test_telemetry(cx);
        }
    }

    fn build_hud_panel(
        &mut self,
        id: irori_core::GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyView> {
        let weak = cx.entity().downgrade();
        let on_open_fps_cap = Rc::new(move |_w: &mut Window, cx: &mut gpui_kit::App| {
            drop(weak.update(cx, |_, cx| {
                if let Some(spec) = crate::registry::find("enableDXVKFpsLimit") {
                    cx.emit(super::JumpToField(spec));
                }
            }));
        });
        hud_panel(
            HudPanelScope::PerGame {
                is_native_linux: self.native,
                is_steam: id.runner == Runner::Steam,
                id,
            },
            false,
            Some(on_open_fps_cap),
            window,
            cx,
        )
        .map(|h| {
            if cfg!(target_os = "linux") {
                self.hud_overview = Some(h.show_overview.clone());
                Self::bind_hud(&cx.entity(), &h, cx);
            }
            h.view
        })
    }

    pub(super) fn build_panel(
        &mut self,
        spec: &'static FieldSpec,
        kind: PanelKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let game_id = match &self.target {
            FormTarget::Game(id) => Some(id.clone()),
            _ => None,
        };
        let view: Option<AnyView> = match kind {
            PanelKind::Controllers => controllers_panel(window, cx),
            PanelKind::ButtonMap => button_map_panel(
                if spec.path == "panel.big-screen-navigation" {
                    ButtonMapMode::Navigation
                } else {
                    ButtonMapMode::Devices
                },
                window,
                cx,
            ),
            PanelKind::GameRemaps => button_map_panel(ButtonMapMode::Games, window, cx),
            PanelKind::ControllerTest => controller_test_panel(window, cx).map(|handle| {
                let view = handle.view.clone();
                self.controller_test_panel = Some(handle);
                view
            }),
            PanelKind::Overlay => Some(cx.new(OverlayPanel::new).into()),
            PanelKind::SteamGuideOverlay => irori_ui::hooks::steam_guide_overlay_panel(window, cx),
            PanelKind::UserActions => {
                game_id.map(|id| cx.new(|cx| UserActionsPanel::new(id, window, cx)).into())
            }
            PanelKind::LaunchPrograms => {
                let target = self.target.clone();
                Some(
                    cx.new(|cx| LaunchProgramsPanel::new(target, window, cx))
                        .into(),
                )
            }
            PanelKind::LaunchPresets => {
                let target = self.target.clone();
                Some(
                    cx.new(|cx| LaunchPresetsPanel::new(target, window, cx))
                        .into(),
                )
            }
            PanelKind::SaveSync => {
                game_id.map(|id| cx.new(|cx| SaveSyncPanel::new(id, window, cx)).into())
            }
            PanelKind::Artwork => {
                game_id.map(|id| cx.new(|cx| ArtworkPanel::new(id, window, cx)).into())
            }
            PanelKind::Ludusavi => {
                Some(irori_ui::save_backups::ludusavi_panel(true, window, cx).view)
            }
            PanelKind::SaveBackups => game_id.and_then(|id| {
                let handle = irori_ui::save_backups::save_backups_panel(id, true, window, cx)?;
                self._subscriptions.push(handle.notify_on_change(cx));
                let view = handle.view.clone();
                self.save_backups_panel = Some(handle);
                Some(view)
            }),
            PanelKind::Replay => replay_panel(game_id, window, cx),
            PanelKind::PerformanceHud => {
                game_id.and_then(|id| self.build_hud_panel(id, window, cx))
            }
            PanelKind::Optiscaler => game_id.and_then(|id| {
                optiscaler_panel(id, window, cx).map(|handle| {
                    let view = handle.view.clone();
                    self.optiscaler_panel = Some(handle);
                    view
                })
            }),
            PanelKind::Sunshine => Some(cx.new(|cx| SunshinePanel::new(window, cx)).into()),
            PanelKind::QuickLaunch => {
                Some(cx.new(crate::quick_launch::QuickLaunchPanel::new).into())
            }
            PanelKind::Igdb => Some(cx.new(|cx| IgdbPanel::new(window, cx)).into()),
            PanelKind::ScreenScraper => Some(
                cx.new(|cx| crate::screenscraper::ScreenScraperPanel::new(window, cx))
                    .into(),
            ),
            PanelKind::LibraryFolders => Some(
                cx.new(|cx| crate::library_folders::LibraryFoldersPanel::new(window, cx))
                    .into(),
            ),
            PanelKind::RemovedGames => {
                let lib = irori_ui::models(cx).library.clone();
                self.removed_games_visible =
                    irori_services_backups::has_removed_games(&lib.read(cx).user);
                self._subscriptions.push(cx.observe(&lib, |this, lib, cx| {
                    let visible = irori_services_backups::has_removed_games(&lib.read(cx).user);
                    if this.removed_games_visible != visible {
                        this.removed_games_visible = visible;
                        cx.notify();
                    }
                }));
                Some(crate::removed_games::panel(cx))
            }
            PanelKind::LibraryLookShortcut => Some(cx.new(LibraryLookShortcut::new).into()),
            PanelKind::DefaultDetailRows => Some(
                cx.new(crate::detail_rows_panel::DefaultDetailRowsPanel::new)
                    .into(),
            ),
            PanelKind::AchievementDetails => Some(
                cx.new(crate::general_widgets::AchievementDetailsPanel::new)
                    .into(),
            ),
            PanelKind::WindowsSandbox => {
                let is_game = game_id.is_some();
                Some(
                    cx.new(|cx| {
                        crate::windows_sandbox::WindowsSandboxPanel::new(is_game, window, cx)
                    })
                    .into(),
                )
            }
            PanelKind::StoreSandbox => matches!(self.target, FormTarget::Defaults)
                .then(|| cx.new(crate::store_sandbox::StoreSandboxPanel::new).into()),
            PanelKind::WebDebrid => Some(
                cx.new(|cx| crate::web_debrid::WebDebridPanel::new(window, cx))
                    .into(),
            ),
            PanelKind::LaunchBox => crate::stores::emulation(cx).map(|store| {
                let entity = cx.new(|cx| crate::launchbox::LaunchBoxPanel::new(store, cx));
                self.launchbox_visible = entity.read(cx).has_visible_content(cx);
                self._subscriptions
                    .push(cx.observe(&entity, |this, panel, cx| {
                        let visible = panel.read(cx).has_visible_content(cx);
                        if this.launchbox_visible != visible {
                            this.launchbox_visible = visible;
                            cx.notify();
                        }
                    }));
                entity.into()
            }),
            PanelKind::ScoreRefresh => {
                Some(cx.new(crate::artwork_backlog::ScoreRefresh::new).into())
            }
            PanelKind::ArtworkBacklog => {
                let entity = cx.new(crate::artwork_backlog::ArtworkBacklogPanel::new);
                self.artwork_backlog_visible = entity.read(cx).has_visible_content(cx);
                self._subscriptions
                    .push(cx.observe(&entity, |this, panel, cx| {
                        let visible = panel.read(cx).has_visible_content(cx);
                        if this.artwork_backlog_visible != visible {
                            this.artwork_backlog_visible = visible;
                            cx.notify();
                        }
                    }));
                Some(entity.into())
            }
            PanelKind::SteamLaunchOptions => game_id
                .filter(|id| id.runner == Runner::Steam)
                .and_then(|id| {
                    crate::stores::steam(cx).map(|steam| {
                        let form = cx.weak_entity();
                        let entity = cx.new(|cx| {
                            let mut panel =
                                crate::steam_launch::SteamLaunchPanel::new(id, steam, window, cx);
                            panel.attach_form(form);
                            panel
                        });
                        self.steam_launch_panel = Some(entity.clone());
                        entity.into()
                    })
                }),
            PanelKind::HowItStarts => game_id.filter(|id| id.runner.manages_installs()).map(|id| {
                cx.new(|cx| crate::how_it_starts::HowItStartsPanel::new(id, window, cx))
                    .into()
            }),
            PanelKind::Umu => game_id.map(|id| cx.new(|cx| UmuPanel::new(id, window, cx)).into()),
        };
        if let Some(view) = view {
            self.panels.insert(spec.path, view);
        }
    }
}
