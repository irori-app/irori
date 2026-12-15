//! Async catalog & system loading, default-build selection, and custom watched
//! folder management for [`WineManagerView`].

use std::collections::HashSet;

use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Sizable as _, WindowExt as _};
use gpui_kit::{Context, PathPromptOptions, SharedString, Window};
use irori_core::{Event, Paths, WineInstallation};
use irori_runtime::manager::{self, Release, ReleaseKind};
use irori_runtime::release_checks;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::installed::{WineOrigin, exclude_managed, group, natural_desc, origin_buckets};
use super::{DefaultBuildChoice, ListState, SystemState, WineManagerView, source_label};
use crate::common::{backend_op, notify_error, notify_success};

/// Why a check didn't reach GitHub, and in how long it can.
fn rate_limited_text(limited: release_checks::RateLimited, now: u64) -> SharedString {
    t_args(
        "manage.wine.rate_limited",
        &[("minutes", &limited.minutes_left(now).to_string())],
    )
}

impl WineManagerView {
    pub(super) fn find_installation_by_bin(&self, bin: &str) -> Option<WineInstallation> {
        let Some(SystemState::Loaded {
            managed,
            all_installs,
            ..
        }) = &self.system
        else {
            return None;
        };
        all_installs
            .iter()
            .find(|w| w.bin == bin)
            .cloned()
            .or_else(|| {
                managed
                    .iter()
                    .filter_map(Release::installation)
                    .find(|w| w.bin == bin)
            })
    }

    pub(super) fn set_default_wine(
        &mut self,
        wine: WineInstallation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if models(cx).settings.read(cx).app.game.wine_version.bin == wine.bin {
            return;
        }
        let name = wine.name.clone();
        backend_op(cx, move |b| {
            b.settings.update_app(move |s| s.game.wine_version = wine);
            b.bus.emit(Event::WineVersionsChanged);
        });
        notify_success(
            t_args("manage.wine.controls.default_changed", &[("name", &name)]),
            window,
            cx,
        );
    }

    pub(super) fn sync_default_select(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(SystemState::Loaded {
            managed, detected, ..
        }) = &self.system
        else {
            return;
        };
        let default_bin = models(cx)
            .settings
            .read(cx)
            .app
            .game
            .wine_version
            .bin
            .clone();
        let (mut items, mut seen) = (Vec::new(), HashSet::new());
        for r in managed {
            if let Some(w) = r.installation()
                && seen.insert(w.bin.clone())
            {
                items.push(DefaultBuildChoice {
                    value: w.bin.into(),
                    title: format!("{} ({})", r.version, WineOrigin::Irori.short_label()).into(),
                });
            }
        }
        for (origin, list) in detected {
            let label = origin.short_label();
            for w in list {
                if seen.insert(w.bin.clone()) {
                    items.push(DefaultBuildChoice {
                        value: w.bin.clone().into(),
                        title: format!("{} ({label})", w.name).into(),
                    });
                }
            }
        }
        let ix = items
            .iter()
            .position(|i| i.value.as_ref() == default_bin)
            .map(|r| IndexPath::default().row(r));
        self.default_select.update(cx, |sel, cx| {
            sel.set_items(items, window, cx);
            sel.set_selected_index(ix, window, cx);
        });
    }

    pub(super) fn load_list(
        &mut self,
        kind: ReleaseKind,
        fetch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lists.entry(kind).or_insert(ListState::Loading);
        if fetch {
            self.refreshing_kind = Some(kind);
        } else if self.refreshing_kind == Some(kind) {
            self.refreshing_kind = None;
        }
        cx.notify();
        let task = irori_ui::run(cx, async move {
            let list = async {
                if fetch {
                    manager::update_releases(true, &[kind]).await?;
                }
                manager::available_releases(kind).await
            }
            .await;
            let now = irori_core::util::unix_now();
            Ok((list, release_checks::exhausted_until(now)))
        });
        let handle = cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if fetch && this.refreshing_kind == Some(kind) {
                    this.refreshing_kind = None;
                }
                let Ok((result, limited_until)) = outcome else {
                    cx.notify();
                    return;
                };
                this.limited_until = limited_until;
                match result {
                    Ok(list) => {
                        this.lists.insert(kind, ListState::Loaded(list));
                        this.load_system(window, cx);
                    }
                    Err(e) => {
                        let now = irori_core::util::unix_now();
                        let limited = release_checks::rate_limited(&e);
                        let bad_token = release_checks::invalid_token(&e);
                        let message = match limited {
                            Some(l) => rate_limited_text(l, now),
                            None if bad_token => format!("{e:#}").into(),
                            None => {
                                t_args("manage.wine.fetch_failed", &[("error", &format!("{e:#}"))])
                            }
                        };
                        if let Some(l) = limited {
                            this.limited_until = Some(l.reset);
                        }
                        match this.lists.get(&kind) {
                            Some(ListState::Loaded(_)) if limited.is_some() || bad_token => {
                                let title = t_args(
                                    "manage.wine.refresh_failed",
                                    &[("source", source_label(kind))],
                                );
                                let note = if bad_token {
                                    Notification::error(message).title(title)
                                } else {
                                    Notification::warning(message).title(title)
                                }
                                .action(|_, _, cx| {
                                    Button::new("wine-rate-limit-add-token")
                                        .small()
                                        .ghost()
                                        .label(t("manage.github.add_token"))
                                        .on_click(cx.listener(|note, _, window, cx| {
                                            cx.stop_propagation();
                                            crate::common::open_github_token_settings(cx);
                                            note.dismiss(window, cx);
                                        }))
                                });
                                window.push_notification(note, cx);
                            }
                            Some(ListState::Loaded(_)) => notify_error(
                                t_args(
                                    "manage.wine.refresh_failed",
                                    &[("source", source_label(kind))],
                                ),
                                &e,
                                window,
                                cx,
                            ),
                            _ => {
                                this.lists.insert(
                                    kind,
                                    ListState::Failed {
                                        message,
                                        github_token_hint: limited.is_some() || bad_token,
                                    },
                                );
                            }
                        }
                    }
                }
                cx.notify();
            });
        });
        self.list_tasks.insert(kind, handle);
    }

    pub(super) fn load_system(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.system.is_none() {
            self.system = Some(SystemState::Loading);
        }
        let b = backend(cx);
        let app = b.settings.app();
        let custom = app.custom_wine_paths.clone();
        let available: HashSet<&'static str> = ReleaseKind::available()
            .iter()
            .map(|k| k.type_str())
            .collect();
        let task = irori_ui::run(cx, async move {
            let (installs, pinned_games) = futures::join!(
                irori_runtime::wine_installations(&app),
                b.wine_pinned_games()
            );
            let cached = irori_core::task::spawn_blocking(manager::cached_releases)
                .await
                .unwrap_or_default();
            let mut managed: Vec<Release> = cached
                .into_iter()
                .filter(|r| r.installed() && available.contains(r.kind.as_str()))
                .collect();
            irori_core::util::sort_by(&mut managed, |a, b| {
                b.is_latest()
                    .cmp(&a.is_latest())
                    .then_with(|| {
                        b.has_update
                            .unwrap_or(false)
                            .cmp(&a.has_update.unwrap_or(false))
                    })
                    .then_with(|| natural_desc(&a.version, &b.version))
            });
            let mut own = vec![Paths::get().tools_dir()];
            let configured_compat = app.compat_tools_path.trim();
            if !configured_compat.is_empty() {
                own.push(irori_core::paths::expand_home(configured_compat));
            }
            let detected = group(&exclude_managed(&installs, &managed), &custom, &own);
            let limited_until = release_checks::exhausted_until(irori_core::util::unix_now());
            Ok((managed, detected, installs, pinned_games, limited_until))
        });
        self.system_task = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok((managed, detected, all_installs, pinned_games, limited_until)) = task.await
            else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let buckets = origin_buckets(&managed, &detected);
                this.origin_filter = buckets.sanitize(this.origin_filter);
                this.limited_until = limited_until;
                this.system = Some(SystemState::Loaded {
                    managed,
                    detected,
                    all_installs,
                    pinned_games,
                });
                this.sync_default_select(window, cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn add_custom_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.wine.custom.prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let path = path.to_string_lossy().into_owned();
            let _ = this.update_in(cx, |_, _, cx| {
                backend_op(cx, move |b| {
                    b.settings.update_app(|s| {
                        if !s.custom_wine_paths.contains(&path) {
                            s.custom_wine_paths.push(path);
                        }
                    });
                    b.bus.emit(Event::WineVersionsChanged);
                });
            });
        })
        .detach();
    }
}
