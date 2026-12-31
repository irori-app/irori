//! Store handle, host-adaptive compatibility badges, and smart 1-click
//! install orchestration for the Stores -> Recomp tab.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use gpui_kit::{AnyElement, App, ElementId, Hsla, IntoElement, SharedString, Styled as _, Window};
use irori_core::{GameId, HostPlatform, Runner};
use irori_settings_schema::settings::{RecompLayout, RecompSortPref};
use irori_ui::components::{PillTone, pill_div};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::recomp::{CatalogEntry, DetectedCopy, FileMode, RecompPort};
use irori_ui::style::{ICON_CONTRAST, MenuItemTone, danger_menu_item, legible, styled_menu_item};
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate, web_url};

use crate::common::{backend_op, muted_xs, notify_error, notify_success};

use super::detail::open_detail_dialog;
use super::query::GroupState;

/// Give the management screens the [`RecompPort`] handle.
pub fn install_recomp_store(store: Arc<dyn RecompPort>, cx: &mut App) {
    irori_ui::store_ports::install_recomp_port(Some(store), cx);
}

pub(crate) fn recomp_store(cx: &App) -> Option<Arc<dyn RecompPort>> {
    irori_ui::store_ports::recomp_port(cx)
}

pub(crate) type RecompSort = RecompSortPref;
pub(crate) type ViewMode = RecompLayout;

pub(crate) const ALL_SORTS: [RecompSort; 5] = [
    RecompSort::Popular,
    RecompSort::Rating,
    RecompSort::Downloads,
    RecompSort::Updated,
    RecompSort::Alpha,
];

pub(crate) fn sort_label(sort: RecompSort) -> SharedString {
    match sort {
        RecompSort::Popular => t("manage.recomps.sort.popular"),
        RecompSort::Downloads => t("manage.recomps.sort.downloads"),
        RecompSort::Rating => t("manage.recomps.sort.rating"),
        RecompSort::Updated => t("manage.recomps.sort.updated"),
        RecompSort::Alpha => t("manage.recomps.sort.alpha"),
    }
}

pub(crate) fn layout_label(mode: ViewMode) -> SharedString {
    match mode {
        ViewMode::Grid => t("manage.recomps.layout.grid"),
        ViewMode::Wide => t("manage.recomps.layout.wide"),
        ViewMode::List => t("manage.recomps.layout.list"),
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
        CardStatus::Installed
    } else {
        CardStatus::Available
    }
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

pub(crate) fn badge_pill(
    tone: Hsla,
    icon: Option<IconName>,
    label: SharedString,
    cx: &App,
) -> AnyElement {
    pill_div(label, PillTone::Custom(tone), icon, false, cx).into_any_element()
}

pub(crate) fn neutral_pill(label: impl Into<SharedString>, cx: &App) -> AnyElement {
    pill_div(label.into(), PillTone::Neutral, None, false, cx).into_any_element()
}

fn host_compat_info(entry: &CatalogEntry, require_windows: bool) -> Option<(bool, SharedString)> {
    let (native_label, compat_label) = match HostPlatform::current() {
        HostPlatform::Windows => return None,
        HostPlatform::Linux => (
            t("manage.recomps.badge.linux_native"),
            t("manage.recomps.badge.windows_proton"),
        ),
        HostPlatform::Mac => (
            t("manage.recomps.badge.macos_native"),
            t("manage.recomps.badge.windows_wine"),
        ),
    };
    if is_native_on_host(entry) {
        Some((true, native_label))
    } else if !require_windows || entry.supports_system("windows") {
        Some((false, compat_label))
    } else {
        None
    }
}

pub(crate) fn runtime_dot_label(entry: &CatalogEntry) -> Option<(bool, SharedString)> {
    host_compat_info(entry, true)
}

pub(crate) fn compat_tag(entry: &CatalogEntry, cx: &App) -> Option<AnyElement> {
    let c = UiColors::of(cx);
    let (native, label) = host_compat_info(entry, false)?;
    let (tone, icon) = if native {
        (c.success, IconName::Check)
    } else {
        (c.warning, IconName::Layers)
    };
    Some(badge_pill(tone, Some(icon), label, cx))
}

pub(crate) fn format_stars(stars: u64) -> String {
    if stars >= 1000 {
        format!("{:.1}k ★", stars as f64 / 1000.0)
    } else {
        format!("{stars} ★")
    }
}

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

/// Shared inline ghost star button used by wide cards, list rows, and the detail modal footer.
pub(crate) fn inline_fav_button(
    id: ElementId,
    fav_id: String,
    is_favorite: bool,
    small: bool,
    stop_prop: bool,
    cx: &App,
) -> Button {
    let c = UiColors::of(cx);
    let fav_icon = if is_favorite {
        Icon::new(IconName::StarFill).text_color(c.warning)
    } else {
        Icon::new(IconName::Star).text_color(c.muted)
    };
    let fav_tip = if is_favorite {
        t("manage.recomps.action.unfavorite")
    } else {
        t("manage.recomps.action.favorite")
    };
    let btn = Button::new(id)
        .ghost()
        .compact()
        .rounded_full()
        .icon(fav_icon)
        .tooltip(fav_tip.clone())
        .accessibility_label(fav_tip)
        .on_click(move |_, _, cx| {
            if stop_prop {
                cx.stop_propagation();
            }
            toggle_recomp_favorite(fav_id.clone(), cx);
        });
    if small { btn.small() } else { btn.xsmall() }
}

pub(crate) fn is_info_only(entry: &CatalogEntry) -> bool {
    !entry.soon && entry.builds.is_empty()
}

pub(crate) fn is_installable_candidate(entry: &CatalogEntry) -> bool {
    !entry.builds.is_empty() || entry.unbaked_native_build
}

fn entry_needs_copy(entry: &CatalogEntry) -> bool {
    entry.requirement_text().is_some()
        || !matches!(entry.file_mode(), FileMode::None | FileMode::Unknown)
}

pub(crate) fn status_indicator(
    entry: &CatalogEntry,
    state: GroupState<'_>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    if entry.soon {
        return badge_pill(
            c.warning,
            Some(IconName::Clock),
            t("manage.recomps.badge.coming_soon"),
            cx,
        );
    }
    if state.status == CardStatus::Installed && state.pending_setup {
        return badge_pill(
            c.warning,
            Some(IconName::TriangleAlert),
            t("manage.recomps.badge.setup_needed"),
            cx,
        );
    }
    if is_info_only(entry) {
        return badge_pill(
            c.info,
            Some(IconName::Info),
            t("manage.recomps.badge.directory"),
            cx,
        );
    }
    if !entry_needs_copy(entry) {
        return badge_pill(
            c.success,
            Some(IconName::CircleCheck),
            t("manage.recomps.badge.standalone"),
            cx,
        );
    }
    if let Some(copy) = state.detected_copy {
        return badge_pill(
            c.success,
            Some(IconName::Check),
            SharedString::from(copy.source_badge()),
            cx,
        );
    }
    muted_xs(t("manage.recomps.badge.needs_copy"), cx).into_any_element()
}

/// Unified CTA button for poster overlays, hero showcase cards, wide cards, and list rows.
pub(crate) fn recomp_cta_button(
    state: GroupState<'_>,
    id_prefix: &str,
    primary_install: bool,
    overlay_full_width: bool,
    setup_aware: bool,
) -> AnyElement {
    let entry = state.active_entry;
    let btn_id = ElementId::Name(format!("{id_prefix}-act-{}", entry.id).into());
    let style = |b: Button| {
        if overlay_full_width {
            b.w_full().px_4().rounded_full().shadow_md()
        } else {
            b.small().rounded_full()
        }
    };
    if entry.soon {
        let url = entry
            .repo_url()
            .or_else(|| entry.about.as_ref().and_then(|a| a.url.clone()));
        return style(Button::new(btn_id).outline())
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
            let label = if setup_aware && state.pending_setup {
                t("manage.recomps.action.set_up_files")
            } else {
                t("manage.recomps.action.play")
            };
            style(Button::new(btn_id).primary())
                .icon(IconName::Play)
                .label(label)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    irori_ui::hooks::play_game(gid.clone(), window, cx);
                })
                .into_any_element()
        }
        CardStatus::Busy => style(Button::new(btn_id).outline())
            .disabled(true)
            .loading(true)
            .label(t("manage.recomps.action.installing"))
            .into_any_element(),
        CardStatus::Available if is_info_only(entry) => {
            if entry.unbaked_slug.is_some() {
                return style(Button::new(btn_id).outline())
                    .icon(IconName::Info)
                    .label(t("manage.recomps.action.details"))
                    .into_any_element();
            }
            let url = entry
                .repo_url()
                .or_else(|| entry.source_links.first().map(|(_, u)| u.clone()))
                .or_else(|| entry.about.as_ref().and_then(|a| a.url.clone()));
            style(Button::new(btn_id).outline())
                .icon(IconName::ExternalLink)
                .label(t("manage.recomps.action.repository"))
                .disabled(url.is_none())
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    if let Some(u) = url.as_deref().and_then(irori_ui::web_url) {
                        cx.open_url(&u);
                    }
                })
                .into_any_element()
        }
        CardStatus::Available => {
            let e = entry.clone();
            let base = if primary_install {
                Button::new(btn_id).primary()
            } else {
                Button::new(btn_id).outline()
            };
            style(base)
                .icon(IconName::Download)
                .label(t("manage.recomps.action.install"))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    trigger_one_click_install(e.clone(), window, cx);
                })
                .into_any_element()
        }
    }
}

fn notify_install_result(res: anyhow::Result<()>, title: &str, window: &mut Window, cx: &mut App) {
    match res {
        Ok(()) => notify_success(
            t_args("manage.recomps.queued", &[("title", title)]),
            window,
            cx,
        ),
        Err(e) => notify_error(
            t_args("manage.recomps.install_failed", &[("title", title)]),
            &e,
            window,
            cx,
        ),
    }
}

fn run_default_install(
    b: irori_services::Backend,
    id: GameId,
    title: String,
    window: &mut Window,
    cx: &mut App,
) {
    let task = irori_ui::run(cx, async move { b.install_with_defaults(&id).await });
    window
        .spawn(cx, async move |cx| {
            let res = task.await;
            let _ = cx.update(|w, cx| notify_install_result(res, &title, w, cx));
        })
        .detach();
}

/// Smart 1-click install: queues immediately with defaults when native or when
/// Wine/Proton is already present on Linux/macOS; opens `InstallSheet` only if
/// a Windows-only port lacks a Wine runtime.
pub(crate) fn trigger_one_click_install(entry: CatalogEntry, window: &mut Window, cx: &mut App) {
    if entry.soon {
        return;
    }
    let id = GameId::new(Runner::Recomp, entry.id.clone());
    let title = entry.name.clone();
    let b = backend(cx);

    if is_native_on_host(&entry) || cfg!(windows) {
        run_default_install(b, id, title, window, cx);
        return;
    }

    let app = b.settings.app();
    let probe = irori_ui::run(cx, async move {
        let wines = irori_runtime::wine_installations_with_sources(&app).await;
        Ok(wines.into_iter().next().map(|(w, _)| w))
    });
    window
        .spawn(cx, async move |cx| {
            let Some(wine) = probe.await.ok().flatten() else {
                let _ = cx.update(|w, cx| irori_ui::hooks::install_game(id.clone(), w, cx));
                return;
            };
            let _ = cx.update(|w, cx| {
                if b.settings.app().game.wine_version.bin.is_empty()
                    && let Ok(val) = serde_json::to_value(&wine)
                {
                    b.settings.set_game_value(&id, "wineVersion", Some(val));
                }
                run_default_install(b, id, title, w, cx);
            });
        })
        .detach();
}

pub(crate) struct CardMenuSpec {
    pub group: DisplayGroup,
    pub origin_label: Option<String>,
    pub active_entry: CatalogEntry,
    pub status: CardStatus,
    pub pending_setup: bool,
    pub detected_copy: Option<DetectedCopy>,
    pub is_favorite: bool,
}

/// Build the right-click context menu for any storefront card or list row.
pub(crate) fn build_card_menu(mut menu: PopupMenu, spec: CardMenuSpec, cx: &App) -> PopupMenu {
    let id = GameId::new(Runner::Recomp, spec.active_entry.id.clone());
    let fav_id = spec.group.primary.id.clone();
    let repo_url = spec.active_entry.repo_url().and_then(|u| web_url(&u));

    let theme = cx.theme();
    let popover_bg = [theme.popover];
    let tint = |c: Hsla| legible(c, &popover_bg, ICON_CONTRAST, cx);
    let (primary_ic, info_ic, warning_ic, danger_ic, muted_ic) = (
        tint(theme.primary),
        tint(theme.info),
        tint(theme.warning),
        tint(theme.danger),
        theme.muted_foreground,
    );

    let fav_item = PopupMenuItem::new(if spec.is_favorite {
        t("manage.recomps.action.unfavorite")
    } else {
        t("manage.recomps.action.favorite")
    })
    .icon(if spec.is_favorite {
        Icon::new(IconName::StarFill).text_color(warning_ic)
    } else {
        Icon::new(IconName::Star).text_color(muted_ic)
    })
    .on_click(move |_, _, cx| toggle_recomp_favorite(fav_id.clone(), cx));

    let (d_group, d_origin, d_copy) = (spec.group, spec.origin_label, spec.detected_copy);
    let details_item = PopupMenuItem::new(t("manage.recomps.menu.details"))
        .icon(Icon::new(IconName::Info).text_color(muted_ic))
        .on_click(move |_, window, cx| {
            open_detail_dialog(
                d_group.clone(),
                d_origin.clone(),
                d_copy.clone(),
                window,
                cx,
            );
        });

    match spec.status {
        CardStatus::Installed => {
            let (play_id, page_id) = (id.clone(), id.clone());
            let (play_label, play_icon) = if spec.pending_setup {
                (
                    t("manage.recomps.action.set_up_files"),
                    Icon::new(IconName::FolderOpen).text_color(warning_ic),
                )
            } else {
                (
                    t("manage.recomps.action.play"),
                    Icon::new(IconName::Play).text_color(primary_ic),
                )
            };
            menu = menu
                .item(
                    styled_menu_item(play_label, play_icon, MenuItemTone::Primary, None, false)
                        .on_click(move |_, w, cx| {
                            irori_ui::hooks::play_game(play_id.clone(), w, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(t("manage.recomps.detail.open_page"))
                        .icon(Icon::new(IconName::Gamepad2).text_color(info_ic))
                        .on_click(move |_, _, cx| navigate(Route::Game(page_id.clone()), cx)),
                );
        }
        CardStatus::Available if spec.active_entry.soon || is_info_only(&spec.active_entry) => {}
        CardStatus::Available => {
            let (entry_install, opts_id) = (spec.active_entry.clone(), id.clone());
            menu = menu
                .item(
                    styled_menu_item(
                        t("manage.recomps.action.install"),
                        Icon::new(IconName::Download).text_color(primary_ic),
                        MenuItemTone::Primary,
                        None,
                        false,
                    )
                    .on_click(move |_, w, cx| {
                        trigger_one_click_install(entry_install.clone(), w, cx);
                    }),
                )
                .item(
                    PopupMenuItem::new(t("manage.recomps.detail.install_options"))
                        .icon(Icon::new(IconName::SlidersHorizontal).text_color(muted_ic))
                        .on_click(move |_, w, cx| {
                            irori_ui::hooks::install_game(opts_id.clone(), w, cx);
                        }),
                );
        }
        CardStatus::Busy => {}
    }

    menu = menu.item(fav_item).item(details_item);

    let is_installed = spec.status == CardStatus::Installed;
    if is_installed || repo_url.is_some() {
        menu = menu.separator();
    }
    if is_installed
        && let Some(dir) = recomp_store(cx).and_then(|s| s.install_dir(&spec.active_entry.id))
    {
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
    if is_installed {
        menu = menu.item(
            danger_menu_item(
                t("manage.recomps.menu.uninstall"),
                Icon::new(IconName::Trash).text_color(danger_ic),
                false,
            )
            .on_click(move |_, w, cx| irori_ui::hooks::uninstall(id.clone(), w, cx)),
        );
    }
    menu
}
