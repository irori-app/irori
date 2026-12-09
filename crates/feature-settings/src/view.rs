//! The application settings page (`Route::Settings`).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
    rems,
};
use irori_ui::components::{CapsuleTab, CapsuleTabs, EmptyState, PageHeader};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models, nav};

use crate::about_system::AboutSystemPanel;
use crate::advanced::{
    OpenSectionFn, TOTAL_ARTWORK_SOURCES, count_active_artwork_sources, render_artwork_summary,
    render_moved_strip,
};
use crate::appearance::AppearancePreview;
use crate::backup::BackupPanel;
use crate::form::{FormTarget, SettingsForm};
use crate::hud::{HudPanel, HudPanelScope};
use crate::i18n::{LanguageStamp, english};
use crate::logs::LogsHubView;
use crate::registry::FieldSection;
use crate::storage::{STORAGE_MAX_WIDTH_REM, StoragePanel};
use crate::widgets::{group_heading, nav_button_with_dot, sidebar_section_label};

/// Sections of the settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsSection {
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
    pub const ALL: [SettingsSection; 12] = [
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
            SettingsSection::WineManager | SettingsSection::Emulators
        )
    }

    /// Route id of the section.
    pub fn id(self) -> &'static str {
        match self {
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
            SettingsSection::WineManager | SettingsSection::Emulators => {
                return SharedString::default();
            }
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
            SettingsSection::WineManager => IconName::Wine,
            SettingsSection::Emulators => IconName::Joystick,
            SettingsSection::General => IconName::Settings,
            SettingsSection::Controller => IconName::Gamepad2,
            SettingsSection::GameDefaults => IconName::SlidersHorizontal,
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
            SettingsSection::WineManager => {
                "wine proton ge-proton umu runner prefix prefixes bottle download version rollback share proton with steam install proton downloads into steam downloadProtonToSteam compatibilitytools"
            }
            SettingsSection::Emulators => {
                "emulators emulation rom roms bios retroarch cores retroachievements console systems"
            }
            SettingsSection::General => {
                "general language folder install updates tray window autostart startup quick launch stores shortcuts downloads network discord sunshine library achievements news deals recomp"
            }
            SettingsSection::Controller => {
                "controller controllers gamepad buttons mapping pointer overlay big picture guide chord"
            }
            SettingsSection::GameDefaults => {
                "game defaults default launch wine proton performance gpu graphics replay saves gamescope gamemode optiscaler"
            }
            SettingsSection::PerformanceHud => {
                "performance hud mangohud metal overlay fps frametime gpu cpu vram temperature in-game stats start hidden no_display"
            }
            SettingsSection::Appearance => {
                "appearance theme colors accent translucency font size layout covers library accessibility reduce motion"
            }
            SettingsSection::Storage => {
                "storage disk drive space size free clean cleanup delete prefix cache clear artwork stores stale metadata"
            }
            SettingsSection::Backup => {
                "game saves save backups ludusavi snapshots cloud backup restore sync export csv json schedule automatic computers devices webdav rclone settings library reset defaults factory redefinir danger"
            }
            SettingsSection::Advanced => {
                "advanced helpers binaries caches reset logs import heroic lutris bottles faugus playnite igdb steamgriddb launchbox github token api rate limit"
            }
            SettingsSection::Logs => {
                "logs log launcher debug diagnostics disablelogs disable_logs write diagnostic logs turn off logs logs folder open logs folder show file report problem crash panic backtrace show open launch game starts output console"
            }
            SettingsSection::About => {
                "about system information hardware cpu gpu memory driver vulkan os kernel display monitor hdr vrr version license credits update check for new versions automatic update iroriCheckForAppUpdates feedback bug issue tour report"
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
    controller_tab: &'static str,
    defaults_tab: &'static str,
    advanced_tab: &'static str,
    search: Entity<InputState>,
    query: String,
    app_form: Entity<SettingsForm>,
    defaults_form: Entity<SettingsForm>,
    hud: Entity<HudPanel>,
    log: Entity<LogsHubView>,
    backup: Entity<BackupPanel>,
    about_system: Entity<AboutSystemPanel>,
    preview: Entity<AppearancePreview>,
    /// Built lazily on first visit to Storage so opening other settings tabs
    /// never allocates `StoragePanel` or its image cache.
    storage: Option<Entity<StoragePanel>>,
    storage_sub: Option<Subscription>,
    wine_view: Option<AnyView>,
    emulators_view: Option<AnyView>,
    nav_focus: gpui_kit::FocusHandle,
    content_focus: gpui_kit::FocusHandle,
    images: Entity<irori_ui::art::LruImageCache>,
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
        let log = cx.new(|cx| LogsHubView::new(window, cx));
        let settings_model = models(cx).settings.clone();
        let default_defaults_tab = crate::layout::supported_defaults_tabs()
            .first()
            .map(|tab| tab.id)
            .unwrap_or("launch");
        let mut this = Self {
            section: SettingsSection::General,
            general_tab: "basics",
            controller_tab: "overview",
            defaults_tab: default_defaults_tab,
            advanced_tab: "artwork",
            search,
            query: String::new(),
            app_form,
            defaults_form,
            hud,
            log,
            backup: cx.new(|cx| BackupPanel::new(window, cx)),
            about_system: cx.new(AboutSystemPanel::new),
            preview: cx.new(AppearancePreview::new),
            storage: None,
            storage_sub: None,
            wine_view: None,
            emulators_view: None,
            nav_focus: cx.focus_handle(),
            content_focus: cx.focus_handle(),
            images: irori_ui::art::LruImageCache::new(24, cx),
            language: LanguageStamp::new(),
            // The header's Rescan button shows the measuring; settings keeps
            // the Advanced summary strip and sub-tab count pills live.
            _subscriptions: vec![sub, cx.observe(&settings_model, |_, _, cx| cx.notify())],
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
        if matches!(id, "accounts" | "account" | "login") {
            nav::navigate(nav::Route::Stores, cx);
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
            let storage = self.ensure_storage(window, cx);
            storage.update(cx, |s, cx| s.open_cleanup_focus(focus, window, cx));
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
                if let Some(found) = crate::layout::GENERAL_TABS.iter().find(|t| t.id == tab) {
                    self.general_tab = found.id;
                }
            }
            SettingsSection::Controller => {
                let normalized = match tab {
                    "controller" => "overview",
                    "games" | "remaps" | "in_game_remaps" => "in-game-remaps",
                    "calibrate" => "test",
                    "big_picture" | "bigpicture" => "big-picture",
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
            SettingsSection::Advanced => {
                if let Some(found) = crate::layout::ADVANCED_TABS.iter().find(|t| t.id == tab) {
                    self.advanced_tab = found.id;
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

    fn ensure_storage(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<StoragePanel> {
        if let Some(storage) = &self.storage {
            return storage.clone();
        }
        let storage = cx.new(|cx| StoragePanel::new(window, cx));
        self.storage_sub = Some(cx.observe(&storage, |_, _, cx| cx.notify()));
        self.storage = Some(storage.clone());
        storage
    }

    /// Drop decoded preview and storage images when leaving `Route::Settings`.
    pub fn clear_inactive_caches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.images
            .update(cx, |images, cx| images.clear(Some(window), cx));
        if let Some(storage) = &self.storage {
            storage.update(cx, |s, cx| s.clear_image_cache(window, cx));
        }
    }

    #[cfg(test)]
    pub(crate) fn storage_panel(&self) -> Option<&Entity<StoragePanel>> {
        self.storage.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn advanced_tab_for_test(&self) -> &'static str {
        self.advanced_tab
    }

    fn set_subtab(&mut self, tab: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        match self.section {
            SettingsSection::General => self.general_tab = tab,
            SettingsSection::Controller => self.controller_tab = tab,
            SettingsSection::GameDefaults => self.defaults_tab = tab,
            SettingsSection::Advanced => self.advanced_tab = tab,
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
            self.log.update(cx, |l, cx| l.stop(cx));
        }
        if self.section == SettingsSection::Storage
            && section != SettingsSection::Storage
            && let Some(storage) = &self.storage
        {
            storage.update(cx, |s, cx| s.clear_image_cache(window, cx));
        }
        self.section = section;
        if !self.query.is_empty() {
            self.query.clear();
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        if let Some(fs) = section.field_section() {
            let subtab = match section {
                SettingsSection::General => Some(self.general_tab),
                SettingsSection::Controller => Some(self.controller_tab),
                SettingsSection::Advanced => Some(self.advanced_tab),
                _ => None,
            };
            self.app_form.update(cx, |f, cx| {
                f.set_sections(vec![fs], cx);
                f.set_subtab(subtab, cx);
            });
        }
        match section {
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
            }
            SettingsSection::About => {
                self.about_system
                    .update(cx, |panel, cx| panel.ensure_loaded(window, cx));
            }
            SettingsSection::Storage => {
                let storage = self.ensure_storage(window, cx);
                storage.update(cx, |s, cx| s.ensure_loaded(window, cx));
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
                list = list.child(nav_button_with_dot(
                    ElementId::Name(format!("settings-nav-{}", s.id()).into()),
                    s.icon(),
                    s.label(),
                    !searching && s == self.section,
                    None,
                    cx.listener(move |this, _, window, cx| this.open(s, true, window, cx)),
                ));
            }
        }
        let config_path = irori_core::Paths::get().config.display().to_string();
        let folder_label = t("settings.nav.settings_folder");
        let folder_tip: SharedString =
            format!("{} ({config_path})", t("settings.nav.settings_folder_tip")).into();
        let muted_fg = cx.theme().muted_foreground;
        let config_footer = div()
            .pt_2()
            .mt_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("settings-open-config-folder")
                    .debug_selector(|| "settings-open-config-folder".into())
                    .ghost()
                    .large()
                    .h_9()
                    .w_full()
                    .accessibility_label(folder_label.clone())
                    .tooltip(folder_tip)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::FolderOpen))
                            .child(div().flex_1().min_w_0().text_ellipsis().child(folder_label))
                            .child(
                                Icon::new(IconName::ExternalLink)
                                    .small()
                                    .text_color(muted_fg),
                            ),
                    )
                    .on_click(|_, window, cx| crate::form::open_config_folder(window, cx)),
            );
        v_flex()
            .track_focus(&self.nav_focus)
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
            .child(config_footer)
    }

    fn render_subtabs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, tabs, current): (&'static str, Vec<crate::layout::SubTab>, &'static str) =
            match self.section {
                SettingsSection::General => (
                    "settings-general-tabs",
                    crate::layout::GENERAL_TABS.to_vec(),
                    self.general_tab,
                ),
                SettingsSection::Controller => (
                    "settings-controller-tabs",
                    crate::layout::CONTROLLER_TABS.to_vec(),
                    self.controller_tab,
                ),
                SettingsSection::GameDefaults => (
                    "settings-defaults-tabs",
                    crate::layout::supported_defaults_tabs(),
                    self.defaults_tab,
                ),
                SettingsSection::Advanced => (
                    "settings-advanced-tabs",
                    crate::layout::supported_advanced_tabs(),
                    self.advanced_tab,
                ),
                _ => return None,
            };
        if tabs.len() <= 1 {
            return None;
        }
        let selected = tabs.iter().position(|tab| tab.id == current).unwrap_or(0);
        let tab_ids: Vec<&'static str> = tabs.iter().map(|tab| tab.id).collect();
        let active_artwork_sources = (self.section == SettingsSection::Advanced).then(|| {
            count_active_artwork_sources(
                &models(cx).settings.read(cx).app,
                backend(cx).steamgrid_key_saved_cached(),
            )
        });
        Some(
            div()
                .pb_2()
                .child(
                    CapsuleTabs::new(id)
                        .selected_index(selected)
                        .children(tabs.iter().map(|tab| {
                            let badge = active_artwork_sources.and_then(|sources| match tab.id {
                                "artwork" => Some(format!("{sources}/{TOTAL_ARTWORK_SOURCES}")),
                                _ => None,
                            });
                            CapsuleTab::new(t(tab.label_key))
                                .icon(tab.icon)
                                .opt_badge(badge.map(SharedString::from))
                        }))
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
        const STORES_KEYWORDS: &str = "stores accounts login sign in logout disconnect unlink auto-detect startup store epic gog amazon zoom itch xbox steam friends turn off region market country microsoft store launchers deals comet galaxy presence online status eos overlay egl sync import heroic lutris bottles faugus playnite auto-sync";
        const CONFIG_FOLDER_KEYWORDS: &str =
            "settings folder config directory open json state irori appdata";
        let q = irori_services::search::fold(&self.query);
        let stores_match = !q.is_empty() && {
            let hay = irori_services::search::fold(&format!(
                "{} {} {}",
                t("settings.page.stores"),
                english("settings.page.stores"),
                STORES_KEYWORDS
            ));
            q.split(' ').all(|t| hay.contains(t))
        };
        let config_folder_match = !q.is_empty() && {
            let hay = irori_services::search::fold(&format!(
                "{} {} {}",
                t("settings.nav.settings_folder"),
                english("settings.nav.settings_folder"),
                CONFIG_FOLDER_KEYWORDS
            ));
            q.split(' ').all(|t| hay.contains(t))
        };
        let pages: Vec<SettingsSection> = if q.is_empty() {
            Vec::new()
        } else {
            SettingsSection::ALL
                .into_iter()
                .filter(|s| s.supported_on_host())
                .filter(|s| {
                    let extra = if *s == SettingsSection::Logs {
                        format!(
                            " {} {}",
                            t("settings.logs.write_diagnostic"),
                            t("settings.logs.logs_folder")
                        )
                    } else {
                        String::new()
                    };
                    let hay = irori_services::search::fold(&format!(
                        "{} {} {}{}",
                        s.label(),
                        s.english_label(),
                        s.search_keywords(),
                        extra
                    ));
                    q.split(' ').all(|t| hay.contains(t))
                })
                .collect()
        };
        let count =
            self.app_form.read(cx).visible_count() + self.defaults_form.read(cx).visible_count();
        if count == 0 && pages.is_empty() && !stores_match && !config_folder_match {
            return EmptyState::new(
                IconName::Search,
                t_args("settings.common.no_match", &[("query", self.query.trim())]),
            )
            .description(t("settings.search.empty_hint"))
            .into_any_element();
        }
        v_flex()
            .w_full()
            .when(
                !pages.is_empty() || stores_match || config_folder_match,
                |v| {
                    v.child(group_heading(t("settings.search.pages"), cx))
                        .child(
                            h_flex()
                                .gap_2()
                                .flex_wrap()
                                .when(stores_match, |row| {
                                    row.child(
                                        Button::new("search-page-stores")
                                            .debug_selector(|| "search-page-stores".into())
                                            .outline()
                                            .icon(IconName::Store)
                                            .label(t("settings.page.stores"))
                                            .on_click(|_, _, cx| {
                                                nav::navigate(nav::Route::Stores, cx)
                                            }),
                                    )
                                })
                                .when(config_folder_match, |row| {
                                    row.child(
                                        Button::new("search-page-config-folder")
                                            .debug_selector(|| "search-page-config-folder".into())
                                            .outline()
                                            .icon(IconName::FolderOpen)
                                            .label(t("settings.nav.settings_folder"))
                                            .on_click(|_, window, cx| {
                                                crate::form::open_config_folder(window, cx)
                                            }),
                                    )
                                })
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
                },
            )
            .child(self.app_form.clone())
            .child(self.defaults_form.clone())
            .into_any_element()
    }

    fn step_subtab(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let (tabs, current): (Vec<crate::layout::SubTab>, &'static str) = match self.section {
            SettingsSection::General => (crate::layout::GENERAL_TABS.to_vec(), self.general_tab),
            SettingsSection::Controller => {
                (crate::layout::CONTROLLER_TABS.to_vec(), self.controller_tab)
            }
            SettingsSection::GameDefaults => {
                (crate::layout::supported_defaults_tabs(), self.defaults_tab)
            }
            SettingsSection::Advanced => {
                (crate::layout::supported_advanced_tabs(), self.advanced_tab)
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
            self.apply_subtab_id(self.section, tab.id, cx);
            self.open(self.section, false, window, cx);
        }
    }

    fn header_actions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match self.section {
            SettingsSection::GameDefaults => Some(self.render_game_defaults_header_action(cx)),
            SettingsSection::Storage => {
                let storage = self.storage.as_ref()?;
                let s = storage.read(cx);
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
                                    let storage = this.ensure_storage(window, cx);
                                    storage.update(cx, |s, cx| s.load(true, window, cx))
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
                                        let storage = this.ensure_storage(window, cx);
                                        storage.update(cx, |s, cx| {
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
            v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .p_6()
                .child(self.log.clone())
                .into_any_element()
        } else if !searching && section == SettingsSection::PerformanceHud {
            v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .w_full()
                .max_w(rems(108.))
                .px_5()
                .pt_4()
                .pb_4()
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
            let header_actions = (!searching).then(|| self.header_actions(cx)).flatten();
            let summary = (!searching && section == SettingsSection::GameDefaults)
                .then(|| self.render_game_defaults_summary(cx))
                .flatten();
            let subtabs = (!searching).then(|| self.render_subtabs(cx)).flatten();
            // Pages that already have capsule sub-tabs and no header actions
            // (General, Controller, Advanced) lead directly with the sub-tabs,
            // since the sidebar already names the active section.
            let show_header = searching || subtabs.is_none() || header_actions.is_some();
            let header = show_header.then(|| {
                let (title, description): (SharedString, SharedString) = if searching {
                    (t("settings.common.search_results"), SharedString::default())
                } else {
                    (section.label(), section.description())
                };
                let mut header = PageHeader::new(title);
                if !description.is_empty() {
                    header = header.description(description);
                }
                if let Some(actions) = header_actions {
                    header = header.action(actions);
                }
                header
            });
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
                    SettingsSection::Appearance | SettingsSection::Controller => {
                        self.app_form.clone().into_any_element()
                    }
                    SettingsSection::Advanced => {
                        let view = cx.entity().downgrade();
                        let open_section: OpenSectionFn = Rc::new(move |target, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.open(target, true, window, cx);
                            });
                        });
                        let app_snapshot = models(cx).settings.read(cx).app.clone();
                        let tab_body: AnyElement = match self.advanced_tab {
                            "artwork" => v_flex()
                                .gap_2()
                                .child(render_artwork_summary(
                                    &app_snapshot,
                                    cx.listener(|this, _, window, cx| {
                                        this.open(SettingsSection::Storage, true, window, cx);
                                    }),
                                    cx,
                                ))
                                .child(self.app_form.clone())
                                .into_any_element(),
                            _ => self.app_form.clone().into_any_element(),
                        };
                        v_flex()
                            .w_full()
                            .child(tab_body)
                            .child(render_moved_strip(self.advanced_tab, open_section, cx))
                            .into_any_element()
                    }
                    SettingsSection::Storage => self
                        .storage
                        .clone()
                        .map_or_else(|| div().into_any_element(), |s| s.into_any_element()),
                    SettingsSection::GameDefaults => self.render_game_defaults_body(cx),
                    SettingsSection::PerformanceHud => self.hud.clone().into_any_element(),
                    SettingsSection::Backup => self.backup.clone().into_any_element(),
                    SettingsSection::About => self.about_system.clone().into_any_element(),
                    SettingsSection::WineManager
                    | SettingsSection::Emulators
                    | SettingsSection::Logs => div().into_any_element(),
                }
            };
            let max_width = if !searching && section == SettingsSection::Storage {
                rems(STORAGE_MAX_WIDTH_REM)
            } else if !searching && section == SettingsSection::Controller {
                match self.controller_tab {
                    "overview" => rems(68.),
                    "in-game-remaps" => rems(84.),
                    "test" => rems(118.),
                    _ => rems(52.),
                }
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
                        .children(header)
                        .children(summary)
                        .children(subtabs)
                        .child(body),
                )
                .into_any_element()
        };
        irori_ui::focus_zones::register_zone(
            irori_ui::focus_zones::ZoneSlot::SubNav,
            &self.nav_focus,
            window,
            cx,
        );
        irori_ui::focus_zones::register_zone(
            irori_ui::focus_zones::ZoneSlot::Content,
            &self.content_focus,
            window,
            cx,
        );
        h_flex()
            .image_cache(self.images.clone())
            .id("settings")
            .size_full()
            .items_stretch()
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::PrevTab, window, cx| {
                    this.step_subtab(-1, window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::NextTab, window, cx| {
                    this.step_subtab(1, window, cx);
                }),
            )
            .child(self.render_nav(cx))
            .child(
                div()
                    .track_focus(&self.content_focus)
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .flex()
                    .child(content),
            )
    }
}

#[cfg(test)]
mod tests;
