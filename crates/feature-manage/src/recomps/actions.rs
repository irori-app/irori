//! Store handle, host-adaptive compatibility badges, and smart 1-click
//! install orchestration for the Stores -> Recomp tab.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::select::SelectItem;
use gpui_kit::component::tag::Tag;
use gpui_kit::{App, Global, ParentElement as _, SharedString, Window};
use irori_core::settings::{RecompLayout, RecompSortPref};
use irori_core::{GameId, HostPlatform, Runner};
use irori_recomp::RecompStore;
use irori_recomp_api::CatalogEntry;
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend, models, navigate, web_url};

use crate::common::{notify_error, notify_success};

use super::detail::open_detail_dialog;

struct RecompHandle(Arc<RecompStore>);
impl Global for RecompHandle {}

/// Give the management screens the concrete [`RecompStore`] handle.
pub fn install_recomp_store(store: Arc<RecompStore>, cx: &mut App) {
    cx.set_global(RecompHandle(store));
}

pub(crate) fn recomp_store(cx: &App) -> Option<Arc<RecompStore>> {
    cx.try_global::<RecompHandle>().map(|h| h.0.clone())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RecompSort {
    #[default]
    Popular,
    Downloads,
    Rating,
    Updated,
    Alpha,
}

impl RecompSort {
    pub(crate) const ALL: [Self; 5] = [
        Self::Popular,
        Self::Downloads,
        Self::Rating,
        Self::Updated,
        Self::Alpha,
    ];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Popular => "popular",
            Self::Downloads => "downloads",
            Self::Rating => "rating",
            Self::Updated => "updated",
            Self::Alpha => "alpha",
        }
    }

    pub(crate) fn from_id(s: &str) -> Self {
        match s {
            "downloads" => Self::Downloads,
            "rating" => Self::Rating,
            "updated" => Self::Updated,
            "alpha" => Self::Alpha,
            _ => Self::Popular,
        }
    }

    pub(crate) fn index(self) -> usize {
        Self::ALL.iter().position(|&s| s == self).unwrap_or(0)
    }

    pub(crate) fn label(self) -> SharedString {
        match self {
            Self::Popular => t("manage.recomps.sort.popular"),
            Self::Downloads => t("manage.recomps.sort.downloads"),
            Self::Rating => t("manage.recomps.sort.rating"),
            Self::Updated => t("manage.recomps.sort.updated"),
            Self::Alpha => t("manage.recomps.sort.alpha"),
        }
    }
}

impl From<RecompSortPref> for RecompSort {
    fn from(pref: RecompSortPref) -> Self {
        match pref {
            RecompSortPref::Popular => Self::Popular,
            RecompSortPref::Downloads => Self::Downloads,
            RecompSortPref::Rating => Self::Rating,
            RecompSortPref::Updated => Self::Updated,
            RecompSortPref::Alpha => Self::Alpha,
        }
    }
}

impl From<RecompSort> for RecompSortPref {
    fn from(sort: RecompSort) -> Self {
        match sort {
            RecompSort::Popular => Self::Popular,
            RecompSort::Downloads => Self::Downloads,
            RecompSort::Rating => Self::Rating,
            RecompSort::Updated => Self::Updated,
            RecompSort::Alpha => Self::Alpha,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ViewMode {
    #[default]
    Grid,
    Wide,
    List,
}

impl ViewMode {
    pub(crate) fn label(self) -> SharedString {
        match self {
            Self::Grid => t("manage.recomps.layout.grid"),
            Self::Wide => t("manage.recomps.layout.wide"),
            Self::List => t("manage.recomps.layout.list"),
        }
    }
}

impl From<RecompLayout> for ViewMode {
    fn from(layout: RecompLayout) -> Self {
        match layout {
            RecompLayout::Grid => Self::Grid,
            RecompLayout::Wide => Self::Wide,
            RecompLayout::List => Self::List,
        }
    }
}

impl From<ViewMode> for RecompLayout {
    fn from(mode: ViewMode) -> Self {
        match mode {
            ViewMode::Grid => Self::Grid,
            ViewMode::Wide => Self::Wide,
            ViewMode::List => Self::List,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SelectChoice {
    pub(crate) value: SharedString,
    pub(crate) title: SharedString,
}

impl SelectItem for SelectChoice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &SharedString {
        &self.value
    }
}

#[derive(Debug, Clone)]
pub(crate) struct DisplayGroup {
    pub title: String,
    pub why: Option<String>,
    pub primary: CatalogEntry,
    pub alternatives: Vec<CatalogEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CardStatus {
    Installed,
    Busy,
    Available,
}

pub(crate) fn is_recomp_installed(app_id: &str, cx: &App) -> bool {
    models(cx)
        .library
        .read(cx)
        .snapshot
        .games
        .iter()
        .any(|g| g.runner == Some(Runner::Recomp) && g.app_name == app_id)
}

pub(crate) fn card_status(app_id: &str, cx: &App) -> CardStatus {
    let id = GameId::new(Runner::Recomp, app_id);
    if models(cx)
        .downloads
        .read(cx)
        .queue
        .active
        .iter()
        .any(|item| item.id == id)
    {
        return CardStatus::Busy;
    }
    if is_recomp_installed(app_id, cx) {
        return CardStatus::Installed;
    }
    CardStatus::Available
}

pub(crate) fn host_system() -> &'static str {
    match HostPlatform::current() {
        HostPlatform::Linux => "linux",
        HostPlatform::Mac => "macos",
        HostPlatform::Windows => "windows",
    }
}

pub(crate) fn is_native_on_host(entry: &CatalogEntry) -> bool {
    entry.supports_system(host_system())
}

pub(crate) fn host_playable(entry: &CatalogEntry) -> bool {
    match HostPlatform::current() {
        HostPlatform::Windows => entry.supports_system("windows"),
        HostPlatform::Linux => entry.supports_system("linux") || entry.supports_system("windows"),
        HostPlatform::Mac => entry.supports_system("macos") || entry.supports_system("windows"),
    }
}

/// Host-adaptive compatibility tag. Windows stays clean with no badge clutter.
pub(crate) fn compat_tag(entry: &CatalogEntry) -> Option<Tag> {
    match HostPlatform::current() {
        HostPlatform::Windows => None,
        HostPlatform::Linux => {
            if entry.supports_system("linux") {
                Some(
                    Tag::success()
                        .xsmall()
                        .child(t("manage.recomps.badge.linux_native")),
                )
            } else {
                Some(
                    Tag::secondary()
                        .xsmall()
                        .child(t("manage.recomps.badge.windows_proton")),
                )
            }
        }
        HostPlatform::Mac => {
            if entry.supports_system("macos") {
                Some(
                    Tag::success()
                        .xsmall()
                        .child(t("manage.recomps.badge.macos_native")),
                )
            } else {
                Some(
                    Tag::secondary()
                        .xsmall()
                        .child(t("manage.recomps.badge.windows_wine")),
                )
            }
        }
    }
}

pub(crate) fn format_stars(stars: u64) -> String {
    if stars >= 1000 {
        format!("{:.1}k ★", stars as f64 / 1000.0)
    } else {
        format!("{stars} ★")
    }
}

/// Smart 1-click install: queues immediately with defaults when native or when
/// Wine/Proton is already present on Linux/macOS; opens `InstallSheet` (with
/// 1-click GE-Proton install) only if a Windows-only port lacks a Wine runtime.
pub(crate) fn trigger_one_click_install(entry: CatalogEntry, window: &mut Window, cx: &mut App) {
    let id = GameId::new(Runner::Recomp, entry.id.clone());
    let title = entry.name.clone();
    let needs_wine = !is_native_on_host(&entry) && !cfg!(windows);
    let b = backend(cx);

    if !needs_wine {
        let id_c = id.clone();
        let task = irori_ui::run(cx, async move { b.install_with_defaults(&id_c).await });
        window
            .spawn(cx, async move |cx| {
                let res = task.await;
                let _ = cx.update(|window, cx| match res {
                    Ok(()) => notify_success(
                        t_args("manage.recomps.queued", &[("title", &title)]),
                        window,
                        cx,
                    ),
                    Err(e) => notify_error(
                        t_args("manage.recomps.install_failed", &[("title", &title)]),
                        &e,
                        window,
                        cx,
                    ),
                });
            })
            .detach();
        return;
    }

    // Windows-only port on Linux/macOS: check installed Wine/Proton asynchronously.
    let app = b.settings.app();
    let probe = irori_ui::run(cx, async move {
        let wines = irori_runtime::wine_installations_with_sources(&app).await;
        Ok(wines.into_iter().next().map(|(w, _)| w))
    });
    window
        .spawn(cx, async move |cx| {
            let best_wine = probe.await.ok().flatten();
            let Some(wine) = best_wine else {
                let _ = cx.update(|window, cx| {
                    irori_ui::hooks::install_game(id.clone(), window, cx);
                });
                return;
            };
            let b_install = b.clone();
            let id_install = id.clone();
            let res = cx
                .update(|_, cx| {
                    if b.settings.app().game.wine_version.bin.is_empty()
                        && let Ok(val) = serde_json::to_value(&wine)
                    {
                        b.settings.set_game_value(&id, "wineVersion", Some(val));
                    }
                    irori_ui::run(cx, async move {
                        b_install.install_with_defaults(&id_install).await
                    })
                })
                .ok();
            let Some(task) = res else {
                return;
            };
            let outcome = task.await;
            let _ = cx.update(|window, cx| match outcome {
                Ok(()) => notify_success(
                    t_args("manage.recomps.queued", &[("title", &title)]),
                    window,
                    cx,
                ),
                Err(e) => notify_error(
                    t_args("manage.recomps.install_failed", &[("title", &title)]),
                    &e,
                    window,
                    cx,
                ),
            });
        })
        .detach();
}

/// Build the right-click context menu for any storefront card or list row.
pub(crate) fn build_card_menu(
    mut menu: PopupMenu,
    group: DisplayGroup,
    origin_label: Option<String>,
    active_entry: CatalogEntry,
    status: CardStatus,
    pending_setup: bool,
    cx: &App,
) -> PopupMenu {
    let id = GameId::new(Runner::Recomp, active_entry.id.clone());
    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let repo_url = active_entry.repo_url().and_then(|u| web_url(&u));

    match status {
        CardStatus::Installed => {
            let play_id = id.clone();
            let play_label = if pending_setup {
                t("manage.recomps.action.set_up_files")
            } else {
                t("manage.recomps.action.play")
            };
            let play_icon = if pending_setup {
                IconName::FolderOpen
            } else {
                IconName::Play
            };
            let page_id = id.clone();
            let uninstall_id = id.clone();
            let install_dir = recomp_store(cx).and_then(|s| s.install_dir(&active_entry.id));

            menu = menu
                .item(PopupMenuItem::new(play_label).icon(play_icon).on_click(
                    move |_, window, cx| {
                        irori_ui::hooks::play_game(play_id.clone(), window, cx);
                    },
                ))
                .item(
                    PopupMenuItem::new(t("manage.recomps.detail.open_page"))
                        .icon(IconName::Gamepad2)
                        .on_click(move |_, _, cx| {
                            navigate(Route::Game(page_id.clone()), cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(t("manage.recomps.menu.details")).on_click(
                        move |_, window, cx| {
                            open_detail_dialog(
                                detail_group.clone(),
                                detail_origin.clone(),
                                window,
                                cx,
                            );
                        },
                    ),
                )
                .separator();

            if let Some(dir) = install_dir {
                menu = menu.item(
                    PopupMenuItem::new(t("manage.recomps.menu.open_folder"))
                        .icon(IconName::FolderOpen)
                        .on_click(move |_, _, cx| cx.reveal_path(&dir)),
                );
            }
            if let Some(url) = repo_url {
                menu = menu.item(
                    PopupMenuItem::new(t("manage.recomps.detail.source_repo"))
                        .icon(IconName::ExternalLink)
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
            menu = menu.item(
                PopupMenuItem::new(t("manage.recomps.menu.uninstall"))
                    .icon(IconName::Trash)
                    .on_click(move |_, window, cx| {
                        irori_ui::hooks::uninstall(uninstall_id.clone(), window, cx);
                    }),
            );
        }
        CardStatus::Available => {
            let entry_install = active_entry.clone();
            let opts_id = id.clone();
            menu = menu
                .item(
                    PopupMenuItem::new(t("manage.recomps.action.install"))
                        .icon(IconName::Download)
                        .on_click(move |_, window, cx| {
                            trigger_one_click_install(entry_install.clone(), window, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(t("manage.recomps.detail.install_options")).on_click(
                        move |_, window, cx| {
                            irori_ui::hooks::install_game(opts_id.clone(), window, cx);
                        },
                    ),
                )
                .item(
                    PopupMenuItem::new(t("manage.recomps.menu.details")).on_click(
                        move |_, window, cx| {
                            open_detail_dialog(
                                detail_group.clone(),
                                detail_origin.clone(),
                                window,
                                cx,
                            );
                        },
                    ),
                );
            if let Some(url) = repo_url {
                menu = menu.separator().item(
                    PopupMenuItem::new(t("manage.recomps.detail.source_repo"))
                        .icon(IconName::ExternalLink)
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
        }
        CardStatus::Busy => {
            menu = menu.item(
                PopupMenuItem::new(t("manage.recomps.menu.details")).on_click(
                    move |_, window, cx| {
                        open_detail_dialog(detail_group.clone(), detail_origin.clone(), window, cx);
                    },
                ),
            );
            if let Some(url) = repo_url {
                menu = menu.separator().item(
                    PopupMenuItem::new(t("manage.recomps.detail.source_repo"))
                        .icon(IconName::ExternalLink)
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
        }
    }
    menu
}
