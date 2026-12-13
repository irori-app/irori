//! Embedded panel construction and lazy Controller/Overlay panel hydration
//! for [`SettingsForm`].

use gpui_kit::{AnyView, AppContext as _, Context, Window};
use irori_core::Runner;

use crate::appearance::LibraryLookShortcut;
use crate::artwork::ArtworkPanel;
use crate::controller_map::ButtonMapPanel;
use crate::controllers::ControllersPanel;
use crate::hud::{HudPanel, HudPanelScope};
use crate::igdb::IgdbPanel;
use crate::launch_presets::LaunchPresetsPanel;
use crate::launch_programs::LaunchProgramsPanel;
use crate::optiscaler::OptiscalerPanel;
use crate::overlay::OverlayPanel;
use crate::registry::{FieldKind, FieldSpec, PanelKind};
use crate::replay::ReplayPanel;
use crate::saves::SaveSyncPanel;
use crate::sunshine::SunshinePanel;
use crate::umu::UmuPanel;
use crate::user_actions::UserActionsPanel;

use super::{FormTarget, SettingsForm};

impl SettingsForm {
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

    pub(super) fn build_panel(
        &mut self,
        spec: &'static FieldSpec,
        kind: PanelKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view: Option<AnyView> = match kind {
            PanelKind::Controllers => Some(cx.new(ControllersPanel::new).into()),
            PanelKind::ButtonMap => {
                Some(cx.new(|cx| ButtonMapPanel::new_overview(window, cx)).into())
            }
            PanelKind::GameRemaps => {
                Some(cx.new(|cx| ButtonMapPanel::new_games(window, cx)).into())
            }
            PanelKind::ControllerTest => {
                let entity = cx.new(|cx| ButtonMapPanel::new_test(window, cx));
                self.controller_test_panel = Some(entity.clone());
                Some(entity.into())
            }
            PanelKind::Overlay => Some(cx.new(OverlayPanel::new).into()),
            PanelKind::UserActions => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    Some(cx.new(|cx| UserActionsPanel::new(id, window, cx)).into())
                }
                _ => None,
            },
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
            PanelKind::SaveSync => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    Some(cx.new(|cx| SaveSyncPanel::new(id, window, cx)).into())
                }
                _ => None,
            },
            PanelKind::Artwork => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    Some(cx.new(|cx| ArtworkPanel::new(id, window, cx)).into())
                }
                _ => None,
            },
            PanelKind::Ludusavi => Some(
                cx.new(|cx| {
                    irori_ui::save_backups::LudusaviPanel::new(window, cx).status_only(true)
                })
                .into(),
            ),
            PanelKind::SaveBackups => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    let entity = cx.new(|cx| {
                        irori_ui::save_backups::SaveBackupsPanel::new(id, window, cx).embedded(true)
                    });
                    self._subscriptions
                        .push(cx.observe(&entity, |_, _, cx| cx.notify()));
                    self.save_backups_panel = Some(entity.clone());
                    Some(entity.into())
                }
                _ => None,
            },
            PanelKind::Replay => {
                let game = match &self.target {
                    FormTarget::Game(id) => Some(id.clone()),
                    _ => None,
                };
                Some(cx.new(|cx| ReplayPanel::new(game, window, cx)).into())
            }
            PanelKind::PerformanceHud => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    let is_native_linux = self.native;
                    let is_steam = id.runner == Runner::Steam;
                    let entity = cx.new(|cx| {
                        HudPanel::new(
                            HudPanelScope::PerGame {
                                id,
                                is_native_linux,
                                is_steam,
                            },
                            None,
                            window,
                            cx,
                        )
                    });
                    self._subscriptions.push(cx.subscribe(
                        &entity,
                        |_, _, _: &crate::hud::panel::OpenFpsCap, cx| {
                            if let Some(spec) = crate::registry::find("enableDXVKFpsLimit") {
                                cx.emit(super::JumpToField(spec));
                            }
                        },
                    ));
                    Some(entity.into())
                }
                _ => None,
            },
            PanelKind::Optiscaler => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    let entity = cx.new(|cx| OptiscalerPanel::new(id, window, cx));
                    self.optiscaler_panel = Some(entity.clone());
                    Some(entity.into())
                }
                FormTarget::App | FormTarget::Defaults => None,
            },
            PanelKind::Sunshine => Some(cx.new(|cx| SunshinePanel::new(window, cx)).into()),
            PanelKind::QuickLaunch => {
                Some(cx.new(crate::quick_launch::QuickLaunchPanel::new).into())
            }
            PanelKind::Igdb => Some(cx.new(|cx| IgdbPanel::new(window, cx)).into()),
            PanelKind::LibraryFolders => Some(
                cx.new(|cx| crate::library_folders::LibraryFoldersPanel::new(window, cx))
                    .into(),
            ),
            PanelKind::LibraryLookShortcut => Some(cx.new(LibraryLookShortcut::new).into()),
            PanelKind::AchievementDetails => Some(
                cx.new(crate::general_widgets::AchievementDetailsPanel::new)
                    .into(),
            ),
            PanelKind::WindowsSandbox => {
                let is_game = matches!(self.target, FormTarget::Game(_));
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
            PanelKind::SteamLaunchOptions => match &self.target {
                FormTarget::Game(id) if id.runner == Runner::Steam => {
                    crate::stores::steam(cx).map(|steam| {
                        let id = id.clone();
                        let entity = cx.new(|cx| {
                            crate::steam_launch::SteamLaunchPanel::new(id, steam, window, cx)
                        });
                        self.steam_launch_panel = Some(entity.clone());
                        entity.into()
                    })
                }
                _ => None,
            },
            PanelKind::HowItStarts => match &self.target {
                FormTarget::Game(id) if id.runner.manages_installs() => {
                    let id = id.clone();
                    Some(
                        cx.new(|cx| crate::how_it_starts::HowItStartsPanel::new(id, window, cx))
                            .into(),
                    )
                }
                _ => None,
            },
            PanelKind::Umu => match &self.target {
                FormTarget::Game(id) => {
                    let id = id.clone();
                    Some(cx.new(|cx| UmuPanel::new(id, window, cx)).into())
                }
                _ => None,
            },
        };
        if let Some(view) = view {
            self.panels.insert(spec.path, view);
        }
    }
}
