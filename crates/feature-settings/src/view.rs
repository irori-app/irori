//! The application settings page (`Route::Settings`).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
    rems,
};
use irori_core::Paths;
use irori_ui::components::{EmptyState, PageHeader};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models, nav};

use crate::about_system::AboutSystemPanel;
use crate::appearance::AppearancePreview;
use crate::backup::BackupPanel;
use crate::form::{FormTarget, SettingsForm};
use crate::hud::{HudPanel, HudPanelScope};
use crate::i18n::{LanguageStamp, english};
use crate::logs::LogViewer;
use crate::registry::FieldSection;
use crate::storage::{STORAGE_MAX_WIDTH_REM, StoragePanel};
use crate::widgets::{
    group_header, group_heading, nav_button_with_dot, panel, sidebar_section_label,
};

/// Sections of the settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    Accounts,
    WineManager,
    Emulators,
    General,
    Controller,
    GameDefaults,
    PerformanceHud,
    Appearance,
    Storage,
    Advanced,
    Backup,
    Logs,
    About,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 13] = [
        SettingsSection::Accounts,
        SettingsSection::WineManager,
        SettingsSection::Emulators,
        SettingsSection::General,
        SettingsSection::Controller,
        SettingsSection::GameDefaults,
        SettingsSection::PerformanceHud,
        SettingsSection::Appearance,
        SettingsSection::Storage,
        SettingsSection::Advanced,
        SettingsSection::Backup,
        SettingsSection::Logs,
        SettingsSection::About,
    ];

    /// Whether this settings section is available on the current host.
    pub fn supported_on_host(self) -> bool {
        match self {
            SettingsSection::PerformanceHud => irori_core::HudBackend::current().is_supported(),
            SettingsSection::WineManager => !cfg!(windows),
            _ => true,
        }
    }

    /// Whether this section hosts an embedded management view that owns its
    /// own page header, layout width and scrolling.
    fn is_embedded(self) -> bool {
        matches!(
            self,
            SettingsSection::Accounts | SettingsSection::WineManager | SettingsSection::Emulators
        )
    }

    /// Route id of the section.
    pub fn id(self) -> &'static str {
        match self {
            SettingsSection::Accounts => "accounts",
            SettingsSection::WineManager => "wine-manager",
            SettingsSection::Emulators => "emulators",
            SettingsSection::General => "general",
            SettingsSection::Controller => "controller",
            SettingsSection::GameDefaults => "game-defaults",
            SettingsSection::PerformanceHud => "hud",
            SettingsSection::Appearance => "appearance",
            SettingsSection::Storage => "storage",
            SettingsSection::Advanced => "advanced",
            SettingsSection::Backup => "backup",
            SettingsSection::Logs => "logs",
            SettingsSection::About => "about",
        }
    }

    /// Parse a route id; accepts Heroic's route names. Unknown or unsupported
    /// ids open General.
    pub fn from_id(id: &str) -> Self {
        let parsed = match id {
            "accounts" | "account" | "login" => SettingsSection::Accounts,
            "wine-manager" | "wine_manager" | "proton" => SettingsSection::WineManager,
            "emulators" | "emulation" | "roms" => SettingsSection::Emulators,
            "game-defaults" | "games" | "games_settings" | "wine" | "defaults" => {
                SettingsSection::GameDefaults
            }
            "controller" | "controllers" | "gamepad" | "buttons" => SettingsSection::Controller,
            "hud" | "mangohud" | "metal-hud" | "performance-hud" => SettingsSection::PerformanceHud,
            "appearance"
            | "appearance/theme"
            | "appearance/library"
            | "appearance/accessibility"
            | "accessibility"
            | "theme" => SettingsSection::Appearance,
            "storage" | "storage-caches" | "disks" | "cleanup" => SettingsSection::Storage,
            "advanced" => SettingsSection::Advanced,
            "backup" | "restore" | "export" | "sync" | "saves" | "ludusavi" | "save-backups" => {
                SettingsSection::Backup
            }
            "logs" | "log" => SettingsSection::Logs,
            "about" | "system" | "systeminfo" | "system-info" => SettingsSection::About,
            _ => SettingsSection::General,
        };
        if parsed.supported_on_host() {
            parsed
        } else {
            SettingsSection::General
        }
    }

    fn label_key(self) -> &'static str {
        match self {
            SettingsSection::Accounts => "settings.page.accounts",
            SettingsSection::WineManager => {
                if cfg!(target_os = "macos") {
                    "settings.page.wine_manager_macos"
                } else {
                    "settings.page.wine_manager"
                }
            }
            SettingsSection::Emulators => "settings.page.emulators",
            SettingsSection::General => "settings.page.general",
            SettingsSection::Controller => "settings.page.controller",
            SettingsSection::GameDefaults => "settings.page.game_defaults",
            SettingsSection::PerformanceHud => "settings.page.performance_hud",
            SettingsSection::Appearance => "settings.page.appearance",
            SettingsSection::Storage => "settings.page.storage",
            SettingsSection::Advanced => "settings.page.advanced",
            SettingsSection::Backup => "settings.page.backup",
            SettingsSection::Logs => "settings.page.logs",
            SettingsSection::About => "settings.page.about",
        }
    }

    /// Name of the section in the interface language.
    pub fn label(self) -> SharedString {
        t(self.label_key())
    }

    /// Name of the section in English (for bilingual search).
    pub fn english_label(self) -> &'static str {
        english(self.label_key())
    }

    /// Top-level route that opens this settings section.
    pub fn route(self) -> nav::Route {
        match self {
            SettingsSection::Accounts => nav::Route::Accounts,
            SettingsSection::WineManager => nav::Route::WineManager,
            SettingsSection::Emulators => nav::Route::Emulators,
            other => nav::Route::Settings(other.id().into()),
        }
    }

    /// Map a registry [`FieldSection`] to the settings page that hosts it.
    pub fn from_field_section(section: FieldSection) -> Self {
        match section {
            FieldSection::General => SettingsSection::General,
            FieldSection::Controller => SettingsSection::Controller,
            FieldSection::Appearance => SettingsSection::Appearance,
            FieldSection::Advanced => SettingsSection::Advanced,
            FieldSection::Saves | FieldSection::CloudSaves => SettingsSection::Backup,
            FieldSection::Wine
            | FieldSection::Performance
            | FieldSection::Gpu
            | FieldSection::Launch
            | FieldSection::Artwork => SettingsSection::GameDefaults,
        }
    }

    fn description(self) -> SharedString {
        let key = match self {
            SettingsSection::Accounts
            | SettingsSection::WineManager
            | SettingsSection::Emulators => return SharedString::default(),
            SettingsSection::General => "settings.page.general_description",
            SettingsSection::Controller => "settings.page.controller_description",
            SettingsSection::GameDefaults => "settings.page.game_defaults_description",
            SettingsSection::PerformanceHud => match irori_core::HudBackend::current() {
                irori_core::HudBackend::MetalHud => {
                    "settings.page.performance_hud_description_metal"
                }
                _ => "settings.page.performance_hud_description_mangohud",
            },
            SettingsSection::Appearance => "settings.page.appearance_description",
            SettingsSection::Storage => "settings.page.storage_description",
            SettingsSection::Advanced => "settings.page.advanced_description",
            SettingsSection::Backup => "settings.page.backup_description",
            SettingsSection::Logs => "settings.page.logs_description",
            SettingsSection::About => "settings.page.about_description",
        };
        t(key)
    }

    /// Icon representing this settings section.
    pub fn icon(self) -> IconName {
        match self {
            SettingsSection::Accounts => IconName::CircleUser,
            SettingsSection::WineManager => IconName::Wine,
            SettingsSection::Emulators => IconName::Joystick,
            SettingsSection::General => IconName::Settings,
            SettingsSection::Controller => IconName::Gamepad2,
            SettingsSection::GameDefaults => IconName::Gamepad2,
            SettingsSection::PerformanceHud => IconName::Gauge,
            SettingsSection::Appearance => IconName::Palette,
            SettingsSection::Storage => IconName::HardDrive,
            SettingsSection::Advanced => IconName::Wrench,
            SettingsSection::Backup => IconName::DatabaseBackup,
            SettingsSection::Logs => IconName::ScrollText,
            SettingsSection::About => IconName::Info,
        }
    }

    /// English search terms for this section (used by both settings search and
    /// the global command palette).
    pub fn search_keywords(self) -> &'static str {
        match self {
            SettingsSection::Accounts => {
                "accounts login sign in logout store epic gog amazon zoom itch xbox steam friends hide show turn off region market country microsoft store"
            }
            SettingsSection::WineManager => {
                "wine proton ge-proton umu runner prefix prefixes bottle download version rollback"
            }
            SettingsSection::Emulators => {
                "emulators emulation rom roms bios retroarch cores retroachievements console systems"
            }
            SettingsSection::General => {
                "general language folder install updates tray window autostart startup quick launch stores shortcuts downloads network discord sunshine"
            }
            SettingsSection::Controller => {
                "controller controllers gamepad buttons mapping pointer overlay big picture guide chord"
            }
            SettingsSection::GameDefaults => {
                "game defaults default launch wine proton performance gpu graphics replay saves gamescope gamemode optiscaler"
            }
            SettingsSection::PerformanceHud => {
                "performance hud mangohud metal overlay fps frametime gpu cpu vram temperature in-game stats"
            }
            SettingsSection::Appearance => {
                "appearance theme colors accent translucency font size layout covers library accessibility reduce motion"
            }
            SettingsSection::Storage => {
                "storage disk drive space size free clean cleanup delete prefix cache artwork stores"
            }
            SettingsSection::Backup => {
                "game saves save backups ludusavi snapshots cloud backup restore sync export csv json schedule automatic computers devices webdav rclone settings library reset defaults factory redefinir danger"
            }
            SettingsSection::Advanced => {
                "advanced helpers binaries caches reset logs import heroic lutris bottles faugus playnite igdb steamgriddb launchbox"
            }
            SettingsSection::Logs => {
                "logs log launcher debug report problem crash panic backtrace show open launch game starts output console"
            }
            SettingsSection::About => {
                "about system information hardware cpu gpu memory driver vulkan os kernel display monitor hdr vrr version license credits update feedback bug issue tour report"
            }
        }
    }

    fn field_section(self) -> Option<FieldSection> {
        match self {
            SettingsSection::General => Some(FieldSection::General),
            SettingsSection::Controller => Some(FieldSection::Controller),
            SettingsSection::Appearance => Some(FieldSection::Appearance),
            SettingsSection::Advanced => Some(FieldSection::Advanced),
            _ => None,
        }
    }
}

/// The settings page: section navigation, a search field filtering every
/// field, and the selected section.
pub struct SettingsView {
    section: SettingsSection,
    general_tab: &'static str,
    defaults_tab: &'static str,
    search: Entity<InputState>,
    query: String,
    app_form: Entity<SettingsForm>,
    defaults_form: Entity<SettingsForm>,
    hud: Entity<HudPanel>,
    log: Entity<LogViewer>,
    crash_reports: Vec<irori_core::crash::CrashReportMeta>,
    backup: Entity<BackupPanel>,
    about_system: Entity<AboutSystemPanel>,
    preview: Entity<AppearancePreview>,
    storage: Entity<StoragePanel>,
    accounts_view: Option<AnyView>,
    wine_view: Option<AnyView>,
    emulators_view: Option<AnyView>,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl SettingsView {
    /// The page opened on `section` (a [`SettingsSection`] route id).
    pub fn new(section: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.common.search_settings"))
        });
        let sub = cx.subscribe_in(
            &search,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let q = state.read(cx).value().to_string();
                    this.set_query(q, window, cx);
                }
            },
        );
        let app_form = cx.new(|cx| {
            let mut form = SettingsForm::new(FormTarget::App, window, cx);
            form.set_compact(true, cx);
            form
        });
        let defaults_form = cx.new(|cx| {
            let mut form = SettingsForm::new(FormTarget::Defaults, window, cx);
            form.set_compact(true, cx);
            form
        });
        let hud = cx.new(|cx| {
            HudPanel::new(HudPanelScope::Global, None, window, cx).with_pinned_preview(true)
        });
        // The upload name identifies the log at the paste service and in the
        // upload history, so it stays the same in every language.
        let log =
            cx.new(|cx| LogViewer::new(Paths::get().launcher_log_file(), "Irori log", window, cx));
        let storage = cx.new(|cx| StoragePanel::new(window, cx));
        let (accounts, settings_model) = {
            let m = models(cx);
            (m.accounts.clone(), m.settings.clone())
        };
        let default_defaults_tab = crate::layout::supported_defaults_tabs()
            .first()
            .map(|tab| tab.id)
            .unwrap_or("launch");
        let mut this = Self {
            section: SettingsSection::General,
            general_tab: "basics",
            defaults_tab: default_defaults_tab,
            search,
            query: String::new(),
            app_form,
            defaults_form,
            hud,
            log,
            crash_reports: Vec::new(),
            backup: cx.new(|cx| BackupPanel::new(window, cx)),
            about_system: cx.new(AboutSystemPanel::new),
            preview: cx.new(AppearancePreview::new),
            storage: storage.clone(),
            accounts_view: None,
            wine_view: None,
            emulators_view: None,
            language: LanguageStamp::new(),
            // The header's Rescan button shows the measuring; accounts updates
            // the expired-login indicator on the Accounts section row; settings
            // keeps the Logs page's "Show the log when a game starts" toggle live.
            _subscriptions: vec![
                sub,
                cx.observe(&storage, |_, _, cx| cx.notify()),
                cx.observe(&accounts, |_, _, cx| cx.notify()),
                cx.observe(&settings_model, |_, _, cx| cx.notify()),
            ],
        };
        this.open_route_id(&section, true, window, cx);
        this
    }

    /// The current section.
    pub fn section(&self) -> SettingsSection {
        self.section
    }

    /// The current search query.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Show a section (route id), sub-tab (`<section>/<subtab>`), or direct
    /// setting (`field:<path>`); the shell calls this when the route changes
    /// while the page is open.
    pub fn set_section(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_route_id(id, false, window, cx);
    }

    fn open_route_id(
        &mut self,
        id: &str,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = id.strip_prefix("field:") {
            if self.open_field(path, window, cx) {
                return;
            }
            self.open(SettingsSection::General, false, window, cx);
            return;
        }
        if id == "downloads" {
            self.general_tab = "downloads";
            self.open(SettingsSection::General, false, window, cx);
            return;
        }
        if let Some((sec, sub)) = id.split_once('/') {
            let target = SettingsSection::from_id(sec);
            self.apply_subtab_id(target, sub, cx);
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
            self.backup.update(cx, |b, cx| b.set_tab(tab, cx));
            self.open(SettingsSection::Backup, false, window, cx);
            return;
        }
        let target = SettingsSection::from_id(id);
        if matches!(id, "storage-caches" | "cleanup") {
            self.open(target, false, window, cx);
            let focus =
                (id == "storage-caches").then_some(irori_services::storage::CleanupKind::ArtCache);
            self.storage
                .update(cx, |s, cx| s.open_cleanup_focus(focus, window, cx));
            return;
        }
        if !force
            && target == self.section
            && self.query.is_empty()
            && (!target.is_embedded() || self.embedded_view(target).is_some())
        {
            return;
        }
        self.open(target, false, window, cx);
    }

    fn apply_subtab_id(&mut self, section: SettingsSection, tab: &str, cx: &mut Context<Self>) {
        match section {
            SettingsSection::General => {
                let normalized = match tab {
                    "library" => "integrations",
                    other => other,
                };
                if let Some(found) = crate::layout::GENERAL_TABS
                    .iter()
                    .find(|t| t.id == normalized)
                {
                    self.general_tab = found.id;
                }
            }
            SettingsSection::GameDefaults => {
                if let Some(found) = crate::layout::supported_defaults_tabs()
                    .into_iter()
                    .find(|t| t.id == tab)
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
                    self.backup.update(cx, |b, cx| b.set_tab(backup_tab, cx));
                }
            }
            _ => {}
        }
    }

    fn open_field(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(spec) = crate::registry::find(path) else {
            return false;
        };
        if !spec.supported_on_host() || spec.scope == crate::registry::Scope::GameOnly {
            return false;
        }
        if matches!(spec.section, FieldSection::Saves | FieldSection::CloudSaves) {
            self.open(SettingsSection::Backup, false, window, cx);
            self.backup
                .update(cx, |b, cx| b.reveal_field(spec.path, window, cx));
            return true;
        }
        let target = SettingsSection::from_field_section(spec.section);
        if let Some(tab) = crate::layout::subtab_of(spec) {
            self.apply_subtab_id(target, tab, cx);
        }
        self.open(target, false, window, cx);
        let form = match spec.scope {
            crate::registry::Scope::App => self.app_form.clone(),
            crate::registry::Scope::Shared => self.defaults_form.clone(),
            crate::registry::Scope::GameOnly => return false,
        };
        let revealed = form.update(cx, |f, cx| f.reveal_field(spec, window, cx));
        if !revealed {
            let label = spec.label_text().to_string();
            self.search
                .update(cx, |s, cx| s.set_value(label.clone(), window, cx));
            self.set_query(label, window, cx);
        }
        true
    }

    fn embedded_view(&self, section: SettingsSection) -> Option<AnyView> {
        match section {
            SettingsSection::Accounts => self.accounts_view.clone(),
            SettingsSection::WineManager => self.wine_view.clone(),
            SettingsSection::Emulators => self.emulators_view.clone(),
            _ => None,
        }
    }

    /// The shared application-fields form (General, Appearance, Advanced).
    pub fn app_form(&self) -> &Entity<SettingsForm> {
        &self.app_form
    }

    #[cfg(test)]
    pub(crate) fn search_input(&self) -> Entity<InputState> {
        self.search.clone()
    }

    /// The game defaults form.
    pub fn defaults_form(&self) -> &Entity<SettingsForm> {
        &self.defaults_form
    }

    pub(crate) fn defaults_tab(&self) -> &'static str {
        self.defaults_tab
    }

    pub(crate) fn set_defaults_tab(
        &mut self,
        tab: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.defaults_tab = tab;
        self.open(SettingsSection::GameDefaults, false, window, cx);
    }

    pub(crate) fn open_section(
        &mut self,
        section: SettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(section, true, window, cx);
    }

    pub(crate) fn open_general_basics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.general_tab = "basics";
        self.open(SettingsSection::General, true, window, cx);
    }

    #[cfg(test)]
    pub(crate) fn set_subtab_for_test(
        &mut self,
        tab: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_subtab(tab, window, cx);
    }

    #[cfg(test)]
    pub(crate) fn backup_panel(&self) -> &Entity<BackupPanel> {
        &self.backup
    }

    #[cfg(test)]
    pub(crate) fn storage_panel(&self) -> &Entity<StoragePanel> {
        &self.storage
    }

    fn set_subtab(&mut self, tab: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        match self.section {
            SettingsSection::General => {
                self.general_tab = match tab {
                    "library" => "integrations",
                    other => other,
                };
            }
            SettingsSection::GameDefaults => self.defaults_tab = tab,
            _ => return,
        }
        self.open(self.section, false, window, cx);
    }

    pub(crate) fn open_section_from_footer(
        &mut self,
        section: SettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(section, true, window, cx);
    }

    fn open(
        &mut self,
        section: SettingsSection,
        sync_nav: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let section = if section.supported_on_host() {
            section
        } else {
            SettingsSection::General
        };
        if self.section == SettingsSection::Logs && section != SettingsSection::Logs {
            self.log.update(cx, |l, _| l.stop());
        }
        self.section = section;
        if !self.query.is_empty() {
            self.query.clear();
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        if let Some(fs) = section.field_section() {
            let subtab = match section {
                SettingsSection::General => Some(self.general_tab),
                _ => None,
            };
            self.app_form.update(cx, |f, cx| {
                f.set_sections(vec![fs], cx);
                f.set_subtab(subtab, cx);
            });
        }
        match section {
            SettingsSection::Accounts if self.accounts_view.is_none() => {
                self.accounts_view = irori_ui::hooks::accounts_view(window, cx);
            }
            SettingsSection::WineManager if self.wine_view.is_none() => {
                self.wine_view = irori_ui::hooks::wine_manager_view(window, cx);
            }
            SettingsSection::Emulators if self.emulators_view.is_none() => {
                self.emulators_view = irori_ui::hooks::emulators_view(window, cx);
            }
            SettingsSection::GameDefaults => {
                let fs = crate::layout::defaults_section_for_tab(self.defaults_tab);
                let tab = self.defaults_tab;
                self.defaults_form.update(cx, |f, cx| {
                    f.set_sections(vec![fs], cx);
                    f.set_subtab(Some(tab), cx);
                    f.load_wine_versions(window, cx);
                });
                self.probe_linux_hud_env(window, cx);
            }
            SettingsSection::Logs => {
                self.log.update(cx, |l, cx| l.start(window, cx));
                self.load_crash_reports(window, cx);
            }
            SettingsSection::About => {
                self.about_system
                    .update(cx, |panel, cx| panel.ensure_loaded(window, cx));
            }
            SettingsSection::Storage => {
                self.storage.update(cx, |s, cx| s.ensure_loaded(window, cx))
            }
            _ => {}
        }
        if sync_nav {
            let navigator = nav::navigator(cx);
            let target = nav::Route::Settings(section.id().into());
            let should_sync = {
                let current = navigator.read(cx).current();
                current.section() == "settings" && current != &target
            };
            if should_sync {
                navigator.update(cx, |n, cx| n.replace(target, cx));
            }
        }
        cx.notify();
    }

    fn set_query(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        if query.trim() == self.query.trim() {
            self.query = query;
            return;
        }
        self.query = query;
        if self.query.trim().is_empty() {
            let section = self.section;
            self.query.clear();
            self.open(section, false, window, cx);
            return;
        }
        let q = self.query.clone();
        self.app_form.update(cx, |f, cx| f.set_query(&q, cx));
        self.defaults_form.update(cx, |f, cx| {
            f.set_query(&q, cx);
            f.load_wine_versions(window, cx);
        });
        cx.notify();
    }

    /// Show this information instead of reading the computer's.
    #[cfg(test)]
    pub(crate) fn show_sysinfo_for_test(
        &mut self,
        info: std::sync::Arc<irori_runtime::sysinfo::SystemInfo>,
        displays: std::sync::Arc<irori_services::displays::DisplayReport>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.about_system
            .update(cx, |p, cx| p.show_sysinfo_for_test(info, displays, cx));
        self.open(SettingsSection::About, false, window, cx);
    }

    #[cfg(test)]
    pub(crate) fn about_system_panel(&self) -> &Entity<AboutSystemPanel> {
        &self.about_system
    }

    fn render_nav(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let searching = !self.query.trim().is_empty();
        let accounts_expired = models(cx).accounts.read(cx).any_expired();
        let warning_dot = cx.theme().warning;
        let mut list = v_flex()
            .id("settings-nav-list")
            .flex_1()
            .min_h_0()
            .gap_0p5()
            .overflow_y_scrollbar();
        for (gx, group) in crate::layout::SIDEBAR_GROUPS.iter().enumerate() {
            let items: Vec<SettingsSection> = group
                .sections
                .iter()
                .copied()
                .filter(|s| s.supported_on_host())
                .collect();
            if items.is_empty() {
                continue;
            }
            list = list.child(sidebar_section_label(t(group.label_key), gx == 0, cx));
            for s in items {
                let dot =
                    (s == SettingsSection::Accounts && accounts_expired).then_some(warning_dot);
                list = list.child(nav_button_with_dot(
                    ElementId::Name(format!("settings-nav-{}", s.id()).into()),
                    s.icon(),
                    s.label(),
                    !searching && s == self.section,
                    dot,
                    cx.listener(move |this, _, window, cx| this.open(s, true, window, cx)),
                ));
            }
        }
        v_flex()
            .w(rems(15.))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .p_3()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                Input::new(&self.search)
                    .id("settings-search")
                    .aria_label(t("settings.common.search_settings"))
                    .prefix(Icon::new(IconName::Search).small())
                    .cleanable(true)
                    .mb_2(),
            )
            .child(list)
    }

    fn render_subtabs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, tabs, current): (&'static str, Vec<crate::layout::SubTab>, &'static str) =
            match self.section {
                SettingsSection::General => (
                    "settings-general-tabs",
                    crate::layout::GENERAL_TABS.to_vec(),
                    self.general_tab,
                ),
                SettingsSection::GameDefaults => (
                    "settings-defaults-tabs",
                    crate::layout::supported_defaults_tabs(),
                    self.defaults_tab,
                ),
                _ => return None,
            };
        if tabs.len() <= 1 {
            return None;
        }
        let selected = tabs.iter().position(|tab| tab.id == current).unwrap_or(0);
        let tab_ids: Vec<&'static str> = tabs.iter().map(|tab| tab.id).collect();
        Some(
            div()
                .pb_2()
                .child(
                    TabBar::new(id)
                        .underline()
                        .large()
                        .selected_index(selected)
                        .children(tabs.iter().map(|tab| Tab::new().label(t(tab.label_key))))
                        .on_click(cx.listener(move |this, ix: &usize, window, cx| {
                            if let Some(&tab_id) = tab_ids.get(*ix) {
                                this.set_subtab(tab_id, window, cx);
                            }
                        })),
                )
                .into_any_element(),
        )
    }

    fn render_search(&self, cx: &mut Context<Self>) -> AnyElement {
        let q = irori_services::search::fold(&self.query);
        let pages: Vec<SettingsSection> = if q.is_empty() {
            Vec::new()
        } else {
            SettingsSection::ALL
                .into_iter()
                .filter(|s| s.supported_on_host())
                .filter(|s| {
                    let hay = irori_services::search::fold(&format!(
                        "{} {} {}",
                        s.label(),
                        s.english_label(),
                        s.search_keywords()
                    ));
                    q.split(' ').all(|t| hay.contains(t))
                })
                .collect()
        };
        let count =
            self.app_form.read(cx).visible_count() + self.defaults_form.read(cx).visible_count();
        if count == 0 && pages.is_empty() {
            return EmptyState::new(
                IconName::Search,
                t_args("settings.common.no_match", &[("query", self.query.trim())]),
            )
            .description(t("settings.search.empty_hint"))
            .into_any_element();
        }
        v_flex()
            .w_full()
            .when(!pages.is_empty(), |v| {
                v.child(group_heading(t("settings.search.pages"), cx))
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .children(pages.into_iter().map(|s| {
                                Button::new(ElementId::Name(
                                    format!("search-page-{}", s.id()).into(),
                                ))
                                .debug_selector(move || format!("search-page-{}", s.id()))
                                .outline()
                                .icon(s.icon())
                                .label(s.label())
                                .on_click(cx.listener(
                                    move |this, _, window, cx| this.open(s, true, window, cx),
                                ))
                            })),
                    )
            })
            .child(self.app_form.clone())
            .child(self.defaults_form.clone())
            .into_any_element()
    }

    fn load_crash_reports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let list = cx
                .background_executor()
                .spawn(async move { irori_core::crash::list_reports(&Paths::get().logs_dir()) })
                .await;
            this.update(cx, |this, cx| {
                this.crash_reports = list;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn delete_crash_report(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result =
                cx.background_executor()
                    .spawn(async move {
                        irori_core::crash::delete_report(&Paths::get().logs_dir(), &path)
                    })
                    .await;
            this.update_in(cx, |this, window, cx| {
                if let Err(e) = result {
                    window.push_notification(
                        Notification::error(format!("{e}"))
                            .title(t("settings.crash.delete_failed")),
                        cx,
                    );
                } else {
                    this.load_crash_reports(window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn render_crash_reports(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.crash_reports.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let (border, muted_fg, warning) = (theme.border, theme.muted_foreground, theme.warning);
        let rows = self.crash_reports.iter().enumerate().map(|(ix, report)| {
            let when = crate::crash_report::format_crash_timestamp(report.timestamp)
                .unwrap_or_else(|| {
                    report
                        .path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("-")
                        .to_string()
                });
            let msg = report
                .summary
                .message
                .as_deref()
                .filter(|m| !m.trim().is_empty() && *m != "(no message)")
                .or(report.summary.location.as_deref())
                .unwrap_or("-");
            let open_path = report.path.clone();
            let reveal_path = report.path.clone();
            let delete_path = report.path.clone();
            h_flex()
                .gap_3()
                .px_3()
                .py_2()
                .items_center()
                .when(ix > 0, |r| r.border_t_1().border_color(border))
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .small()
                        .text_color(warning),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .truncate()
                                .child(msg.to_string()),
                        )
                        .child(div().text_xs().text_color(muted_fg).truncate().child(when)),
                )
                .child(
                    Button::new(ElementId::Name(format!("crash-review-{ix}").into()))
                        .outline()
                        .xsmall()
                        .label(t("settings.crash.review_action"))
                        .on_click(move |_, window, cx| {
                            crate::open_crash_report_sheet(open_path.clone(), window, cx);
                        }),
                )
                .child(
                    Button::new(ElementId::Name(format!("crash-show-{ix}").into()))
                        .ghost()
                        .xsmall()
                        .icon(IconName::FolderOpen)
                        .tooltip(t("settings.logs.show_file"))
                        .on_click(move |_, _, cx| {
                            if reveal_path.exists() {
                                cx.reveal_path(&reveal_path);
                            } else if let Some(dir) = reveal_path.parent() {
                                cx.open_with_system(dir);
                            }
                        }),
                )
                .child(
                    Button::new(ElementId::Name(format!("crash-delete-{ix}").into()))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Trash)
                        .tooltip(t("settings.crash.delete"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.delete_crash_report(delete_path.clone(), window, cx);
                        })),
                )
        });
        Some(
            v_flex()
                .gap_1()
                .child(group_header(
                    t("settings.crash.recent_title"),
                    Some(t("settings.crash.recent_help")),
                    true,
                    cx,
                ))
                .child(panel(cx).children(rows))
                .into_any_element(),
        )
    }

    fn header_actions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match self.section {
            SettingsSection::GameDefaults => Some(self.render_game_defaults_header_action(cx)),
            SettingsSection::Storage => {
                let s = self.storage.read(cx);
                let freeable = s.selected_cleanup_bytes();
                let loading = s.loading();
                let cleaning = s.cleaning();
                Some(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("storage-rescan")
                                .outline()
                                .icon(IconName::RefreshCw)
                                .label(t("settings.storage.rescan"))
                                .loading(loading)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.storage.update(cx, |s, cx| s.load(true, window, cx))
                                })),
                        )
                        .when(freeable > 0, |row| {
                            row.child(
                                Button::new("storage-header-free-up")
                                    .primary()
                                    .icon(IconName::BrushCleaning)
                                    .label(t_args(
                                        "settings.storage.header_free_up",
                                        &[("size", &irori_core::util::format_bytes(freeable))],
                                    ))
                                    .loading(cleaning)
                                    .disabled(cleaning)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.storage.update(cx, |s, cx| {
                                            s.confirm_selected_from_header(window, cx)
                                        })
                                    })),
                            )
                        })
                        .into_any_element(),
                )
            }
            _ => None,
        }
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, window, cx| {
                let placeholder = t("settings.common.search_settings");
                this.search
                    .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
            });
        }
        let searching = !self.query.trim().is_empty();
        let section = self.section;
        let content: AnyElement = if !searching && section.is_embedded() {
            match self.embedded_view(section) {
                Some(view) => div()
                    .id("settings-embedded-content")
                    .debug_selector(|| "settings-embedded-content".into())
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .child(view)
                    .into_any_element(),
                None => v_flex()
                    .id("settings-embedded-fallback")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .p_6()
                    .child(PageHeader::new(section.label()))
                    .into_any_element(),
            }
        } else if !searching && section == SettingsSection::Logs {
            let show_on_launch = models(cx).settings.read(cx).app.show_log_on_launch;
            let show_label = t("settings.field.show_log_on_launch.label");
            let show_toggle = h_flex()
                .id("logs-show-on-launch")
                .debug_selector(|| "logs-show-on-launch".into())
                .gap_2()
                .items_center()
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(show_label.clone()),
                )
                .child(
                    Switch::new("logs-show-on-launch-switch")
                        .checked(show_on_launch)
                        .accessibility_label(show_label)
                        .on_change(|on: &bool, _, cx| {
                            let on = *on;
                            backend(cx)
                                .settings
                                .update_app(|s| s.show_log_on_launch = on);
                        }),
                );
            v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .gap_4()
                .p_6()
                .child(
                    PageHeader::new(section.label())
                        .description(section.description())
                        .action(show_toggle),
                )
                .children(self.render_crash_reports(cx))
                .child(div().flex_1().min_h_0().child(self.log.clone()))
                .into_any_element()
        } else if !searching && section == SettingsSection::PerformanceHud {
            v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .max_w(rems(52.))
                .p_5()
                .pb_4()
                .gap_2()
                .child(PageHeader::new(section.label()).description(section.description()))
                .child(div().flex_1().min_h_0().child(self.hud.clone()))
                .into_any_element()
        } else if !searching && section == SettingsSection::Appearance {
            let border = cx.theme().border;
            v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(border)
                        .child(
                            v_flex()
                                .w_full()
                                .max_w(rems(52.))
                                .px_5()
                                .pt_5()
                                .pb_3()
                                .gap_2()
                                .child(
                                    PageHeader::new(section.label())
                                        .description(section.description()),
                                )
                                .child(self.preview.clone()),
                        ),
                )
                .child(
                    div()
                        .id("settings-content")
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .child(
                            v_flex()
                                .w_full()
                                .max_w(rems(52.))
                                .px_5()
                                .pt_2()
                                .pb_10()
                                .child(self.app_form.clone()),
                        ),
                )
                .into_any_element()
        } else {
            let (title, description): (SharedString, SharedString) = if searching {
                (t("settings.common.search_results"), SharedString::default())
            } else {
                (section.label(), section.description())
            };
            let mut header = PageHeader::new(title);
            if !description.is_empty() {
                header = header.description(description);
            }
            if !searching && let Some(actions) = self.header_actions(cx) {
                header = header.action(actions);
            }
            let summary = (!searching && section == SettingsSection::GameDefaults)
                .then(|| self.render_game_defaults_summary(cx))
                .flatten();
            let subtabs = (!searching).then(|| self.render_subtabs(cx)).flatten();
            let body: AnyElement = if searching {
                self.render_search(cx)
            } else {
                match section {
                    SettingsSection::General => v_flex()
                        .w_full()
                        .child(self.app_form.clone())
                        .children(crate::general_widgets::render_general_footer(
                            self.general_tab,
                            cx,
                        ))
                        .into_any_element(),
                    SettingsSection::Appearance
                    | SettingsSection::Controller
                    | SettingsSection::Advanced => self.app_form.clone().into_any_element(),
                    SettingsSection::Storage => self.storage.clone().into_any_element(),
                    SettingsSection::GameDefaults => self.render_game_defaults_body(cx),
                    SettingsSection::PerformanceHud => self.hud.clone().into_any_element(),
                    SettingsSection::Backup => self.backup.clone().into_any_element(),
                    SettingsSection::About => self.about_system.clone().into_any_element(),
                    SettingsSection::Accounts
                    | SettingsSection::WineManager
                    | SettingsSection::Emulators
                    | SettingsSection::Logs => div().into_any_element(),
                }
            };
            let max_width = if !searching && section == SettingsSection::Storage {
                rems(STORAGE_MAX_WIDTH_REM)
            } else {
                rems(52.)
            };
            div()
                .id("settings-content")
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(
                    v_flex()
                        .w_full()
                        .max_w(max_width)
                        .p_5()
                        .pb_10()
                        .gap_2()
                        .child(header)
                        .children(summary)
                        .children(subtabs)
                        .child(body),
                )
                .into_any_element()
        };
        h_flex()
            .id("settings")
            .size_full()
            .items_stretch()
            .child(self.render_nav(cx))
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_ids_round_trip_and_accept_heroic_names() {
        for s in SettingsSection::ALL {
            if s.supported_on_host() {
                assert_eq!(SettingsSection::from_id(s.id()), s);
            } else {
                assert_eq!(SettingsSection::from_id(s.id()), SettingsSection::General);
            }
        }
        assert_eq!(
            SettingsSection::from_id("games_settings"),
            SettingsSection::GameDefaults
        );
        assert_eq!(
            SettingsSection::from_id("wine"),
            SettingsSection::GameDefaults
        );
        for alias in ["accounts", "account", "login"] {
            assert_eq!(SettingsSection::from_id(alias), SettingsSection::Accounts);
        }
        let expected_wine = if SettingsSection::WineManager.supported_on_host() {
            SettingsSection::WineManager
        } else {
            SettingsSection::General
        };
        for alias in ["wine-manager", "wine_manager", "proton"] {
            assert_eq!(SettingsSection::from_id(alias), expected_wine);
        }
        for alias in ["emulators", "emulation", "roms"] {
            assert_eq!(SettingsSection::from_id(alias), SettingsSection::Emulators);
        }
        let expected_hud = if SettingsSection::PerformanceHud.supported_on_host() {
            SettingsSection::PerformanceHud
        } else {
            SettingsSection::General
        };
        for alias in ["hud", "mangohud", "metal-hud", "performance-hud"] {
            assert_eq!(SettingsSection::from_id(alias), expected_hud);
        }
        for alias in ["about", "system", "systeminfo", "system-info"] {
            assert_eq!(SettingsSection::from_id(alias), SettingsSection::About);
        }
        assert_eq!(SettingsSection::from_id("log"), SettingsSection::Logs);
        assert_eq!(
            SettingsSection::from_id("nonsense"),
            SettingsSection::General
        );
    }
}
