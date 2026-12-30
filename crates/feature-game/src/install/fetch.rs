//! Async metadata fetching, disk probing, folder browsing, and branch password
//! unlocking for [`InstallSheet`].

use std::collections::BTreeSet;
use std::path::PathBuf;

use futures::StreamExt as _;
use gpui_kit::{App, AppContext as _, Context, Window};
use irori_core::{InstallInfo, InstallInfoQuery};
use irori_ui::backend;
use irori_ui::i18n::t;

use super::{InstallMode, InstallSheet, InstallTarget};
use crate::choice::{Choice, set_choices};
use crate::hooks;
use crate::load::{Load, language_name, preferred_language};
use crate::ops::{notify_error, pick_path};
use crate::sizes::{InstallSize, disk_space, free_space, same_dir};

impl Choice {
    fn value_str(&self) -> &str {
        use gpui_kit::component::select::SelectItem as _;
        self.value().as_ref()
    }
}

impl InstallSheet {
    pub(super) fn probe_library_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_modify() {
            return;
        }
        let skip_extra_drives =
            crate::is_romm_game(&self.id) || self.id.runner == irori_core::Runner::Steam;
        let configured: Vec<PathBuf> = self
            .install_targets
            .iter()
            .map(|t| irori_core::paths::expand_home(t.base_path.trim()))
            .collect();
        let task = cx.background_spawn(async move {
            let spaces: Vec<_> = configured
                .iter()
                .enumerate()
                .filter_map(|(ix, path)| free_space(path).ok().map(|free| (ix, free)))
                .collect();
            (spaces, irori_services::probe_install_drives(&configured))
        });
        cx.spawn_in(window, async move |this, cx| {
            let (spaces, probe) = task.await;
            let _ = this.update(cx, |this, cx| {
                for (ix, free) in spaces {
                    if let Some(target) = this.install_targets.get_mut(ix) {
                        target.free = Some(free);
                    }
                }
                let default_name = irori_ui::library_folders::label(
                    &irori_settings_schema::settings::LibraryFolder::default(),
                );
                for (ix, resolved) in probe.configured_labels.into_iter().enumerate() {
                    if let (Some(disk_label), Some(target)) =
                        (resolved, this.install_targets.get_mut(ix))
                        && target.is_default
                    {
                        target.label = format!("{default_name} ({disk_label})").into();
                    }
                }
                if !skip_extra_drives {
                    for drive in probe.extras {
                        let already = this.install_targets.iter().any(|t| {
                            let expanded = irori_core::paths::expand_home(t.base_path.trim());
                            same_dir(&expanded, &drive.mount)
                                || same_dir(
                                    &expanded,
                                    PathBuf::from(&drive.suggested_base).as_path(),
                                )
                        });
                        if !already {
                            this.install_targets.push(InstallTarget {
                                label: drive.disk_label.into(),
                                base_path: drive.suggested_base,
                                free: Some(drive.free),
                                is_default: false,
                            });
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn fetch_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.info_rev += 1;
        let rev = self.info_rev;
        self.info = Load::Loading;
        self.dlc_sizes.clear();
        cx.notify();
        let (b, id, platform) = (backend(cx), self.id.clone(), self.platform);
        let query = InstallInfoQuery {
            branch: self.branch.clone(),
            build: self.chosen_build(),
            language: None,
        };
        let task = irori_ui::run(cx, async move {
            let store = b
                .store(&id.runner)
                .ok_or_else(|| crate::i18n::store_unavailable(id.runner))?;
            store.install_info(&id.app_name, platform, &query).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if this.info_rev == rev {
                    this.apply_info(result, w, cx);
                }
            });
        })
        .detach();
    }

    fn apply_info(
        &mut self,
        result: anyhow::Result<InstallInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let info = match result {
            Ok(info) => {
                self.info_auth_required = false;
                info
            }
            Err(e) => {
                self.info_auth_required = irori_core::AureliaAuthRequired::of(&e).is_some();
                self.info = Load::Failed(format!("{e:#}").into());
                cx.notify();
                return;
            }
        };
        let ui_language = backend(cx).settings.app().ui_language.clone();
        self.language = preferred_language(&info.languages, self.language.as_deref(), &ui_language);
        let mut languages = info.languages.clone();
        languages.sort();
        let lang_items = languages
            .iter()
            .map(|l| Choice::new(l.clone(), language_name(l)))
            .collect();
        set_choices(
            &self.language_select,
            lang_items,
            self.language.as_deref(),
            window,
            cx,
        );

        let branches = std::iter::once(Choice::new("", t("game.install.branch_default")))
            .chain(
                info.branches
                    .iter()
                    .filter(|b| !b.is_empty())
                    .map(|b| Choice::new(b.clone(), b.clone())),
            )
            .collect();
        set_choices(
            &self.branch_select,
            branches,
            Some(self.branch.as_deref().unwrap_or("")),
            window,
            cx,
        );

        let builds: Vec<Choice> = info
            .builds
            .iter()
            .filter(|b| b.branch == self.branch)
            .map(|b| {
                let date: String = b.date.chars().take(10).collect();
                let label = if date.is_empty() {
                    b.version_name.clone()
                } else {
                    format!("{} · {date}", b.version_name)
                };
                Choice::new(b.build_id.clone(), label)
            })
            .collect();
        if self.build.is_none()
            || !builds
                .iter()
                .any(|c| Some(c.value_str()) == self.build.as_deref())
        {
            self.build = builds.first().map(|c| c.value_str().to_string());
        }
        set_choices(
            &self.build_select,
            builds,
            self.build.as_deref(),
            window,
            cx,
        );

        let owned: BTreeSet<String> = info.dlcs.iter().map(|d| d.app_name.clone()).collect();
        if self.selection_made {
            let sdl_ids: BTreeSet<String> = info.sdl.iter().map(|o| o.id.clone()).collect();
            self.sdl.retain(|id| sdl_ids.contains(id));
            self.selected_dlcs.retain(|d| owned.contains(d));
        } else {
            self.selection_made = true;
            self.apply_store_default_dir(&info, window, cx);
            self.sdl = info
                .sdl
                .iter()
                .filter(|o| o.mandatory || o.default_selected)
                .map(|o| o.id.clone())
                .collect();
            self.selected_dlcs = self.default_dlcs(&owned);
        }
        let dlc_ids = info.dlcs.iter().map(|d| d.app_name.clone()).collect();
        self.info = Load::Ready(info);
        self.fetch_dlc_sizes(dlc_ids, window, cx);
        cx.notify();
    }

    /// Owned DLCs preselected for a new install; installed ones when modifying.
    fn default_dlcs(&self, owned: &BTreeSet<String>) -> BTreeSet<String> {
        match self.mode {
            InstallMode::Install => owned.clone(),
            InstallMode::Modify => self
                .game
                .install
                .as_ref()
                .map(|i| {
                    i.installed_dlcs
                        .iter()
                        .filter(|d| owned.contains(*d))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    fn fetch_dlc_sizes(&mut self, dlcs: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        if dlcs.is_empty() {
            return;
        }
        let (rev, b, runner, platform) = (
            self.info_rev,
            backend(cx),
            self.id.runner.clone(),
            self.platform,
        );
        let task = irori_ui::run(cx, async move {
            let store = b
                .store(&runner)
                .ok_or_else(|| crate::i18n::store_unavailable(runner))?;
            let sizes: Vec<_> = futures::stream::iter(dlcs)
                .map(|dlc| {
                    let store = store.clone();
                    async move {
                        let info = store
                            .install_info(&dlc, platform, &InstallInfoQuery::default())
                            .await
                            .ok()?;
                        Some((dlc, InstallSize::new(info.download_size, info.disk_size)))
                    }
                })
                .buffer_unordered(4)
                .filter_map(|x| async move { x })
                .collect()
                .await;
            Ok(sizes)
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(sizes) = task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.info_rev == rev {
                        this.dlc_sizes
                            .extend(sizes.into_iter().filter(|(_, s)| s.is_known()));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Replace a saved prefix that no longer exists with the one the
    /// defaults give, unless the user already typed another.
    pub(super) fn check_prefix(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_modify()
            || self.id.runner == irori_core::Runner::Emulation
            || !super::sheet_shows_wine_prefix(&self.id.runner)
        {
            return;
        }
        let b = backend(cx);
        let (app, settings) = (b.settings.app(), b.settings.game(&self.id));
        if settings.wine_prefix.is_empty() {
            return;
        }
        let (shown, game) = (self.prefix.read(cx).value().to_string(), self.game.clone());
        let task = irori_ui::run(cx, async move {
            Ok(irori_runtime::install_prefix(&app, &settings, &game))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(suggested) = task.await else { return };
            let _ = this.update_in(cx, |this, w, cx| {
                let suggested = suggested.to_string_lossy().into_owned();
                if this.prefix.read(cx).value() == shown && suggested != shown {
                    this.prefix
                        .update(cx, |s, cx| s.set_value(suggested, w, cx));
                }
            });
        })
        .detach();
    }

    pub(super) fn fetch_compat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = hooks::fetch_compatibility(self.game.clone(), cx) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.compat = result.ok();
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn fetch_requirements(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_modify() || self.id.runner == irori_core::Runner::Emulation {
            return;
        }
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move {
            let (extra, pc) =
                futures::join!(b.metadata.extra_info(&id), crate::page::pc_check::this_pc());
            let requirements = extra.map(|e| e.requirements).unwrap_or_default();
            Ok((requirements, pc))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((requirements, pc)) = task.await else {
                return;
            };
            let Ok(()) = this.update(cx, |this, cx| {
                this.pc_check = irori_extras::pc_check::check(&requirements, &pc);
                this.requirements = requirements;
                cx.notify();
            }) else {
                return;
            };
        })
        .detach();
    }

    pub(super) fn install_dir(&self, cx: &App) -> PathBuf {
        irori_core::paths::expand_home(self.path.read(cx).value().trim())
    }

    fn disk_probe_dir(&self, cx: &App) -> Option<PathBuf> {
        if self.is_modify() {
            self.game.install_path()
        } else {
            let dir = self.install_dir(cx);
            (!dir.as_os_str().is_empty()).then_some(dir)
        }
    }

    pub(super) fn refresh_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.disk_rev += 1;
        let rev = self.disk_rev;
        let Some(dir) = self.disk_probe_dir(cx) else {
            self.disk = Load::Idle;
            cx.notify();
            return;
        };
        self.disk = Load::Loading;
        cx.notify();
        let task = cx.background_spawn(async move { disk_space(&dir) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.disk_rev == rev {
                    this.disk = Load::from_result(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn browse_folder(
        &mut self,
        for_prefix: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pick = pick_path(window, cx, true, t("game.common.select"));
        cx.spawn_in(window, async move |this, cx| {
            if let Some(path) = pick.await {
                let _ = this.update_in(cx, |this, w, cx| {
                    let value = path.to_string_lossy().into_owned();
                    let target = if for_prefix { &this.prefix } else { &this.path };
                    target.update(cx, |s, cx| s.set_value(value, w, cx));
                    if !for_prefix {
                        this.refresh_disk(w, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn apply_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let password = self.password.read(cx).value();
        self.password_busy = true;
        cx.notify();
        let task = hooks::set_branch_password(self.id.clone(), password, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.password_busy = false;
                match result {
                    Ok(()) => this.fetch_info(w, cx),
                    Err(e) => notify_error(t("game.install.password_failed"), &e, w, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
