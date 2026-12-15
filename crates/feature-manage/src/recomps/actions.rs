//! Store handle, host-adaptive compatibility badges, and smart 1-click
//! install orchestration for the Stores -> Recomp tab.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, Global, Hsla, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, rems,
};
use irori_core::settings::{RecompLayout, RecompSortPref};
use irori_core::{GameId, HostPlatform, Runner};
use irori_recomp::{DetectedCopy, RecompStore};
use irori_recomp_api::CatalogEntry;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{
    ICON_CONTRAST, MenuItemTone, TEXT_CONTRAST, danger_menu_item, legible, styled_menu_item,
};
use irori_ui::surface::hairline_color;
use irori_ui::{Route, backend, models, navigate, web_url};

use crate::common::{backend_op, notify_error, notify_success};

use super::detail::open_detail_dialog;
use super::query::GroupState;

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
        Self::Rating,
        Self::Downloads,
        Self::Updated,
        Self::Alpha,
    ];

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

#[derive(Debug, Clone)]
pub(crate) struct DisplayGroup {
    pub title: String,
    pub why: Option<String>,
    pub primary: Arc<CatalogEntry>,
    pub alternatives: Vec<Arc<CatalogEntry>>,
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

/// Translucent tonal capsule badge with legible foreground ink in both dark and
/// light themes.
pub(crate) fn badge_pill(
    tone: Hsla,
    icon: Option<IconName>,
    label: SharedString,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let fg = legible(
        tone,
        &[theme.secondary, theme.background],
        TEXT_CONTRAST,
        cx,
    );
    h_flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(tone.opacity(0.14))
        .border_1()
        .border_color(tone.opacity(0.38))
        .text_xs()
        .font_medium()
        .text_color(fg)
        .when_some(icon, |row, ic| {
            row.child(Icon::new(ic).size(rems(0.72)).text_color(fg))
        })
        .child(label)
        .into_any_element()
}

/// Hairline neutral capsule badge for console origin, version, star count, or
/// feature metadata.
pub(crate) fn neutral_pill(label: impl Into<SharedString>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let hairline = hairline_color(cx);
    div()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(theme.muted.opacity(0.55))
        .border_1()
        .border_color(hairline)
        .text_xs()
        .font_medium()
        .text_color(theme.muted_foreground)
        .child(label.into())
        .into_any_element()
}

/// Host-adaptive compatibility capsule with soft tinted contrast that stays
/// legible on both dark and light themes. Windows stays clean with no clutter.
pub(crate) fn compat_tag(entry: &CatalogEntry, cx: &App) -> Option<AnyElement> {
    let (success, warning) = {
        let theme = cx.theme();
        (theme.success, theme.warning)
    };
    match HostPlatform::current() {
        HostPlatform::Windows => None,
        HostPlatform::Linux => {
            if entry.supports_system("linux") {
                Some(badge_pill(
                    success,
                    Some(IconName::Check),
                    t("manage.recomps.badge.linux_native"),
                    cx,
                ))
            } else {
                Some(badge_pill(
                    warning,
                    Some(IconName::Layers),
                    t("manage.recomps.badge.windows_proton"),
                    cx,
                ))
            }
        }
        HostPlatform::Mac => {
            if entry.supports_system("macos") {
                Some(badge_pill(
                    success,
                    Some(IconName::Check),
                    t("manage.recomps.badge.macos_native"),
                    cx,
                ))
            } else {
                Some(badge_pill(
                    warning,
                    Some(IconName::Layers),
                    t("manage.recomps.badge.windows_wine"),
                    cx,
                ))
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

pub(crate) fn runtime_dot_label(entry: &CatalogEntry) -> Option<(bool, SharedString)> {
    match HostPlatform::current() {
        HostPlatform::Windows => None,
        HostPlatform::Linux => {
            if is_native_on_host(entry) {
                Some((true, t("manage.recomps.badge.linux_native")))
            } else if entry.supports_system("windows") {
                Some((false, t("manage.recomps.badge.windows_proton")))
            } else {
                None
            }
        }
        HostPlatform::Mac => {
            if is_native_on_host(entry) {
                Some((true, t("manage.recomps.badge.macos_native")))
            } else if entry.supports_system("windows") {
                Some((false, t("manage.recomps.badge.windows_wine")))
            } else {
                None
            }
        }
    }
}

/// Toggle whether `app_id` is bookmarked in `ui.recomps.favorites`.
pub(crate) fn toggle_recomp_favorite(app_id: String, cx: &App) {
    backend_op(cx, move |b| {
        b.settings.update_app(|s| {
            let favs = &mut s.ui.recomps.favorites;
            if let Some(pos) = favs.iter().position(|id| id == &app_id) {
                favs.remove(pos);
            } else {
                favs.push(app_id);
            }
        });
    });
}

/// Whether `app_id` is currently saved in `ui.recomps.favorites`.
pub(crate) fn is_recomp_favorite(app_id: &str, cx: &App) -> bool {
    models(cx)
        .settings
        .read(cx)
        .app
        .ui
        .recomps
        .favorites
        .iter()
        .any(|id| id == app_id)
}

fn entry_needs_copy(entry: &CatalogEntry) -> bool {
    entry.requirement_text().is_some()
        || !matches!(
            entry.file_mode(),
            irori_recomp_api::FileMode::None | irori_recomp_api::FileMode::Unknown
        )
}

pub(crate) fn status_indicator(
    entry: &CatalogEntry,
    state: GroupState<'_>,
    cx: &App,
) -> AnyElement {
    let (muted, success, warning) = {
        let theme = cx.theme();
        (theme.muted_foreground, theme.success, theme.warning)
    };
    if entry.soon {
        return badge_pill(
            warning,
            Some(IconName::Clock),
            t("manage.recomps.badge.coming_soon"),
            cx,
        );
    }
    if state.status == CardStatus::Installed && state.pending_setup {
        return badge_pill(
            warning,
            Some(IconName::TriangleAlert),
            t("manage.recomps.badge.setup_needed"),
            cx,
        );
    }
    if !entry_needs_copy(entry) {
        return badge_pill(
            success,
            Some(IconName::CircleCheck),
            t("manage.recomps.badge.standalone"),
            cx,
        );
    }
    if let Some(copy) = state.detected_copy {
        return badge_pill(
            success,
            Some(IconName::Check),
            SharedString::from(copy.source_badge()),
            cx,
        );
    }
    div()
        .text_xs()
        .text_color(muted)
        .child(t("manage.recomps.badge.needs_copy"))
        .into_any_element()
}

pub(crate) fn action_button(
    state: GroupState<'_>,
    id_prefix: &str,
    primary_install: bool,
) -> AnyElement {
    let entry = state.active_entry;
    let btn_id = ElementId::Name(format!("{id_prefix}-act-{}", entry.id).into());
    if entry.soon {
        let url = entry
            .repo_url()
            .or_else(|| entry.about.as_ref().and_then(|a| a.url.clone()));
        return Button::new(btn_id)
            .outline()
            .small()
            .rounded_full()
            .icon(IconName::ExternalLink)
            .label(t("manage.recomps.action.repository"))
            .disabled(url.is_none())
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                if let Some(u) = url.as_deref().and_then(irori_ui::web_url) {
                    cx.open_url(&u);
                }
            })
            .into_any_element();
    }
    match state.status {
        CardStatus::Installed => {
            let gid = GameId::new(Runner::Recomp, entry.id.clone());
            Button::new(btn_id)
                .primary()
                .small()
                .rounded_full()
                .icon(IconName::Play)
                .label(t("manage.recomps.action.play"))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    irori_ui::hooks::play_game(gid.clone(), window, cx);
                })
                .into_any_element()
        }
        CardStatus::Busy => Button::new(btn_id)
            .outline()
            .small()
            .rounded_full()
            .disabled(true)
            .loading(true)
            .label(t("manage.recomps.action.installing"))
            .into_any_element(),
        CardStatus::Available => {
            let e = entry.clone();
            let mut btn = Button::new(btn_id)
                .small()
                .rounded_full()
                .icon(IconName::Download)
                .label(t("manage.recomps.action.install"))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    trigger_one_click_install(e.clone(), window, cx);
                });
            btn = if primary_install {
                btn.primary()
            } else {
                btn.outline()
            };
            btn.into_any_element()
        }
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
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_card_menu(
    mut menu: PopupMenu,
    group: DisplayGroup,
    origin_label: Option<String>,
    active_entry: CatalogEntry,
    status: CardStatus,
    pending_setup: bool,
    detected_copy: Option<DetectedCopy>,
    is_favorite: bool,
    cx: &App,
) -> PopupMenu {
    let id = GameId::new(Runner::Recomp, active_entry.id.clone());
    let detail_group = group.clone();
    let detail_origin = origin_label.clone();
    let detail_copy = detected_copy.clone();
    let fav_id = group.primary.id.clone();
    let repo_url = active_entry.repo_url().and_then(|u| web_url(&u));

    let theme = cx.theme();
    let popover_bg = [theme.popover];
    let tint = |c: Hsla| legible(c, &popover_bg, ICON_CONTRAST, cx);
    let primary_ic = tint(theme.primary);
    let info_ic = tint(theme.info);
    let warning_ic = tint(theme.warning);
    let danger_ic = tint(theme.danger);
    let muted_ic = theme.muted_foreground;
    let fav_label = if is_favorite {
        t("manage.recomps.action.unfavorite")
    } else {
        t("manage.recomps.action.favorite")
    };
    let fav_icon = if is_favorite {
        Icon::new(IconName::StarFill).text_color(warning_ic)
    } else {
        Icon::new(IconName::Star).text_color(muted_ic)
    };

    match status {
        CardStatus::Installed => {
            let play_id = id.clone();
            let play_label = if pending_setup {
                t("manage.recomps.action.set_up_files")
            } else {
                t("manage.recomps.action.play")
            };
            let play_icon = if pending_setup {
                Icon::new(IconName::FolderOpen).text_color(warning_ic)
            } else {
                Icon::new(IconName::Play).text_color(primary_ic)
            };
            let page_id = id.clone();
            let uninstall_id = id.clone();
            let install_dir = recomp_store(cx).and_then(|s| s.install_dir(&active_entry.id));

            menu = menu
                .item(
                    styled_menu_item(play_label, play_icon, MenuItemTone::Primary, None, false)
                        .on_click(move |_, window, cx| {
                            irori_ui::hooks::play_game(play_id.clone(), window, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(t("manage.recomps.detail.open_page"))
                        .icon(Icon::new(IconName::Gamepad2).text_color(info_ic))
                        .on_click(move |_, _, cx| {
                            navigate(Route::Game(page_id.clone()), cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(fav_label)
                        .icon(fav_icon)
                        .on_click(move |_, _, cx| {
                            toggle_recomp_favorite(fav_id.clone(), cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(t("manage.recomps.menu.details"))
                        .icon(Icon::new(IconName::Info).text_color(muted_ic))
                        .on_click(move |_, window, cx| {
                            open_detail_dialog(
                                detail_group.clone(),
                                detail_origin.clone(),
                                detail_copy.clone(),
                                window,
                                cx,
                            );
                        }),
                )
                .separator();

            if let Some(dir) = install_dir {
                menu = menu.item(
                    PopupMenuItem::new(t("manage.recomps.menu.open_folder"))
                        .icon(Icon::new(IconName::FolderOpen).text_color(warning_ic))
                        .on_click(move |_, _, cx| cx.reveal_path(&dir)),
                );
            }
            if let Some(url) = repo_url {
                menu = menu.item(
                    PopupMenuItem::new(t("manage.recomps.detail.source_repo"))
                        .icon(Icon::new(IconName::ExternalLink).text_color(info_ic))
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
            menu = menu.item(
                danger_menu_item(
                    t("manage.recomps.menu.uninstall"),
                    Icon::new(IconName::Trash).text_color(danger_ic),
                    false,
                )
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
                    styled_menu_item(
                        t("manage.recomps.action.install"),
                        Icon::new(IconName::Download).text_color(primary_ic),
                        MenuItemTone::Primary,
                        None,
                        false,
                    )
                    .on_click(move |_, window, cx| {
                        trigger_one_click_install(entry_install.clone(), window, cx);
                    }),
                )
                .item(
                    PopupMenuItem::new(t("manage.recomps.detail.install_options"))
                        .icon(Icon::new(IconName::SlidersHorizontal).text_color(muted_ic))
                        .on_click(move |_, window, cx| {
                            irori_ui::hooks::install_game(opts_id.clone(), window, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(fav_label)
                        .icon(fav_icon)
                        .on_click(move |_, _, cx| {
                            toggle_recomp_favorite(fav_id.clone(), cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(t("manage.recomps.menu.details"))
                        .icon(Icon::new(IconName::Info).text_color(muted_ic))
                        .on_click(move |_, window, cx| {
                            open_detail_dialog(
                                detail_group.clone(),
                                detail_origin.clone(),
                                detail_copy.clone(),
                                window,
                                cx,
                            );
                        }),
                );
            if let Some(url) = repo_url {
                menu = menu.separator().item(
                    PopupMenuItem::new(t("manage.recomps.detail.source_repo"))
                        .icon(Icon::new(IconName::ExternalLink).text_color(info_ic))
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
        }
        CardStatus::Busy => {
            menu =
                menu.item(PopupMenuItem::new(fav_label).icon(fav_icon).on_click(
                    move |_, _, cx| {
                        toggle_recomp_favorite(fav_id.clone(), cx);
                    },
                ))
                .item(
                    PopupMenuItem::new(t("manage.recomps.menu.details"))
                        .icon(Icon::new(IconName::Info).text_color(muted_ic))
                        .on_click(move |_, window, cx| {
                            open_detail_dialog(
                                detail_group.clone(),
                                detail_origin.clone(),
                                detail_copy.clone(),
                                window,
                                cx,
                            );
                        }),
                );
            if let Some(url) = repo_url {
                menu = menu.separator().item(
                    PopupMenuItem::new(t("manage.recomps.detail.source_repo"))
                        .icon(Icon::new(IconName::ExternalLink).text_color(info_ic))
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
        }
    }
    menu
}
