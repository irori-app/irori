//! Game page install-state loading and hero status strip (including first-launch
//! bundled redistributable offers).

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, InteractiveElement as _, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement as _, Styled, WeakEntity, Window, div,
    rems,
};
use irori_core::{ExtraInfo, GameId, GameInfo, InstallPlatform, Runner, StatusKind};
use irori_services_prefixes::PrefixServiceExt as _;
use irori_ui::components::ProgressSummary;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::GamePage;
use super::overlay::{self, EosOverlayPanel};
use super::ui::sm;
use crate::ops;

/// Cached per-game install/prefix display state resolved off the GPUI UI thread
/// so [`GamePage::render`] performs zero synchronous `settings.game()` reads or
/// `prefix_display_name()` canonicalizations per frame.
#[derive(Debug, Default, Clone)]
pub(crate) struct InstallDisplayCache {
    pub(crate) wine_name: Option<SharedString>,
    pub(crate) prefix_path: Option<PathBuf>,
    pub(crate) prefix_display_name: Option<SharedString>,
    pub(crate) auto_sync_saves: bool,
    pub(crate) has_target_exe: bool,
    pub(crate) hidden_detail_rows: Vec<String>,
}

fn compute_install_display(
    b: &irori_services::Backend,
    id: &GameId,
    game: &GameInfo,
) -> InstallDisplayCache {
    let settings = b.settings.game(id);
    let app = b.settings.app();
    let wine_name = settings
        .wine_version
        .is_set()
        .then(|| SharedString::from(settings.wine_version.name.clone()));
    let auto_sync_saves = settings.auto_sync_saves;
    let has_target_exe = !settings.target_exe.trim().is_empty();
    let proton = cfg!(target_os = "linux") && id.runner == Runner::Steam;
    let managed_wine = id.runner.manages_installs()
        && game
            .install
            .as_ref()
            .is_some_and(|i| game.is_installed && i.platform.needs_wine());
    let offers_wine = super::menu::offers_wine_submenu(
        id.runner.clone(),
        game.installed_platform(),
        irori_core::HostPlatform::current(),
    );
    let prefix_path = if offers_wine || managed_wine {
        Some(irori_runtime::prefix_path(&app, &settings, game))
    } else if proton {
        game.install_path()
            .and_then(|p| irori_runtime::protontricks::prefix_of(&p, &id.app_name))
    } else {
        None
    };
    let prefix_display_name = (!proton)
        .then(|| {
            prefix_path
                .as_deref()
                .and_then(|p| b.prefix_display_name(p).map(SharedString::from))
        })
        .flatten();
    let hidden_detail_rows = b
        .settings
        .overrides(id)
        .hidden_detail_rows()
        .unwrap_or_else(|| app.ui.hidden_detail_rows.clone());
    InstallDisplayCache {
        wine_name,
        prefix_path,
        prefix_display_name,
        auto_sync_saves,
        has_target_exe,
        hidden_detail_rows,
    }
}

impl GamePage {
    /// Resolve `InstallDisplayCache` off the UI thread, seeding
    /// `hidden_detail_rows` synchronously from in-memory cached settings so
    /// row visibility toggles update immediately without disk I/O.
    pub(super) fn load_install_display_cache(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.install_display.hidden_detail_rows =
            crate::detail_rows::effective_hidden(&self.id, cx);
        let Some(game) = self.game.clone() else {
            self.install_display.wine_name = None;
            self.install_display.prefix_path = None;
            self.install_display.prefix_display_name = None;
            self.install_display.auto_sync_saves = false;
            self.install_display.has_target_exe = false;
            return;
        };
        self.install_display_gen = self.install_display_gen.wrapping_add(1);
        let generation = self.install_display_gen;
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            let b2 = b.clone();
            b.spawn_blocking(move || compute_install_display(&b2, &id, &game))
                .await
                .map_err(anyhow::Error::from)
        });
        self.spawn_task(
            task,
            move |this, res, _, _| {
                if this.install_display_gen == generation
                    && let Ok(next) = res
                {
                    this.install_display = next;
                }
            },
            window,
            cx,
        );
    }

    #[cfg(test)]
    pub(crate) fn install_display_for_test(&self) -> &InstallDisplayCache {
        &self.install_display
    }
    /// Refresh install-derived state (disk size, availability, shortcuts,
    /// redistributables, launch options) when `is_installed` flips or when an
    /// installed game's install path or executable changes.
    pub(super) fn sync_install_state(
        &mut self,
        previous: Option<&GameInfo>,
        first: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let installed = self.game.as_ref().is_some_and(|g| g.is_installed);
        let location_changed = match (previous, self.game.as_deref()) {
            (Some(a), Some(b)) => {
                a.install.as_ref().map(|i| (&i.install_path, &i.executable))
                    != b.install.as_ref().map(|i| (&i.install_path, &i.executable))
            }
            _ => false,
        };
        if installed != self.was_installed || (installed && location_changed && !first) {
            self.was_installed = installed;
            if location_changed {
                self.measured_size = None;
            }
            self.load_install_state(window, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn install_path_for_test(&self) -> Option<std::path::PathBuf> {
        self.game.as_ref().and_then(|g| g.install_path())
    }

    #[cfg(test)]
    pub(crate) fn measured_size_for_test(&self) -> Option<u64> {
        self.measured_size
    }

    /// Data that depends on the game being installed.
    pub(super) fn load_install_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.game.clone() else {
            return;
        };
        self.overlay = overlay::applies(&game, cx).then(|| {
            let game = game.clone();
            cx.new(|cx| EosOverlayPanel::new(game, window, cx))
        });
        if game.is_installed && self.setup.is_none() {
            self.setup = irori_ui::hooks::game_setup(self.id.clone(), window, cx);
        }
        self.load_manuals(window, cx);
        if !game.is_installed {
            self.launch_options.clear();
            self.selected_option = None;
            self.files_available = true;
            self.shortcuts_exist = None;
            self.measured_size = None;
            self.needs_prepare = false;
            self.bundled_redists.clear();
            return;
        }
        let b = backend(cx);
        let id = self.id.clone();
        let browser = game.browser_url.is_some();
        let measure = game
            .install
            .as_ref()
            .is_some_and(|i| i.install_size_bytes == 0 && i.install_size.trim().is_empty());
        let task = irori_ui::run(cx, {
            let game = game.clone();
            async move {
                let store = b
                    .store(&id.runner)
                    .ok_or_else(|| crate::i18n::store_unavailable(id.runner.clone()))?;
                let options = store.launch_options(&id.app_name).await.unwrap_or_default();
                let available = browser || store.is_available(&id.app_name).await;
                let shortcuts = irori_extras::shortcuts::exists(&game).await;
                let size = match measure {
                    true => b.install_folder_size(&id).await,
                    false => None,
                };
                let needs_prepare = b.needs_prepare(&id).await;
                let bundled_redists = b.bundled_redists(&id).await;
                Ok((
                    options,
                    available,
                    shortcuts,
                    size,
                    needs_prepare,
                    bundled_redists,
                ))
            }
        });
        self.spawn_task(
            task,
            |this, res, window, cx| {
                let Ok((options, available, shortcuts, size, needs_prepare, bundled_redists)) = res
                else {
                    return;
                };
                this.files_available = available;
                this.shortcuts_exist = Some(shortcuts);
                this.measured_size = size;
                this.needs_prepare = needs_prepare;
                this.bundled_redists = bundled_redists;
                this.set_launch_options(options, window, cx);
            },
            window,
            cx,
        );
    }

    /// Discover local/eXo/GOG/ScreenScraper/custom manuals off the UI thread.
    pub(super) fn load_manuals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let id = self.id.clone();
        let extra_manual = self.extra.ready().and_then(|e| e.manual_path.clone());
        let task = irori_ui::state::run_infallible(cx, async move {
            b.metadata.discover_manuals(&id, extra_manual).await
        });
        self.spawn_task(
            task,
            |this, found, _, _| {
                if let Some(discovery) = found {
                    this.manuals = discovery;
                }
            },
            window,
            cx,
        );
    }

    /// 1-click manual action: open directly when 1 manual exists, else open picker modal.
    pub(super) fn open_manuals(&self, window: &mut Window, cx: &mut App) {
        if self.manuals.entries.len() == 1
            && let Some(only) = self.manuals.entries.first().cloned()
        {
            irori_ui_dialogs::manuals::open_manual_entry(only, window, cx);
            return;
        }
        let extra_manual = self.extra.ready().and_then(|e| e.manual_path.clone());
        irori_ui_dialogs::manuals::open_manuals_dialog_with(
            self.id.clone(),
            Some(self.manuals.clone()),
            extra_manual,
            window,
            cx,
        );
    }

    /// Progress, busy detail or hints below the actions.
    pub(super) fn render_status_line(
        &self,
        game: &GameInfo,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let m = models(cx);
        let status = m.statuses.read(cx).get(&self.id).cloned();
        if let Some(status) = status.filter(|s| {
            s.kind.is_busy() && !matches!(s.kind, StatusKind::Playing | StatusKind::Queued)
        }) {
            return Some(
                div()
                    .max_w(rems(36.))
                    .child(ProgressSummary::new("game-progress", status))
                    .into_any_element(),
            );
        }
        let c = UiColors::of(cx);
        let online = m.accounts.read(cx).online;
        let strip = |text: SharedString, color: gpui_kit::Hsla, small: bool| -> Div {
            let row = h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap_2()
                .text_color(color);
            (if small { row.text_xs() } else { row.text_sm() })
                .child(div().min_w_0().truncate().child(text))
        };
        if game.is_installed && !online && !game.can_run_offline {
            return Some(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .text_color(c.warning)
                    .child(Icon::new(IconName::WifiOff).small())
                    .child(t("game.page.offline_warning"))
                    .into_any_element(),
            );
        }
        if game.runner() == Runner::Sideload
            && !game.is_installed
            && !game.installable
            && game.browser_url.is_none()
        {
            return Some(render_sideload_uninstalled_status(game, c));
        }
        if !self.files_available && game.is_installed {
            let path = game
                .install_path()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            return Some(
                sm(
                    t_args("game.hero.files_missing", &[("path", &path)]),
                    c.warning,
                )
                .into_any_element(),
            );
        }
        if game.is_installed
            && game
                .install
                .as_ref()
                .is_some_and(|i| i.executable_ambiguous && !i.executable_user_chosen)
            && !self.install_display.has_target_exe
        {
            let id = self.id.clone();
            return Some(
                strip(t("game.hero.exe_ambiguous"), c.warning, false)
                    .child(
                        Button::new("choose-ambiguous-executable")
                            .small()
                            .outline()
                            .icon(IconName::AppWindow)
                            .label(t("game.hero.choose_exe"))
                            .on_click(move |_, window, cx| {
                                irori_ui_dialogs::exe_picker::open(id.clone(), None, window, cx);
                            }),
                    )
                    .into_any_element(),
            );
        }
        if needs_mac_steam_bottle_cta(
            cfg!(target_os = "macos"),
            game,
            self.extra.ready(),
            bottle_is_active(cx),
        ) {
            return Some(
                strip(t("game.steam_bottle.cta_hint"), c.muted, true)
                    .debug_selector(|| "game-mac-steam-bottle-cta".into())
                    .child(
                        Button::new("setup-mac-steam-bottle")
                            .small()
                            .outline()
                            .icon(IconName::Package)
                            .label(t("game.steam_bottle.cta_button"))
                            .on_click(|_, window, cx| {
                                irori_ui::hooks::open_steam_store(window, cx);
                            }),
                    )
                    .into_any_element(),
            );
        }
        let lib = m.library.read(cx);
        let played_before = lib.playtime_minutes(&self.id) > 0
            || lib
                .user
                .playtime
                .get(&self.id.key())
                .is_some_and(|r| r.extra_seconds > 0 || r.last_played.is_some());
        let matched_bundled: Vec<std::path::PathBuf> =
            if game.is_installed && !played_before && !self.bundled_dismissed {
                self.bundled_redists
                    .iter()
                    .filter(|r| {
                        !r.already_installed
                            && r.match_kind
                                == irori_services::troubleshoot::RedistMatch::RequiredByImports
                    })
                    .map(|r| r.rel_path.clone())
                    .collect()
            } else {
                Vec::new()
            };
        if !matched_bundled.is_empty() {
            let count = matched_bundled.len().to_string();
            let (id_install, id_choose, page) = (self.id.clone(), self.id.clone(), cx.entity());
            return Some(
                strip(
                    t_args("game.prepare.inline_matched", &[("count", &count)]),
                    c.muted,
                    true,
                )
                .child(
                    Button::new("install-matched-redists")
                        .small()
                        .outline()
                        .icon(IconName::Wrench)
                        .label(t_args("game.prepare.install_count", &[("count", &count)]))
                        .on_click(move |_, window, cx| {
                            ops::install_bundled_redists(
                                &id_install,
                                matched_bundled.clone(),
                                window,
                                cx,
                            )
                            .detach();
                        }),
                )
                .child(
                    Button::new("choose-bundled-redists")
                        .small()
                        .ghost()
                        .label(t("game.prepare.choose"))
                        .on_click(move |_, window, cx| {
                            crate::prepare_sheet::open_bundled_redists_sheet(
                                id_choose.clone(),
                                window,
                                cx,
                            );
                        }),
                )
                .child(
                    Button::new("dismiss-bundled-redists")
                        .small()
                        .ghost()
                        .icon(IconName::X)
                        .accessibility_label(t("game.common.dismiss"))
                        .on_click(move |_, _, cx| {
                            page.update(cx, |p, cx| p.dismiss_bundled_redists(cx));
                        }),
                )
                .into_any_element(),
            );
        }
        None
    }
}

/// Whether a macOS Windows Steam bottle is configured and enabled in settings.
pub(super) fn bottle_is_active(cx: &App) -> bool {
    models(cx)
        .settings
        .read(cx)
        .app
        .mac_steam_bottle
        .as_ref()
        .is_some_and(|b| b.is_active())
}

/// Whether the game menu should offer the explicit "Install in Windows bottle"
/// item for `game` using the page's loaded store metadata when available.
pub(super) fn menu_offers_windows_bottle(
    game: &GameInfo,
    page: Option<&WeakEntity<GamePage>>,
    cx: &App,
) -> bool {
    let page_entity = page.and_then(|p| p.upgrade());
    let extra = page_entity.as_ref().and_then(|p| p.read(cx).extra.ready());
    can_install_in_windows_bottle(cfg!(target_os = "macos"), game, extra, bottle_is_active(cx))
}

/// Resolve `(supports_windows, supports_mac)` from store metadata or game platforms.
fn steam_platform_support(game: &GameInfo, extra: Option<&ExtraInfo>) -> Option<(bool, bool)> {
    if let Some(info) = extra {
        if !info.supported_platforms.is_empty() {
            return Some((
                info.supported_platforms.contains(&InstallPlatform::Windows),
                info.supported_platforms.contains(&InstallPlatform::Mac),
            ));
        }
        if !info.requirements.is_empty() {
            let has = |name: &str| {
                info.requirements
                    .iter()
                    .any(|r| r.title.eq_ignore_ascii_case(name))
            };
            return Some((has("Windows"), has("macOS")));
        }
    }
    (!game.platforms.is_empty()).then(|| {
        (
            game.platforms.contains(&InstallPlatform::Windows),
            game.platforms.contains(&InstallPlatform::Mac),
        )
    })
}

/// Whether the Game Page should offer the secondary "Install in Windows bottle"
/// action: on macOS, when an uninstalled Steam game with an active Windows
/// bottle also supports native macOS.
pub(crate) fn can_install_in_windows_bottle(
    is_macos: bool,
    game: &GameInfo,
    extra: Option<&ExtraInfo>,
    bottle_active: bool,
) -> bool {
    is_macos
        && !game.is_installed
        && game.runner() == Runner::Steam
        && bottle_active
        && steam_platform_support(game, extra) == Some((true, true))
}

/// Whether the Game Page should show the 1-click "Set up Windows Steam bottle"
/// CTA: on macOS, when viewing a Windows-only Steam game and no Windows Steam
/// bottle is currently active.
pub(crate) fn needs_mac_steam_bottle_cta(
    is_macos: bool,
    game: &GameInfo,
    extra: Option<&ExtraInfo>,
    bottle_active: bool,
) -> bool {
    if !is_macos || bottle_active || game.runner() != Runner::Steam {
        return false;
    }
    if game.is_installed && game.installed_platform() == Some(InstallPlatform::Windows) {
        return true;
    }
    if let Some((win, mac)) = steam_platform_support(game, extra)
        && win
        && !mac
    {
        return true;
    }
    // Requirements without Windows/macOS entries still fall back to game.platforms.
    extra.is_some_and(|i| i.supported_platforms.is_empty() && !i.requirements.is_empty())
        && !game.platforms.is_empty()
        && game.platforms.contains(&InstallPlatform::Windows)
        && !game.platforms.contains(&InstallPlatform::Mac)
}

/// Status hint for a sideloaded non-browser entry that is not currently
/// installed: missing local path, synced path hint from another computer, or
/// generic unset hint.
fn render_sideload_uninstalled_status(game: &GameInfo, c: UiColors) -> AnyElement {
    let install = game.install.as_ref();
    let path = install.map(|i| i.executable.as_str()).unwrap_or_default();
    if !path.is_empty() {
        return sm(
            t_args("game.hero.program_missing", &[("path", path)]),
            c.warning,
        )
        .into_any_element();
    }
    if let Some(hint) = install
        .and_then(|i| i.remote_path_hint.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let full_hint = SharedString::from(hint.to_string());
        let text = t_args("game.hero.synced_program_hint", &[("path", hint)]);
        return h_flex()
            .id("synced-program-hint")
            .w_full()
            .min_w_0()
            .gap_1p5()
            .items_center()
            .text_xs()
            .text_color(c.muted)
            .tooltip(move |window, cx| irori_ui::tooltip::plain(full_hint.clone(), window, cx))
            .child(Icon::new(IconName::Info).xsmall().flex_shrink_0())
            .child(div().min_w_0().truncate().child(text))
            .into_any_element();
    }
    h_flex()
        .w_full()
        .min_w_0()
        .gap_1p5()
        .items_center()
        .text_xs()
        .text_color(c.muted)
        .child(Icon::new(IconName::Info).xsmall().flex_shrink_0())
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(t("game.hero.program_unset")),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests;
