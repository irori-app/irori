//! Command Palette quick switcher for live theme modes, bundled theme families,
//! declarative visual packs, and functional extensions/plugins.

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, SharedString, Window};
use irori_settings_schema::{ThemePreference, UiPrefs};
use irori_ui::components::PillTone;
use irori_ui::i18n::t;
use irori_ui::models;

#[cfg(feature = "feature-extensions")]
use irori_extensions::{ExtensionStatus, InstalledExtensionInfo};
#[cfg(feature = "feature-extensions")]
use irori_packs::InstalledPack;
#[cfg(feature = "feature-extensions")]
use irori_settings_schema::PackSlotsPrefs;
#[cfg(feature = "feature-extensions")]
use irori_ui::i18n::{language, t_args};

use super::PaletteTarget;
use super::commands::cmd;
use super::entry::Entry;
#[cfg(test)]
use super::score::GroupKind;
use super::score::ShownGroup;
use super::view::Row;
use crate::strings::english;

/// Direct root command rows for switching to any inactive theme mode (`System`,
/// `Dark`, `Light`) in one keystroke.
pub(super) fn theme_mode_entries(active: ThemePreference) -> Vec<(Entry, PaletteTarget)> {
    const MODES: [(ThemePreference, &str, IconName); 3] = [
        (
            ThemePreference::Dark,
            "shell.palette.theme_mode_dark",
            IconName::Moon,
        ),
        (
            ThemePreference::Light,
            "shell.palette.theme_mode_light",
            IconName::Sun,
        ),
        (
            ThemePreference::System,
            "shell.palette.theme_mode_system",
            IconName::Monitor,
        ),
    ];
    MODES
        .into_iter()
        .filter(|(mode, _, _)| *mode != active)
        .map(|(mode, label_key, icon)| {
            (
                cmd(label_key, "shell.palette.theme_mode_keywords", icon)
                    .window_only()
                    .finish(),
                PaletteTarget::SetThemeMode(mode),
            )
        })
        .collect()
}

/// Root command row entering `Level::ThemeAndPacks`.
pub(super) fn open_theme_and_packs_row() -> Row {
    Row::command(
        cmd(
            "shell.palette.switch_theme_packs",
            "shell.palette.switch_theme_packs_keywords",
            IconName::Palette,
        )
        .window_only()
        .finish(),
        PaletteTarget::OpenThemeAndPacks,
    )
}

/// Root command row entering `Level::Plugins` (shown only when installed
/// extensions > 0).
#[cfg(feature = "feature-extensions")]
pub(super) fn open_plugins_row(ext_count: usize) -> Row {
    Row {
        badge_count: (ext_count > 0).then_some(ext_count),
        ..Row::command(
            cmd(
                "shell.palette.plugins",
                "shell.palette.plugins_keywords",
                IconName::Puzzle,
            )
            .window_only()
            .finish(),
            PaletteTarget::OpenPlugins,
        )
    }
}

/// Pure update helper for selecting a bundled theme name (or `""` for Default).
///
/// Mirrors `Settings -> Appearance -> ThemeGallery::pick_theme_name` and, when
/// `clear_desktop_pack` is set, clears conflicting desktop pack slots so
/// `pack_pair` does not shadow the selected bundled theme.
pub(super) fn apply_theme_name_to_prefs(
    ui: &mut UiPrefs,
    name: String,
    current_dark: bool,
    target_dark: Option<bool>,
    followed_desktop: bool,
    clear_desktop_pack: bool,
) {
    if name.is_empty() && followed_desktop {
        ui.theme = ThemePreference::System;
    } else if let Some(dark) = target_dark
        && dark != current_dark
    {
        ui.theme = if dark {
            ThemePreference::Dark
        } else {
            ThemePreference::Light
        };
    }
    ui.theme_name = name;
    if clear_desktop_pack {
        ui.pack_slots.desktop_pack = None;
        ui.pack_slots.primary_pack = None;
    }
}

/// Toggle `pack_id` as the active desktop/primary pack: if already active as
/// the effective desktop pack, deactivate it; otherwise set `primary_pack` and
/// clear any overriding `desktop_pack`.
#[cfg(feature = "feature-extensions")]
pub(super) fn toggle_pack_slots(current: &PackSlotsPrefs, pack_id: &str) -> PackSlotsPrefs {
    let mut next = current.clone();
    if current.effective_desktop_pack() == Some(pack_id) {
        if next.desktop_pack.as_deref().map(str::trim) == Some(pack_id) {
            next.desktop_pack = None;
        }
        if next.primary_pack.as_deref().map(str::trim) == Some(pack_id) {
            next.primary_pack = None;
        }
    } else {
        next.primary_pack = Some(pack_id.to_owned());
        next.desktop_pack = None;
    }
    next
}

/// Eligibility classification for toggling an installed extension in `Level::Plugins`.
#[cfg(feature = "feature-extensions")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PluginToggleGuard {
    Eligible,
    SafeMode,
    ViewerMode,
    AutoDisabled,
    PendingUpgrade,
    GrantError,
}

#[cfg(feature = "feature-extensions")]
pub(super) fn plugin_toggle_guard(
    ext: &InstalledExtensionInfo,
    suppressed: bool,
    viewer_mode: bool,
) -> PluginToggleGuard {
    if suppressed || matches!(ext.status, ExtensionStatus::Suppressed) {
        return PluginToggleGuard::SafeMode;
    }
    if viewer_mode {
        return PluginToggleGuard::ViewerMode;
    }
    if ext.auto_disabled || matches!(ext.status, ExtensionStatus::AutoDisabled) {
        return PluginToggleGuard::AutoDisabled;
    }
    if ext.pending_upgrade.is_some() || matches!(ext.status, ExtensionStatus::PendingUpgrade) {
        return PluginToggleGuard::PendingUpgrade;
    }
    if matches!(ext.status, ExtensionStatus::GrantError(_)) {
        return PluginToggleGuard::GrantError;
    }
    PluginToggleGuard::Eligible
}

/// Apply `ThemePreference` live (persisted in `AppSettings`, picked up on the
/// next frame by `AppShell::on_settings_changed` + `irori_ui::theme::apply`).
pub(super) fn apply_theme_mode(mode: ThemePreference, window: &mut Window, cx: &mut App) {
    let backend = irori_ui::backend(cx);
    backend.settings.update_app(|s| s.ui.theme = mode);
    let prefs = backend.settings.app().ui.clone();
    irori_ui::theme::apply(&prefs, Some(window), cx);
}

/// Apply bundled theme `name` live (clearing conflicting desktop pack slots if
/// no trial session is active so the chosen theme is immediately visible).
pub(super) fn apply_bundled_theme(
    name: String,
    #[cfg(feature = "feature-extensions")] installed_packs: Vec<InstalledPack>,
    window: &mut Window,
    cx: &mut App,
) {
    let backend = irori_ui::backend(cx);
    let followed = irori_ui::theme::followed_desktop(cx).is_some();
    let current_dark = cx.theme().mode.is_dark();
    let target_dark = irori_ui::theme::is_dark_theme(&name, cx);

    #[cfg(feature = "feature-extensions")]
    let trial_active = irori_extensions_ui::trial_bar::current_trial_state(cx).is_visible();
    #[cfg(not(feature = "feature-extensions"))]
    let trial_active = false;

    let had_desktop_pack = backend
        .settings
        .app()
        .ui
        .pack_slots
        .effective_desktop_pack()
        .is_some();
    let clear_pack = had_desktop_pack && !trial_active;

    backend.settings.update_app(|s| {
        apply_theme_name_to_prefs(
            &mut s.ui,
            name,
            current_dark,
            target_dark,
            followed,
            clear_pack,
        );
    });

    let prefs = backend.settings.app().ui.clone();
    if clear_pack {
        #[cfg(feature = "feature-extensions")]
        {
            let pack_apply = irori_ui::hooks::pack_apply_callbacks(cx);
            irori_extensions_ui::slots_prefs::apply_pack_slots_live(
                &backend,
                pack_apply,
                prefs.pack_slots.clone(),
                installed_packs,
                window,
                cx,
            );
            return;
        }
        #[cfg(not(feature = "feature-extensions"))]
        {
            irori_ui::pack_theme::set_active_pack(None, cx);
        }
    }
    irori_ui::theme::apply(&prefs, Some(window), cx);
}

/// Apply or deactivate a declarative pack live via `apply_pack_slots_live`
/// (guarding against `--safe-mode` and active `TrialSession`/`QuickPeek`).
#[cfg(feature = "feature-extensions")]
pub(super) fn apply_pack_toggle(
    pack_id: Option<String>,
    installed_packs: Vec<InstalledPack>,
    window: &mut Window,
    cx: &mut App,
) {
    let backend = irori_ui::backend(cx);
    if backend.boot_guard.is_suppressed() || backend.ext_host.is_suppressed() {
        irori_ui::toast::notify_warning(t("settings.addons.safe_mode.banner"), window, cx);
        return;
    }
    if irori_extensions_ui::trial_bar::current_trial_state(cx).is_visible() {
        irori_ui::toast::notify_info(t("shell.palette.theme_trial_blocked"), window, cx);
        return;
    }
    let current = backend.settings.app().ui.pack_slots.clone();
    let next_slots = match pack_id.as_deref() {
        Some(id) => toggle_pack_slots(&current, id),
        None => PackSlotsPrefs::default(),
    };
    let pack_apply = irori_ui::hooks::pack_apply_callbacks(cx);
    irori_extensions_ui::slots_prefs::apply_pack_slots_live(
        &backend,
        pack_apply,
        next_slots,
        installed_packs,
        window,
        cx,
    );
}

/// Build grouped rows for `Level::ThemeAndPacks`, filtered by `query`.
pub(super) fn theme_and_packs_groups(
    query: &str,
    #[cfg(feature = "feature-extensions")] addons: Option<
        &irori_extensions_ui::model::AddonsSnapshot,
    >,
    cx: &App,
) -> Vec<ShownGroup> {
    let prefs = models(cx).settings.read(cx).app.ui.clone();
    let active_theme_name = prefs.theme_name.trim().to_string();
    let active_desktop_pack = prefs.pack_slots.effective_desktop_pack().map(str::to_owned);
    let active_pill = (t("shell.palette.status.active"), PillTone::Success);

    let mut groups = Vec::with_capacity(3);

    // 1. Mode group (System / Dark / Light).
    let mode_specs = [
        (
            ThemePreference::System,
            "shell.palette.theme_mode_system",
            IconName::Monitor,
        ),
        (
            ThemePreference::Dark,
            "shell.palette.theme_mode_dark",
            IconName::Moon,
        ),
        (
            ThemePreference::Light,
            "shell.palette.theme_mode_light",
            IconName::Sun,
        ),
    ];
    let mode_rows: Vec<Row> = mode_specs
        .into_iter()
        .map(|(mode, key, icon)| Row {
            status_pill: (prefs.theme == mode).then(|| active_pill.clone()),
            ..Row::command(
                cmd(key, "shell.palette.theme_mode_keywords", icon)
                    .window_only()
                    .finish(),
                PaletteTarget::SetThemeMode(mode),
            )
        })
        .filter(|r| r.entry.matches_text(query))
        .collect();
    if !mode_rows.is_empty() {
        groups.push(ShownGroup {
            #[cfg(test)]
            kind: GroupKind::Commands,
            heading: t("shell.palette.group.theme_mode"),
            rows: mode_rows,
        });
    }

    // 2. Bundled themes group (Default + all theme family variants).
    let dark_label = t("settings.option.theme_mode.dark");
    let light_label = t("settings.option.theme_mode.light");
    let mut theme_rows = Vec::new();
    let default_selected = active_theme_name.is_empty() && active_desktop_pack.is_none();
    theme_rows.push(Row {
        status_pill: default_selected.then(|| active_pill.clone()),
        ..Row::command(
            Entry::new()
                .label(t("shell.palette.theme_default"))
                .english_label(english("shell.palette.theme_default"))
                .keywords([
                    SharedString::from("default"),
                    SharedString::from("system"),
                    SharedString::from("irori"),
                ])
                .icon(IconName::Sparkles)
                .window_only()
                .finish(),
            PaletteTarget::SetBundledTheme(String::new()),
        )
    });
    for fam in irori_ui::theme::theme_families(cx) {
        for variant in fam.variants {
            let selected =
                active_desktop_pack.is_none() && active_theme_name == variant.name.as_ref();
            let mode_text = if variant.dark {
                dark_label.clone()
            } else {
                light_label.clone()
            };
            let mode_en = if variant.dark { "dark" } else { "light" };
            theme_rows.push(Row {
                detail: Some(mode_text),
                status_pill: selected.then(|| active_pill.clone()),
                ..Row::command(
                    Entry::new()
                        .label(variant.name.clone())
                        .keywords([
                            fam.name.clone(),
                            variant.short_label,
                            SharedString::from(mode_en),
                        ])
                        .icon(IconName::Palette)
                        .window_only()
                        .finish(),
                    PaletteTarget::SetBundledTheme(variant.name.to_string()),
                )
            });
        }
    }
    theme_rows.retain(|r| r.entry.matches_text(query));
    if !theme_rows.is_empty() {
        groups.push(ShownGroup {
            #[cfg(test)]
            kind: GroupKind::Commands,
            heading: t("shell.palette.group.themes"),
            rows: theme_rows,
        });
    }

    // 3. Installed desktop-capable declarative packs (progressive disclosure).
    #[cfg(feature = "feature-extensions")]
    if let Some(snap) = addons {
        let lang = language();
        let trial_active = irori_extensions_ui::trial_bar::current_trial_state(cx).is_visible();
        let mut pack_rows: Vec<Row> = snap
            .packs
            .iter()
            .filter(|pack| irori_extensions_ui::model::pack_targets_desktop(pack))
            .map(|pack| {
                let name = SharedString::from(pack.manifest.localized_name(&lang).to_string());
                let is_active = active_desktop_pack.as_deref() == Some(pack.manifest.id.as_str());
                let status_pill = if snap.suppressed {
                    Some((t("settings.addons.status.suppressed"), PillTone::Warning))
                } else if trial_active {
                    Some((t("shell.palette.status.trial_active"), PillTone::Info))
                } else if is_active {
                    Some(active_pill.clone())
                } else {
                    None
                };
                Row {
                    detail: Some(SharedString::from(pack.manifest.id.clone())),
                    status_pill,
                    ..Row::command(
                        Entry::new()
                            .label(name)
                            .keywords([
                                SharedString::from(pack.manifest.id.clone()),
                                SharedString::from("pack"),
                            ])
                            .icon(IconName::Layers)
                            .window_only()
                            .finish(),
                        PaletteTarget::TogglePack(pack.manifest.id.clone()),
                    )
                }
            })
            .collect();
        if !pack_rows.is_empty()
            && !snap.suppressed
            && !trial_active
            && !prefs.pack_slots.is_empty()
        {
            pack_rows.push(Row::command(
                Entry::new()
                    .label(t("shell.palette.reset_packs"))
                    .english_label(english("shell.palette.reset_packs"))
                    .keywords([SharedString::from("reset default pack clear")])
                    .icon(IconName::RotateCcw)
                    .window_only()
                    .finish(),
                PaletteTarget::ResetPacks,
            ));
        }
        pack_rows.retain(|r| r.entry.matches_text(query));
        if !pack_rows.is_empty() {
            groups.push(ShownGroup {
                #[cfg(test)]
                kind: GroupKind::Commands,
                heading: t("shell.palette.group.packs"),
                rows: pack_rows,
            });
        }
    }

    groups
}

/// Build grouped rows for `Level::Plugins`, filtered by `query`.
#[cfg(feature = "feature-extensions")]
pub(super) fn plugins_groups(
    query: &str,
    addons: Option<&irori_extensions_ui::model::AddonsSnapshot>,
    busy_id: Option<&str>,
    cx: &App,
) -> Vec<ShownGroup> {
    let Some(snap) = addons else {
        return Vec::new();
    };
    let viewer_mode = irori_ui::models::viewer_mode(cx);
    let rows: Vec<Row> = snap
        .extensions
        .iter()
        .map(|ext| {
            let is_store = ext.manifest.permissions.store_adapter;
            let icon = if is_store {
                IconName::Store
            } else {
                IconName::Puzzle
            };
            let guard = plugin_toggle_guard(ext, snap.suppressed, viewer_mode);
            let is_busy = busy_id == Some(ext.manifest.id.as_str());
            let (pill_text, pill_tone) = match guard {
                PluginToggleGuard::SafeMode => {
                    (t("settings.addons.status.suppressed"), PillTone::Warning)
                }
                PluginToggleGuard::ViewerMode => (t("shell.viewer_mode"), PillTone::Primary),
                PluginToggleGuard::AutoDisabled => {
                    (t("settings.addons.status.auto_disabled"), PillTone::Danger)
                }
                PluginToggleGuard::PendingUpgrade => (
                    t("settings.addons.status.pending_upgrade"),
                    PillTone::Warning,
                ),
                PluginToggleGuard::GrantError => {
                    (t("settings.addons.status.grant_error"), PillTone::Danger)
                }
                PluginToggleGuard::Eligible if is_busy => {
                    (t("shell.addons.slot.loading"), PillTone::Info)
                }
                PluginToggleGuard::Eligible if ext.enabled => {
                    (t("settings.addons.status.active"), PillTone::Success)
                }
                PluginToggleGuard::Eligible => {
                    (t("settings.addons.status.disabled"), PillTone::Neutral)
                }
            };
            let target = match guard {
                PluginToggleGuard::Eligible => PaletteTarget::TogglePlugin {
                    ext_id: ext.manifest.id.clone(),
                    name: ext.manifest.name.clone(),
                    enable: !ext.enabled,
                    is_store_adapter: is_store,
                },
                PluginToggleGuard::AutoDisabled
                | PluginToggleGuard::PendingUpgrade
                | PluginToggleGuard::GrantError => PaletteTarget::OpenAddons,
                PluginToggleGuard::SafeMode | PluginToggleGuard::ViewerMode => {
                    PaletteTarget::PluginBlocked(guard)
                }
            };
            Row {
                detail: Some(SharedString::from(ext.manifest.id.clone())),
                status_pill: Some((pill_text, pill_tone)),
                ..Row::command(
                    Entry::new()
                        .label(ext.manifest.name.clone())
                        .keywords([
                            SharedString::from(ext.manifest.id.clone()),
                            SharedString::from(if is_store { "store" } else { "plugin" }),
                        ])
                        .icon(icon)
                        .window_only()
                        .finish(),
                    target,
                )
            }
        })
        .filter(|r| r.entry.matches_text(query))
        .collect();

    if rows.is_empty() {
        return Vec::new();
    }
    vec![ShownGroup {
        #[cfg(test)]
        kind: GroupKind::Commands,
        heading: t("shell.palette.group.plugins"),
        rows,
    }]
}

/// Notify user when a blocked plugin row is confirmed under Safe Mode or Viewer Mode.
#[cfg(feature = "feature-extensions")]
pub(super) fn notify_plugin_blocked(guard: PluginToggleGuard, window: &mut Window, cx: &mut App) {
    match guard {
        PluginToggleGuard::SafeMode => {
            irori_ui::toast::notify_warning(t("settings.addons.safe_mode.banner"), window, cx);
        }
        PluginToggleGuard::ViewerMode => {
            crate::shell::notify_viewer_mode_blocked(window, cx);
        }
        _ => {}
    }
}

/// Push localized toast feedback for the outcome of [`irori_extensions_ui::ops::toggle_extension`].
#[cfg(feature = "feature-extensions")]
pub(super) fn notify_plugin_toggle_result(
    name: &str,
    result: anyhow::Result<irori_extensions_ui::ops::ToggleOutcome>,
    window: &mut Window,
    cx: &mut App,
) {
    use irori_extensions_ui::ops::ToggleOutcome;
    match result {
        Ok(ToggleOutcome::Enabled) => irori_ui::toast::notify_success(
            t_args("settings.addons.toast.ext_enabled", &[("name", name)]),
            window,
            cx,
        ),
        Ok(ToggleOutcome::Disabled) => irori_ui::toast::notify_success(
            t_args("settings.addons.toast.ext_disabled", &[("name", name)]),
            window,
            cx,
        ),
        Ok(ToggleOutcome::DeferredRunningGames(games)) => irori_ui::toast::notify_warning(
            t_args(
                "settings.addons.toast.deferred_running",
                &[("name", name), ("games", &games.join(", "))],
            ),
            window,
            cx,
        ),
        Err(err) => irori_ui::toast::notify_error(
            t("settings.addons.toast.toggle_failed"),
            &err,
            window,
            cx,
        ),
    }
}

#[cfg(test)]
#[path = "quick_toggle_tests.rs"]
mod tests;
