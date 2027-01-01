//! Route parsing, deep-link `field:<path>` resolution, and sub-tab switching
//! for [`SettingsView`].

use gpui_kit::{Context, Window};
use irori_ui::{backend, nav};

use crate::changed_defaults::ChangedSettingsIndex;
use crate::registry::FieldSection;

use super::{SettingsSection, SettingsView};

impl SettingsView {
    fn open_storage_cleanup(
        &mut self,
        art_cache: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(SettingsSection::Storage, false, window, cx);
        let focus = art_cache.then_some(irori_services_prefixes::storage::CleanupKind::ArtCache);
        let storage = self.ensure_storage(window, cx);
        storage.update(cx, |s, cx| s.open_cleanup_focus(focus, window, cx));
    }

    fn open_wine_tab(&mut self, tab: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !SettingsSection::WineManager.supported_on_host() {
            return false;
        }
        self.open(SettingsSection::WineManager, false, window, cx);
        if let Some(view) = self.wine_view.clone() {
            irori_ui::hooks::set_wine_manager_tab(&view, tab, window, cx);
        }
        true
    }

    pub(super) fn open_route_id(
        &mut self,
        id: &str,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            id,
            "media"
                | "media/library"
                | "media/display"
                | "library/media"
                | "library/playback"
                | "advanced/media"
                | "advanced/artwork"
        ) {
            self.select_family(
                false,
                if matches!(id, "media/display" | "library/playback") {
                    2
                } else {
                    1
                },
                false,
                window,
                cx,
            );
            return;
        }
        if matches!(id, "recovery" | "system/recovery" | "general/recovery") {
            self.select_family(true, 2, false, window, cx);
            return;
        }
        if id == "system/logs" {
            self.open(SettingsSection::Logs, false, window, cx);
            return;
        }
        if id == "storage/folders" {
            self.open(SettingsSection::Storage, false, window, cx);
            self.ensure_storage(window, cx)
                .update(cx, |s, cx| s.open_folders(cx));
            return;
        }
        if let Some(path) = id.strip_prefix("field:") {
            if !self.open_field(path, window, cx) {
                self.open(SettingsSection::General, false, window, cx);
            }
            return;
        }
        if id == "advanced/compat"
            && cfg!(target_os = "linux")
            && self.open_field("allowInstallationBrokenAnticheat", window, cx)
        {
            return;
        }
        if id == "general" && self.general_tab == "recovery" {
            self.general_tab = "app";
            self.open(SettingsSection::General, false, window, cx);
            return;
        }
        if matches!(id, "accounts" | "account" | "login") {
            irori_ui::hooks::request_stores_tab("stores", cx);
            nav::navigate(nav::Route::Stores, cx);
            return;
        }
        if let Some(tab) = crate::layout::GENERAL_TABS.iter().find(|tab| tab.id == id) {
            self.general_tab = tab.id;
            self.open(SettingsSection::General, false, window, cx);
            return;
        }
        if let Some((sec, sub)) = id.split_once('/') {
            let target = SettingsSection::from_id(
                if sec == "advanced" && matches!(sub, "artwork" | "media" | "system" | "compat") {
                    id
                } else {
                    sec
                },
            );
            if target == SettingsSection::Controller && matches!(sub, "overlay" | "shortcuts") {
                self.open_field("panel.overlay", window, cx);
                return;
            }
            if target == SettingsSection::Controller
                && matches!(sub, "big-picture" | "big_picture" | "bigpicture")
            {
                self.general_tab = "big-picture";
                self.open(SettingsSection::General, false, window, cx);
                return;
            }
            if target == SettingsSection::WineManager {
                let _ = self.open_wine_tab(sub, window, cx);
                return;
            }
            if target == SettingsSection::Storage && matches!(sub, "cleanup" | "caches") {
                self.open_storage_cleanup(sub == "caches", window, cx);
                return;
            }
            if target == SettingsSection::PerformanceHud {
                self.open(target, false, window, cx);
                if let Some(hud) = self.ensure_hud(window, cx) {
                    (hud.set_tab_by_id)(sub, cx);
                }
                return;
            }
            self.apply_subtab_id(target, sub, window, cx);
            self.open(target, false, window, cx);
            return;
        }
        let alias_tab = match id {
            "saves" | "ludusavi" | "save-backups" => Some(crate::backup::BackupTab::Saves),
            "restore" | "export" => Some(crate::backup::BackupTab::Library),
            "sync" => Some(crate::backup::BackupTab::Sync),
            _ => None,
        };
        if let Some(tab) = alias_tab {
            let backup = self.ensure_backup(window, cx);
            backup.update(cx, |b, cx| b.set_tab(tab, cx));
            self.open(SettingsSection::Backup, false, window, cx);
            return;
        }
        if matches!(id, "storage-caches" | "cleanup") {
            self.open_storage_cleanup(id == "storage-caches", window, cx);
            return;
        }
        let target = SettingsSection::from_id(id);
        if !force
            && target == self.section
            && self.query.is_empty()
            && (!target.is_embedded() || self.embedded_view(target).is_some())
        {
            return;
        }
        self.open(target, false, window, cx);
    }

    pub(super) fn apply_subtab_id(
        &mut self,
        section: SettingsSection,
        tab: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match section {
            SettingsSection::General => {
                if tab == "recovery" {
                    self.general_tab = "recovery";
                    return;
                }
                let normalized = match tab {
                    "basics" | "window" => "app",
                    "big_picture" | "bigpicture" => "big-picture",
                    other => other,
                };
                if let Some(found) = crate::layout::GENERAL_TABS
                    .iter()
                    .find(|t| t.id == normalized)
                {
                    self.general_tab = found.id;
                }
            }
            SettingsSection::Controller => {
                let normalized = match tab {
                    "controller" => "overview",
                    "games" | "remaps" | "in_game_remaps" => "in-game-remaps",
                    "calibrate" => "test",
                    other => other,
                };
                if let Some(found) = crate::layout::CONTROLLER_TABS
                    .iter()
                    .find(|t| t.id == normalized)
                {
                    self.controller_tab = found.id;
                }
            }
            SettingsSection::GameDefaults => {
                let normalized = match tab {
                    "graphics" | "gpu" | "display-gpu" | "display-perf" => "performance",
                    "clips" => "replay",
                    other => other,
                };
                if let Some(found) = crate::layout::supported_defaults_tabs()
                    .into_iter()
                    .find(|t| t.id == normalized)
                {
                    self.defaults_tab = found.id;
                }
            }
            SettingsSection::Backup => {
                let backup_tab = match tab {
                    "saves" | "ludusavi" | "save-backups" => Some(crate::backup::BackupTab::Saves),
                    "sync" => Some(crate::backup::BackupTab::Sync),
                    "library" | "backup_restore" | "backup" | "restore" | "export" => {
                        Some(crate::backup::BackupTab::Library)
                    }
                    _ => None,
                };
                if let Some(backup_tab) = backup_tab {
                    let backup = self.ensure_backup(window, cx);
                    backup.update(cx, |b, cx| b.set_tab(backup_tab, cx));
                }
            }
            _ => {}
        }
    }

    // A local selection must replace the current deep link. Otherwise the
    // command palette treats a later return to that link as a no-op.
    pub(super) fn jump_to_field(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open_field(path, window, cx) {
            self.sync_settings_route(nav::Route::Settings(format!("field:{path}").into()), cx);
        }
    }

    fn open_field(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if path == crate::search_catalog::HIGHLIGHT_CHANGED_PATH {
            let b = backend(cx);
            if !b.settings.app().ui.highlight_changed_settings {
                b.settings
                    .update_app(|s| s.ui.highlight_changed_settings = true);
            }
            self.changed_index = Some(ChangedSettingsIndex::compute(&b.settings.app()));
            self.open(self.section, false, window, cx);
            return true;
        }
        if path == crate::search_catalog::APP_UPDATES_PATH {
            self.open(SettingsSection::About, false, window, cx);
            return true;
        }
        if path == crate::search_catalog::SHARE_PROTON_STEAM_PATH
            || matches!(
                path,
                "iroriCompatToolsPath"
                    | "defaultWinePrefixDir"
                    | "iroriCrossoverBottlesPath"
                    | "iroriProtonCpuLevel"
                    | "showValveProton"
            )
        {
            return self.open_wine_tab("settings", window, cx);
        }
        if path == crate::search_catalog::HUD_ENABLED_PATH
            || (cfg!(target_os = "linux")
                && (path == "panel.performance-hud"
                    || crate::registry::find(path)
                        .is_some_and(|s| s.group == "settings.group.frame_rate")))
            || (cfg!(windows) && matches!(path, "enableDXVKFpsLimit" | "DXVKFpsCap"))
        {
            if !SettingsSection::PerformanceHud.supported_on_host() {
                return false;
            }
            self.open(SettingsSection::PerformanceHud, false, window, cx);
            if cfg!(target_os = "linux") {
                if let Some(h) = self.ensure_hud(window, cx) {
                    (h.show_overview)(cx);
                }
                self.ensure_defaults_form(window, cx)
                    .update(cx, |f, cx| f.focus_limiter(path, cx));
            }
            return true;
        }
        if path == crate::search_catalog::SYSTEM_ACCENT_PATH {
            self.open(SettingsSection::Appearance, false, window, cx);
            if let Some(accent) = crate::registry::find("iroriUi.accentColor") {
                let _ = self
                    .app_form
                    .update(cx, |f, cx| f.reveal_field(accent, window, cx));
            }
            return true;
        }
        if matches!(path, "disableLogs" | "iroriShowLogOnLaunch") {
            self.open(SettingsSection::Logs, false, window, cx);
            return true;
        }
        if path == "panel.libraryFolders" {
            self.open_route_id("storage/folders", false, window, cx);
            return true;
        }
        if path == "iroriArtCacheLimit" {
            self.open_storage_cleanup(true, window, cx);
            return true;
        }
        let Some(spec) = crate::registry::find(path) else {
            return false;
        };
        if !spec.supported_on_host() || spec.scope == crate::registry::Scope::GameOnly {
            return false;
        }
        if matches!(spec.section, FieldSection::Saves | FieldSection::CloudSaves) {
            self.open(SettingsSection::Backup, false, window, cx);
            let backup = self.ensure_backup(window, cx);
            backup.update(cx, |b, cx| b.reveal_field(spec.path, window, cx));
            return true;
        }
        let (target, tab) = SettingsSection::home_for_spec(spec);
        if let Some(tab) = tab {
            self.apply_subtab_id(target, tab, window, cx);
        }
        self.open(target, false, window, cx);
        let form = match spec.scope {
            crate::registry::Scope::App => self.app_form.clone(),
            crate::registry::Scope::Shared => self.ensure_defaults_form(window, cx),
            crate::registry::Scope::GameOnly => return false,
        };
        // The recorder owns its fields, including the explanation when replay
        // is off. Keep the user on Clips rather than opening a second search.
        let destination = if spec.path.starts_with("iroriReplay.") {
            crate::registry::find("panel.replay").unwrap_or(spec)
        } else {
            spec
        };
        self.content_focus.focus(window, cx);
        let revealed = form.update(cx, |f, cx| f.reveal_field(destination, window, cx));
        if !revealed {
            let label = spec.label_text().to_string();
            self.search
                .update(cx, |s, cx| s.set_value(label.clone(), window, cx));
            self.set_query(label, window, cx);
        }
        true
    }

    pub(super) fn step_subtab(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.query.is_empty()
            && (self.section == SettingsSection::Appearance
                || (self.section == SettingsSection::General && self.general_tab == "big-picture"))
        {
            let appearance = self.section == SettingsSection::Appearance;
            self.app_form.update(cx, |form, cx| {
                form.step_preference_tab(appearance, delta, cx)
            });
            return;
        }
        if let Some((system, index)) = self.family(cx)
            && self.query.is_empty()
        {
            let next = (index as isize + delta).rem_euclid(3) as usize;
            self.select_family(system, next, true, window, cx);
            return;
        }
        if self.section == SettingsSection::Backup {
            let backup = self.ensure_backup(window, cx);
            backup.update(cx, |b, cx| b.step_tab(delta, cx));
            return;
        }
        if self.section == SettingsSection::Storage {
            let storage = self.ensure_storage(window, cx);
            storage.update(cx, |s, cx| s.step_tab(delta, cx));
            return;
        }
        let (tabs, current): (Vec<crate::layout::SubTab>, &'static str) = match self.section {
            SettingsSection::General => (crate::layout::GENERAL_TABS.to_vec(), self.general_tab),
            SettingsSection::Controller => {
                (crate::layout::CONTROLLER_TABS.to_vec(), self.controller_tab)
            }
            SettingsSection::GameDefaults => {
                (crate::layout::supported_defaults_tabs(), self.defaults_tab)
            }
            _ => return,
        };
        if tabs.len() <= 1 {
            return;
        }
        let idx = tabs.iter().position(|tab| tab.id == current).unwrap_or(0);
        let len = tabs.len();
        let next = if delta >= 0 {
            (idx + 1) % len
        } else {
            (idx + len - 1) % len
        };
        if let Some(tab) = tabs.get(next) {
            self.apply_subtab_id(self.section, tab.id, window, cx);
            self.open(self.section, false, window, cx);
        }
    }
}
