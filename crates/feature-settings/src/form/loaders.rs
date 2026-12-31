use irori_services_media_tuning::MediaTuningServiceExt as _;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, SharedString, Window,
};
use irori_core_io::launcher_bypass::ExecutableRole;
use irori_runtime::graphics::HostGraphics;
use irori_settings_schema::WineInstallation;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::clamped_dropdown_max_h as dropdown_h;
use irori_ui::wine_choice::build_label;
use serde_json::Value;

use crate::registry::{self, CustomKind, FieldKind};
use crate::value::value_to_text;

use super::controls::{choice_items, hide_gpu_items};
use super::{ChoiceItem, FormTarget, PairEditor, SettingsForm};

impl SettingsForm {
    /// Load the Wine/Proton builds for the version picker (once).
    pub fn load_wine_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_tool_versions(window, cx);
        let Some(wine) = &mut self.wine else { return };
        if wine.loading || wine.builds.is_some() {
            return;
        }
        wine.loading = true;
        let app = backend(cx).settings.app();
        let task = irori_ui::run(cx, async move {
            Ok(irori_runtime::wine_installations_with_sources(&app).await)
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = task.await.unwrap_or_default();
            this.update_in(cx, |this, window, cx| {
                if let Some(wine) = &mut this.wine {
                    wine.loading = false;
                    wine.sources = found
                        .iter()
                        .filter_map(|(w, source)| Some((w.bin.clone(), (*source)?)))
                        .collect();
                    wine.builds = Some(found.into_iter().map(|(w, _)| w).collect());
                }
                this.sync_wine_select(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Look for the graphics cards, Smooth Motion and lsfg-vk.
    pub(super) fn load_graphics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let app = b.settings.app();
        let job = b.spawn_blocking(move || HostGraphics::probe(&app));
        let task = irori_ui::run(cx, async move { Ok(job.await?) });
        cx.spawn_in(window, async move |this, cx| {
            let graphics = task.await.unwrap_or_default();
            this.update_in(cx, |this, window, cx| {
                this.graphics = Some(Arc::new(graphics));
                this.sync_gpu_select(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Look for the graphics cards a game could hide (Windows).
    pub(super) fn load_hideable_gpus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.hw.hideable_gpus().await });
        cx.spawn_in(window, async move |this, cx| {
            let adapters = task.await.unwrap_or_else(|e| {
                tracing::warn!("graphics cards: {e:#}");
                Vec::new()
            });
            this.update_in(cx, |this, window, cx| {
                this.hideable_gpus = Some(Arc::new(adapters));
                this.sync_hide_gpu_select(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Look for an external Linux SC Controller daemon and its profiles.
    pub(super) fn load_sc_controller(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.target, FormTarget::Game(_)) {
            return;
        }
        let b = backend(cx);
        let job = b.spawn_blocking({
            let b = b.clone();
            move || b.sc_controller_status()
        });
        let task = irori_ui::run(cx, async move { Ok(job.await?) });
        cx.spawn_in(window, async move |this, cx| {
            let status = task.await.unwrap_or_default();
            this.update(cx, |this, cx| {
                if this.sc_controller != status {
                    this.sc_controller = status;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Look for the prefixes a game (or Game defaults) could share (its prefix menu).
    pub(super) fn load_prefix_choices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let exclude = match &self.target {
            FormTarget::Game(id) => Some(id.clone()),
            FormTarget::Defaults => None,
            FormTarget::App => return,
        };
        let b = backend(cx);
        let job = b.spawn_blocking({
            let b = b.clone();
            move || match exclude {
                Some(ref id) => b.prefix_choices(id),
                None => b.all_prefix_choices(),
            }
        });
        let task = irori_ui::run(cx, async move { Ok(job.await?) });
        cx.spawn_in(window, async move |this, cx| {
            let choices = task.await.unwrap_or_default();
            this.update(cx, |this, cx| {
                this.prefix_choices = Some(Arc::new(choices));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Scan the game's install folder for candidate executables (its 1-click
    /// Executable menu and bypass preview).
    pub(super) fn load_game_executables(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let FormTarget::Game(id) = &self.target else {
            return;
        };
        let b = backend(cx);
        let install_path = b.game(id).and_then(|g| g.install_path());
        self.exe_scan_install_path = install_path.clone();
        let id = id.clone();
        let task =
            irori_ui::state::run_infallible(cx, async move { b.game_executables(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let candidates = task.await.unwrap_or_default();
            this.update(cx, |this, cx| {
                if this.exe_scan_install_path == install_path {
                    this.exe_candidates = Some(Arc::new(candidates));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Dynamic help text for `iroriBypassLauncher`.
    pub(super) fn bypass_field_help(
        &self,
        spec: &crate::registry::FieldSpec,
    ) -> Option<SharedString> {
        if spec.path != "iroriBypassLauncher" || !self.string_value("targetExe").trim().is_empty() {
            return None;
        }
        let list = self
            .exe_candidates
            .as_deref()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let direct = list.iter().find(|c| c.role == ExecutableRole::DirectGame);
        let launcher = list
            .iter()
            .find(|c| c.is_store_default && c.role == ExecutableRole::SecondaryLauncher)
            .or_else(|| {
                list.iter()
                    .find(|c| c.role == ExecutableRole::SecondaryLauncher)
            });
        let direct_pair = direct
            .zip(launcher)
            .map(|(d, l)| (l.relative.as_str(), d.relative.as_str()));
        let flag_pair = list
            .iter()
            .find_map(|c| c.bypass_skip_flag.map(|f| (c.relative.as_str(), f)));
        crate::registry::form_rules::bypass_launcher_help(
            direct_pair,
            flag_pair,
            self.bool_value("iroriBypassLauncher"),
        )
    }

    /// 1-click menu beside a game's `Executable` (`targetExe`) field listing
    /// launchable executables found in the game's install folder.
    pub(super) fn executable_menu(
        &self,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let FormTarget::Game(id) = &self.target else {
            return None;
        };
        let list = self.exe_candidates.as_ref()?;
        let current_raw = self.string_value("targetExe").trim().to_string();
        let has_override = !current_raw.is_empty();
        if !has_override && list.len() <= 1 && list.iter().all(|c| c.is_store_default) {
            return None;
        }
        let install_path = backend(cx).game(id).and_then(|g| g.install_path());
        let current_resolved =
            irori_services::resolve_game_exe_path(&current_raw, install_path.as_deref());
        let (choices, view) = (Arc::clone(list), cx.entity().downgrade());
        Some(
            Button::new("executables-targetExe")
                .debug_selector(|| "executables-targetExe".into())
                .ghost()
                .xsmall()
                .icon(IconName::ChevronDown)
                .tooltip(t("settings.exe_menu.tooltip"))
                .disabled(disabled)
                .dropdown_menu(move |menu, window, _| {
                    let mut menu = menu.scrollable(true).max_h(dropdown_h(24.0, window));
                    if has_override {
                        let view = view.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t("settings.exe_menu.use_default")).on_click(
                                move |_, w, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.write("targetExe", Value::String(String::new()), w, cx)
                                    });
                                },
                            ),
                        );
                        if !choices.is_empty() {
                            menu = menu.separator();
                        }
                    }
                    choices.iter().fold(menu, |menu, c| {
                        use crate::registry::form_rules::ExeMenuRole;
                        let role = match c.role {
                            ExecutableRole::DirectGame => ExeMenuRole::DirectGame,
                            ExecutableRole::ModLoader => ExeMenuRole::ModLoader,
                            ExecutableRole::Editor => ExeMenuRole::Editor,
                            ExecutableRole::SecondaryLauncher => ExeMenuRole::SecondaryLauncher,
                            ExecutableRole::Other => ExeMenuRole::Other,
                        };
                        let label = crate::registry::form_rules::exe_candidate_label(
                            &c.relative,
                            c.is_store_default,
                            role,
                        );
                        let checked = if has_override {
                            current_resolved
                                .as_ref()
                                .is_some_and(|cur| cur == &c.absolute)
                        } else {
                            c.is_store_default
                        };
                        let value = if c.is_store_default {
                            String::new()
                        } else {
                            c.absolute.to_string_lossy().into_owned()
                        };
                        let view = view.clone();
                        menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                            move |_, w, cx| {
                                let v = value.clone();
                                let _ = view.update(cx, |this, cx| {
                                    this.write("targetExe", Value::String(v), w, cx)
                                });
                            },
                        ))
                    })
                })
                .into_any_element(),
        )
    }

    /// Scan the game's install folder for local proxy DLLs (once).
    pub(super) fn load_detected_proxy_dlls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let FormTarget::Game(id) = &self.target else {
            return;
        };
        let (b, id) = (backend(cx), id.clone());
        let task = irori_ui::run(cx, async move { b.detect_game_proxy_dlls(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let dlls = task.await.unwrap_or_default();
            this.update(cx, |this, cx| {
                this.detected_proxy_dlls = Some(dlls);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The menu beside a game's (or Game defaults') prefix field: the prefixes
    /// in the prefixes folder and those installed games play in, to share one.
    pub(super) fn prefix_menu(&self, disabled: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !matches!(self.target, FormTarget::Game(_) | FormTarget::Defaults) {
            return None;
        }
        let choices = self.prefix_choices.clone();
        let view = cx.entity().downgrade();
        Some(
            Button::new("prefixes-winePrefix")
                .ghost()
                .xsmall()
                .icon(IconName::ChevronDown)
                .tooltip(t("settings.prefix_menu.tooltip"))
                .disabled(disabled)
                .dropdown_menu(move |menu, window, _| {
                    let menu = menu.scrollable(true).max_h(dropdown_h(24.0, window));
                    let Some(list) = &choices else {
                        return menu.label(t("settings.prefix_menu.looking"));
                    };
                    if list.is_empty() {
                        return menu.label(t("settings.prefix_menu.none"));
                    }
                    list.iter().fold(menu, |menu, choice| {
                        let path = choice.path.to_string_lossy().into_owned();
                        let label = crate::registry::form_rules::prefix_menu_label(
                            &path,
                            choice.name.as_deref(),
                            &choice.games,
                        );
                        let view = view.clone();
                        menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            let path = path.clone();
                            let _ = view.update(cx, |this, cx| {
                                this.write("winePrefix", Value::String(path), window, cx)
                            });
                        }))
                    })
                })
                .into_any_element(),
        )
    }

    /// Read the displays for the HDR and gamescope fields' hints, and probe
    /// `gamescope` and `gamemoderun` availability off the UI thread.
    pub(super) fn load_displays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let (displays, gs_ver, gamemode_bin) = tokio::join!(
                b.hw.displays(false),
                irori_runtime::wrappers::GamescopeProbe::detect(),
                irori_core_io::host::find_preferred_program("gamemoderun"),
            );
            Ok((displays, gs_ver, gamemode_bin.is_some()))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((displays, gs_ver, has_gamemode)) = task.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.displays.get_or_insert(displays);
                this.gamescope_probe = Some(gs_ver);
                this.gamemode_available = Some(has_gamemode);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Load the releases for the DXVK and VKD3D-Proton pickers (once).
    fn load_tool_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.tool_versions_requested, true) {
            return;
        }
        for spec in self.fields.clone() {
            let path = spec.path;
            let task = match spec.kind {
                FieldKind::Custom(CustomKind::ToolVersion(tool)) => {
                    irori_ui::run(cx, irori_runtime::tools::tool_versions(tool))
                }
                FieldKind::Custom(CustomKind::DxmtVersion) => {
                    irori_ui::run(cx, irori_runtime::dxmt::versions())
                }
                _ => continue,
            };
            cx.spawn_in(window, async move |this, cx| {
                let result = task.await;
                this.update_in(cx, |this, window, cx| {
                    this.record_tool_versions(path, result);
                    let items = this.tool_version_items(path);
                    let current = value_to_text(this.value(path));
                    this.sync_select(path, items, current, window, cx);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    pub(super) fn record_tool_versions(
        &mut self,
        path: &'static str,
        result: anyhow::Result<Vec<String>>,
    ) {
        match result {
            Ok(tags) => {
                self.errors.remove(path);
                self.tool_versions.insert(path, tags);
            }
            Err(e) => {
                tracing::warn!("Could not load {path} releases: {e:#}");
                self.errors
                    .insert(path, t("settings.tool_version.unavailable"));
            }
        }
    }

    /// "Latest", the loaded releases, and the stored version even when it
    /// isn't among them (offline, or an older release than the list reaches).
    pub(super) fn tool_version_items(&self, path: &str) -> Vec<ChoiceItem> {
        let current = value_to_text(self.value(path));
        let tags = self.tool_versions.get(path).map_or(&[][..], Vec::as_slice);
        crate::registry::form_rules::tool_version_pairs(&current, tags)
            .into_iter()
            .map(|(k, l)| ChoiceItem::new(k, l))
            .collect()
    }

    fn sync_select(
        &self,
        path: &str,
        items: Vec<ChoiceItem>,
        current: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.choices.get(path).cloned() else {
            return;
        };
        let selected: SharedString = current.into();
        state.update(cx, |s, cx| {
            s.set_items(items, window, cx);
            s.set_selected_value(&selected, window, cx);
        });
    }

    pub(super) fn sync_hide_gpu_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = value_to_text(self.value("iroriHideGpu")).trim().to_string();
        let items = hide_gpu_items(self.hideable_gpus.as_deref().map(Vec::as_slice), &current);
        self.sync_select("iroriHideGpu", items, current, window, cx);
    }

    pub(super) fn sync_gpu_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = value_to_text(self.value("iroriGpu")).trim().to_string();
        let items =
            crate::registry::form_rules::gpu_choice_pairs(self.graphics.as_deref(), &current)
                .into_iter()
                .map(|(k, l)| ChoiceItem::new(k, l))
                .collect();
        self.sync_select("iroriGpu", items, current, window, cx);
    }

    pub(super) fn sync_wine_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current: WineInstallation = self
            .value("wineVersion")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let Some(wine) = &mut self.wine else { return };
        let mut items: Vec<ChoiceItem> = wine
            .builds
            .iter()
            .flatten()
            .map(|w| ChoiceItem {
                key: w.bin.clone().into(),
                label: build_label(w, wine.sources.get(&w.bin).copied()),
            })
            .collect();
        if current.is_set() && !items.iter().any(|i| i.key.as_ref() == current.bin) {
            let label = if wine.builds.is_some() {
                t_args("settings.wine.build_missing", &[("name", &current.name)])
            } else {
                current.name.clone().into()
            };
            items.insert(
                0,
                ChoiceItem {
                    key: current.bin.clone().into(),
                    label,
                },
            );
            if let Some(builds) = &mut wine.builds {
                builds.insert(0, current.clone());
            }
        }
        let key: SharedString = current.bin.into();
        wine.select.update(cx, |s, cx| {
            s.set_items(items, window, cx);
            s.set_selected_value(&key, window, cx);
        });
    }

    /// Rebuild the retained text (placeholders, select items) in the
    /// current interface language.
    pub(super) fn retranslate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (path, input) in &self.texts {
            if let Some(spec) = registry::find(path) {
                let placeholder = self.placeholder(spec, cx);
                input.update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
            }
        }
        for editor in self.pairs.values() {
            let (first, second) = PairEditor::placeholders(editor.kind);
            editor
                .first
                .update(cx, |s, cx| s.set_placeholder(first, window, cx));
            editor
                .second
                .update(cx, |s, cx| s.set_placeholder(second, window, cx));
        }
        for (path, state) in &self.choices {
            let items = match registry::find(path).map(|f| f.kind) {
                Some(FieldKind::Choice(options)) => choice_items(options),
                Some(FieldKind::Custom(CustomKind::ToolVersion(_) | CustomKind::DxmtVersion)) => {
                    self.tool_version_items(path)
                }
                _ => continue,
            };
            state.update(cx, |s, cx| s.set_items(items, window, cx));
        }
        self.sync_wine_select(window, cx);
        self.sync_gpu_select(window, cx);
        self.sync_hide_gpu_select(window, cx);
        cx.notify();
    }
}
