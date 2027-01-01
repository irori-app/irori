//! Lazy sub-panel initialization, lightweight navigation memory, and
//! active-work detection for [`SettingsView`].

use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Window};
use irori_ui::hooks::{HudPanelHandle, HudPanelScope, hud_panel};
use irori_ui::i18n::t;
use irori_ui::models;

use crate::about_system::AboutSystemPanel;
use crate::appearance::AppearancePreview;
use crate::backup::BackupPanel;
use crate::form::{FormTarget, SettingsForm};
use crate::i18n::LanguageStamp;
use crate::logs::LogsHubView;
use crate::storage::StoragePanel;

use super::{SettingsSection, SettingsView};

/// Lightweight tab/section metadata preserved across event-driven
/// [`SettingsView`] evictions so returning to `Route::Settings` restores the
/// user's last sub-tab without keeping heavy panel entities in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsMemory {
    pub(super) section: SettingsSection,
    pub(super) defaults_expanded: bool,
    pub(super) general_tab: &'static str,
    pub(super) controller_tab: &'static str,
    pub(super) defaults_tab: &'static str,
}

impl SettingsView {
    /// The page opened on `section`, restoring sub-tab selections from `memory`.
    pub fn new_with_memory(
        section: SharedString,
        memory: Option<SettingsMemory>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.common.search_settings"))
        });
        let sub = cx.subscribe_in(
            &search,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let q = state.read(cx).value().to_string();
                    this.set_query(q, window, cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.open_first_search_match(window, cx);
                }
                _ => {}
            },
        );
        let app_form = cx.new(|cx| {
            let mut form = SettingsForm::new(FormTarget::App, window, cx);
            form.set_compact(true, cx);
            form
        });
        let settings_model = models(cx).settings.clone();
        let default_defaults_tab = crate::layout::supported_defaults_tabs()
            .first()
            .map(|tab| tab.id)
            .unwrap_or("launch");
        let (general_tab, controller_tab, defaults_tab) = match memory {
            Some(m) => (m.general_tab, m.controller_tab, m.defaults_tab),
            None => ("app", "overview", default_defaults_tab),
        };
        let initial_changed_index = {
            let app = settings_model.read(cx).app.clone();
            app.ui
                .highlight_changed_settings
                .then(|| crate::changed_defaults::ChangedSettingsIndex::compute(&app))
        };
        let mut this = Self {
            section: memory.map_or(SettingsSection::General, |m| m.section),
            defaults_expanded: memory.is_some_and(|m| m.defaults_expanded),
            general_tab,
            controller_tab,
            defaults_tab,
            search,
            query: String::new(),
            search_return: None,
            search_scroll: Default::default(),
            only_changes: false,
            app_form: app_form.clone(),
            defaults_form: None,
            hud: None,
            log: None,
            backup: None,
            about_system: None,
            preview: None,
            packs_panel: None,
            addons: None,
            storage: None,
            storage_sub: None,
            wine_view: None,
            emulators_view: None,
            nav_scroll: gpui_kit::ScrollHandle::new(),
            last_revealed: None,
            addons_view: None,
            nav_focus: cx.focus_handle(),
            content_focus: cx.focus_handle(),
            images: irori_ui::art::LruImageCache::new(24, cx),
            changed_index: initial_changed_index,
            language: LanguageStamp::new(),
            // The header's Rescan button shows the measuring; settings keeps
            // the Advanced summary strip and sub-tab count pills live.
            _subscriptions: vec![
                cx.observe_window_bounds(window, |this, _, cx| {
                    this.last_revealed = None;
                    cx.notify();
                }),
                sub,
                cx.subscribe_in(
                    &app_form,
                    window,
                    |this, _, ev: &crate::form::JumpToField, window, cx| {
                        this.jump_to_field(ev.0.path, window, cx);
                    },
                ),
                cx.observe(&settings_model, |this, _, cx| {
                    this.refresh_changed_index(cx);
                    cx.notify();
                }),
            ],
        };
        this.open_route_id(&section, true, window, cx);
        this
    }

    /// Snapshot lightweight section/sub-tab metadata before evicting this view.
    pub fn snapshot_memory(&self) -> SettingsMemory {
        SettingsMemory {
            section: self.section,
            defaults_expanded: self.defaults_expanded,
            general_tab: self.general_tab,
            controller_tab: self.controller_tab,
            defaults_tab: self.defaults_tab,
        }
    }

    /// Whether any active settings operation (backup/restore/sync/reset,
    /// storage cleanup, live HUD preview, or Wine/Proton download) is in
    /// progress. `Pages` keeps [`SettingsView`] mounted while this is true.
    pub fn has_active_work(&self, cx: &App) -> bool {
        self.backup
            .as_ref()
            .is_some_and(|b| b.read(cx).has_active_work(cx))
            || self.storage.as_ref().is_some_and(|s| s.read(cx).cleaning())
            || self.hud.as_ref().is_some_and(|h| (h.has_active_work)(cx))
            || irori_ui_dialogs::wine_installs::has_running(cx)
    }

    pub(super) fn ensure_defaults_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SettingsForm> {
        if let Some(form) = &self.defaults_form {
            return form.clone();
        }
        let form = cx.new(|cx| {
            let mut form = SettingsForm::new(FormTarget::Defaults, window, cx);
            form.set_compact(true, cx);
            form
        });
        self._subscriptions.push(cx.subscribe_in(
            &form,
            window,
            |this, _, ev: &crate::form::JumpToField, window, cx| {
                this.jump_to_field(ev.0.path, window, cx);
            },
        ));
        self.defaults_form = Some(form.clone());
        form
    }

    pub(super) fn ensure_hud(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<HudPanelHandle> {
        if let Some(hud) = &self.hud {
            return Some(hud.clone());
        }
        let weak = cx.entity().downgrade();
        let on_open_fps_cap = Rc::new(move |window: &mut Window, cx: &mut App| {
            drop(weak.update(cx, |this, cx| {
                this.jump_to_field("enableDXVKFpsLimit", window, cx);
            }));
        });
        let hud = hud_panel(
            HudPanelScope::Global,
            true,
            Some(on_open_fps_cap),
            window,
            cx,
        )?;
        if cfg!(target_os = "linux") {
            let form = self.ensure_defaults_form(window, cx);
            SettingsForm::bind_hud(&form, &hud, cx);
        }
        self.hud = Some(hud.clone());
        Some(hud)
    }

    pub(super) fn ensure_log(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<LogsHubView> {
        self.log
            .get_or_insert_with(|| cx.new(|cx| LogsHubView::new(window, cx)))
            .clone()
    }

    pub(super) fn ensure_backup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<BackupPanel> {
        self.backup
            .get_or_insert_with(|| cx.new(|cx| BackupPanel::new(window, cx)))
            .clone()
    }

    pub(super) fn ensure_about_system(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Entity<AboutSystemPanel> {
        self.about_system
            .get_or_insert_with(|| cx.new(AboutSystemPanel::new))
            .clone()
    }

    pub(super) fn ensure_preview(&mut self, cx: &mut Context<Self>) -> Entity<AppearancePreview> {
        self.preview
            .get_or_insert_with(|| cx.new(AppearancePreview::new))
            .clone()
    }

    pub(super) fn ensure_packs_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.packs_panel.is_none() {
            self.packs_panel = irori_ui::hooks::addons::packs_settings_panel(window, cx);
        }
    }

    pub(super) fn ensure_storage(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<StoragePanel> {
        if let Some(storage) = &self.storage {
            return storage.clone();
        }
        let storage = cx.new(|cx| StoragePanel::new(window, cx));
        storage.update(cx, |s, _| s.folder_settings = Some(self.app_form.clone()));
        self.storage_sub = Some(cx.observe(&storage, |_, _, cx| cx.notify()));
        self.storage = Some(storage.clone());
        storage
    }
}
